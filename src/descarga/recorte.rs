//! Descargar solo una parte de un video o una canción.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::herramientas::Programas;
use crate::proceso::{self, Cancelacion, Linea};
use crate::texto;
use crate::{tr, trf};

/// Inicio y fin, en segundos.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Recorte {
    pub desde: f64,
    pub hasta: f64,
}

impl Recorte {
    /// Lee lo que escribió el usuario. El error ya está listo para mostrarse.
    pub fn leer(desde: &str, hasta: &str, duracion: Option<f64>) -> Result<Self, String> {
        let tiempo = |t: &str| {
            texto::leer_duracion(t).ok_or(
                tr!(
                    "Escribe los tiempos así: 1:30 o 1:02:30.",
                    "Write times like this: 1:30 or 1:02:30."
                )
                .to_owned(),
            )
        };
        let desde = match desde.trim() {
            "" => 0.0,
            t => tiempo(t)?,
        };
        let hasta = match (hasta.trim(), duracion) {
            ("", Some(d)) => d,
            ("", None) => return Err(tr!("Escribe dónde termina.", "Write where it ends.").into()),
            (t, _) => tiempo(t)?,
        };
        if let Some(d) = duracion {
            // La duración en pantalla va redondeada: se perdona ese segundo.
            if desde >= d || hasta > d + 1.0 {
                return Err(trf!(
                    "Solo dura {}.",
                    "It is only {} long.",
                    texto::duracion(d)
                ));
            }
        }
        let hasta = duracion.map_or(hasta, |d| hasta.min(d));
        if hasta <= desde {
            return Err(tr!(
                "El final debe ir después del inicio.",
                "The end must come after the start."
            )
            .into());
        }
        Ok(Self { desde, hasta })
    }

    pub fn segundos(&self) -> f64 {
        self.hasta - self.desde
    }

    /// Baja solo esa parte. ffmpeg se rinde si la red se queda muda, en vez de
    /// esperar para siempre.
    pub(super) fn argumentos(&self) -> [String; 5] {
        [
            "--download-sections".into(),
            format!("*{}-{}", self.desde, self.hasta),
            "--downloader-args".into(),
            "ffmpeg_i:-rw_timeout 20000000".into(),
            // Los capítulos son los del video completo y no coincidirían.
            "--no-embed-chapters".into(),
        ]
    }

    /// Si se corta la red, ffmpeg entrega lo que tenga sin dar ningún error.
    pub(super) fn completo(&self, archivo: &Path, programas: &Programas) -> bool {
        let mut medida = None;
        let _ = proceso::ejecutar(
            Command::new(programas.ffmpeg.join("ffprobe.exe"))
                .args(["-v", "error", "-show_entries", "format=duration"])
                .args(["-of", "csv=p=0"])
                .arg(archivo),
            &Cancelacion::nueva(),
            Some(Duration::from_secs(20)),
            |linea| {
                if let Linea::Salida(l) = linea {
                    medida = l.trim().parse::<f64>().ok();
                }
            },
        );
        let margen = (self.segundos() * 0.03).max(1.5);
        medida.is_none_or(|m| m + margen >= self.segundos())
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn valida_lo_que_se_escribe() {
        let r = |desde, hasta| Recorte::leer(desde, hasta, Some(90.4)).map(|r| (r.desde, r.hasta));
        assert_eq!(r("0:10", "1:05"), Ok((10.0, 65.0)));
        assert_eq!(r("", ""), Ok((0.0, 90.4)));
        assert_eq!(r("5,5", " 20 "), Ok((5.5, 20.0)));
        assert_eq!(r("0", "1:31"), Ok((0.0, 90.4)));
        assert!(r("0", "2:00").unwrap_err().contains("1:30"));
        assert!(r("0:30", "0:30").unwrap_err().contains("después"));
        assert!(r("hola", "0:30").unwrap_err().contains("así"));
        assert!(Recorte::leer("0", "", None).is_err());
    }
}
