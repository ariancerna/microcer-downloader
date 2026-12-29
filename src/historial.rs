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
/// Mucho más que el historial: cada uno ocupa muy poco.
const MAXIMO_HECHOS: usize = 10_000;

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

/// Lo que se recuerda de un video cuando ya salió del historial, para avisar si
/// se quiere descargar otra vez.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hecho {
    /// De la última [`Entrada`] que tuvo.
    pub id: String,
    pub fecha: i64,
    pub calidad: String,
    /// Vacío si se anotó en la 1.6.0, que no lo guardaba, y ya no está en el
    /// historial.
    #[serde(default)]
    pub archivo: PathBuf,
    /// Su [`identidad`].
    video: (String, u32),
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
    ruta_hechos: PathBuf,
    /// Del más antiguo al más reciente, cada video una sola vez.
    hechos: Vec<Hecho>,
}

impl Historial {
    pub fn abrir(datos: &Path) -> Self {
        let ruta = datos.join("historial.json");
        let ruta_hechos = datos.join("descargados.json");
        let mut historial = Self {
            entradas: almacen::leer(&ruta),
            hechos: almacen::leer(&ruta_hechos),
            miniaturas: datos.join("miniaturas"),
            ruta,
            ruta_hechos,
        };
        // Las versiones anteriores solo guardaban el historial.
        if historial.hechos.is_empty() {
            for i in (0..historial.entradas.len()).rev() {
                historial.recordar(i);
            }
        }
        for h in &mut historial.hechos {
            if h.archivo.as_os_str().is_empty()
                && let Some(e) = historial.entradas.iter().find(|e| e.id == h.id)
            {
                h.archivo.clone_from(&e.archivo);
            }
        }
        historial
    }

    /// De la más reciente a la más antigua.
    pub fn entradas(&self) -> &[Entrada] {
        &self.entradas
    }

    /// Lo último que se descargó de cada video, por su [`identidad`].
    pub fn por_video(&self) -> HashMap<(String, u32), Hecho> {
        let hechos = self.hechos.iter();
        hechos.map(|h| (h.video.clone(), h.clone())).collect()
    }

    /// Dónde se guardó una descarga, aunque ya no quepa en el historial.
    pub fn archivo(&self, id: &str) -> Option<&Path> {
        let entrada = self.entradas.iter().find(|e| e.id == id);
        let hecho = || self.hechos.iter().find(|h| h.id == id);
        entrada
            .map(|e| &e.archivo)
            .or_else(|| hecho().map(|h| &h.archivo))
            .map(PathBuf::as_path)
    }

    /// Anota una entrada como lo último que se descargó de su video.
    fn recordar(&mut self, i: usize) {
        let e = &self.entradas[i];
        let hecho = Hecho {
            id: e.id.clone(),
            fecha: e.fecha,
            calidad: e.calidad.clone(),
            archivo: e.archivo.clone(),
            video: identidad(&e.url, e.parte),
        };
        self.hechos.retain(|h| h.video != hecho.video);
        self.hechos.push(hecho);
        let sobran = self.hechos.len().saturating_sub(MAXIMO_HECHOS);
        self.hechos.drain(..sobran);
    }

    pub fn miniatura(&self, id: &str) -> PathBuf {
        self.miniaturas.join(format!("{id}.jpg"))
    }

    pub fn agregar(&mut self, entrada: Entrada) -> io::Result<()> {
        self.entradas.insert(0, entrada);
        self.recordar(0);
        for sobrante in self.entradas.drain(MAXIMO.min(self.entradas.len())..) {
            let _ = fs::remove_file(self.miniaturas.join(format!("{}.jpg", sobrante.id)));
        }
        self.guardar()
    }

    /// Quita la entrada y olvida que se descargó; el archivo no se toca.
    pub fn quitar(&mut self, id: &str) -> io::Result<()> {
        if let Some(i) = self.entradas.iter().position(|e| e.id == id) {
            let quitada = self.entradas.remove(i);
            let video = identidad(&quitada.url, quitada.parte);
            self.hechos.retain(|h| h.video != video);
            // Pudo descargarse más de una vez.
            let otra = |e: &Entrada| identidad(&e.url, e.parte) == video;
            if let Some(i) = self.entradas.iter().position(otra) {
                self.recordar(i);
            }
        }
        let _ = fs::remove_file(self.miniatura(id));
        self.guardar()
    }

    pub fn vaciar(&mut self) -> io::Result<()> {
        for e in std::mem::take(&mut self.entradas) {
            let _ = fs::remove_file(self.miniatura(&e.id));
        }
        self.hechos.clear();
        self.guardar()
    }

    fn guardar(&self) -> io::Result<()> {
        almacen::guardar(&self.ruta, &self.entradas)?;
        almacen::guardar(&self.ruta_hechos, &self.hechos)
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

        // Al quitar la última vale la anterior, y después ninguna.
        let quedan = |h: &Historial| -> Vec<String> {
            let mut ids: Vec<_> = h.por_video().into_values().map(|x| x.id).collect();
            ids.sort();
            ids
        };
        h.quitar("2").unwrap();
        assert_eq!(quedan(&h), ["1", "3"]);
        h.quitar("1").unwrap();
        assert_eq!(quedan(&h), ["3"]);

        // Quien viene de una versión anterior no pierde lo que tenía.
        fs::remove_file(datos.join("descargados.json")).unwrap();
        assert_eq!(quedan(&Historial::abrir(&datos)), ["3"]);
        fs::remove_dir_all(datos).unwrap();
    }

    #[test]
    fn recuerda_lo_que_ya_no_cabe_en_el_historial() {
        let datos = std::env::temp_dir().join(format!("microcer-hechos-{}", std::process::id()));
        let mut h = Historial::abrir(&datos);
        h.entradas = (1..=MAXIMO).rev().map(entrada).collect();
        for e in &mut h.entradas {
            e.url = format!("https://youtu.be/v{}", e.id);
            e.archivo = format!("C:/{}.mp4", e.id).into();
        }
        h.recordar(MAXIMO - 1);
        let nueva = Entrada {
            url: "https://youtu.be/nuevo".into(),
            ..entrada(MAXIMO + 1)
        };
        h.agregar(nueva).unwrap();
        let mut h = Historial::abrir(&datos);
        assert_eq!(h.entradas().len(), MAXIMO);
        assert!(h.entradas().iter().all(|e| e.id != "1"));
        let primero = identidad("https://youtu.be/v1", None);
        assert!(h.por_video().contains_key(&primero));
        assert_eq!(h.archivo("1"), Some(Path::new("C:/1.mp4")));
        assert_eq!(h.archivo("x"), None);

        // La 1.6.0 no guardaba la ruta: se recupera si sigue en el historial.
        h.recordar(MAXIMO - 1);
        for hecho in &mut h.hechos {
            hecho.archivo = PathBuf::new();
        }
        h.guardar().unwrap();
        let ruta = datos.join("descargados.json");
        let sin_ruta = fs::read_to_string(&ruta).unwrap();
        let sin_ruta = sin_ruta.replace("\"archivo\": \"\",", "");
        assert!(!sin_ruta.contains("\"archivo\": \"\""));
        fs::write(&ruta, sin_ruta).unwrap();
        let mut h = Historial::abrir(&datos);
        assert_eq!(h.archivo("1"), Some(Path::new("")));
        let segundo = identidad("https://youtu.be/v2", None);
        assert_eq!(h.por_video()[&segundo].archivo, Path::new("C:/2.mp4"));
        h.vaciar().unwrap();
        assert!(Historial::abrir(&datos).por_video().is_empty());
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
