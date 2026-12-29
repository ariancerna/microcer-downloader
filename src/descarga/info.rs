//! Consulta los datos de un video antes de descargarlo.

use std::process::{Command, ExitStatus};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use super::formatos::{self, Formato, Voces};
use super::subtitulos::{self, Subtitulo};
use crate::canales;
use crate::cookies::{Cookies, Preparadas};
use crate::errores::{Causa, ErrorApp, Resultado};
use crate::herramientas::Programas;
use crate::proceso::{self, Cancelacion, Fin, Linea};
use crate::{tr, trf};

#[derive(Debug, Clone)]
pub struct Video {
    pub url: String,
    pub titulo: String,
    pub autor: String,
    pub sitio: String,
    pub duracion: Option<f64>,
    pub miniatura: Option<String>,
    pub formatos: Vec<Formato>,
    pub voces: Voces,
    pub subtitulos: Vec<Subtitulo>,
    /// Qué video del enlace es, si no es el primero.
    pub parte: Option<u32>,
    /// Respuesta completa de yt-dlp: ahorra repetir la consulta al descargar.
    pub json: String,
}

/// Una lista de reproducción, sin los datos completos de cada video.
#[derive(Debug, Clone)]
pub struct Lista {
    pub titulo: String,
    pub autor: String,
    pub videos: Vec<Elemento>,
    /// Tiene más videos de los que se muestran.
    pub hay_mas: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Elemento {
    pub url: String,
    pub titulo: String,
    pub duracion: Option<f64>,
    pub miniatura: Option<String>,
    /// Qué video del enlace es, si el enlace trae varios.
    pub parte: Option<u32>,
    /// Respuesta de yt-dlp, si ya la dio.
    pub json: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Hallado {
    Video(Box<Video>),
    Lista(Lista),
}

/// Más videos harían lenta la consulta y el sitio podría bloquearla.
pub const MAXIMO_LISTA: usize = 2000;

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

/// Sitio de un enlace, sin `www.` ni mayúsculas.
pub fn servidor(url: &str) -> String {
    let resto = url.split_once("://").map_or(url, |(_, r)| r);
    let servidor = resto.split(['/', '?', '#']).next().unwrap_or_default();
    let servidor = servidor.to_ascii_lowercase();
    match servidor.strip_prefix("www.").unwrap_or(&servidor) {
        "youtu.be" | "m.youtube.com" | "music.youtube.com" => "youtube.com".to_owned(),
        otro => otro.to_owned(),
    }
}

/// Sitios de video y música que se reconocen al copiar un enlace.
const CONOCIDOS: &[&str] = &[
    "bilibili.com",
    "dailymotion.com",
    "facebook.com",
    "fb.watch",
    "instagram.com",
    "kick.com",
    "pinterest.com",
    "reddit.com",
    "soundcloud.com",
    "streamable.com",
    "tiktok.com",
    "twitch.tv",
    "twitter.com",
    "vimeo.com",
    "x.com",
    "youtube.com",
];

/// Enlace que vale la pena ofrecer entre lo que el usuario copió.
///
/// Solo si copió el enlace y nada más, y es de un video de un sitio conocido.
pub fn enlace_copiado(texto: &str) -> Option<String> {
    let texto = texto.trim();
    if texto.len() > 2000 || texto.contains(char::is_whitespace) || !texto.starts_with("http") {
        return None;
    }
    let enlace = validar_enlace(texto).ok()?;
    let servidor = servidor(&enlace);
    let conocido = CONOCIDOS
        .iter()
        .any(|c| servidor == *c || servidor.ends_with(&format!(".{c}")));
    // La portada del sitio no es ningún video.
    let ruta = enlace.split_once("://")?.1.split_once('/')?.1;
    (conocido && !ruta.trim_matches('/').is_empty()).then_some(enlace)
}

/// Dirección de la lista completa si el enlace es de un video dentro de una.
///
/// Las mezclas automáticas (`RD…`) no tienen fin y las listas personales
/// (`WL`, `LL`) son privadas, así que no se ofrecen.
pub fn lista_de(url: &str) -> Option<String> {
    let (servidor, consulta) = url.split_once("://")?.1.split_once('?')?;
    let servidor = servidor.split('/').next()?.to_ascii_lowercase();
    let de_youtube = ["youtube.com", "youtu.be"]
        .iter()
        .any(|s| servidor == *s || servidor.ends_with(&format!(".{s}")));
    let id = consulta
        .split(['&', '#'])
        .find_map(|p| p.strip_prefix("list="))?;
    let sirve = de_youtube
        && id.len() > 2
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        && !["RD", "WL", "LL"].iter().any(|p| id.starts_with(p));
    sirve.then(|| format!("https://www.youtube.com/playlist?list={id}"))
}

/// Opciones comunes a consultar y descargar.
pub(super) fn comando(programas: &Programas, cookies: &Preparadas) -> Command {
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
    if CON_LOS_DE_WINDOWS.load(Ordering::Relaxed) {
        c.args(["--compat-options", "no-certifi"]);
    }
    cookies.agregar_a(&mut c);
    c
}

/// yt-dlp se fía de su propia lista de certificados. Los antivirus y las redes
/// que revisan las conexiones ponen el suyo, que solo está en la de Windows.
static CON_LOS_DE_WINDOWS: AtomicBool = AtomicBool::new(false);

/// Si se rechaza el certificado, prueba una vez con la otra lista y se queda
/// con la que funcione. Nunca se deja de comprobar.
pub(super) fn con_certificados<T>(mut intento: impl FnMut() -> Resultado<T>) -> Resultado<T> {
    let rechazado = |r: &Resultado<T>| matches!(r, Err(e) if e.causa == Causa::Certificado);
    let usada = CON_LOS_DE_WINDOWS.load(Ordering::Relaxed);
    let r = intento();
    if !rechazado(&r) {
        return r;
    }
    CON_LOS_DE_WINDOWS.store(!usada, Ordering::Relaxed);
    let r = intento();
    if rechazado(&r) {
        CON_LOS_DE_WINDOWS.store(usada, Ordering::Relaxed);
    }
    r
}

/// Consulta un enlace. Devuelve `None` si se canceló.
pub fn consultar(
    url: &str,
    programas: &Programas,
    cookies: &Cookies,
    cancelacion: &Cancelacion,
) -> Resultado<Option<Hallado>> {
    let url = validar_enlace(url)?;
    // Uno de más, para saber si la lista sigue.
    let cuantos = MAXIMO_LISTA + 1;
    match con_certificados(|| pedir(&url, cuantos, programas, cookies, cancelacion))? {
        Some(json) => interpretar(url, json).map(Some),
        None => Ok(None),
    }
}

/// Identificador y nombre del canal de YouTube al que pertenece un enlace.
pub fn canal(
    url: &str,
    programas: &Programas,
    cookies: &Cookies,
    cancelacion: &Cancelacion,
) -> Resultado<(String, String)> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Suyo {
        channel_id: Option<String>,
        channel: Option<String>,
        uploader: Option<String>,
    }
    let json = con_certificados(|| pedir(url, 1, programas, cookies, cancelacion))?;
    let c: Suyo = serde_json::from_str(&json.unwrap_or_default()).unwrap_or_default();
    let id = c.channel_id.filter(|id| canales::es_id(id, 24));
    let id = id.ok_or_else(|| ErrorApp::nuevo(Causa::SinCanal, url))?;
    let nombre = c.channel.or(c.uploader).unwrap_or_else(|| id.clone());
    Ok((id, nombre))
}

/// La respuesta de yt-dlp sobre un enlace, con los primeros videos si es una lista.
fn pedir(
    url: &str,
    cuantos: usize,
    programas: &Programas,
    cookies: &Cookies,
    cancelacion: &Cancelacion,
) -> Resultado<Option<String>> {
    let cookies = cookies.preparar()?;
    let mut json = String::new();
    let mut errores = String::new();
    let fin = proceso::ejecutar(
        comando(programas, &cookies)
            .args(["--playlist-items", &format!("1:{cuantos}")])
            // Avisa de cada página que lee: una lista larga con internet lento no
            // debe parecer un programa colgado.
            .args(["--flat-playlist", "--no-quiet", "--dump-single-json", "--"])
            .arg(url),
        cancelacion,
        Some(Duration::from_secs(90)),
        |linea| match linea {
            Linea::Salida(l) if l.starts_with('{') => json = l,
            Linea::Salida(_) => {}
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
            trf!(
                "yt-dlp dejó de responder\n{errores}",
                "yt-dlp stopped responding\n{errores}"
            ),
        )),
        Fin::Terminado(estado) if estado.success() => Ok(Some(json)),
        Fin::Terminado(estado) => Err(fallo(estado, &errores)),
    }
}

/// Por qué terminó mal yt-dlp.
pub(super) fn fallo(estado: ExitStatus, errores: &str) -> ErrorApp {
    if errores.trim().is_empty() && !estado.success() {
        // Ni siquiera pudo quejarse: Windows no consiguió arrancarlo.
        return ErrorApp::nuevo(Causa::HerramientaFalla, format!("yt-dlp: {estado}"));
    }
    ErrorApp::de_ytdlp(errores)
}

fn interpretar(url: String, mut json: String) -> Resultado<Hallado> {
    let danado = |e: serde_json::Error| {
        ErrorApp::nuevo(
            Causa::ExtractorAntiguo,
            trf!("Respuesta ilegible: {e}", "Unreadable response: {e}"),
        )
    };
    let mut crudo: Crudo = serde_json::from_str(&json).map_err(danado)?;
    let mut parte = None;

    if matches!(crudo.tipo.as_deref(), Some("playlist" | "multi_video")) {
        let entradas = crudo.entries.take().unwrap_or_default();
        // Algunas publicaciones llegan como una lista: casi siempre de un solo
        // video, pero también pueden traer varios.
        let mut completos: Vec<(u32, &Value)> = (1..)
            .zip(&entradas)
            .filter(|(_, e)| e.get("formats").is_some_and(Value::is_array))
            .collect();
        // Las fotos no tienen nada que descargar.
        completos.sort_by_key(|(_, e)| e["formats"] == Value::Array(Vec::new()));
        let con_video = completos.partition_point(|(_, e)| e["formats"][0].is_object());
        let &[(n, video), ..] = completos.as_slice() else {
            let mut videos = Vec::new();
            let mut hay_mas = juntar(entradas, &mut videos);
            if videos.is_empty() {
                return Err(ErrorApp::nuevo(Causa::ListaVacia, url));
            }
            hay_mas |= videos.len() > MAXIMO_LISTA;
            videos.truncate(MAXIMO_LISTA);
            return Ok(Hallado::Lista(Lista {
                titulo: crudo
                    .title
                    .unwrap_or_else(|| tr!("Lista", "Playlist").into()),
                autor: crudo.uploader.or(crudo.channel).unwrap_or_default(),
                videos,
                hay_mas,
            }));
        };
        if con_video > 1 {
            return Ok(Hallado::Lista(Lista {
                titulo: crudo
                    .title
                    .unwrap_or_else(|| tr!("Lista", "Playlist").into()),
                autor: crudo.uploader.or(crudo.channel).unwrap_or_default(),
                videos: repartir(&url, &completos[..con_video]),
                hay_mas: entradas.len() > MAXIMO_LISTA,
            }));
        }
        parte = Some(n).filter(|n| *n > 1);
        json = video.to_string();
        crudo = serde_json::from_value(video.clone()).map_err(danado)?;
    }
    if matches!(
        crudo.live_status.as_deref(),
        Some("is_live" | "is_upcoming")
    ) {
        return Err(ErrorApp::nuevo(Causa::EnVivo, url));
    }

    let duracion = crudo.duration.filter(|d| *d > 0.0);
    let formatos = crudo.formats.unwrap_or_default();
    Ok(Hallado::Video(Box::new(Video {
        url,
        titulo: crudo
            .title
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| tr!("Sin título", "Untitled").into()),
        autor: crudo.uploader.or(crudo.channel).unwrap_or_default(),
        sitio: crudo.extractor_key.unwrap_or_default(),
        duracion,
        miniatura: crudo.thumbnail,
        voces: formatos::voces(&formatos),
        formatos,
        subtitulos: subtitulos::leer(&json),
        parte,
        json,
    })))
}

/// Los videos de una misma publicación. Comparten el enlace y a menudo el título.
fn repartir(url: &str, videos: &[(u32, &Value)]) -> Vec<Elemento> {
    let texto = |e: &Value, clave: &str| e.get(clave).and_then(Value::as_str).map(str::to_owned);
    let titulo = |e: &Value| texto(e, "title").filter(|t| !t.trim().is_empty());
    videos
        .iter()
        .zip(1..)
        .map(|((parte, e), n)| {
            let propio = titulo(e).unwrap_or_else(|| "Video".into());
            let repetido = videos
                .iter()
                .any(|(otra, o)| otra != parte && titulo(o) == titulo(e));
            Elemento {
                url: url.to_owned(),
                titulo: if repetido {
                    format!("{propio} ({n})")
                } else {
                    propio
                },
                duracion: e.get("duration").and_then(Value::as_f64),
                miniatura: texto(e, "thumbnail"),
                parte: Some(*parte),
                json: Some(e.to_string()),
            }
        })
        .collect()
}

/// Reúne los videos, también los de las secciones de un canal. `true` si alguna
/// lista llegó cortada.
fn juntar(entradas: Vec<Value>, videos: &mut Vec<Elemento>) -> bool {
    let mut hay_mas = entradas.len() > MAXIMO_LISTA;
    for mut e in entradas {
        if let Some(Value::Array(internas)) = e.get_mut("entries").map(Value::take) {
            hay_mas |= juntar(internas, videos);
            continue;
        }
        let texto = |clave: &str| e.get(clave).and_then(Value::as_str);
        // Una lista dentro de otra no es un video.
        if texto("ie_key") == Some("YoutubeTab") {
            continue;
        }
        let Some(url) = texto("url")
            .or_else(|| texto("webpage_url"))
            .filter(|u| u.starts_with("http"))
        else {
            continue;
        };
        let titulo = texto("title").unwrap_or_default();
        // Así marca YouTube los videos que ya no se pueden ver.
        if matches!(titulo, "[Private video]" | "[Deleted video]") {
            continue;
        }
        videos.push(Elemento {
            url: url.to_owned(),
            titulo: if titulo.is_empty() {
                format!("Video {}", videos.len() + 1)
            } else {
                titulo.to_owned()
            },
            duracion: e.get("duration").and_then(Value::as_f64),
            miniatura: e
                .get("thumbnails")
                .and_then(Value::as_array)
                .and_then(|m| m.last()?.get("url")?.as_str())
                .map(str::to_owned),
            ..Default::default()
        });
    }
    hay_mas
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
        let lista = r#"{"_type":"playlist","title":"Mi lista","entries":[
            {"_type":"url","url":"https://a","title":"Uno","duration":10},
            {"_type":"url","url":"https://b","title":"[Private video]"},
            {"_type":"url","url":"https://d","title":"Otra lista","ie_key":"YoutubeTab"},
            {"_type":"playlist","entries":[{"_type":"url","url":"https://c"}]}]}"#;
        let Hallado::Lista(l) = interpretar(url(), lista.into()).unwrap() else {
            panic!("debía ser una lista")
        };
        let vistos: Vec<_> = l.videos.iter().map(|v| (&*v.url, &*v.titulo)).collect();
        assert_eq!(l.titulo, "Mi lista");
        assert_eq!(vistos, [("https://a", "Uno"), ("https://c", "Video 2")]);

        let vacia = r#"{"_type":"playlist","entries":[]}"#;
        assert_eq!(
            interpretar(url(), vacia.into()).unwrap_err().causa,
            Causa::ListaVacia
        );
        let unica = r#"{"_type":"playlist","entries":[{"title":"Hola","formats":[]}]}"#;
        assert!(matches!(
            interpretar(url(), unica.into()).unwrap(),
            Hallado::Video(v) if v.titulo == "Hola"
        ));
        // Una foto entre dos videos no cuenta, pero sí ocupa su lugar.
        let publicacion = r#"{"_type":"playlist","title":"Publicación","entries":[
            {"title":"Hola","formats":[{"format_id":"0"}],"duration":4},
            {"title":"Hola","formats":[]},
            {"title":"Hola","formats":[{"format_id":"0"}]}]}"#;
        let Hallado::Lista(l) = interpretar(url(), publicacion.into()).unwrap() else {
            panic!("debía ser una lista")
        };
        let vistos: Vec<_> = l.videos.iter().map(|v| (&*v.titulo, v.parte)).collect();
        assert_eq!(vistos, [("Hola (1)", Some(1)), ("Hola (2)", Some(3))]);
        assert_eq!(l.videos[1].url, url());
        let foto_y_video = r#"{"_type":"playlist","entries":[
            {"formats":[]},{"title":"Hola","formats":[{"format_id":"0"}]}]}"#;
        assert!(matches!(
            interpretar(url(), foto_y_video.into()).unwrap(),
            Hallado::Video(v) if v.parte == Some(2) && v.formatos.len() == 1
        ));
        let vivo = r#"{"title":"x","live_status":"is_live"}"#;
        assert_eq!(
            interpretar(url(), vivo.into()).unwrap_err().causa,
            Causa::EnVivo
        );
    }

    #[test]
    fn ofrece_solo_enlaces_de_video_copiados() {
        for si in [
            " https://youtu.be/abc\n",
            "https://www.youtube.com/watch?v=1",
            "https://vm.tiktok.com/x/",
        ] {
            assert_eq!(enlace_copiado(si).as_deref(), Some(si.trim()));
        }
        for no in [
            "https://www.youtube.com/",
            "https://mibanco.com/cuenta?id=1",
            "mira https://youtu.be/abc",
            "youtu.be/abc",
            "https://falsoyoutube.com/x",
            "",
        ] {
            assert_eq!(enlace_copiado(no), None, "{no}");
        }
    }

    #[test]
    fn dice_si_la_lista_sigue() {
        for (cuantos, hay_mas) in [(MAXIMO_LISTA, false), (MAXIMO_LISTA + 1, true)] {
            let videos = vec![r#"{"_type":"url","url":"https://a","title":"x"}"#; cuantos];
            let json = format!(r#"{{"_type":"playlist","entries":[{}]}}"#, videos.join(","));
            let Hallado::Lista(l) = interpretar("https://x.com/1".into(), json).unwrap() else {
                panic!("debía ser una lista")
            };
            assert_eq!((l.videos.len(), l.hay_mas), (MAXIMO_LISTA, hay_mas));
        }
    }

    #[test]
    fn ofrece_la_lista_completa_solo_si_sirve() {
        assert_eq!(
            lista_de("https://www.youtube.com/watch?v=1&list=PLab-_1&index=2").unwrap(),
            "https://www.youtube.com/playlist?list=PLab-_1"
        );
        for no in [
            "https://www.youtube.com/watch?v=1",
            "https://www.youtube.com/watch?v=1&list=RDabc",
            "https://www.youtube.com/watch?v=1&list=WL",
            "https://otrositio.com/watch?v=1&list=PLab",
        ] {
            assert_eq!(lista_de(no), None, "{no}");
        }
    }
}
