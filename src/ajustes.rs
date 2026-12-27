//! Preferencias del usuario.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::cookies::Cookies;
use crate::descarga::formatos::{Calidad, Pedido};
use crate::descarga::nombres::Modelo;
use crate::idioma::Idioma;
use crate::perfiles::Perfil;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ajustes {
    pub carpeta: PathBuf,
    pub musica: bool,
    /// Calidad de video que se propone; si no existe, la inmediata inferior.
    pub altura: u32,
    pub kbps: u32,
    /// Poner la miniatura como carátula en la música.
    pub caratula: bool,
    pub nombres: Modelo,
    /// Quitar de los videos de YouTube la publicidad que mete su autor.
    pub sin_patrocinios: bool,
    /// Cuántas descargas corren a la vez.
    pub simultaneas: usize,
    /// Velocidad máxima de cada descarga, en KB/s; 0 es sin límite.
    pub limite: u32,
    /// Ofrecer el enlace de video que se haya copiado al volver a la app.
    pub ofrecer_enlaces: bool,
    pub avisar_al_terminar: bool,
    pub abrir_carpeta: bool,
    /// Al cerrar la ventana, la app sigue junto al reloj.
    pub bandeja: bool,
    pub actualizar_ytdlp: bool,
    pub cookies: Cookies,
    pub idioma: Idioma,
    pub apariencia: Apariencia,
    /// Mirar una vez al día si hay una versión nueva de la app.
    pub buscar_versiones: bool,
    /// Vacío hasta que se guarda o borra uno: mientras, valen los de ejemplo.
    pub perfiles: Option<Vec<Perfil>>,
}

/// Colores de la app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Apariencia {
    /// Los mismos que Windows, también si cambian con la app abierta.
    #[default]
    Sistema,
    Clara,
    Oscura,
}

impl Default for Ajustes {
    fn default() -> Self {
        Self {
            carpeta: dirs::download_dir()
                .or_else(dirs::home_dir)
                .unwrap_or_default(),
            musica: false,
            altura: 1080,
            kbps: 192,
            caratula: true,
            nombres: Modelo::Titulo,
            sin_patrocinios: false,
            simultaneas: 2,
            limite: 0,
            ofrecer_enlaces: true,
            avisar_al_terminar: true,
            abrir_carpeta: false,
            bandeja: false,
            actualizar_ytdlp: true,
            cookies: Cookies::Ninguna,
            idioma: Idioma::Sistema,
            apariencia: Apariencia::Sistema,
            buscar_versiones: true,
            perfiles: None,
        }
    }
}

impl Ajustes {
    /// Posición de la calidad preferida dentro de una lista de mayor a menor.
    pub fn elegir(&self, calidades: &[Calidad]) -> usize {
        calidades
            .iter()
            .position(|c| match c.pedido {
                Pedido::Audio { kbps, .. } => kbps <= self.kbps,
                Pedido::Video { .. } => c.altura <= self.altura,
            })
            .unwrap_or(calidades.len().saturating_sub(1))
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::descarga::formatos::{Contenedor, Sonido, calidades_audio};

    #[test]
    fn propone_la_calidad_preferida_o_la_mas_cercana() {
        let video = |altura| Calidad {
            nombre: String::new(),
            altura,
            bytes: None,
            pedido: Pedido::Video {
                pistas: None,
                lado: None,
                contenedor: Contenedor::Mp4,
                voz: None,
            },
        };
        let a = Ajustes::default();
        assert_eq!(a.elegir(&[video(2160), video(1080), video(720)]), 1);
        assert_eq!(a.elegir(&[video(2160), video(720)]), 1);
        assert_eq!(a.elegir(&[video(2160), video(1440)]), 1);
        assert_eq!(a.elegir(&calidades_audio(&[], None, Sonido::Mp3, None)), 1);
    }
}
