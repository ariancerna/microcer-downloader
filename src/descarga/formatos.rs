//! Elige qué pistas descargar para cada calidad y calcula su tamaño.

use serde::{Deserialize, Serialize};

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
    pub language_preference: Option<f64>,
    pub audio_channels: Option<f64>,
    pub has_drm: Option<serde_json::Value>,
}

/// Lo que el usuario eligió. Se guarda para poder reanudar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pedido {
    Video {
        /// Pistas exactas (por ejemplo, `137+140`), si se conocen.
        pistas: Option<String>,
        /// Lado menor de la imagen, en píxeles.
        lado: Option<u32>,
    },
    Audio {
        kbps: u32,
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

    fn es_h264(&self) -> bool {
        self.vcodec
            .as_deref()
            .is_some_and(|c| c.starts_with("avc") || c.starts_with("h264"))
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

/// Calidades de video disponibles, de mayor a menor.
pub fn calidades(formatos: &[Formato], duracion: Option<f64>) -> Vec<Calidad> {
    let audio = mejor_audio(formatos);
    let videos: Vec<&Formato> = formatos
        .iter()
        .filter(|f| f.es_video() && !f.con_drm() && !f.format_id.is_empty())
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
            let video = mejor_video(&videos, altura)?;
            Some(calidad(video, altura, audio, duracion))
        })
        .collect();

    // Hay sitios que no indican la resolución.
    if lista.is_empty() {
        lista.push(Calidad {
            nombre: "Mejor disponible".into(),
            altura: 0,
            bytes: videos.last().and_then(|f| f.bytes(duracion)),
            pedido: Pedido::Video {
                pistas: None,
                lado: None,
            },
        });
    }
    lista
}

fn mejor_video<'a>(videos: &[&'a Formato], altura: u32) -> Option<&'a Formato> {
    videos
        .iter()
        .enumerate()
        .filter(|(_, f)| f.altura() == Some(altura))
        .max_by_key(|(i, f)| {
            (
                f.es_sdr(),
                altura > ALTURA_COMPATIBLE || f.es_h264(),
                f.es_directo(),
                *i,
            )
        })
        .map(|(_, f)| *f)
}

/// El idioma original manda; después, estéreo y AAC, que admite cualquier MP4.
fn mejor_audio(formatos: &[Formato]) -> Option<&Formato> {
    formatos
        .iter()
        .enumerate()
        .filter(|(_, f)| f.es_audio() && !f.con_drm() && !f.format_id.is_empty())
        .max_by_key(|(i, f)| {
            (
                f.language_preference.unwrap_or(-1.0) as i64,
                // El sonido 5.1 pesa el triple y casi nadie lo aprovecha.
                f.audio_channels.is_none_or(|c| c <= 2.0),
                f.ext.as_deref() == Some("m4a"),
                f.es_directo(),
                *i,
            )
        })
        .map(|(_, f)| f)
}

fn calidad(
    video: &Formato,
    altura: u32,
    audio: Option<&Formato>,
    duracion: Option<f64>,
) -> Calidad {
    let audio = audio.filter(|_| video.acodec.as_deref() == Some("none"));
    let mut nombre = nombre_altura(altura);
    if video.fps.is_some_and(|f| f >= 49.0) {
        nombre.push_str(&format!(" · {:.0} fps", video.fps.unwrap_or_default()));
    }
    let bytes_video = video.bytes(duracion);
    let (pistas, bytes) = match audio {
        Some(a) => (
            format!("{}+{}", video.format_id, a.format_id),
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
        },
    }
}

pub fn calidades_mp3(duracion: Option<f64>) -> Vec<Calidad> {
    KBPS.into_iter()
        .map(|kbps| Calidad {
            nombre: format!("{kbps} kbps"),
            altura: 0,
            bytes: duracion.map(|d| (d * f64::from(kbps) * 1000.0 / 8.0) as u64),
            pedido: Pedido::Audio { kbps },
        })
        .collect()
}

/// Calidades para una lista: cada video usa la más alta que no pase de la elegida.
pub fn calidades_lista() -> Vec<Calidad> {
    [2160, 1440, 1080, 720, 480, 360]
        .into_iter()
        .map(|altura| Calidad {
            nombre: nombre_altura(altura),
            altura,
            bytes: None,
            pedido: Pedido::Video {
                pistas: None,
                lado: Some(altura),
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
        if self.es_audio() { "mp3" } else { "mp4" }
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
            Self::Audio { kbps } => [
                "--format",
                "ba/b",
                "--extract-audio",
                "--audio-format",
                "mp3",
                "--audio-quality",
                &format!("{kbps}K"),
                "--embed-metadata",
            ]
            .map(str::to_owned)
            .to_vec(),
            Self::Video { pistas, lado } => {
                // Si las pistas exactas ya no existen, se busca lo más parecido.
                let formato = match pistas {
                    Some(p) => format!("{p}/bv*+ba/b"),
                    None => "bv*+ba/b".into(),
                };
                let mut orden = vec![format!("res:{}", lado.unwrap_or(ALTURA_MAXIMA))];
                orden.push("hdr:SDR".into());
                if lado.is_none_or(|l| l <= ALTURA_COMPATIBLE) {
                    orden.push("vcodec:h264".into());
                }
                orden.push("aext:m4a".into());
                vec![
                    "--format".into(),
                    formato,
                    "--format-sort".into(),
                    orden.join(","),
                    "--merge-output-format".into(),
                    "mp4".into(),
                    "--remux-video".into(),
                    "mp4".into(),
                ]
            }
        }
    }
}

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
        let c = calidades(&formatos, Some(60.0));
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
        assert_eq!(pistas(&calidades(&formatos, None)[0]), "137+251-original");
    }

    #[test]
    fn nombra_bien_cine_y_vertical() {
        let formatos = [
            video("vertical", 720, 1280, "avc1", 1.0),
            video("cine", 1920, 804, "avc1", 1.0),
        ];
        let c = calidades(&formatos, None);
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
        assert_eq!(pistas(&calidades(&formatos, None)[0]), "sdr");
    }

    #[test]
    fn sin_resolucion_ofrece_la_mejor() {
        let c = calidades(
            &[Formato {
                format_id: "0".into(),
                ..Default::default()
            }],
            None,
        );
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].pedido.partes(), 1);
    }

    #[test]
    fn no_agrega_audio_si_ya_lo_trae() {
        let mut completo = video("18", 640, 360, "avc1", 5.0);
        completo.acodec = Some("mp4a".into());
        let c = calidades(&[audio("140", "m4a", 1.0), completo], None);
        assert_eq!(pistas(&c[0]), "18");
        assert_eq!(c[0].bytes, Some(5));
    }
}
