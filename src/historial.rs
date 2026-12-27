//! Descargas terminadas.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::{fs, io};

use serde::{Deserialize, Serialize};

use crate::almacen;
use crate::descarga::info::servidor;
use crate::enlaces::clave;
use crate::texto::simple;

const MAXIMO: usize = 500;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entrada {
    pub id: String,
    /// Segundos desde 1970.
    pub fecha: i64,
    pub url: String,
    /// Qué video del enlace es, si trae varios.
    #[serde(default)]
    pub parte: Option<u32>,
    pub titulo: String,
    pub calidad: String,
    pub archivo: PathBuf,
    pub bytes: u64,
}

/// Igual para el mismo video, aunque su enlace se haya compartido de otra forma.
pub fn identidad(url: &str, parte: Option<u32>) -> (String, u32) {
    (clave(url), parte.unwrap_or(1))
}

impl Entrada {
    pub fn es_musica(&self) -> bool {
        const MUSICA: [&str; 6] = ["mp3", "m4a", "opus", "ogg", "wav", "flac"];
        let extension = self.archivo.extension().unwrap_or_default();
        MUSICA.iter().any(|m| extension.eq_ignore_ascii_case(m))
    }

    /// Tiene todas las palabras en el título, el nombre del archivo o el sitio,
    /// en cualquier orden.
    pub fn contiene(&self, busqueda: &str) -> bool {
        let archivo = self.archivo.file_name().unwrap_or_default();
        let donde = format!(
            "{} {} {}",
            self.titulo,
            archivo.to_string_lossy(),
            servidor(&self.url)
        );
        let donde = simple(&donde);
        simple(busqueda)
            .split_whitespace()
            .all(|palabra| donde.contains(palabra))
    }
}

pub struct Historial {
    ruta: PathBuf,
    miniaturas: PathBuf,
    entradas: Vec<Entrada>,
}

impl Historial {
    pub fn abrir(datos: &Path) -> Self {
        let ruta = datos.join("historial.json");
        Self {
            entradas: almacen::leer(&ruta),
            miniaturas: datos.join("miniaturas"),
            ruta,
        }
    }

    /// De la más reciente a la más antigua.
    pub fn entradas(&self) -> &[Entrada] {
        &self.entradas
    }

    /// Lo último que se descargó de cada video, por su [`identidad`].
    pub fn por_video(&self) -> HashMap<(String, u32), Entrada> {
        let antiguas_primero = self.entradas.iter().rev();
        antiguas_primero
            .map(|e| (identidad(&e.url, e.parte), e.clone()))
            .collect()
    }

    pub fn miniatura(&self, id: &str) -> PathBuf {
        self.miniaturas.join(format!("{id}.jpg"))
    }

    pub fn agregar(&mut self, entrada: Entrada) -> io::Result<()> {
        self.entradas.insert(0, entrada);
        for sobrante in self.entradas.drain(MAXIMO.min(self.entradas.len())..) {
            let _ = fs::remove_file(self.miniaturas.join(format!("{}.jpg", sobrante.id)));
        }
        self.guardar()
    }

    /// Quita la entrada; el archivo descargado no se toca.
    pub fn quitar(&mut self, id: &str) -> io::Result<()> {
        self.entradas.retain(|e| e.id != id);
        let _ = fs::remove_file(self.miniatura(id));
        self.guardar()
    }

    pub fn vaciar(&mut self) -> io::Result<()> {
        for e in std::mem::take(&mut self.entradas) {
            let _ = fs::remove_file(self.miniatura(&e.id));
        }
        self.guardar()
    }

    fn guardar(&self) -> io::Result<()> {
        almacen::guardar(&self.ruta, &self.entradas)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn entrada(id: usize) -> Entrada {
        Entrada {
            id: id.to_string(),
            fecha: 0,
            url: String::new(),
            parte: None,
            titulo: format!("Video {id}"),
            calidad: String::new(),
            archivo: PathBuf::new(),
            bytes: 0,
        }
    }

    #[test]
    fn busca_sin_tildes_y_en_cualquier_orden() {
        let e = Entrada {
            titulo: "Canción del Niño – ÉXITO".into(),
            url: "https://www.tiktok.com/@a/video/1".into(),
            archivo: "C:/Música/otro nombre.MP3".into(),
            ..entrada(1)
        };
        for si in ["", "cancion", "nino CANCIÓN", "exito", "tiktok", "otro"] {
            assert!(e.contiene(si), "{si}");
        }
        assert!(!e.contiene("cancion triste"));
        assert!(!e.contiene("Música"), "la carpeta no cuenta");
        assert!(e.es_musica() && !entrada(1).es_musica());
    }

    #[test]
    fn encuentra_lo_ultimo_de_cada_video() {
        let datos = std::env::temp_dir().join(format!("microcer-repetido-{}", std::process::id()));
        let mut h = Historial::abrir(&datos);
        let de = |id, url: &str, parte| Entrada {
            url: url.into(),
            parte,
            ..entrada(id)
        };
        h.agregar(de(1, "https://youtu.be/abc?si=1", None)).unwrap();
        h.agregar(de(2, "https://www.youtube.com/watch?v=abc", None))
            .unwrap();
        h.agregar(de(3, "https://instagram.com/p/A", Some(2)))
            .unwrap();
        let hechos = h.por_video();
        let id = |url, parte| hechos.get(&identidad(url, parte)).map(|e| e.id.as_str());
        assert_eq!(id("https://youtube.com/shorts/abc", Some(1)), Some("2"));
        assert_eq!(id("https://instagram.com/p/A/?igsh=x", Some(2)), Some("3"));
        assert_eq!(id("https://instagram.com/p/A/?igsh=x", None), None);
        fs::remove_dir_all(datos).unwrap();
    }

    #[test]
    fn agrega_quita_y_recuerda() {
        let datos = std::env::temp_dir().join(format!("microcer-historial-{}", std::process::id()));
        let mut h = Historial::abrir(&datos);
        h.agregar(entrada(1)).unwrap();
        h.agregar(entrada(2)).unwrap();
        fs::create_dir_all(datos.join("miniaturas")).unwrap();
        fs::write(h.miniatura("1"), "x").unwrap();
        h.quitar("1").unwrap();
        assert!(!h.miniatura("1").exists());
        assert_eq!(Historial::abrir(&datos).entradas(), [entrada(2)]);
        h.vaciar().unwrap();
        assert!(Historial::abrir(&datos).entradas().is_empty());
        fs::remove_dir_all(datos).unwrap();
    }
}
