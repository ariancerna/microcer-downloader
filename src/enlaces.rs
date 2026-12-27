//! Varios enlaces a la vez, pegados o leídos de un archivo de texto.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use crate::descarga::info::{MAXIMO_LISTA, servidor, validar_enlace};
use crate::errores::{Causa, ErrorApp, Resultado};

/// Un archivo de enlaces nunca es tan grande: será otra cosa.
const MAXIMO_ARCHIVO: u64 = 1024 * 1024;

/// Lo que se encontró en el texto, en el mismo orden.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Leidos {
    pub enlaces: Vec<String>,
    /// Listas de reproducción: se abren aparte para elegir sus videos.
    pub listas: Vec<String>,
    /// Líneas sin ningún enlace.
    pub malas: Vec<String>,
    pub repetidos: usize,
    /// Enlaces que pasan del máximo.
    pub sobran: usize,
}

impl Leidos {
    pub fn son_varios(&self) -> bool {
        self.enlaces.len() + self.listas.len() > 1
    }
}

pub fn leer(texto: &str) -> Leidos {
    let mut leidos = Leidos::default();
    let mut vistos = HashSet::new();
    // Las listas separadas por comas suelen ir sin espacios.
    let texto = texto.replace(",http", " http").replace(";http", " http");
    for linea in texto.lines().map(str::trim) {
        // Con `#` se escriben comentarios en los archivos de enlaces de yt-dlp.
        if linea.is_empty() || linea.starts_with('#') {
            continue;
        }
        let mut hallados: Vec<String> = linea
            .split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"'))
            .filter(|p| p.to_ascii_lowercase().contains("http"))
            .filter_map(|p| validar_enlace(p.trim_end_matches([',', ';', ')', '.'])).ok())
            .collect();
        if hallados.is_empty() && linea.contains('/') && !linea.contains(char::is_whitespace) {
            hallados.extend(validar_enlace(linea));
        }
        if hallados.is_empty() {
            leidos.malas.push(linea.to_owned());
        }
        for enlace in hallados {
            if !vistos.insert(clave(&enlace)) {
                leidos.repetidos += 1;
            } else if es_lista(&enlace) {
                leidos.listas.push(enlace);
            } else if leidos.enlaces.len() == MAXIMO_LISTA {
                leidos.sobran += 1;
            } else {
                leidos.enlaces.push(enlace);
            }
        }
    }
    leidos
}

/// Texto de un archivo guardado con cualquier versión del Bloc de notas.
pub fn leer_archivo(ruta: &Path) -> Resultado<String> {
    let es_texto = ruta
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("txt"));
    if !es_texto || fs::metadata(ruta)?.len() > MAXIMO_ARCHIVO {
        return Err(ErrorApp::nuevo(
            Causa::SinEnlaces,
            ruta.display().to_string(),
        ));
    }
    let bytes = fs::read(ruta)?;
    Ok(match &bytes[..] {
        [0xff, 0xfe, resto @ ..] => {
            let unidades: Vec<u16> = resto
                .as_chunks()
                .0
                .iter()
                .map(|b| u16::from_le_bytes(*b))
                .collect();
            String::from_utf16_lossy(&unidades)
        }
        [0xef, 0xbb, 0xbf, resto @ ..] => String::from_utf8_lossy(resto).into_owned(),
        todo => String::from_utf8_lossy(todo).into_owned(),
    })
}

fn partes(url: &str) -> (&str, &str) {
    let resto = url.split_once("://").map_or(url, |(_, r)| r);
    let resto = resto.split('#').next().unwrap_or_default();
    let ruta = resto.split_once('/').map_or("", |(_, r)| r);
    ruta.split_once('?').unwrap_or((ruta, ""))
}

fn es_lista(url: &str) -> bool {
    servidor(url) == "youtube.com" && partes(url).0.trim_end_matches('/') == "playlist"
}

/// Lo que añaden los sitios al compartir y no cambia el video.
fn es_rastreo(parametro: &str) -> bool {
    let nombre = parametro.split('=').next().unwrap_or_default();
    nombre.starts_with("utm_")
        || matches!(
            nombre,
            "" | "si"
                | "feature"
                | "igsh"
                | "igshid"
                | "fbclid"
                | "gclid"
                | "mibextid"
                | "rdid"
                | "_t"
                | "_r"
                | "is_from_webapp"
                | "sender_device"
                | "web_id"
                | "ref"
                | "ref_src"
        )
}

/// Igual para dos direcciones del mismo video.
pub fn clave(url: &str) -> String {
    let servidor = servidor(url);
    let servidor = match servidor
        .trim_start_matches("m.")
        .trim_start_matches("mobile.")
    {
        "twitter.com" => "x.com",
        otro => otro,
    };
    let (ruta, consulta) = partes(url);
    if servidor == "youtube.com" && !es_lista(url) {
        let id = consulta
            .split('&')
            .find_map(|p| p.strip_prefix("v="))
            .or_else(|| ruta.trim_end_matches('/').rsplit('/').next())
            .unwrap_or_default();
        return format!("{servidor}/{id}");
    }
    let ruta = ruta.trim_end_matches('/');
    // X siempre pone el video en la ruta; lo demás es de quien lo compartió.
    let consulta: Vec<_> = consulta
        .split('&')
        .filter(|p| servidor != "x.com" && !es_rastreo(p))
        .collect();
    format!("{servidor}/{ruta}?{}", consulta.join("&"))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn separa_enlaces_listas_y_lineas_malas() {
        let l = leer(
            "# mis videos\r\n\
             https://www.youtube.com/watch?v=abc&t=10\r\n\
             \r\n\
             Mi canción: https://vimeo.com/123.\r\n\
             youtube.com/watch?v=def\r\n\
             https://www.youtube.com/playlist?list=PL123\r\n\
             hola que tal\r\n\
             https://x.com/a/1,https://x.com/a/2\r\n",
        );
        assert_eq!(
            l.enlaces,
            [
                "https://www.youtube.com/watch?v=abc&t=10",
                "https://vimeo.com/123",
                "https://youtube.com/watch?v=def",
                "https://x.com/a/1",
                "https://x.com/a/2",
            ]
        );
        assert_eq!(l.listas, ["https://www.youtube.com/playlist?list=PL123"]);
        assert_eq!(l.malas, ["hola que tal"]);
        assert!(l.son_varios());
    }

    #[test]
    fn reconoce_el_mismo_video_con_otra_direccion() {
        let l = leer(
            "https://youtu.be/abc?si=x https://m.youtube.com/watch?v=abc&list=PL1 \
             https://youtube.com/shorts/abc https://vimeo.com/1 https://www.vimeo.com/1/",
        );
        assert_eq!((l.enlaces.len(), l.repetidos), (2, 3));
    }

    #[test]
    fn respeta_el_maximo() {
        let texto: String = (0..MAXIMO_LISTA + 3)
            .map(|i| format!("https://a.com/{i}\n"))
            .collect();
        let l = leer(&texto);
        assert_eq!((l.enlaces.len(), l.sobran), (MAXIMO_LISTA, 3));
        assert!(!leer("https://a.com/1").son_varios());
    }

    #[test]
    fn lee_archivos_del_bloc_de_notas() {
        let ruta = std::env::temp_dir().join(format!("microcer-{}.txt", std::process::id()));
        let texto = "canción\r\nhttps://a.com/1";
        let mut utf16 = vec![0xff, 0xfe];
        utf16.extend(texto.encode_utf16().flat_map(u16::to_le_bytes));
        for bytes in [
            texto.as_bytes().to_vec(),
            [b"\xef\xbb\xbf", texto.as_bytes()].concat(),
            utf16,
        ] {
            fs::write(&ruta, bytes).unwrap();
            assert_eq!(leer_archivo(&ruta).unwrap(), texto);
        }
        fs::remove_file(&ruta).unwrap();
        let mal = leer_archivo(Path::new("video.mp4")).unwrap_err();
        assert_eq!(mal.causa, Causa::SinEnlaces);
    }

    #[test]
    fn reconoce_el_mismo_video_en_otra_direccion() {
        for (a, b) in [
            (
                "https://youtu.be/jNQXAC9IVRw?si=abc",
                "https://www.youtube.com/watch?v=jNQXAC9IVRw&t=3s",
            ),
            (
                "https://twitter.com/a/status/1?s=20&t=x",
                "https://x.com/a/status/1",
            ),
            (
                "https://www.instagram.com/reel/A1/?igsh=MW==",
                "https://instagram.com/reel/A1",
            ),
            (
                "https://m.facebook.com/watch/?v=5&mibextid=z",
                "https://www.facebook.com/watch?v=5",
            ),
        ] {
            assert_eq!(clave(a), clave(b));
        }
        assert_ne!(
            clave("https://www.facebook.com/watch?v=5"),
            clave("https://www.facebook.com/watch?v=6")
        );
    }
}
