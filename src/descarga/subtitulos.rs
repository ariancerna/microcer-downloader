//! Subtítulos de un video: cuáles hay, cómo se llaman y cómo se piden.

use std::collections::BTreeMap;

use crate::idioma::es_ingles;
use crate::trf;

use serde::{Deserialize, Serialize};

use super::formatos::{Contenedor, Pedido};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subtitulo {
    /// Código del sitio: `es`, `pt-BR`, `en-orig`…
    pub codigo: String,
    /// Nombre que le da el sitio, por si aquí no se conoce.
    del_sitio: Option<String>,
    /// Los creó el sitio a partir del audio, no una persona.
    pub automatico: bool,
}

impl Subtitulo {
    pub fn nombre(&self) -> String {
        let nombre = nombre(&self.codigo, self.del_sitio.as_deref());
        if self.automatico {
            trf!("{nombre} · automáticos", "{nombre} · automatic")
        } else {
            nombre
        }
    }
}

/// Lo que el usuario eligió. Se guarda para poder reanudar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Eleccion {
    /// Código exacto o solo el idioma (`es`), que admite cualquier variante.
    pub idioma: String,
    /// En un archivo `.srt` junto al video, en vez de dentro.
    pub aparte: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Crudo {
    extractor_key: Option<String>,
    subtitles: Option<BTreeMap<String, Vec<Formato>>>,
    automatic_captions: Option<BTreeMap<String, Vec<Formato>>>,
}

#[derive(Deserialize)]
struct Formato {
    name: Option<String>,
}

/// Idiomas que se ofrecen al descargar una lista, sin saber qué trae cada video.
/// El de la app va primero.
pub fn para_listas() -> [&'static str; 8] {
    let mut idiomas = ["es", "en", "pt", "fr", "de", "it", "ja", "ko"];
    if es_ingles() {
        idiomas.swap(0, 1);
    }
    idiomas
}

const IDIOMAS: &[(&str, &str, &str)] = &[
    ("ar", "Árabe", "Arabic"),
    ("bg", "Búlgaro", "Bulgarian"),
    ("bn", "Bengalí", "Bengali"),
    ("ca", "Catalán", "Catalan"),
    ("cs", "Checo", "Czech"),
    ("da", "Danés", "Danish"),
    ("de", "Alemán", "German"),
    ("el", "Griego", "Greek"),
    ("en", "Inglés", "English"),
    ("eo", "Esperanto", "Esperanto"),
    ("es", "Español", "Spanish"),
    ("et", "Estonio", "Estonian"),
    ("eu", "Euskera", "Basque"),
    ("fa", "Persa", "Persian"),
    ("fi", "Finés", "Finnish"),
    ("fil", "Filipino", "Filipino"),
    ("fr", "Francés", "French"),
    ("gl", "Gallego", "Galician"),
    ("gu", "Guyaratí", "Gujarati"),
    ("he", "Hebreo", "Hebrew"),
    ("hi", "Hindi", "Hindi"),
    ("hr", "Croata", "Croatian"),
    ("hu", "Húngaro", "Hungarian"),
    ("id", "Indonesio", "Indonesian"),
    ("it", "Italiano", "Italian"),
    ("iw", "Hebreo", "Hebrew"),
    ("ja", "Japonés", "Japanese"),
    ("kn", "Canarés", "Kannada"),
    ("ko", "Coreano", "Korean"),
    ("lt", "Lituano", "Lithuanian"),
    ("lv", "Letón", "Latvian"),
    ("ml", "Malabar", "Malayalam"),
    ("mr", "Maratí", "Marathi"),
    ("ms", "Malayo", "Malay"),
    ("nl", "Neerlandés", "Dutch"),
    ("no", "Noruego", "Norwegian"),
    ("pa", "Panyabí", "Punjabi"),
    ("pl", "Polaco", "Polish"),
    ("pt", "Portugués", "Portuguese"),
    ("qu", "Quechua", "Quechua"),
    ("ro", "Rumano", "Romanian"),
    ("ru", "Ruso", "Russian"),
    ("sk", "Eslovaco", "Slovak"),
    ("sl", "Esloveno", "Slovenian"),
    ("sr", "Serbio", "Serbian"),
    ("sv", "Sueco", "Swedish"),
    ("sw", "Suajili", "Swahili"),
    ("ta", "Tamil", "Tamil"),
    ("te", "Telugu", "Telugu"),
    ("th", "Tailandés", "Thai"),
    ("tr", "Turco", "Turkish"),
    ("uk", "Ucraniano", "Ukrainian"),
    ("ur", "Urdu", "Urdu"),
    ("vi", "Vietnamita", "Vietnamese"),
    ("zh", "Chino", "Chinese"),
];

const VARIANTES: &[(&str, &str, &str)] = &[
    ("419", "Latinoamérica", "Latin America"),
    ("BR", "Brasil", "Brazil"),
    ("CA", "Canadá", "Canada"),
    ("CN", "simplificado", "simplified"),
    ("ES", "España", "Spain"),
    ("GB", "Reino Unido", "United Kingdom"),
    ("Hans", "simplificado", "simplified"),
    ("Hant", "tradicional", "traditional"),
    ("MX", "México", "Mexico"),
    ("PT", "Portugal", "Portugal"),
    ("TW", "tradicional", "traditional"),
    ("US", "Estados Unidos", "United States"),
];

fn buscar_en(tabla: &[(&str, &'static str, &'static str)], clave: &str) -> Option<&'static str> {
    let (_, es, en) = tabla.iter().find(|(c, ..)| *c == clave)?;
    Some(if es_ingles() { en } else { es })
}

/// Marca de YouTube para los automáticos en el idioma en que se habla.
const ORIGINAL: &str = "-orig";

pub fn base(codigo: &str) -> &str {
    codigo.split(['-', '_']).next().unwrap_or(codigo)
}

/// Nombre del idioma; si no se conoce, el que da el sitio.
pub fn nombre(codigo: &str, del_sitio: Option<&str>) -> String {
    let codigo = codigo.trim_end_matches(ORIGINAL);
    let base = base(codigo);
    let Some(idioma) = buscar_en(IDIOMAS, base) else {
        return del_sitio.unwrap_or(codigo).to_owned();
    };
    match codigo[base.len()..].trim_start_matches(['-', '_']) {
        "" => idioma.to_owned(),
        v => format!("{idioma} ({})", buscar_en(VARIANTES, v).unwrap_or(v)),
    }
}

/// Primero el idioma de la app y el otro que habla; después, por nombre.
pub(super) fn orden(codigo: &str) -> (usize, String) {
    let preferidos = &para_listas()[..2];
    let lugar = preferidos.iter().position(|i| *i == base(codigo));
    (lugar.unwrap_or(2), nombre(codigo, None))
}

/// Subtítulos que trae la respuesta de yt-dlp; primero, español e inglés.
pub fn leer(json: &str) -> Vec<Subtitulo> {
    let crudo: Crudo = serde_json::from_str(json).unwrap_or_default();
    // YouTube ofrece los automáticos traducidos a cientos de idiomas, pero casi
    // siempre se niega a entregarlos. Solo sirven los del idioma original.
    let de_youtube = crudo.extractor_key.as_deref() == Some("Youtube");
    let automaticos = crudo
        .automatic_captions
        .unwrap_or_default()
        .into_iter()
        .filter(|(c, _)| !de_youtube || c.ends_with(ORIGINAL))
        .map(|s| (s, true));
    let mut lista: Vec<Subtitulo> = crudo
        .subtitles
        .unwrap_or_default()
        .into_iter()
        .map(|s| (s, false))
        .chain(automaticos)
        // El chat de los directos llega como si fuera un subtítulo.
        .filter(|((c, f), _)| !f.is_empty() && !matches!(c.as_str(), "live_chat" | "danmaku"))
        .map(|((codigo, mut formatos), automatico)| Subtitulo {
            codigo,
            del_sitio: formatos.swap_remove(0).name,
            automatico,
        })
        .collect();
    lista.sort_by_cached_key(|s| {
        let (lugar, _) = orden(&s.codigo);
        (lugar, s.automatico, s.nombre())
    });
    lista
}

/// El código exacto; si no está, el mismo idioma, mejor si no es automático.
pub fn buscar<'a>(lista: &'a [Subtitulo], idioma: &str) -> Option<&'a Subtitulo> {
    lista.iter().find(|s| s.codigo == idioma).or_else(|| {
        lista
            .iter()
            .filter(|s| base(&s.codigo) == base(idioma))
            .min_by_key(|s| s.automatico)
    })
}

impl Eleccion {
    pub fn argumentos(&self, elegido: &Subtitulo, pedido: &Pedido) -> Vec<String> {
        // Dentro de un WebM solo caben subtítulos VTT.
        let en_webm = matches!(
            pedido,
            Pedido::Video {
                contenedor: Contenedor::Webm,
                ..
            }
        );
        let mut args = vec![
            if elegido.automatico {
                "--write-auto-subs"
            } else {
                "--write-subs"
            },
            "--sub-langs",
            &elegido.codigo,
            "--sub-format",
            "srt/vtt/best",
            "--convert-subs",
            if en_webm && !self.aparte {
                "vtt"
            } else {
                "srt"
            },
        ];
        if !self.aparte {
            args.push("--embed-subs");
        }
        args.into_iter().map(str::to_owned).collect()
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const YOUTUBE: &str = r#"{"extractor_key":"Youtube",
        "subtitles":{"live_chat":[{"ext":"json"}],"pt-BR":[{"ext":"srt"}],"en":[{"ext":"srt"}],
            "tlh":[{"ext":"srt","name":"Klingon"}],"es-419":[{"ext":"srt"}]},
        "automatic_captions":{"en":[{"ext":"srt"}],"fr":[{"ext":"srt"}],"es-orig":[{"ext":"srt"}]}}"#;

    #[test]
    fn ordena_y_nombra_en_espanol() {
        let nombres: Vec<_> = leer(YOUTUBE).into_iter().map(|s| s.nombre()).collect();
        assert_eq!(
            nombres,
            [
                "Español (Latinoamérica)",
                "Español · automáticos",
                "Inglés",
                "Klingon",
                "Portugués (Brasil)",
            ]
        );
        assert!(leer("{}").is_empty());
    }

    #[test]
    fn busca_el_codigo_exacto_o_el_mismo_idioma() {
        let lista = leer(YOUTUBE);
        let codigo = |i| buscar(&lista, i).map(|s| s.codigo.as_str());
        assert_eq!(codigo("es-orig"), Some("es-orig"));
        assert_eq!(codigo("es"), Some("es-419"), "mejor uno hecho a mano");
        assert_eq!(codigo("pt"), Some("pt-BR"));
        assert_eq!(codigo("fr"), None, "sin traducciones automáticas");
    }
}
