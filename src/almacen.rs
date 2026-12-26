//! Guarda datos en JSON sin riesgo de dejarlos a medias.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Archivos que existen pero no se dejaron leer: no se pueden reemplazar sin más.
static SIN_LEER: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Lee un archivo. Si no existe, devuelve los valores iniciales; si está
/// dañado, además lo aparta para no perderlo.
pub fn leer<T: DeserializeOwned + Default>(ruta: &Path) -> T {
    let bytes = match insistir(20, || fs::read(ruta)) {
        Ok(bytes) => bytes,
        Err(e) => {
            if e.kind() != io::ErrorKind::NotFound {
                sin_leer().push(ruta.to_owned());
            }
            return T::default();
        }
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
    let mut pendientes = sin_leer();
    if let Some(i) = pendientes.iter().position(|p| p == ruta) {
        // Lo que tenía nunca se llegó a ver: se aparta en vez de perderlo.
        insistir(3, || fs::rename(ruta, ruta.with_extension("anterior.json")))?;
        pendientes.remove(i);
    }
    drop(pendientes);
    insistir(3, || fs::rename(&temporal, ruta))
}

fn sin_leer() -> std::sync::MutexGuard<'static, Vec<PathBuf>> {
    SIN_LEER.lock().unwrap_or_else(|e| e.into_inner())
}

/// El antivirus o una copia de seguridad retienen a veces un archivo unos instantes.
fn insistir<T>(veces: u32, operacion: impl Fn() -> io::Result<T>) -> io::Result<T> {
    for _ in 1..veces {
        match operacion() {
            // 5, 32 y 33: acceso denegado, o abierto por otro programa.
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32 | 33)) => {
                thread::sleep(Duration::from_millis(100));
            }
            otro => return otro,
        }
    }
    operacion()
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

    /// Abre el archivo como un antivirus que no deja leerlo a nadie más.
    fn ocupar(ruta: &Path) -> File {
        use std::os::windows::fs::OpenOptionsExt;
        let mut opciones = fs::OpenOptions::new();
        opciones.read(true).share_mode(0).open(ruta).unwrap()
    }

    #[test]
    fn un_archivo_ocupado_no_se_pierde() {
        let carpeta = std::env::temp_dir().join(format!("microcer-ocupado-{}", std::process::id()));
        let ruta = carpeta.join("datos.json");
        guardar(&ruta, &vec![1]).unwrap();

        // Si se libera pronto, se lee como siempre.
        let otro = ocupar(&ruta);
        let soltar = thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            drop(otro);
        });
        assert_eq!(leer::<Vec<u32>>(&ruta), vec![1]);
        soltar.join().unwrap();

        // Si no, lo que tenía queda aparte al guardar lo nuevo.
        let otro = ocupar(&ruta);
        assert_eq!(leer::<Vec<u32>>(&ruta), Vec::<u32>::new());
        assert!(guardar(&ruta, &vec![2]).is_err());
        drop(otro);
        guardar(&ruta, &vec![2]).unwrap();
        guardar(&ruta, &vec![3]).unwrap();
        assert_eq!(leer::<Vec<u32>>(&ruta), vec![3]);
        let aparte = carpeta.join("datos.anterior.json");
        assert_eq!(leer::<Vec<u32>>(&aparte), vec![1]);
        fs::remove_dir_all(carpeta).unwrap();
    }
}
