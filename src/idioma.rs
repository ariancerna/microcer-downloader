//! Idioma de la app: español o inglés.
//!
//! Los textos de Rust llevan los dos idiomas juntos con [`tr!`](crate::tr) y
//! [`trf!`](crate::trf), así que no compilan si falta uno. Los de las pantallas
//! usan `@tr` y se traducen en `idiomas/en/LC_MESSAGES/microcer-downloader.po`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;

/// Lo que se elige en Ajustes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Idioma {
    /// Español si Windows está en español; si no, inglés.
    #[default]
    Sistema,
    Espanol,
    Ingles,
}

static INGLES: AtomicBool = AtomicBool::new(false);

impl Idioma {
    /// Lo usan todos los textos que se escriban a partir de ahora.
    pub fn aplicar(self) {
        let ingles = match self {
            // SAFETY: la función no recibe nada y no puede fallar.
            Self::Sistema => !es_espanol(unsafe { GetUserDefaultUILanguage() }),
            Self::Espanol => false,
            Self::Ingles => true,
        };
        INGLES.store(ingles, Ordering::Relaxed);
    }
}

pub fn es_ingles() -> bool {
    INGLES.load(Ordering::Relaxed)
}

/// El idioma principal ocupa los 10 bits bajos; los demás indican el país.
fn es_espanol(idioma: u16) -> bool {
    idioma & 0x3ff == 0x0a
}

/// Un texto fijo en el idioma de la app: `tr!("Cola", "Queue")`.
#[macro_export]
macro_rules! tr {
    ($es:literal, $en:literal $(,)?) => {
        if $crate::idioma::es_ingles() {
            $en
        } else {
            $es
        }
    };
}

/// Como [`tr!`](crate::tr), pero con datos dentro, igual que `format!`.
#[macro_export]
macro_rules! trf {
    ($es:literal, $en:literal $(, $($dato:tt)*)?) => {
        if $crate::idioma::es_ingles() {
            format!($en $(, $($dato)*)?)
        } else {
            format!($es $(, $($dato)*)?)
        }
    };
}

/// Texto que sigue en pantalla si se cambia de idioma: se escribe al leerlo.
#[derive(Clone)]
pub struct Frase(Arc<dyn Fn() -> String + Send + Sync>);

impl Frase {
    pub fn nueva(escribir: impl Fn() -> String + Send + Sync + 'static) -> Self {
        Self(Arc::new(escribir))
    }

    pub fn leer(&self) -> String {
        (self.0)()
    }
}

impl Default for Frase {
    fn default() -> Self {
        Self::nueva(String::new)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn reconoce_el_espanol_de_cualquier_pais() {
        // España, México, Perú y Estados Unidos.
        assert!([0x0c0a, 0x080a, 0x280a, 0x540a].into_iter().all(es_espanol));
        // Inglés, portugués y catalán.
        assert!(![0x0409, 0x0416, 0x0403].into_iter().any(es_espanol));
    }
}
