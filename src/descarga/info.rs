//! Consulta los datos de un video antes de descargarlo.

use std::process::Command;
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use super::formatos::{Calidad, Formato, calidades, calidades_mp3};
use crate::errores::{Causa, ErrorApp, Resultado};
use crate::herramientas::Programas;
use crate::proceso::{self, Cancelacion, Fin, Linea};

#[derive(Debug, Clone)]
pub struct Video {
    pub url: String,
    pub titulo: String,
    pub autor: String,
    pub sitio: String,
    pub duracion: Option<f64>,
    pub miniatura: Option<String>,
    pub mp4: Vec<Calidad>,
    pub mp3: Vec<Calidad>,
    /// Respuesta completa de yt-dlp: ahorra repetir la consulta al descargar.
    pub json: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Crudo {
    #[serde(rename = "_type")]
    tipo: Option<String>,
    title: Option<String>,
    uploader: Option<String>,
    channel: Option<String>,
    extractor_key: Option<String>,
    duration: Option<f64>,
    thumbnail: Option<String>,
    live_status: Option<String>,
    formats: Option<Vec<Formato>>,
    entries: Option<Vec<Value>>,
}

/// Encuentra el enlace web aunque venga entre otro texto o sin `https://`.
///
/// Cualquier otra cosa se rechaza y ni siquiera llega a yt-dlp.
pub fn validar_enlace(texto: &str) -> Resultado<String> {
    let minusculas = texto.to_ascii_lowercase();
    let inicio = ["https://", "http://"]
        .iter()
        .filter_map(|p| minusculas.find(p))
        .min();
    let candidato = texto[inicio.unwrap_or(0)..]
        .split_whitespace()
        .next()
        .unwrap_or("");
    let resto = candidato.split_once("://").map_or(candidato, |(_, r)| r);
    let servidor = resto.split(['/', '?', '#']).next().unwrap_or("");
    let valido = (inicio.is_some() || !candidato.contains("://"))
        && servidor.contains('.')
        && !servidor.starts_with(['.', '-'])
        && !servidor.ends_with('.')
        && servidor
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | ':'));
    if !valido {
        return Err(ErrorApp::nuevo(Causa::EnlaceNoValido, texto.trim()));
    }
    Ok(if inicio.is_some() {
        candidato.to_owned()
    } else {
        format!("https://{candidato}")
    })
}

/// Opciones comunes a consultar y descargar.
pub(super) fn comando(programas: &Programas) -> Command {
    let mut c = Command::new(&programas.ytdlp);
    let mut deno = std::ffi::OsString::from("deno:");
    deno.push(&programas.deno);
    c.args(["--ignore-config", "--encoding", "utf-8", "--color", "never"])
        .args(["--no-playlist", "--playlist-items", "1"])
        .args(["--socket-timeout", "20", "--extractor-retries", "2"])
        .arg("--js-runtimes")
        .arg(deno)
        .arg("--ffmpeg-location")
        .arg(&programas.ffmpeg);
    c
}

/// Consulta un enlace. Devuelve `None` si se canceló.
pub fn consultar(
    url: &str,
    programas: &Programas,
    cancelacion: &Cancelacion,
) -> Resultado<Option<Video>> {
    let url = validar_enlace(url)?;
    let mut json = String::new();
    let mut errores = String::new();
    let fin = proceso::ejecutar(
        comando(programas)
            .args(["--flat-playlist", "--dump-single-json", "--"])
            .arg(&url),
        cancelacion,
        Some(Duration::from_secs(90)),
        |linea| match linea {
            Linea::Salida(l) => json = l,
            Linea::Error(l) => {
                errores.push_str(&l);
                errores.push('\n');
            }
        },
    )
    .map_err(|e| ErrorApp::nuevo(Causa::HerramientaFalla, e.to_string()))?;

    match fin {
        Fin::Cancelado => Ok(None),
        Fin::SinRespuesta => Err(ErrorApp::nuevo(
            Causa::SinConexion,
            format!("yt-dlp dejó de responder\n{errores}"),
        )),
        Fin::Terminado(estado) if estado.success() => interpretar(url, json).map(Some),
        Fin::Terminado(_) => Err(ErrorApp::de_ytdlp(&errores)),
    }
}

fn interpretar(url: String, mut json: String) -> Resultado<Video> {
    let danado = |e: serde_json::Error| {
        ErrorApp::nuevo(Causa::ExtractorAntiguo, format!("Respuesta ilegible: {e}"))
    };
    let mut crudo: Crudo = serde_json::from_str(&json).map_err(danado)?;

    if matches!(crudo.tipo.as_deref(), Some("playlist" | "multi_video")) {
        // Algunas publicaciones llegan como una lista de un solo video.
        let video = crudo
            .entries
            .unwrap_or_default()
            .into_iter()
            .find(|e| e.get("formats").is_some_and(Value::is_array))
            .ok_or_else(|| ErrorApp::nuevo(Causa::EsPlaylist, url.clone()))?;
        json = video.to_string();
        crudo = serde_json::from_value(video).map_err(danado)?;
    }
    if matches!(
        crudo.live_status.as_deref(),
        Some("is_live" | "is_upcoming")
    ) {
        return Err(ErrorApp::nuevo(Causa::EnVivo, url));
    }

    let formatos = crudo.formats.unwrap_or_default();
    let duracion = crudo.duration.filter(|d| *d > 0.0);
    Ok(Video {
        url,
        titulo: crudo
            .title
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| "Sin título".into()),
        autor: crudo.uploader.or(crudo.channel).unwrap_or_default(),
        sitio: crudo.extractor_key.unwrap_or_default(),
        duracion,
        miniatura: crudo.thumbnail,
        mp4: calidades(&formatos, duracion),
        mp3: calidades_mp3(duracion),
        json,
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn encuentra_el_enlace() {
        for (texto, enlace) in [
            ("  https://youtu.be/abc \n", "https://youtu.be/abc"),
            (
                "Mira ¡esto! https://vm.tiktok.com/x/ 😂",
                "https://vm.tiktok.com/x/",
            ),
            ("youtube.com/watch?v=1", "https://youtube.com/watch?v=1"),
            ("HTTPS://X.com/a", "HTTPS://X.com/a"),
        ] {
            assert_eq!(validar_enlace(texto).unwrap(), enlace);
        }
        for malo in [
            "",
            "hola",
            "file:///C:/Windows/a.exe",
            "C:\\video.mp4",
            "--exec calc.exe",
            "-o.x",
            "https://",
            "https://?a.b",
        ] {
            assert!(validar_enlace(malo).is_err(), "{malo}");
        }
    }

    #[test]
    fn distingue_listas_videos_y_directos() {
        let url = || "https://x.com/1".to_owned();
        let lista = r#"{"_type":"playlist","entries":[{"_type":"url","url":"https://a"}]}"#;
        assert_eq!(
            interpretar(url(), lista.into()).unwrap_err().causa,
            Causa::EsPlaylist
        );
        let unica = r#"{"_type":"playlist","entries":[{"title":"Hola","formats":[]}]}"#;
        assert_eq!(interpretar(url(), unica.into()).unwrap().titulo, "Hola");
        let vivo = r#"{"title":"x","live_status":"is_live"}"#;
        assert_eq!(
            interpretar(url(), vivo.into()).unwrap_err().causa,
            Causa::EnVivo
        );
    }
}
