//! Busca versiones nuevas de la app y las descarga.
//!
//! Cada publicación incluye `version.json`, firmado con una clave que solo tiene
//! el autor. Ese archivo lleva la huella SHA-256 del instalador: si alguien
//! cambia uno de los dos, la actualización se rechaza.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use minisign_verify::{PublicKey, Signature};
use serde::{Deserialize, Serialize};

use crate::almacen;
use crate::errores::{Causa, ErrorApp, Resultado};
use crate::idioma::es_ingles;
use crate::proceso::Cancelacion;
use crate::red;
use crate::{tr, trf};

/// Página que se abre cuando la app no puede actualizarse sola.
pub const PAGINA: &str = "https://github.com/ariancerna/microcer-downloader/releases/latest";
const PUBLICACIONES: &str = "https://github.com/ariancerna/microcer-downloader/releases";
/// Clave pública. Su pareja privada firma cada publicación.
const CLAVE: &str = "RWQDxZjnRIATSi4ei/I3k4vO05iTrVs9/XsFsBVhK8EABModCCih2RIT";
const DIA: i64 = 24 * 60 * 60;

/// Contenido de `version.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    pub version: String,
    /// Novedades, tal como las lee el usuario.
    pub cambios: String,
    /// Las mismas en inglés. La 1.0.0 no lo conoce y lo pasa por alto.
    #[serde(default)]
    pub cambios_en: String,
    /// Nombre del instalador dentro de la publicación.
    pub instalador: String,
    pub bytes: u64,
    pub sha256: String,
}

impl Version {
    pub fn novedades(&self) -> &str {
        if es_ingles() && !self.cambios_en.is_empty() {
            &self.cambios_en
        } else {
            &self.cambios
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Memoria {
    ultima_busqueda: i64,
    /// Versión a la que el usuario respondió «Ahora no».
    omitida: String,
}

pub struct Actualizador {
    ruta: PathBuf,
    carpeta: PathBuf,
    memoria: Mutex<Memoria>,
}

impl Actualizador {
    pub fn abrir(datos: &Path) -> Self {
        let ruta = datos.join("actualizacion.json");
        let carpeta = datos.join("actualizacion");
        // Instalador de la vez anterior: ya cumplió.
        let _ = fs::remove_dir_all(&carpeta);
        Self {
            memoria: Mutex::new(almacen::leer(&ruta)),
            ruta,
            carpeta,
        }
    }

    /// ¿Pasó ya un día desde la última búsqueda?
    pub fn toca_buscar(&self) -> bool {
        let pasado = chrono::Utc::now().timestamp() - self.memoria().ultima_busqueda;
        !(0..DIA).contains(&pasado)
    }

    pub fn esta_omitida(&self, version: &str) -> bool {
        self.memoria().omitida == version
    }

    pub fn omitir(&self, version: &str) {
        self.recordar(|m| version.clone_into(&mut m.omitida));
    }

    /// Versión publicada, solo si es posterior a esta.
    pub fn buscar(&self) -> Resultado<Option<Version>> {
        let base = format!("{}/latest/download/version.json", publicaciones());
        let json = red::leer_bytes(&base, 64 * 1024)?;
        let firma = red::leer_bytes(&format!("{base}.minisig"), 4 * 1024)?;
        let version = leer_version(&json, &firma, CLAVE)?;
        self.recordar(|m| m.ultima_busqueda = chrono::Utc::now().timestamp());
        Ok(es_posterior(&version.version, env!("CARGO_PKG_VERSION")).then_some(version))
    }

    /// Descarga el instalador y comprueba que es exactamente el firmado.
    pub fn descargar(
        &self,
        version: &Version,
        cancelacion: &Cancelacion,
        al_avanzar: impl FnMut(u64),
    ) -> Resultado<PathBuf> {
        fs::create_dir_all(&self.carpeta)?;
        let instalador = self.carpeta.join(&version.instalador);
        let parcial = instalador.with_added_extension("descarga");
        let url = format!(
            "{}/download/v{}/{}",
            publicaciones(),
            version.version,
            version.instalador
        );
        red::descargar(&url, &parcial, &version.sha256, cancelacion, al_avanzar)?;
        fs::rename(&parcial, &instalador)?;
        Ok(instalador)
    }

    fn memoria(&self) -> MutexGuard<'_, Memoria> {
        self.memoria.lock().unwrap()
    }

    /// Si no se puede guardar, como mucho se volverá a preguntar.
    fn recordar(&self, cambio: impl FnOnce(&mut Memoria)) {
        let mut memoria = self.memoria();
        cambio(&mut memoria);
        let _ = almacen::guardar(&self.ruta, &*memoria);
    }
}

fn publicaciones() -> String {
    // Permite probar una actualización completa sin publicar nada.
    #[cfg(debug_assertions)]
    if let Ok(url) = std::env::var("MICROCER_PUBLICACIONES") {
        return url;
    }
    PUBLICACIONES.to_owned()
}

fn leer_version(json: &[u8], firma: &[u8], clave: &str) -> Resultado<Version> {
    let no_sirve = |detalle: String| ErrorApp::nuevo(Causa::DescargaDanada, detalle);
    let firma = String::from_utf8_lossy(firma);
    PublicKey::from_base64(clave)
        .and_then(|clave| clave.verify(json, &Signature::decode(&firma)?, false))
        .map_err(|e| {
            no_sirve(trf!(
                "La firma de la versión no es válida: {e}",
                "The signature of the version is not valid: {e}"
            ))
        })?;
    let version: Version =
        serde_json::from_slice(json).map_err(|e| no_sirve(format!("version.json: {e}")))?;
    // El nombre acaba en una ruta de disco: no puede salir de su carpeta.
    let nombre_valido = version.instalador.ends_with(".exe")
        && version
            .instalador
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    if !nombre_valido || numeros(&version.version).is_none() {
        return Err(no_sirve(
            tr!(
                "version.json tiene datos no válidos",
                "version.json has invalid data"
            )
            .to_owned(),
        ));
    }
    Ok(version)
}

fn numeros(version: &str) -> Option<[u32; 3]> {
    let partes: Vec<u32> = version
        .split('.')
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    partes.try_into().ok()
}

fn es_posterior(nueva: &str, actual: &str) -> bool {
    numeros(nueva) > numeros(actual)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use minisign::{KeyAlgorithm, KeyPair};

    fn version() -> Version {
        Version {
            version: "9.0.0".to_owned(),
            cambios: "Más rápida".to_owned(),
            cambios_en: "Faster".to_owned(),
            instalador: "Microcer-9.0.0.exe".to_owned(),
            bytes: 10,
            sha256: "a".repeat(64),
        }
    }

    fn firmar(claves: &KeyPair, version: &Version) -> (Vec<u8>, Vec<u8>) {
        let json = serde_json::to_vec(version).unwrap();
        let firma = minisign::sign(Some(&claves.pk), &claves.sk, &json[..], None, None).unwrap();
        (json, firma.into_string().into_bytes())
    }

    fn claves() -> KeyPair {
        KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap()
    }

    #[test]
    fn acepta_solo_lo_que_firma_el_autor() {
        let autor = claves();
        let clave = autor.pk.to_base64();
        let (json, firma) = firmar(&autor, &version());
        assert_eq!(leer_version(&json, &firma, &clave).unwrap(), version());

        // Un solo carácter cambiado, otra clave o una firma vacía.
        let alterado = String::from_utf8(json.clone())
            .unwrap()
            .replace("9.0.0", "9.0.1");
        let (_, ajena) = firmar(&claves(), &version());
        for (json, firma) in [
            (alterado.as_bytes(), &firma[..]),
            (&json, &ajena),
            (&json, b""),
        ] {
            let e = leer_version(json, firma, &clave).unwrap_err();
            assert_eq!(e.causa, Causa::DescargaDanada);
        }
    }

    #[test]
    fn rechaza_nombres_que_salen_de_la_carpeta() {
        let autor = claves();
        for nombre in [r"..\otro.exe", "a/b.exe", "guion.bat", r"C:\x.exe"] {
            let (json, firma) = firmar(
                &autor,
                &Version {
                    instalador: nombre.to_owned(),
                    ..version()
                },
            );
            assert!(leer_version(&json, &firma, &autor.pk.to_base64()).is_err());
        }
    }

    #[test]
    fn nunca_vuelve_a_una_version_anterior() {
        assert!(es_posterior("1.0.1", "1.0.0"));
        assert!(es_posterior("1.10.0", "1.9.9"));
        assert!(!es_posterior("1.0.0", "1.0.0"));
        assert!(!es_posterior("0.9.9", "1.0.0"));
        for mala in ["1.0", "1.0.0.0", "v1.0.0", "1.0.0-beta", "", "../1"] {
            assert!(!es_posterior(mala, "0.0.0"), "{mala}");
        }
    }

    #[test]
    fn la_clave_de_la_app_es_valida() {
        assert!(PublicKey::from_base64(CLAVE).is_ok());
    }
}
