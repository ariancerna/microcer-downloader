//! Integración con Windows: abrir archivos y permitir una sola ventana.

use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::null;

use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, SW_RESTORE, SW_SHOWNORMAL, SetForegroundWindow, ShowWindow,
};

use crate::errores::{Causa, ErrorApp, Resultado};

/// Carpeta con ajustes, historial y componentes.
pub fn carpeta_datos() -> PathBuf {
    // Permite probar la app sin tocar los datos del usuario.
    std::env::var_os("MICROCER_DATOS").map_or_else(
        || {
            dirs::data_local_dir()
                .unwrap_or_else(std::env::temp_dir)
                .join("Microcer Downloader")
        },
        PathBuf::from,
    )
}

fn ancha(texto: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    texto.as_ref().encode_wide().chain([0]).collect()
}

/// `false` si la app ya estaba abierta; en ese caso, trae su ventana al frente.
pub fn es_unica(titulo: &str) -> bool {
    let nombre = ancha("Local\\MicrocerDownloader");
    // SAFETY: las cadenas terminan en cero. El candado se deja abierto a
    // propósito: Windows lo libera cuando el proceso termina.
    unsafe {
        CreateMutexW(null(), 0, nombre.as_ptr());
        if GetLastError() != ERROR_ALREADY_EXISTS {
            return true;
        }
        let ventana = FindWindowW(null(), ancha(titulo).as_ptr());
        if !ventana.is_null() {
            ShowWindow(ventana, SW_RESTORE);
            SetForegroundWindow(ventana);
        }
    }
    false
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

/// Abre un archivo con su programa predeterminado.
pub fn abrir_archivo(archivo: &Path) -> Resultado<()> {
    comprobar(archivo)?;
    let ruta = ancha(archivo);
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
