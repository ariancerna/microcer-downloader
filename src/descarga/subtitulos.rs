//! Subtítulos de un video: cuáles hay, cómo se llaman y cómo se piden.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::formatos::{Contenedor, Pedido};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subtitulo {
    /// Código del sitio: `es`, `pt-BR`, `en-orig`…
    pub codigo: String,
    pub nombre: String,
    /// Los creó el sitio a partir del audio, no una persona.
    pub automatico: bool,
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
pub const PARA_LISTAS: [&str; 8] = ["es", "en", "pt", "fr", "de", "it", "ja", "ko"];

const IDIOMAS: &[(&str, &str)] = &[
    ("ar", "Árabe"),
    ("bg", "Búlgaro"),
    ("bn", "Bengalí"),
    ("ca", "Catalán"),
    ("cs", "Checo"),
    ("da", "Danés"),
    ("de", "Alemán"),
    ("el", "Griego"),
    ("en", "Inglés"),
    ("eo", "Esperanto"),
    ("es", "Español"),
    ("et", "Estonio"),
    ("eu", "Euskera"),
    ("fa", "Persa"),
    ("fi", "Finés"),
    ("fil", "Filipino"),
    ("fr", "Francés"),
    ("gl", "Gallego"),
    ("he", "Hebreo"),
    ("hi", "Hindi"),
    ("hr", "Croata"),
    ("hu", "Húngaro"),
    ("id", "Indonesio"),
    ("it", "Italiano"),
    ("iw", "Hebreo"),
    ("ja", "Japonés"),
    ("ko", "Coreano"),
    ("lt", "Lituano"),
    ("lv", "Letón"),
    ("ms", "Malayo"),
    ("nl", "Neerlandés"),
    ("no", "Noruego"),
    ("pl", "Polaco"),
    ("pt", "Portugués"),
    ("qu", "Quechua"),
    ("ro", "Rumano"),
    ("ru", "Ruso"),
    ("sk", "Eslovaco"),
    ("sl", "Esloveno"),
    ("sr", "Serbio"),
    ("sv", "Sueco"),
    ("ta", "Tamil"),
    ("th", "Tailandés"),
    ("tr", "Turco"),
    ("uk", "Ucraniano"),
    ("ur", "Urdu"),
    ("vi", "Vietnamita"),
    ("zh", "Chino"),
];

const VARIANTES: &[(&str, &str)] = &[
    ("419", "Latinoamérica"),
    ("BR", "Brasil"),
    ("CA", "Canadá"),
    ("CN", "simplificado"),
    ("ES", "España"),
    ("GB", "Reino Unido"),
    ("Hans", "simplificado"),
    ("Hant", "tradicional"),
    ("MX", "México"),
    ("PT", "Portugal"),
    ("TW", "tradicional"),
    ("US", "Estados Unidos"),
];

fn buscar_en(tabla: &[(&str, &'static str)], clave: &str) -> Option<&'static str> {
    tabla.iter().find(|(c, _)| *c == clave).map(|(_, n)| *n)
}

/// Marca de YouTube para los automáticos en el idioma en que se habla.
const ORIGINAL: &str = "-orig";

fn base(codigo: &str) -> &str {
    codigo.split(['-', '_']).next().unwrap_or(codigo)
}

/// Nombre del idioma en español; si no se conoce, el que da el sitio.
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

/// Subtítulos que trae la respuesta de yt-dlp: español e inglés, primero.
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
        .map(|((codigo, formatos), automatico)| {
            let mut nombre = nombre(&codigo, formatos[0].name.as_deref());
            if automatico {
                nombre.push_str(" · automáticos");
            }
            Subtitulo {
                codigo,
                nombre,
                automatico,
            }
        })
        .collect();
    lista.sort_by_key(|s| {
        let preferido = ["es", "en"].iter().position(|i| *i == base(&s.codigo));
        (preferido.unwrap_or(2), s.automatico, s.nombre.clone())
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
        let nombres: Vec<_> = leer(YOUTUBE).into_iter().map(|s| s.nombre).collect();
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
