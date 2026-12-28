//! Elige qué pistas descargar para cada calidad y calcula su tamaño.

use serde::{Deserialize, Serialize};

use super::subtitulos;
use crate::tr;

/// Formato tal como lo describe yt-dlp, ordenado de peor a mejor.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Formato {
    pub format_id: String,
    pub ext: Option<String>,
    pub vcodec: Option<String>,
    pub acodec: Option<String>,
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub fps: Option<f64>,
    pub tbr: Option<f64>,
    pub filesize: Option<f64>,
    pub filesize_approx: Option<f64>,
    pub dynamic_range: Option<String>,
    pub protocol: Option<String>,
    pub language: Option<String>,
    pub language_preference: Option<f64>,
    pub audio_channels: Option<f64>,
    pub has_drm: Option<serde_json::Value>,
}

/// Tipo de archivo de video.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Contenedor {
    #[default]
    Mp4,
    Mkv,
    Webm,
}

/// Tipo de archivo de música.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sonido {
    #[default]
    Mp3,
    M4a,
    Opus,
    Wav,
    Flac,
}

/// Lo que el usuario eligió. Se guarda para poder reanudar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pedido {
    Video {
        /// Pistas exactas (por ejemplo, `137+140`), si se conocen.
        pistas: Option<String>,
        /// Lado menor de la imagen, en píxeles.
        lado: Option<u32>,
        #[serde(default)]
        contenedor: Contenedor,
        /// Idioma del audio; sin él, el original.
        #[serde(default)]
        voz: Option<String>,
    },
    Audio {
        kbps: u32,
        #[serde(default)]
        sonido: Sonido,
        /// Poner la miniatura como carátula.
        #[serde(default)]
        caratula: bool,
        #[serde(default)]
        voz: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Calidad {
    pub nombre: String,
    /// Altura con la que se conoce la calidad (1080, 2160…); 0 si se desconoce.
    pub altura: u32,
    pub bytes: Option<u64>,
    pub pedido: Pedido,
}

const ALTURAS: [u32; 9] = [4320, 2160, 1440, 1080, 720, 480, 360, 240, 144];
const ALTURA_MAXIMA: u32 = 2160;
/// Hasta aquí se prefiere H.264, que abre cualquier reproductor.
const ALTURA_COMPATIBLE: u32 = 1080;
pub const KBPS: [u32; 3] = [320, 192, 128];
/// En TikTok, la pista `audio` es la canción del clip y no lo que se oye en él.
const SIN_CANCION: &str = "[format_id!=audio]";
/// Para cuando el sitio no tiene el sonido original en el formato pedido.
const KBPS_AL_CONVERTIR: u32 = 192;

impl Contenedor {
    pub const TODOS: [Self; 3] = [Self::Mp4, Self::Mkv, Self::Webm];

    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mkv => "mkv",
            Self::Webm => "webm",
        }
    }

    pub fn nota(self) -> &'static str {
        match self {
            Self::Mp4 => tr!("Abre en cualquier dispositivo.", "Plays on any device."),
            Self::Mkv => tr!(
                "Guarda la mejor versión del sitio. Algunos televisores no lo abren.",
                "Keeps the best version the site has. Some TVs can't play it."
            ),
            Self::Webm => tr!(
                "Formato libre y ligero. Algunos televisores no lo abren.",
                "Free, lightweight format. Some TVs can't play it."
            ),
        }
    }

    fn admite(self, video: &Formato) -> bool {
        self != Self::Webm || video.codec_empieza(&["vp", "av01"])
    }
}

impl Sonido {
    pub const TODOS: [Self; 5] = [Self::Mp3, Self::M4a, Self::Opus, Self::Wav, Self::Flac];

    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp3 => "mp3",
            Self::M4a => "m4a",
            Self::Opus => "opus",
            Self::Wav => "wav",
            Self::Flac => "flac",
        }
    }

    pub fn nota(self) -> &'static str {
        match self {
            Self::Mp3 => tr!("Suena en cualquier dispositivo.", "Plays on any device."),
            Self::M4a => tr!(
                "Conserva el sonido del sitio, sin reconvertirlo.",
                "Keeps the site's sound, without converting it."
            ),
            Self::Opus => tr!(
                "Conserva el sonido del sitio, sin reconvertirlo. Pesa menos.",
                "Keeps the site's sound, without converting it. Smaller files."
            ),
            Self::Wav | Self::Flac => tr!(
                "Pesa mucho más, pero no suena mejor que el original.",
                "Much larger, but doesn't sound better than the original."
            ),
        }
    }

    /// Los WAV no tienen dónde guardar una imagen.
    pub fn admite_caratula(self) -> bool {
        self != Self::Wav
    }

    /// Primero la pista que ya viene en este formato y no hay que reconvertir.
    fn seleccion(self, voz: Option<&str>) -> String {
        let codec = match self {
            Self::M4a => "[acodec^=mp4a]",
            Self::Opus => "[acodec=opus]",
            _ => "",
        };
        let mut opciones: Vec<String> = filtros_de_voz(voz)
            .flat_map(|v| [format!("{codec}{v}"), v])
            .chain([codec.to_owned(), String::new()])
            .map(|filtros| format!("ba{SIN_CANCION}{filtros}"))
            .collect();
        // Primero el sonido del propio video; la canción, solo si no hay nada más.
        opciones.extend(["b".into(), "ba".into()]);
        opciones.dedup();
        opciones.join("/")
    }
}

impl Formato {
    fn tiene(codec: &Option<String>) -> bool {
        codec.as_deref() != Some("none")
    }

    fn es_audio(&self) -> bool {
        !Self::tiene(&self.vcodec) && Self::tiene(&self.acodec)
    }

    fn es_video(&self) -> bool {
        Self::tiene(&self.vcodec)
    }

    fn con_drm(&self) -> bool {
        self.has_drm.as_ref().is_some_and(|v| *v == true)
    }

    fn codec_empieza(&self, inicios: &[&str]) -> bool {
        self.vcodec
            .as_deref()
            .is_some_and(|c| inicios.iter().any(|i| c.starts_with(i)))
    }

    fn suena_en(&self, codecs: &[&str]) -> bool {
        self.acodec
            .as_deref()
            .is_some_and(|c| codecs.iter().any(|i| c.starts_with(i)))
    }

    fn es_h264(&self) -> bool {
        self.codec_empieza(&["avc", "h264"])
    }

    fn es_sdr(&self) -> bool {
        self.dynamic_range.as_deref().is_none_or(|r| r == "SDR")
    }

    fn es_directo(&self) -> bool {
        self.protocol
            .as_deref()
            .is_none_or(|p| p.starts_with("http"))
    }

    fn bytes(&self, duracion: Option<f64>) -> Option<u64> {
        self.filesize
            .or(self.filesize_approx)
            .or_else(|| Some(self.tbr? * 1000.0 / 8.0 * duracion?))
            .filter(|b| *b > 0.0)
            .map(|b| b as u64)
    }

    fn lado(&self) -> Option<u32> {
        match (self.width, self.height) {
            (Some(a), Some(b)) => Some(a.min(b) as u32),
            (None, Some(b)) => Some(b as u32),
            _ => None,
        }
        .filter(|l| *l > 0)
    }

    /// Altura equivalente en 16:9: así un video de cine de 1920×804 es «1080p».
    fn altura(&self) -> Option<u32> {
        let lado = self.lado()?;
        let largo = self.width.unwrap_or(0.0).max(self.height?);
        let equivalente = f64::from(lado).max(if self.width.is_some() {
            largo * 9.0 / 16.0
        } else {
            0.0
        });
        let cercana = ALTURAS
            .into_iter()
            .find(|a| (equivalente / f64::from(*a) - 1.0).abs() < 0.08);
        Some(cercana.unwrap_or(equivalente.round() as u32))
    }
}

/// El idioma exacto y, si no está, cualquier variante suya.
fn filtros_de_voz(voz: Option<&str>) -> impl Iterator<Item = String> {
    voz.filter(|v| es_codigo(v))
        .into_iter()
        .flat_map(|v| [format!("[language={v}]"), format!("[language^={v}]")])
}

/// Se puede escribir en un filtro de yt-dlp sin romperlo.
fn es_codigo(texto: &str) -> bool {
    !texto.is_empty()
        && texto
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

/// Idiomas en que se puede escuchar un video.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Voces {
    /// El que suena si no se elige otro.
    pub habitual: String,
    /// El sitio asegura que el habitual es el original.
    pub es_original: bool,
    /// Los doblajes; primero, español e inglés.
    pub otras: Vec<String>,
}

pub fn voces(formatos: &[Formato]) -> Voces {
    let habitual = mejor_audio(formatos, Contenedor::Mp4, None);
    let Some((audio, idioma)) = habitual.and_then(|f| Some((f, f.language.as_ref()?))) else {
        return Voces::default();
    };
    let mut otras: Vec<String> = formatos
        .iter()
        .filter(|f| f.es_audio() && !f.con_drm())
        .filter_map(|f| f.language.clone())
        .filter(|v| v != idioma && es_codigo(v))
        .collect();
    otras.sort_by_cached_key(|v| subtitulos::orden(v));
    otras.dedup();
    Voces {
        habitual: idioma.clone(),
        es_original: audio.language_preference.is_some_and(|p| p > 0.0),
        otras,
    }
}

/// Solo música, como en SoundCloud.
pub fn sin_imagen(formatos: &[Formato]) -> bool {
    !formatos.is_empty() && !formatos.iter().any(Formato::es_video)
}

/// El sitio asegura que ninguna pista suena. Si no lo dice, no se da por hecho.
pub fn sin_sonido(formatos: &[Formato]) -> bool {
    !formatos.is_empty() && !formatos.iter().any(|f| Formato::tiene(&f.acodec))
}

/// Tipos de archivo que se pueden crear sin reconvertir el video.
pub fn contenedores(formatos: &[Formato]) -> Vec<Contenedor> {
    let sirve = |c: &Contenedor| match c {
        Contenedor::Webm => {
            formatos.iter().any(|f| f.es_video() && c.admite(f))
                && (formatos
                    .iter()
                    .any(|f| c.admite(f) && f.suena_en(SONIDO_WEBM))
                    || mejor_audio(formatos, *c, None).is_some())
        }
        _ => true,
    };
    Contenedor::TODOS.into_iter().filter(sirve).collect()
}

/// Calidades de video disponibles, de mayor a menor.
pub fn calidades(
    formatos: &[Formato],
    duracion: Option<f64>,
    contenedor: Contenedor,
    voz: Option<&str>,
) -> Vec<Calidad> {
    // Un doblaje que no cabe en el contenedor pedido vale más que otro idioma.
    let audio = mejor_audio(formatos, contenedor, voz)
        .or_else(|| mejor_audio(formatos, Contenedor::Mkv, voz))
        .or_else(|| mejor_audio(formatos, contenedor, None));
    let videos: Vec<&Formato> = formatos
        .iter()
        .filter(|f| f.es_video() && !f.con_drm() && !f.format_id.is_empty())
        .filter(|f| contenedor.admite(f))
        .collect();

    let mut alturas: Vec<u32> = videos
        .iter()
        .filter_map(|f| f.altura())
        .filter(|a| *a <= ALTURA_MAXIMA)
        .collect();
    alturas.sort_unstable_by(|a, b| b.cmp(a));
    alturas.dedup();

    let mut lista: Vec<Calidad> = alturas
        .into_iter()
        .filter_map(|altura| {
            let video = mejor_video(&videos, altura, contenedor)?;
            Some(calidad(video, altura, audio, duracion, contenedor))
        })
        .collect();

    // Hay sitios que no indican la resolución.
    if lista.is_empty() {
        lista.push(Calidad {
            nombre: tr!("Mejor disponible", "Best available").into(),
            altura: 0,
            bytes: videos.last().and_then(|f| f.bytes(duracion)),
            pedido: Pedido::Video {
                pistas: None,
                lado: None,
                contenedor,
                voz: None,
            },
        });
    }
    lista
}

fn mejor_video<'a>(
    videos: &[&'a Formato],
    altura: u32,
    contenedor: Contenedor,
) -> Option<&'a Formato> {
    videos
        .iter()
        .enumerate()
        .filter(|(_, f)| f.altura() == Some(altura))
        .max_by_key(|(i, f)| {
            (
                f.es_sdr(),
                // Los demás contenedores se eligen por calidad, no por compatibilidad.
                contenedor != Contenedor::Mp4 || altura > ALTURA_COMPATIBLE || f.es_h264(),
                f.es_directo(),
                *i,
            )
        })
        .map(|(_, f)| *f)
}

const SONIDO_WEBM: &[&str] = &["opus", "vorbis"];

/// Sin elegir voz, el idioma original manda; después, estéreo y, en MP4, AAC.
fn mejor_audio<'a>(
    formatos: &'a [Formato],
    contenedor: Contenedor,
    voz: Option<&str>,
) -> Option<&'a Formato> {
    formatos
        .iter()
        .enumerate()
        .filter(|(_, f)| f.es_audio() && !f.con_drm() && !f.format_id.is_empty())
        .filter(|(_, f)| contenedor != Contenedor::Webm || f.suena_en(SONIDO_WEBM))
        .filter(|(_, f)| voz.is_none() || f.language.as_deref() == voz)
        .max_by_key(|(i, f)| {
            (
                f.language_preference.unwrap_or(-1.0) as i64,
                // El sonido 5.1 pesa el triple y casi nadie lo aprovecha.
                f.audio_channels.is_none_or(|c| c <= 2.0),
                contenedor != Contenedor::Mp4 || f.ext.as_deref() == Some("m4a"),
                f.es_directo(),
                *i,
            )
        })
        .map(|(_, f)| f)
}

/// Cómo pedir una pista de audio. Con varios idiomas, yt-dlp los numera
/// (`140-3`) y el número puede cambiar en la próxima consulta: se pide el idioma.
fn pista(audio: &Formato) -> String {
    let numerada = audio
        .format_id
        .rsplit_once('-')
        .filter(|(id, n)| es_codigo(id) && n.parse::<u32>().is_ok());
    match (numerada, &audio.language) {
        (Some((id, _)), Some(voz)) if es_codigo(voz) => {
            format!("ba[format_id^={id}][language={voz}]")
        }
        _ => audio.format_id.clone(),
    }
}

fn calidad(
    video: &Formato,
    altura: u32,
    audio: Option<&Formato>,
    duracion: Option<f64>,
    contenedor: Contenedor,
) -> Calidad {
    let audio = audio.filter(|_| video.acodec.as_deref() == Some("none"));
    let mut nombre = nombre_altura(altura);
    if video.fps.is_some_and(|f| f >= 49.0) {
        nombre.push_str(&format!(" · {:.0} fps", video.fps.unwrap_or_default()));
    }
    let bytes_video = video.bytes(duracion);
    let (pistas, bytes) = match audio {
        Some(a) => (
            format!("{}+{}", video.format_id, pista(a)),
            bytes_video.map(|v| v + a.bytes(duracion).unwrap_or(0)),
        ),
        None => (video.format_id.clone(), bytes_video),
    };
    Calidad {
        nombre,
        altura,
        bytes,
        pedido: Pedido::Video {
            pistas: Some(pistas),
            lado: video.lado(),
            contenedor,
            voz: None,
        },
    }
}

/// Calidades de música. Solo el MP3 deja elegir: los demás conservan el original.
pub fn calidades_audio(
    formatos: &[Formato],
    duracion: Option<f64>,
    sonido: Sonido,
    voz: Option<&str>,
) -> Vec<Calidad> {
    let con_kbps = |kbps: u32| duracion.map(|d| (d * f64::from(kbps) * 1000.0 / 8.0) as u64);
    let calidad = |nombre: String, kbps, bytes| Calidad {
        nombre,
        altura: 0,
        bytes,
        pedido: Pedido::Audio {
            kbps,
            sonido,
            caratula: false,
            voz: None,
        },
    };
    let original = |codec: &str| {
        formatos
            .iter()
            .rfind(|f| {
                f.es_audio()
                    && f.suena_en(&[codec])
                    && (voz.is_none() || f.language.as_deref() == voz)
            })
            .and_then(|f| f.bytes(duracion))
            .or(con_kbps(KBPS_AL_CONVERTIR))
    };
    let unica = |nombre: &str, bytes| vec![calidad(nombre.into(), KBPS_AL_CONVERTIR, bytes)];
    match sonido {
        Sonido::Mp3 => KBPS
            .into_iter()
            .map(|kbps| calidad(format!("{kbps} kbps"), kbps, con_kbps(kbps)))
            .collect(),
        Sonido::M4a => unica("Original", original("mp4a")),
        Sonido::Opus => unica("Original", original("opus")),
        Sonido::Wav => unica(tr!("Sin comprimir", "Uncompressed"), con_kbps(1536)),
        // Lo que suele ocupar la música una vez comprimida sin pérdida.
        Sonido::Flac => unica(tr!("Sin pérdida", "Lossless"), con_kbps(900)),
    }
}

/// Calidades para una lista: cada video usa la más alta que no pase de la elegida.
pub fn calidades_lista(contenedor: Contenedor) -> Vec<Calidad> {
    [2160, 1440, 1080, 720, 480, 360]
        .into_iter()
        .map(|altura| Calidad {
            nombre: nombre_altura(altura),
            altura,
            bytes: None,
            pedido: Pedido::Video {
                pistas: None,
                lado: Some(altura),
                contenedor,
                voz: None,
            },
        })
        .collect()
}

fn nombre_altura(altura: u32) -> String {
    match altura {
        2160 => "4K (2160p)".to_owned(),
        1440 => "2K (1440p)".to_owned(),
        otra => format!("{otra}p"),
    }
}

impl Pedido {
    pub fn es_audio(&self) -> bool {
        matches!(self, Self::Audio { .. })
    }

    pub fn extension(&self) -> &'static str {
        match self {
            Self::Video { contenedor, .. } => contenedor.extension(),
            Self::Audio { sonido, .. } => sonido.extension(),
        }
    }

    /// Pone o quita la carátula, si el formato la admite.
    pub fn con_caratula(mut self, si: bool) -> Self {
        if let Self::Audio {
            sonido, caratula, ..
        } = &mut self
        {
            *caratula = si && sonido.admite_caratula();
        }
        self
    }

    /// Idioma en que se escuchará; sin él, el original.
    pub fn con_voz(mut self, nueva: Option<String>) -> Self {
        let (Self::Video { voz, .. } | Self::Audio { voz, .. }) = &mut self;
        *voz = nueva;
        self
    }

    pub fn voz(&self) -> Option<&str> {
        let (Self::Video { voz, .. } | Self::Audio { voz, .. }) = self;
        voz.as_deref()
    }

    /// Cuántos archivos bajará yt-dlp antes de unirlos.
    pub fn partes(&self) -> usize {
        match self {
            Self::Video {
                pistas: Some(p), ..
            } => p.split('+').count(),
            _ => 1,
        }
    }

    pub fn argumentos(&self) -> Vec<String> {
        match self {
            Self::Audio {
                kbps,
                sonido,
                caratula,
                voz,
            } => {
                let mut args = vec![
                    "--format".to_owned(),
                    sonido.seleccion(voz.as_deref()),
                    "--extract-audio".into(),
                    "--audio-format".into(),
                    sonido.extension().into(),
                    "--audio-quality".into(),
                    format!("{kbps}K"),
                    "--embed-metadata".into(),
                ];
                if *caratula {
                    args.extend(CARATULA.map(str::to_owned));
                }
                args
            }
            Self::Video {
                pistas,
                lado,
                contenedor,
                voz,
            } => {
                let mut parecido: String = filtros_de_voz(voz.as_deref())
                    .map(|v| format!("bv*+ba{v}/"))
                    .collect();
                parecido.push_str(match contenedor {
                    Contenedor::Webm => {
                        "bv*[vcodec~='^(vp|av01)']+ba[acodec~='^(opus|vorbis)']/bv*+ba/b"
                    }
                    _ => "bv*+ba/b",
                });
                // Si las pistas exactas ya no existen, se busca lo más parecido.
                let formato = match pistas {
                    Some(p) => format!("{p}/{parecido}"),
                    None => parecido,
                };
                let mut orden = vec![format!("res:{}", lado.unwrap_or(ALTURA_MAXIMA))];
                orden.push("hdr:SDR".into());
                if *contenedor == Contenedor::Mp4 {
                    if lado.is_none_or(|l| l <= ALTURA_COMPATIBLE) {
                        orden.push("vcodec:h264".into());
                    }
                    orden.push("aext:m4a".into());
                }
                // Un video que no cabe en WebM se guarda en MKV sin reconvertirlo.
                let (union, cambio) = match contenedor {
                    Contenedor::Mp4 => ("mp4", "mp4"),
                    Contenedor::Mkv => ("mkv", "mkv"),
                    Contenedor::Webm => ("webm/mkv", "webm>webm/mkv"),
                };
                vec![
                    "--format".into(),
                    formato,
                    "--format-sort".into(),
                    orden.join(","),
                    "--merge-output-format".into(),
                    union.into(),
                    "--remux-video".into(),
                    cambio.into(),
                    // También guarda los capítulos.
                    "--embed-metadata".into(),
                ]
            }
        }
    }
}

/// La miniatura se recorta al cuadrado, como la portada de un disco.
const CARATULA: [&str; 5] = [
    "--embed-thumbnail",
    "--convert-thumbnails",
    "jpg",
    "--postprocessor-args",
    "ThumbnailsConvertor+ffmpeg_o:-q:v 2 -vf crop=w='min(iw\\,ih)':h='min(iw\\,ih)'",
];

#[cfg(test)]
mod pruebas {
    use super::*;

    fn video(id: &str, ancho: u32, alto: u32, codec: &str, bytes: f64) -> Formato {
        Formato {
            format_id: id.into(),
            vcodec: Some(codec.into()),
            acodec: Some("none".into()),
            width: Some(ancho.into()),
            height: Some(alto.into()),
            filesize: Some(bytes),
            protocol: Some("https".into()),
            ..Default::default()
        }
    }

    fn audio(id: &str, ext: &str, idioma: f64) -> Formato {
        Formato {
            format_id: id.into(),
            ext: Some(ext.into()),
            vcodec: Some("none".into()),
            acodec: Some("x".into()),
            filesize: Some(10.0),
            protocol: Some("https".into()),
            language_preference: Some(idioma),
            ..Default::default()
        }
    }

    fn pistas(c: &Calidad) -> &str {
        match &c.pedido {
            Pedido::Video {
                pistas: Some(p), ..
            } => p,
            _ => "",
        }
    }

    #[test]
    fn prefiere_h264_hasta_1080_y_suma_el_audio() {
        let formatos = [
            audio("140", "m4a", 10.0),
            audio("251", "webm", 10.0),
            video("137", 1920, 1080, "avc1.64", 100.0),
            video("248", 1920, 1080, "vp9", 90.0),
            video("399", 1920, 1080, "av01", 80.0),
            video("313", 3840, 2160, "vp9", 400.0),
            video("401", 3840, 2160, "av01", 300.0),
            video("571", 7680, 4320, "av01", 900.0),
        ];
        let c = calidades(&formatos, Some(60.0), Contenedor::Mp4, None);
        let nombres: Vec<_> = c.iter().map(|c| c.nombre.as_str()).collect();
        assert_eq!(nombres, ["4K (2160p)", "1080p"]);
        assert_eq!(pistas(&c[0]), "401+140");
        assert_eq!(pistas(&c[1]), "137+140");
        assert_eq!(c[1].bytes, Some(110));
    }

    #[test]
    fn respeta_el_idioma_original() {
        let formatos = [
            audio("140-doblado", "m4a", -1.0),
            audio("251-original", "webm", 10.0),
            video("137", 1920, 1080, "avc1", 1.0),
        ];
        assert_eq!(
            pistas(&calidades(&formatos, None, Contenedor::Mp4, None)[0]),
            "137+251-original"
        );
    }

    #[test]
    fn nombra_bien_cine_y_vertical() {
        let formatos = [
            video("vertical", 720, 1280, "avc1", 1.0),
            video("cine", 1920, 804, "avc1", 1.0),
        ];
        let c = calidades(&formatos, None, Contenedor::Mp4, None);
        assert_eq!((c[0].altura, pistas(&c[0])), (1080, "cine"));
        assert_eq!((c[1].altura, pistas(&c[1])), (720, "vertical"));
        assert!(
            c[0].pedido
                .argumentos()
                .contains(&"res:804,hdr:SDR,vcodec:h264,aext:m4a".into())
        );
    }

    #[test]
    fn evita_hdr_si_hay_alternativa() {
        let mut hdr = video("hdr", 3840, 2160, "vp9.2", 1.0);
        hdr.dynamic_range = Some("HDR10".into());
        let formatos = [video("sdr", 3840, 2160, "vp9", 1.0), hdr];
        assert_eq!(
            pistas(&calidades(&formatos, None, Contenedor::Mp4, None)[0]),
            "sdr"
        );
    }

    #[test]
    fn sin_resolucion_ofrece_la_mejor() {
        let c = calidades(
            &[Formato {
                format_id: "0".into(),
                ..Default::default()
            }],
            None,
            Contenedor::Mp4,
            None,
        );
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].pedido.partes(), 1);
    }

    #[test]
    fn reconoce_lo_que_no_tiene_imagen_o_sonido() {
        let (imagen, musica) = (video("1", 640, 640, "avc1", 1.0), audio("2", "m4a", 1.0));
        let sin_decir = Formato {
            format_id: "0".into(),
            ..Default::default()
        };
        let de = |f: &[Formato]| (sin_imagen(f), sin_sonido(f));
        assert_eq!(de(&[imagen.clone(), musica.clone()]), (false, false));
        assert_eq!(de(&[musica]), (true, false));
        assert_eq!(de(std::slice::from_ref(&imagen)), (false, true));
        assert_eq!(de(&[imagen, sin_decir]), (false, false));
        assert_eq!(de(&[]), (false, false));
    }

    #[test]
    fn cada_contenedor_elige_sus_pistas() {
        let mut opus = audio("251", "webm", 10.0);
        opus.acodec = Some("opus".into());
        let formatos = [
            audio("140", "m4a", 10.0),
            opus,
            video("137", 1920, 1080, "avc1.64", 100.0),
            video("248", 1920, 1080, "vp9", 90.0),
            video("22", 1280, 720, "avc1", 50.0),
        ];
        let de = |c| {
            let lista = calidades(&formatos, None, c, None);
            lista
                .iter()
                .map(|q| pistas(q).to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(contenedores(&formatos), Contenedor::TODOS);
        assert_eq!(de(Contenedor::Mp4), ["137+140", "22+140"]);
        assert_eq!(de(Contenedor::Mkv), ["248+251", "22+251"]);
        assert_eq!(de(Contenedor::Webm), ["248+251"]);
        // Solo con H.264 no se puede hacer un WebM sin reconvertir.
        assert_eq!(
            contenedores(&formatos[2..3]),
            [Contenedor::Mp4, Contenedor::Mkv]
        );
    }

    #[test]
    fn la_musica_conserva_el_original_y_su_caratula() {
        let mut aac = audio("140", "m4a", 1.0);
        aac.acodec = Some("mp4a.40.2".into());
        aac.filesize = Some(77.0);
        let c = calidades_audio(&[aac], Some(8.0), Sonido::M4a, None);
        assert_eq!((c.len(), c[0].bytes), (1, Some(77)));
        assert_eq!(calidades_audio(&[], None, Sonido::Mp3, None).len(), 3);

        let con = |s| {
            calidades_audio(&[], None, s, None)[0]
                .pedido
                .clone()
                .con_caratula(true)
                .argumentos()
                .contains(&"--embed-thumbnail".to_owned())
        };
        assert!(con(Sonido::Mp3) && con(Sonido::Flac) && !con(Sonido::Wav));
    }

    #[test]
    fn lee_pedidos_de_versiones_anteriores() {
        let v: Pedido = serde_json::from_str(r#"{"Video":{"pistas":"1","lado":720}}"#).unwrap();
        assert_eq!(v.extension(), "mp4");
        let a: Pedido = serde_json::from_str(r#"{"Audio":{"kbps":192}}"#).unwrap();
        assert_eq!(a.extension(), "mp3");
    }

    #[test]
    fn no_agrega_audio_si_ya_lo_trae() {
        let mut completo = video("18", 640, 360, "avc1", 5.0);
        completo.acodec = Some("mp4a".into());
        let c = calidades(
            &[audio("140", "m4a", 1.0), completo],
            None,
            Contenedor::Mp4,
            None,
        );
        assert_eq!(pistas(&c[0]), "18");
        assert_eq!(c[0].bytes, Some(5));
    }

    #[test]
    fn el_audio_se_pide_por_idioma_y_no_por_numero() {
        let voz = |id: &str, idioma: &str, preferencia| Formato {
            language: Some(idioma.into()),
            ..audio(id, "m4a", preferencia)
        };
        let formatos = [
            voz("140-0", "fr", -1.0),
            voz("140-1", "es-US", -1.0),
            voz("140-2", "en-US", 10.0),
            voz("140-3", "pt", -1.0),
            voz("139-3", "pt", -1.0),
            video("137", 1920, 1080, "avc1", 1.0),
        ];
        let v = voces(&formatos);
        assert_eq!((v.habitual.as_str(), v.es_original), ("en-US", true));
        assert_eq!(v.otras, ["es-US", "fr", "pt"]);
        let de = |voz| pistas(&calidades(&formatos, None, Contenedor::Mp4, voz)[0]).to_owned();
        assert_eq!(de(None), "137+ba[format_id^=140][language=en-US]");
        assert_eq!(de(Some("es-US")), "137+ba[format_id^=140][language=es-US]");
        assert_eq!(voces(&formatos[2..3]).otras.len(), 0);
    }

    #[test]
    fn si_falta_la_voz_se_usa_la_original() {
        let formato = |p: Pedido| p.con_voz(Some("es".into())).argumentos()[1].clone();
        let musica = calidades_audio(&[], None, Sonido::M4a, None).remove(0);
        assert_eq!(
            formato(musica.pedido),
            "ba[format_id!=audio][acodec^=mp4a][language=es]/ba[format_id!=audio][language=es]\
             /ba[format_id!=audio][acodec^=mp4a][language^=es]/ba[format_id!=audio][language^=es]\
             /ba[format_id!=audio][acodec^=mp4a]/ba[format_id!=audio]/b/ba"
        );
        let video = calidades_lista(Contenedor::Mp4).remove(0);
        assert_eq!(
            formato(video.pedido.clone()),
            "bv*+ba[language=es]/bv*+ba[language^=es]/bv*+ba/b"
        );
        // Un código raro no llega al filtro de yt-dlp.
        let raro = video.pedido.con_voz(Some("es]/b[x".into()));
        assert_eq!(raro.argumentos()[1], "bv*+ba/b");
    }
}
