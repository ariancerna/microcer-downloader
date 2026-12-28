//! Integración con Windows: abrir archivos y permitir una sola ventana.

use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::{null, null_mut};
use std::time::Duration;

use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, WAIT_OBJECT_0};
use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, INFINITE, SetEvent, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_TIP, NIIF_LARGE_ICON, NIIF_RESPECT_QUIET_TIME, NIIF_USER, NIM_ADD,
    NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW, ShellExecuteW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, LoadIconW, SW_SHOWNORMAL,
};

use crate::errores::{Causa, ErrorApp, Resultado};

/// Carpeta con ajustes, historial y componentes.
pub fn carpeta_datos() -> PathBuf {
    // Permite probar la app sin tocar los datos del usuario.
    if let Some(carpeta) = std::env::var_os("MICROCER_DATOS") {
        return carpeta.into();
    }
    std::env::current_exe()
        .ok()
        .and_then(|programa| datos_portables(programa.parent()?))
        .unwrap_or_else(|| {
            dirs::data_local_dir()
                .unwrap_or_else(std::env::temp_dir)
                .join("Microcer Downloader")
        })
}

/// La versión portable se reconoce por su `portable.txt` y guarda todo a su lado.
fn datos_portables(carpeta: &Path) -> Option<PathBuf> {
    carpeta
        .join("portable.txt")
        .is_file()
        .then(|| carpeta.join("datos"))
}

/// La app se puso con el instalador, y por tanto puede actualizarse sola.
pub fn es_instalada() -> bool {
    std::env::current_exe().is_ok_and(|programa| {
        programa.with_file_name("unins000.exe").is_file()
            && !programa.with_file_name("portable.txt").is_file()
    })
}

fn ancha(texto: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    texto.as_ref().encode_wide().chain([0]).collect()
}

/// Señal con la que otra copia pide ver la ventana de esta.
pub struct Llamadas(isize);

/// `None` si la app ya estaba abierta; en ese caso, le pide que se muestre.
///
/// Una copia no puede mostrar la ventana de la otra: si está oculta en la
/// bandeja, solo su dueña sabe volver a dibujarla.
pub fn ser_unica() -> Option<Llamadas> {
    // El instalador también busca este candado para saber si la app está abierta.
    #[cfg_attr(not(debug_assertions), allow(unused_mut))]
    let mut nombre = String::from("Local\\MicrocerDownloader");
    // Permite probar la app sin cerrar la del usuario.
    #[cfg(debug_assertions)]
    if let Ok(otro) = std::env::var("MICROCER_CANDADO") {
        nombre.push_str(&otro);
    }
    let candado = ancha(&nombre);
    let llamada = ancha(nombre + ".Mostrar");
    // SAFETY: las cadenas terminan en cero. El candado y la señal se dejan
    // abiertos a propósito: Windows los libera cuando el proceso termina.
    unsafe {
        CreateMutexW(null(), 0, candado.as_ptr());
        let ocupado = GetLastError() == ERROR_ALREADY_EXISTS;
        let evento = CreateEventW(null(), 0, 0, llamada.as_ptr());
        if !ocupado {
            return Some(Llamadas(evento as isize));
        }
        // Cede a la otra copia el permiso para ponerse al frente.
        AllowSetForegroundWindow(ASFW_ANY);
        SetEvent(evento);
    }
    None
}

impl Llamadas {
    /// Espera a la próxima llamada. `false` si ya no puede haber más.
    pub fn esperar(&self) -> bool {
        // SAFETY: el identificador sigue abierto hasta que termina el proceso.
        unsafe { WaitForSingleObject(self.0 as _, INFINITE) == WAIT_OBJECT_0 }
    }
}

/// Si Windows muestra las apps con colores oscuros.
pub fn usa_colores_oscuros() -> bool {
    let clave = ancha(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let valor = ancha("AppsUseLightTheme");
    let mut claros = 1u32;
    let mut bytes = size_of::<u32>() as u32;
    // SAFETY: los textos terminan en cero y `claros` tiene los bytes indicados.
    let error = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            clave.as_ptr(),
            valor.as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&raw mut claros).cast(),
            &mut bytes,
        )
    };
    error == 0 && claros == 0
}

/// Bytes que se pueden escribir en una carpeta, aunque todavía no exista.
pub fn espacio_libre(carpeta: &Path) -> Option<u64> {
    let existe = carpeta.ancestors().find(|c| c.is_dir())?;
    // Las carpetas de red solo valen con la barra final.
    let ruta = ancha(existe.join(""));
    let mut libre = 0;
    // SAFETY: `ruta` termina en cero y `libre` vive durante la llamada.
    let ok = unsafe { GetDiskFreeSpaceExW(ruta.as_ptr(), &mut libre, null_mut(), null_mut()) };
    (ok != 0).then_some(libre)
}

/// Texto que el usuario tiene copiado.
pub fn portapapeles() -> Option<String> {
    // Permite probar la app sin tocar el portapapeles del usuario.
    #[cfg(debug_assertions)]
    if let Ok(texto) = std::env::var("MICROCER_PORTAPAPELES") {
        return Some(texto);
    }
    arboard::Clipboard::new().ok()?.get_text().ok()
}

/// Muestra una notificación de Windows. Espera a que se vea antes de volver.
///
/// `ventana` es el identificador nativo de la ventana de la app.
pub fn notificar(ventana: isize, titulo: &str, texto: &str) {
    fn copiar(destino: &mut [u16], texto: &str) {
        let maximo = destino.len() - 1;
        for (d, u) in destino[..maximo].iter_mut().zip(texto.encode_utf16()) {
            *d = u;
        }
    }
    let mut datos = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: ventana as _,
        uID: 1,
        uFlags: NIF_ICON | NIF_TIP | NIF_INFO,
        dwInfoFlags: NIIF_USER | NIIF_LARGE_ICON | NIIF_RESPECT_QUIET_TIME,
        ..Default::default()
    };
    copiar(&mut datos.szTip, "Microcer Downloader");
    copiar(&mut datos.szInfoTitle, titulo);
    copiar(&mut datos.szInfo, texto);
    // SAFETY: `datos` está completo y vive durante las dos llamadas. El icono 1
    // es el del propio ejecutable y no hay que liberarlo.
    unsafe {
        datos.hIcon = LoadIconW(GetModuleHandleW(null()), 1 as _);
        if Shell_NotifyIconW(NIM_ADD, &datos) != 0 {
            // Quitar antes el icono haría desaparecer la notificación.
            std::thread::sleep(Duration::from_secs(10));
            Shell_NotifyIconW(NIM_DELETE, &datos);
        }
    }
}

/// Abre un archivo con su programa predeterminado.
pub fn abrir_archivo(archivo: &Path) -> Resultado<()> {
    comprobar(archivo)?;
    abrir(archivo.as_os_str())
}

/// Abre una página en el navegador.
pub fn abrir_pagina(url: &str) -> Resultado<()> {
    abrir(url.as_ref())
}

fn abrir(objeto: &std::ffi::OsStr) -> Resultado<()> {
    let ruta = ancha(objeto);
    // SAFETY: las cadenas terminan en cero y los demás parámetros son opcionales.
    let r = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            ancha("open").as_ptr(),
            ruta.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    // Por diseño de Windows, un resultado mayor que 32 significa éxito.
    if r as usize > 32 {
        Ok(())
    } else {
        Err(io::Error::last_os_error().into())
    }
}

/// Muestra el archivo seleccionado en el Explorador.
pub fn abrir_carpeta(archivo: &Path) -> Resultado<()> {
    comprobar(archivo)?;
    Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{}\"", archivo.display()))
        .spawn()?;
    Ok(())
}

fn comprobar(archivo: &Path) -> Resultado<()> {
    if archivo.is_file() {
        Ok(())
    } else {
        Err(ErrorApp::nuevo(
            Causa::ArchivoNoExiste,
            archivo.display().to_string(),
        ))
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn la_version_portable_guarda_todo_a_su_lado() {
        let carpeta =
            std::env::temp_dir().join(format!("microcer-portable-{}", std::process::id()));
        std::fs::create_dir_all(&carpeta).unwrap();
        assert_eq!(datos_portables(&carpeta), None);
        std::fs::write(carpeta.join("portable.txt"), "").unwrap();
        assert_eq!(datos_portables(&carpeta), Some(carpeta.join("datos")));
        std::fs::remove_dir_all(&carpeta).unwrap();
    }
}
