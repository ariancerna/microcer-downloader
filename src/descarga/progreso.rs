//! Une el avance de las pistas de video y audio en una sola barra.

use serde::Deserialize;

pub const MARCA_AVANCE: &str = "[mc-avance]";
pub const MARCA_PROCESO: &str = "[mc-proceso]";
pub const MARCA_ARCHIVO: &str = "[mc-archivo]";
pub const MARCA_DATOS: &str = "[mc-datos]";
pub const MARCA_ESTADO: &str = "[mc-estado]";

/// Argumentos para que yt-dlp informe con datos y no con texto.
pub fn argumentos() -> Vec<String> {
    vec![
        "--newline".into(),
        "--progress".into(),
        "--progress-template".into(),
        format!(
            "download:{MARCA_AVANCE}%(info.format_id)s %(progress.{{downloaded_bytes,total_bytes,total_bytes_estimate,speed}})j"
        ),
        "--progress-template".into(),
        format!("postprocess:{MARCA_PROCESO}%(progress.postprocessor)s"),
        "--print".into(),
        format!("after_move:{MARCA_ARCHIVO}%(filepath)j"),
    ]
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Avance {
    pub hecho: u64,
    pub total: Option<u64>,
    /// De 0 a 1, si se conoce el total.
    pub fraccion: Option<f32>,
    pub velocidad: Option<f64>,
    pub segundos: Option<u64>,
}

#[derive(Deserialize)]
struct Crudo {
    downloaded_bytes: Option<f64>,
    total_bytes: Option<f64>,
    total_bytes_estimate: Option<f64>,
    speed: Option<f64>,
}

struct Parte {
    id: String,
    hecho: u64,
    total: Option<u64>,
}

pub struct Contador {
    estimado: Option<u64>,
    esperadas: usize,
    partes: Vec<Parte>,
    mayor: f32,
}

impl Contador {
    pub fn nuevo(estimado: Option<u64>, esperadas: usize) -> Self {
        Self {
            estimado,
            esperadas,
            partes: Vec::new(),
            mayor: 0.0,
        }
    }

    /// Lee lo que sigue a `MARCA_AVANCE`.
    pub fn anotar(&mut self, texto: &str) -> Option<Avance> {
        let (id, json) = texto.split_once(' ')?;
        // Los subtítulos llegan sin identificador y no cuentan para la barra.
        if id == "NA" {
            return None;
        }
        let crudo: Crudo = serde_json::from_str(json).ok()?;
        let hecho = crudo.downloaded_bytes? as u64;
        let total = crudo
            .total_bytes
            .or(crudo.total_bytes_estimate)
            .map(|t| t as u64);
        match self.partes.iter_mut().find(|p| p.id == id) {
            Some(parte) => (parte.hecho, parte.total) = (hecho, total),
            None => self.partes.push(Parte {
                id: id.into(),
                hecho,
                total,
            }),
        }

        let hecho: u64 = self.partes.iter().map(|p| p.hecho).sum();
        let conocido: Option<u64> = self.partes.iter().map(|p| p.total).sum();
        let total = if self.partes.len() >= self.esperadas {
            conocido.or(self.estimado)
        } else {
            // Falta alguna pista: el total conocido aún no es el definitivo.
            self.estimado.max(conocido)
        }
        .map(|t| t.max(hecho));
        // Las estimaciones bailan, pero la barra nunca retrocede.
        let fraccion = total.filter(|t| *t > 0).map(|t| {
            self.mayor = self.mayor.max((hecho as f64 / t as f64) as f32);
            self.mayor
        });
        let velocidad = crudo.speed.filter(|v| *v > 0.0);
        Some(Avance {
            hecho,
            total,
            fraccion,
            velocidad,
            segundos: total
                .zip(velocidad)
                .map(|(t, v)| ((t - hecho) as f64 / v).ceil() as u64),
        })
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn suma_video_y_audio_sin_retroceder() {
        let mut c = Contador::nuevo(Some(1000), 2);
        let a = c
            .anotar(r#"137 {"downloaded_bytes": 450, "total_bytes": 900, "speed": 50.0}"#)
            .unwrap();
        assert_eq!((a.hecho, a.total), (450, Some(1000)));
        assert_eq!(a.fraccion, Some(0.45));
        assert_eq!(a.segundos, Some(11));
        c.anotar(r#"137 {"downloaded_bytes": 900, "total_bytes": 900}"#);
        let b = c
            .anotar(r#"140 {"downloaded_bytes": 100, "total_bytes": 200}"#)
            .unwrap();
        assert_eq!((b.hecho, b.total), (1000, Some(1100)));
        assert!(b.fraccion.unwrap() >= 0.9);
    }

    #[test]
    fn admite_totales_desconocidos() {
        let mut c = Contador::nuevo(None, 1);
        let a = c
            .anotar(r#"0 {"downloaded_bytes": 10, "total_bytes": null, "speed": null}"#)
            .unwrap();
        assert_eq!((a.hecho, a.total, a.fraccion), (10, None, None));
        assert!(c.anotar("basura").is_none());
        assert!(c.anotar(r#"NA {"downloaded_bytes": 5}"#).is_none());
    }
}
