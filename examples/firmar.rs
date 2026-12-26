//! Herramienta del autor para publicar versiones. No forma parte de la app.
//!
//! `firmar crear CARPETA` crea la pareja de claves.
//! `firmar version NUMERO CAMBIOS INSTALADOR` escribe `version.json` y su firma
//! junto al instalador, con la clave privada de `MICROCER_CLAVE_FIRMA`.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use microcer::actualizador::Version;
use minisign::{KeyAlgorithm, KeyPair, PublicKey, SecretKeyBox};
use sha2::{Digest, Sha256};

type Fin = Result<(), Box<dyn std::error::Error>>;

fn main() -> Fin {
    let argumentos: Vec<String> = std::env::args().skip(1).collect();
    match &argumentos.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["crear", carpeta] => crear(Path::new(carpeta)),
        ["version", numero, cambios, instalador] => {
            firmar(numero, Path::new(cambios), Path::new(instalador))
        }
        _ => Err("Uso: crear CARPETA | version NUMERO CAMBIOS INSTALADOR".into()),
    }
}

fn crear(carpeta: &Path) -> Fin {
    let claves = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519)?;
    fs::create_dir_all(carpeta)?;
    // Perder o cambiar la clave dejaría sin actualizaciones a quien ya tiene la app.
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(carpeta.join("clave-privada.txt"))?
        .write_all(claves.sk.to_box(None)?.into_string().as_bytes())?;
    println!("{}", claves.pk.to_base64());
    Ok(())
}

fn firmar(numero: &str, cambios: &Path, instalador: &Path) -> Fin {
    let clave = std::env::var("MICROCER_CLAVE_FIRMA").map_err(|_| "Falta MICROCER_CLAVE_FIRMA")?;
    let clave = SecretKeyBox::from_string(clave.trim())?.into_unencrypted_secret_key()?;
    let publica = PublicKey::from_secret_key(&clave)?;
    let contenido = fs::read(instalador)?;
    let version = Version {
        version: numero.to_owned(),
        cambios: fs::read_to_string(cambios)?.trim().to_owned(),
        // Junto a `1.1.0.txt` va `1.1.0.en.txt`.
        cambios_en: fs::read_to_string(cambios.with_extension("en.txt"))?
            .trim()
            .to_owned(),
        instalador: instalador
            .file_name()
            .ok_or("El instalador no tiene nombre")?
            .to_string_lossy()
            .into_owned(),
        bytes: contenido.len() as u64,
        sha256: Sha256::digest(&contenido)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
    };
    let json = serde_json::to_vec_pretty(&version)?;
    let firma = minisign::sign(Some(&publica), &clave, &json[..], Some(numero), None)?;
    let destino = instalador.with_file_name("version.json");
    fs::write(&destino, json)?;
    fs::write(destino.with_added_extension("minisig"), firma.into_string())?;
    println!("Firmada con la clave {}", publica.to_base64());
    Ok(())
}
