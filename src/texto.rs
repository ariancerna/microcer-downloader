//! Cantidades, tiempos y fechas escritos para personas.

use chrono::{DateTime, Datelike, Local};

use crate::idioma::es_ingles;

const MESES: [&str; 12] = [
    "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic",
];
const MESES_EN: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Usa múltiplos de 1024, igual que el Explorador de Windows.
pub fn tamano(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= 1000.0 * MB {
        format!("{:.2} GB", b / MB / 1024.0)
    } else if b >= 100.0 * MB {
        format!("{:.0} MB", b / MB)
    } else if b >= 0.1 * MB {
        format!("{:.1} MB", b / MB)
    } else {
        format!("{:.0} KB", (b / 1024.0).ceil())
    }
}

/// Duración de un video: `1:02:03`.
pub fn duracion(segundos: f64) -> String {
    let s = segundos.round() as u64;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Lee un tiempo escrito a mano: `45`, `1:30`, `1:02:30` o `5,5`.
pub fn leer_duracion(texto: &str) -> Option<f64> {
    let partes: Vec<&str> = texto.trim().split(':').collect();
    if partes.len() > 3 {
        return None;
    }
    let mut total = 0.0;
    for (i, parte) in partes.iter().enumerate() {
        let valido = parte.starts_with(|c: char| c.is_ascii_digit())
            && parte.len() <= 9
            && parte
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, '.' | ','));
        let numero: f64 = valido
            .then(|| parte.replace(',', ".").parse().ok())
            .flatten()?;
        if i > 0 && numero >= 60.0 {
            return None;
        }
        total = total * 60.0 + numero;
    }
    Some(total)
}

/// Tiempo restante aproximado.
pub fn espera(segundos: u64) -> String {
    match segundos {
        0..60 => format!("{} s", segundos.max(1)),
        60..3600 => format!("{} min {} s", segundos / 60, segundos % 60),
        _ => format!("{} h {} min", segundos / 3600, segundos / 60 % 60),
    }
}

/// Minúsculas y sin tildes, para buscar sin tener que escribirlo igual.
pub fn simple(texto: &str) -> String {
    texto
        .chars()
        .flat_map(char::to_lowercase)
        .filter_map(|c| {
            Some(match c {
                'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => 'a',
                'é' | 'è' | 'ë' | 'ê' => 'e',
                'í' | 'ì' | 'ï' | 'î' => 'i',
                'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
                'ú' | 'ù' | 'ü' | 'û' => 'u',
                'ñ' => 'n',
                'ç' => 'c',
                // Tildes escritas como un signo aparte.
                '\u{300}'..='\u{36f}' => return None,
                otro => otro,
            })
        })
        .collect()
}

pub fn fecha(segundos: i64) -> String {
    DateTime::from_timestamp(segundos, 0)
        .map(|f| f.with_timezone(&Local))
        .map(|f| {
            let (dia, mes, hora) = (f.day(), f.month0() as usize, f.format("%H:%M"));
            if es_ingles() {
                format!("{} {dia}, {}, {hora}", MESES_EN[mes], f.year())
            } else {
                format!("{dia} {} {}, {hora}", MESES[mes], f.year())
            }
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn escribe_cantidades_y_tiempos() {
        assert_eq!(tamano(500), "1 KB");
        assert_eq!(tamano(629_172), "0.6 MB");
        assert_eq!(tamano(292_480_667), "279 MB");
        assert_eq!(tamano(1_500_000_000), "1.40 GB");
        assert_eq!(duracion(19.0), "0:19");
        assert_eq!(duracion(3723.4), "1:02:03");
        assert_eq!(espera(0), "1 s");
        assert_eq!(espera(80), "1 min 20 s");
        assert_eq!(espera(7320), "2 h 2 min");
    }
}
