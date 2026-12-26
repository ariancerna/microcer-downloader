//! Descargas terminadas.

use std::path::{Path, PathBuf};
use std::{fs, io};

use serde::{Deserialize, Serialize};

use crate::almacen;

const MAXIMO: usize = 500;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entrada {
    pub id: String,
    /// Segundos desde 1970.
    pub fecha: i64,
    pub url: String,
    pub titulo: String,
    pub calidad: String,
    pub archivo: PathBuf,
    pub bytes: u64,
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
            titulo: format!("Video {id}"),
            calidad: String::new(),
            archivo: PathBuf::new(),
            bytes: 0,
        }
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
