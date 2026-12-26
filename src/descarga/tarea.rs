//! Una descarga de principio a fin: intentos, esperas, reanudación y archivo final.

use std::fs;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_HIDDEN, MOVEFILE_WRITE_THROUGH, MoveFileExW, SetFileAttributesW,
};

use super::formatos::Pedido;
use super::info;
use super::progreso::{self, Avance, Contador, MARCA_ARCHIVO, MARCA_AVANCE, MARCA_PROCESO};
use crate::errores::{Causa, ErrorApp, Resultado};
use crate::herramientas::{Actualizacion, Herramientas, Programas};
use crate::proceso::{self, Cancelacion, Fin, Linea};
use crate::reintentos::Reintentos;

/// Carpeta oculta, junto al destino, con lo que aún no termina.
const PARCIALES: &str = ".microcer";
/// La barra se ve fluida con diez cambios por segundo; más solo gasta CPU.
const REFRESCO: Duration = Duration::from_millis(100);

/// Datos para empezar una descarga o continuarla otro día.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tarea {
    pub id: String,
    pub url: String,
    pub titulo: String,
    pub autor: String,
    pub duracion: Option<f64>,
    pub calidad: String,
    pub pedido: Pedido,
    pub bytes: Option<u64>,
    pub destino: PathBuf,
    #[serde(default)]
    pub miniatura: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Evento {
    Preparando,
    Avance(Avance),
    Uniendo,
    Convirtiendo,
    Esperando {
        segundos: u64,
        intento: usize,
        causa: Causa,
    },
    RenovandoYtdlp,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Final {
    Completa { archivo: PathBuf, bytes: u64 },
    Cancelada,
}

/// Lo que la descarga necesita del resto de la app.
pub trait Entorno {
    fn programas(&self) -> Option<Programas>;
    /// Busca una versión nueva de yt-dlp. `true` si instaló una.
    fn renovar(&self, cancelacion: &Cancelacion) -> Resultado<bool>;
}

impl Entorno for Herramientas {
    fn programas(&self) -> Option<Programas> {
        self.programas()
    }

    fn renovar(&self, cancelacion: &Cancelacion) -> Resultado<bool> {
        Ok(matches!(
            self.actualizar_ytdlp(cancelacion)?,
            Actualizacion::Instalada(_)
        ))
    }
}

impl Tarea {
    fn carpeta(&self) -> PathBuf {
        self.destino.join(PARCIALES).join(&self.id)
    }

    /// Borra lo descargado a medias.
    pub fn descartar(&self) -> io::Result<()> {
        match fs::remove_dir_all(self.carpeta()) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        // Solo se borra si no quedan otras descargas pendientes.
        let _ = fs::remove_dir(self.destino.join(PARCIALES));
        Ok(())
    }
}

/// Descarga hasta terminar, cancelar o toparse con un error sin arreglo.
///
/// `json` es la consulta previa del video y ahorra repetirla al empezar.
pub fn ejecutar(
    tarea: &Tarea,
    json: Option<&str>,
    entorno: &dyn Entorno,
    cancelacion: &Cancelacion,
    mut al_cambiar: impl FnMut(Evento),
) -> Resultado<Final> {
    let carpeta = tarea.carpeta();
    preparar_carpeta(tarea, &carpeta)?;
    let consulta = carpeta.join("consulta.json");
    match json {
        Some(json) => fs::write(&consulta, json)?,
        // Los enlaces guardados caducan: al reanudar se piden otros.
        None => olvidar(&consulta)?,
    }

    let mut contador = Contador::nuevo(tarea.bytes, tarea.pedido.partes());
    let mut reintentos = Reintentos::default();
    let mut renovado = false;
    loop {
        al_cambiar(Evento::Preparando);
        let antes = ocupado(&carpeta);
        let usado = entorno.programas().map(|p| p.ytdlp);
        let error = match intentar(
            tarea,
            &carpeta,
            &consulta,
            entorno,
            cancelacion,
            &mut contador,
            &mut al_cambiar,
        ) {
            Ok(Some(archivo)) => {
                let bytes = fs::metadata(&archivo)?.len();
                let archivo = colocar(&archivo, tarea)?;
                let _ = tarea.descartar();
                return Ok(Final::Completa { archivo, bytes });
            }
            Ok(None) => return Ok(Final::Cancelada),
            Err(e) => e,
        };
        olvidar(&consulta)?;

        if error.causa == Causa::ExtractorAntiguo && !renovado {
            renovado = true;
            al_cambiar(Evento::RenovandoYtdlp);
            match entorno.renovar(cancelacion) {
                Ok(true) => continue,
                // Otra descarga simultánea pudo instalar ya la versión nueva.
                Ok(false) if entorno.programas().map(|p| p.ytdlp) != usado => continue,
                _ if cancelacion.cancelada() => return Ok(Final::Cancelada),
                _ => return Err(error),
            }
        }
        if !error.causa.es_pasajera() {
            return Err(error);
        }
        if ocupado(&carpeta) > antes {
            reintentos.reiniciar();
        }
        let Some(espera) = reintentos.siguiente() else {
            return Err(error);
        };
        for segundos in (1..=espera.as_secs()).rev() {
            al_cambiar(Evento::Esperando {
                segundos,
                intento: reintentos.numero(),
                causa: error.causa,
            });
            if !cancelacion.dormir(Duration::from_secs(1)) {
                return Ok(Final::Cancelada);
            }
        }
    }
}

/// Un intento con yt-dlp. `None` si se canceló.
fn intentar(
    tarea: &Tarea,
    carpeta: &Path,
    consulta: &Path,
    entorno: &dyn Entorno,
    cancelacion: &Cancelacion,
    contador: &mut Contador,
    al_cambiar: &mut impl FnMut(Evento),
) -> Resultado<Option<PathBuf>> {
    let programas = entorno
        .programas()
        .ok_or_else(|| ErrorApp::nuevo(Causa::HerramientaFalla, "Falta un componente"))?;
    let mut comando = info::comando(&programas);
    comando
        .args(tarea.pedido.argumentos())
        .args(progreso::argumentos())
        .args(["--retries", "2", "--fragment-retries", "3"])
        // Sin esto, un corte dejaría huecos en el video en vez de dar error.
        .arg("--abort-on-unavailable-fragments")
        .args(["--concurrent-fragments", "4", "--continue"])
        .args(["--output", "archivo.%(ext)s", "--paths"])
        .arg(carpeta);
    if consulta.is_file() {
        comando.arg("--load-info-json").arg(consulta);
    } else {
        comando.arg("--").arg(&tarea.url);
    }

    let mut archivo = None;
    let mut ultimo: Option<Instant> = None;
    let mut errores = String::new();
    let fin = proceso::ejecutar(&mut comando, cancelacion, None, |linea| {
        // yt-dlp reparte sus avisos entre las dos salidas.
        let (Linea::Salida(l) | Linea::Error(l)) = &linea;
        if let Some(datos) = l.strip_prefix(MARCA_AVANCE) {
            if let Some(avance) = contador.anotar(datos)
                && ultimo.is_none_or(|u| u.elapsed() >= REFRESCO)
            {
                ultimo = Some(Instant::now());
                al_cambiar(Evento::Avance(avance));
            }
        } else if let Some(paso) = l.strip_prefix(MARCA_PROCESO) {
            match paso {
                "Merger" => al_cambiar(Evento::Uniendo),
                "ExtractAudio" | "VideoRemuxer" => al_cambiar(Evento::Convirtiendo),
                _ => {}
            }
        } else if let Some(ruta) = l.strip_prefix(MARCA_ARCHIVO) {
            archivo = serde_json::from_str::<PathBuf>(ruta).ok();
        } else if let Linea::Error(l) = linea {
            errores.push_str(&l);
            errores.push('\n');
        }
    })
    .map_err(|e| ErrorApp::nuevo(Causa::HerramientaFalla, e.to_string()))?;

    match (fin, archivo) {
        (Fin::Cancelado, _) => Ok(None),
        (Fin::Terminado(estado), Some(archivo)) if estado.success() && archivo.is_file() => {
            Ok(Some(archivo))
        }
        _ => Err(ErrorApp::de_ytdlp(&errores)),
    }
}

fn preparar_carpeta(tarea: &Tarea, carpeta: &Path) -> Resultado<()> {
    if !tarea.destino.is_dir() {
        return Err(ErrorApp::nuevo(
            Causa::CarpetaNoExiste,
            tarea.destino.display().to_string(),
        ));
    }
    fs::create_dir_all(carpeta)?;
    let oculta = ancha(&tarea.destino.join(PARCIALES));
    // SAFETY: `oculta` es una cadena UTF-16 terminada en cero.
    unsafe { SetFileAttributesW(oculta.as_ptr(), FILE_ATTRIBUTE_HIDDEN) };
    Ok(())
}

fn olvidar(ruta: &Path) -> io::Result<()> {
    match fs::remove_file(ruta) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Bytes de video y audio que hay en la carpeta de la descarga.
fn ocupado(carpeta: &Path) -> u64 {
    fs::read_dir(carpeta).map_or(0, |entradas| {
        entradas
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("archivo."))
            .filter_map(|e| e.metadata().ok())
            .map(|m| m.len())
            .sum()
    })
}

/// Lleva el archivo a su carpeta definitiva sin pisar ninguno existente.
fn colocar(origen: &Path, tarea: &Tarea) -> Resultado<PathBuf> {
    const YA_EXISTE: [i32; 2] = [80, 183];
    // La extensión real puede cambiar: lo que no cabe en WebM llega en MKV.
    let extension = origen
        .extension()
        .map_or(tarea.pedido.extension().into(), |e| e.to_string_lossy());
    let libre = 245usize.saturating_sub(tarea.destino.as_os_str().encode_wide().count());
    let nombre = nombre_archivo(&tarea.titulo, libre.clamp(20, 150));
    let origen_ancho = ancha(origen);
    for n in 1.. {
        let nombre = if n == 1 {
            format!("{nombre}.{extension}")
        } else {
            format!("{nombre} ({n}).{extension}")
        };
        let destino = tarea.destino.join(nombre);
        let destino_ancho = ancha(&destino);
        // SAFETY: ambas rutas son cadenas UTF-16 terminadas en cero. Sin la
        // opción de reemplazar, Windows falla si el archivo ya existe.
        let ok = unsafe {
            MoveFileExW(
                origen_ancho.as_ptr(),
                destino_ancho.as_ptr(),
                MOVEFILE_WRITE_THROUGH,
            )
        };
        if ok != 0 {
            return Ok(destino);
        }
        let e = io::Error::last_os_error();
        if !e.raw_os_error().is_some_and(|c| YA_EXISTE.contains(&c)) {
            return Err(e.into());
        }
    }
    unreachable!("siempre hay un número libre")
}

fn ancha(ruta: &Path) -> Vec<u16> {
    ruta.as_os_str().encode_wide().chain([0]).collect()
}

/// Convierte un título en un nombre de archivo válido en Windows.
pub fn nombre_archivo(titulo: &str, maximo: usize) -> String {
    let limpio: String = titulo
        .chars()
        .map(|c| match c {
            '<' | '>' | '"' | '/' | '\\' | '|' | '?' | '*' | ':' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let mut nombre = String::new();
    let mut unidades = 0;
    for c in limpio
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
    {
        unidades += c.len_utf16();
        if unidades > maximo {
            break;
        }
        nombre.push(c);
    }
    let nombre = nombre.trim_matches([' ', '.']);
    let base = nombre.split('.').next().unwrap_or("").to_uppercase();
    let reservado = matches!(base.trim(), "CON" | "PRN" | "AUX" | "NUL")
        || (base.len() == 4
            && (base.starts_with("COM") || base.starts_with("LPT"))
            && base.ends_with(|c: char| c.is_ascii_digit()));
    if nombre.is_empty() {
        "video".into()
    } else if reservado {
        format!("_{nombre}")
    } else {
        nombre.into()
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn crea_nombres_validos() {
        assert_eq!(nombre_archivo("¿Qué: es / esto?", 150), "¿Qué es esto");
        assert_eq!(nombre_archivo("...", 150), "video");
        assert_eq!(nombre_archivo("..\\..\\Windows", 150), "Windows");
        assert_eq!(nombre_archivo("con", 150), "_con");
        assert_eq!(nombre_archivo("COM1.algo", 150), "_COM1.algo");
        assert_eq!(nombre_archivo("canción 🎵", 150), "canción 🎵");
        assert_eq!(nombre_archivo(&"a".repeat(400), 100).len(), 100);
    }
}
