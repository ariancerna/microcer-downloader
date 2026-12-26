//! Cookies opcionales para los videos que piden una cuenta.
//!
//! Solo se las pasa a yt-dlp mientras trabaja. La app no las guarda.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use serde::{Deserialize, Serialize};

use crate::errores::{Causa, ErrorApp, Resultado};
use crate::tr;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cookies {
    #[default]
    Ninguna,
    Firefox,
    /// Archivo `cookies.txt` exportado por el usuario.
    Archivo(PathBuf),
}

/// Cookies listas para un solo uso. Al soltarlas se borra la copia temporal.
#[derive(Debug)]
pub struct Preparadas {
    origen: Cookies,
    copia: Option<PathBuf>,
}

/// Un archivo de cookies normal no llega a 1 MB.
const TAMANO_MAXIMO: u64 = 10 * 1024 * 1024;
const PREFIJO: &str = "microcer-cookies-";

impl Cookies {
    pub fn preparar(&self) -> Resultado<Preparadas> {
        static SIGUIENTE: AtomicU32 = AtomicU32::new(0);
        let copia = match self {
            Self::Archivo(ruta) => {
                let contenido = leer(ruta)?;
                // yt-dlp reescribe el archivo al terminar: así no toca el del
                // usuario, ni chocan dos descargas simultáneas.
                let copia = std::env::temp_dir().join(format!(
                    "{PREFIJO}{}-{}.txt",
                    std::process::id(),
                    SIGUIENTE.fetch_add(1, Ordering::Relaxed)
                ));
                fs::write(&copia, contenido).map_err(|e| no_sirve(ruta, &e.to_string()))?;
                Some(copia)
            }
            _ => None,
        };
        Ok(Preparadas {
            origen: self.clone(),
            copia,
        })
    }
}

impl Preparadas {
    pub fn agregar_a(&self, comando: &mut Command) {
        if let Some(copia) = &self.copia {
            comando.arg("--cookies").arg(copia);
        } else if self.origen == Cookies::Firefox {
            comando.args(["--cookies-from-browser", "firefox"]);
        }
    }
}

impl Drop for Preparadas {
    fn drop(&mut self) {
        if let Some(copia) = &self.copia {
            let _ = fs::remove_file(copia);
        }
    }
}

fn no_sirve(ruta: &Path, motivo: &str) -> ErrorApp {
    ErrorApp::nuevo(
        Causa::CookiesNoValidas,
        format!("{}: {motivo}", ruta.display()),
    )
}

/// Comprueba que sea un archivo de cookies de verdad.
pub fn comprobar(ruta: &Path) -> Resultado<()> {
    leer(ruta).map(drop)
}

/// Devuelve solo las cookies, con la cabecera que exige yt-dlp aunque falte
/// en el original o el Bloc de notas la haya alterado.
fn leer(ruta: &Path) -> Resultado<String> {
    let mut bytes = Vec::new();
    fs::File::open(ruta)
        .and_then(|a| a.take(TAMANO_MAXIMO).read_to_end(&mut bytes))
        .map_err(|e| no_sirve(ruta, &e.to_string()))?;
    let mut limpio = "# Netscape HTTP Cookie File\n".to_owned();
    let cabecera = limpio.len();
    for linea in String::from_utf8_lossy(&bytes).lines() {
        let linea = linea.trim_start_matches('\u{feff}');
        // `#HttpOnly_` marca una cookie, no un comentario.
        let datos = linea.strip_prefix("#HttpOnly_").unwrap_or(linea);
        if !datos.starts_with('#') && datos.split('\t').count() == 7 {
            limpio.push_str(linea);
            limpio.push('\n');
        }
    }
    if limpio.len() == cabecera {
        return Err(no_sirve(
            ruta,
            tr!(
                "no tiene el formato de cookies.txt",
                "it is not in cookies.txt format"
            ),
        ));
    }
    Ok(limpio)
}

/// Borra copias que quedaron si la app se cerró de golpe.
pub fn limpiar_copias() {
    let entradas = fs::read_dir(std::env::temp_dir())
        .into_iter()
        .flatten()
        .flatten();
    for entrada in entradas {
        if entrada.file_name().to_string_lossy().starts_with(PREFIJO) {
            let _ = fs::remove_file(entrada.path());
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn copia_las_validas_y_rechaza_lo_demas() {
        let carpeta = std::env::temp_dir().join(format!("prueba-cookies-{}", std::process::id()));
        fs::create_dir_all(&carpeta).unwrap();
        let ruta = carpeta.join("cookies.txt");
        let cookie = "#HttpOnly_.x.com\tTRUE\t/\tTRUE\t0\tsesion\tabc";
        fs::write(&ruta, format!("\u{feff}{cookie}\r\nbasura\r\n")).unwrap();

        let preparadas = Cookies::Archivo(ruta.clone()).preparar().unwrap();
        let copia = preparadas.copia.clone().unwrap();
        assert_eq!(
            fs::read_to_string(&copia).unwrap(),
            format!("# Netscape HTTP Cookie File\n{cookie}\n")
        );
        let mut comando = Command::new("x");
        preparadas.agregar_a(&mut comando);
        assert_eq!(comando.get_args().next().unwrap(), "--cookies");
        drop(preparadas);
        assert!(!copia.exists(), "no debe quedar ninguna copia");

        fs::write(&ruta, "esto no son cookies").unwrap();
        for mala in [ruta, carpeta.join("no existe.txt")] {
            let e = Cookies::Archivo(mala).preparar().unwrap_err();
            assert_eq!(e.causa, Causa::CookiesNoValidas);
        }
        fs::remove_dir_all(carpeta).unwrap();

        let mut comando = Command::new("x");
        Cookies::Ninguna.preparar().unwrap().agregar_a(&mut comando);
        assert_eq!(comando.get_args().count(), 0);
    }
}
