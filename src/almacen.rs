//! Guarda datos en JSON sin riesgo de dejarlos a medias.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Lee un archivo. Si no existe, devuelve los valores iniciales; si está
/// dañado, además lo aparta para no perderlo.
pub fn leer<T: DeserializeOwned + Default>(ruta: &Path) -> T {
    let Ok(bytes) = fs::read(ruta) else {
        return T::default();
    };
    serde_json::from_slice(&bytes).unwrap_or_else(|_| {
        let _ = fs::rename(ruta, ruta.with_extension("dañado.json"));
        T::default()
    })
}

/// Escribe en un archivo aparte y lo cambia por el definitivo de un solo paso.
pub fn guardar<T: Serialize>(ruta: &Path, datos: &T) -> io::Result<()> {
    if let Some(carpeta) = ruta.parent() {
        fs::create_dir_all(carpeta)?;
    }
    let temporal = ruta.with_extension("tmp");
    let mut archivo = File::create(&temporal)?;
    archivo.write_all(&serde_json::to_vec_pretty(datos)?)?;
    archivo.sync_all()?;
    drop(archivo);
    fs::rename(temporal, ruta)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn guarda_lee_y_aparta_lo_danado() {
        let carpeta = std::env::temp_dir().join(format!("microcer-almacen-{}", std::process::id()));
        let ruta = carpeta.join("datos.json");
        assert_eq!(leer::<Vec<u32>>(&ruta), Vec::<u32>::new());
        guardar(&ruta, &vec![1, 2, 3]).unwrap();
        assert_eq!(leer::<Vec<u32>>(&ruta), vec![1, 2, 3]);
        fs::write(&ruta, "{a medias").unwrap();
        assert_eq!(leer::<Vec<u32>>(&ruta), Vec::<u32>::new());
        assert!(carpeta.join("datos.dañado.json").exists());
        fs::remove_dir_all(carpeta).unwrap();
    }
}
