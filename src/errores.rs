//! Convierte fallos técnicos en mensajes claros: qué pasó, cómo resolverlo y
//! los detalles para quien los necesite.

use std::io;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Causa {
    SinConexion,
    ServidorOcupado,
    EnlaceCaducado,
    ExtractorAntiguo,
    DemasiadasSolicitudes,
    /// El sitio desconfía de toda la conexión, no de un video concreto.
    PareceRobot,
    PideIniciarSesion,
    CookiesNoValidas,
    Edad,
    Privado,
    SoloMiembros,
    NoDisponible,
    Pais,
    EnVivo,
    Protegido,
    EnlaceNoValido,
    SitioNoCompatible,
    ListaVacia,
    FormatoNoDisponible,
    DiscoLleno,
    SinPermiso,
    CarpetaNoExiste,
    ArchivoNoExiste,
    Conversion,
    DescargaDanada,
    HerramientaFalla,
    Desconocida,
}

impl Causa {
    /// Fallos pasajeros: vale la pena volver a intentarlo solo.
    pub fn es_pasajera(self) -> bool {
        matches!(
            self,
            Self::SinConexion | Self::ServidorOcupado | Self::EnlaceCaducado
        )
    }

    /// El sitio no atenderá más pedidos por un rato: insistir lo empeora.
    pub fn bloquea_el_sitio(self) -> bool {
        matches!(self, Self::PareceRobot | Self::DemasiadasSolicitudes)
    }

    /// Título y solución que ve el usuario.
    pub fn mensaje(self) -> (&'static str, &'static str) {
        match self {
            Self::SinConexion => (
                "Se perdió la conexión a internet",
                "Revisa tu wifi o cable de red. Lo descargado se conserva y podrás continuar donde quedó.",
            ),
            Self::ServidorOcupado => (
                "El sitio no responde bien en este momento",
                "Suele ser pasajero. Espera unos minutos y vuelve a intentarlo.",
            ),
            Self::EnlaceCaducado => (
                "El sitio cortó la descarga",
                "Vuelve a intentarlo: se pedirá un enlace nuevo y continuará donde quedó.",
            ),
            Self::ExtractorAntiguo => (
                "El sitio cambió y yt-dlp aún no lo entiende",
                "Abre Ajustes y pulsa «Buscar actualización». Si ya está al día, inténtalo de nuevo mañana.",
            ),
            Self::DemasiadasSolicitudes => (
                "El sitio pide una pausa",
                "Se hicieron demasiadas consultas seguidas. Espera entre 15 y 30 minutos antes de reintentar.",
            ),
            Self::PareceRobot => (
                "El sitio bloqueó tu conexión por un tiempo",
                "Recibió muchas consultas desde tu red y sospecha que es un robot. El video está bien: espera unas horas o prueba con otra red, como los datos del celular. Si usas una VPN, desactívala. También puedes activar las cookies en Ajustes.",
            ),
            Self::PideIniciarSesion => (
                "El sitio pide iniciar sesión",
                "Este video solo se ve con una cuenta. Si tienes una, activa las cookies en Ajustes.",
            ),
            Self::CookiesNoValidas => (
                "No se pudieron leer las cookies",
                "Abre Ajustes y revisa esa opción: elige otra vez el archivo cookies.txt o entra al sitio desde Firefox. También puedes desactivarlas.",
            ),
            Self::Edad => (
                "El video tiene restricción de edad",
                "El sitio exige una cuenta que confirme la edad. Si tienes una, activa las cookies en Ajustes.",
            ),
            Self::Privado => (
                "El video es privado",
                "Pide a quien lo publicó que lo haga público. Si tu cuenta tiene acceso, activa las cookies en Ajustes.",
            ),
            Self::SoloMiembros => (
                "El video es solo para miembros",
                "Está reservado a suscriptores de pago del canal. Si lo eres, activa las cookies en Ajustes.",
            ),
            Self::NoDisponible => (
                "El video no está disponible",
                "Ábrelo en tu navegador para comprobar que existe. Puede que lo hayan eliminado.",
            ),
            Self::Pais => (
                "El video no está disponible en tu país",
                "Quien lo publicó limitó los países donde se puede ver. Busca otra publicación del mismo video.",
            ),
            Self::EnVivo => (
                "Es una transmisión en vivo o un estreno",
                "Podrás descargarlo cuando termine y el sitio publique la grabación.",
            ),
            Self::Protegido => (
                "El video está protegido contra copia",
                "Usa DRM, como las plataformas de streaming de pago, y no se puede descargar.",
            ),
            Self::EnlaceNoValido => (
                "El enlace no es válido",
                "Copia la dirección completa del video; debe empezar por https://",
            ),
            Self::SitioNoCompatible => (
                "No se encontró ningún video en ese enlace",
                "Abre el video y copia su dirección, no la de la portada o el perfil. También puede que el sitio no sea compatible.",
            ),
            Self::ListaVacia => (
                "La lista no tiene videos disponibles",
                "Puede estar vacía o ser privada. Pide a quien la creó que la haga pública.",
            ),
            Self::FormatoNoDisponible => (
                "Esa calidad ya no está disponible",
                "Vuelve a buscar el enlace y elige otra calidad.",
            ),
            Self::DiscoLleno => (
                "No queda espacio en el disco",
                "Libera espacio o elige una carpeta en otro disco y continúa la descarga.",
            ),
            Self::SinPermiso => (
                "No se pudo guardar el archivo",
                "Elige otra carpeta, como Descargas. Si el archivo está abierto en otro programa, ciérralo. El antivirus también puede bloquearlo.",
            ),
            Self::CarpetaNoExiste => (
                "La carpeta de descarga no existe",
                "Elige otra carpeta. Si está en una memoria USB o disco externo, vuelve a conectarlo.",
            ),
            Self::ArchivoNoExiste => (
                "El archivo ya no está en su sitio",
                "Puede que lo hayas movido, renombrado o borrado. Puedes descargarlo de nuevo.",
            ),
            Self::Conversion => (
                "No se pudo preparar el archivo final",
                "Inténtalo otra vez o elige otra calidad.",
            ),
            Self::DescargaDanada => (
                "Un componente llegó dañado",
                "No se instaló, por seguridad. Vuelve a intentarlo; si se repite, prueba con otra red.",
            ),
            Self::HerramientaFalla => (
                "No se pudo iniciar un componente",
                "Puede que el antivirus lo haya bloqueado. Cierra la app, ábrela de nuevo y permite Microcer Downloader.",
            ),
            Self::Desconocida => (
                "Algo salió mal",
                "Vuelve a intentarlo. Si se repite, copia los detalles para pedir ayuda.",
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorApp {
    pub causa: Causa,
    pub detalles: String,
}

pub type Resultado<T> = Result<T, ErrorApp>;

impl ErrorApp {
    pub fn nuevo(causa: Causa, detalles: impl Into<String>) -> Self {
        Self {
            causa,
            detalles: detalles.into(),
        }
    }

    pub fn titulo(&self) -> &'static str {
        self.causa.mensaje().0
    }

    pub fn solucion(&self) -> &'static str {
        self.causa.mensaje().1
    }

    /// Interpreta lo que yt-dlp escribió antes de fallar.
    pub fn de_ytdlp(texto: &str) -> Self {
        Self::nuevo(clasificar(texto), texto.trim())
    }
}

impl std::fmt::Display for ErrorApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.titulo(), self.detalles)
    }
}

impl std::error::Error for ErrorApp {}

impl From<io::Error> for ErrorApp {
    fn from(e: io::Error) -> Self {
        use io::ErrorKind::*;
        let causa = match e.kind() {
            StorageFull | QuotaExceeded => Causa::DiscoLleno,
            PermissionDenied | ReadOnlyFilesystem | ResourceBusy => Causa::SinPermiso,
            TimedOut | ConnectionReset | ConnectionAborted | ConnectionRefused | NotConnected
            | HostUnreachable | NetworkUnreachable | NetworkDown | UnexpectedEof | BrokenPipe => {
                Causa::SinConexion
            }
            // 32 y 33: otro programa tiene el archivo abierto.
            _ if matches!(e.raw_os_error(), Some(32 | 33)) => Causa::SinPermiso,
            _ => Causa::Desconocida,
        };
        Self::nuevo(causa, e.to_string())
    }
}

/// Orden de búsqueda: primero lo más concreto. La red va antes que los fallos
/// del extractor porque yt-dlp mezcla ambos textos cuando se corta la conexión.
const PISTAS: &[(Causa, &[&str])] = &[
    (
        Causa::DiscoLleno,
        &["no space left on device", "errno 28", "not enough space"],
    ),
    (
        Causa::SinPermiso,
        &[
            "permission denied",
            "errno 13",
            "winerror 5]",
            "winerror 32",
        ],
    ),
    (
        Causa::DemasiadasSolicitudes,
        &["http error 429", "too many requests", "rate-limit"],
    ),
    (
        Causa::SinConexion,
        &[
            "getaddrinfo",
            "failed to resolve",
            "name resolution",
            "winerror 10050",
            "winerror 10051",
            "winerror 10053",
            "winerror 10054",
            "winerror 10060",
            "winerror 10061",
            "winerror 10065",
            "network is unreachable",
            "timed out",
            "timeout",
            "connection reset",
            "connection aborted",
            "connection refused",
            "connection broken",
            "remote end closed connection",
            "incompleteread",
            "more expected",
            "unexpected_eof",
            "eof occurred in violation of protocol",
            "unable to connect",
            "failed to establish a new connection",
        ],
    ),
    (
        Causa::ServidorOcupado,
        &[
            "http error 500",
            "http error 502",
            "http error 503",
            "http error 504",
        ],
    ),
    (Causa::Protegido, &["drm protected", "known to use drm"]),
    (
        Causa::SoloMiembros,
        &[
            "members-only",
            "join this channel",
            "available to this channel's members",
        ],
    ),
    (Causa::Privado, &["private video", "video is private"]),
    (
        Causa::Edad,
        &[
            "confirm your age",
            "age-restricted",
            "inappropriate for some users",
        ],
    ),
    (
        Causa::Pais,
        &[
            "in your country",
            "not available from your location",
            "geo restriction",
            "geo-restricted",
        ],
    ),
    (
        Causa::EnVivo,
        &[
            "live event will begin",
            "premieres in",
            "live event has ended",
        ],
    ),
    (
        Causa::CookiesNoValidas,
        &["cookies database", "netscape format cookies file"],
    ),
    (Causa::PareceRobot, &["not a bot"]),
    (
        Causa::PideIniciarSesion,
        &[
            "sign in",
            "log in",
            "login required",
            "requires authentication",
            "use --cookies",
            "cookies are needed",
        ],
    ),
    (
        Causa::NoDisponible,
        &[
            "video unavailable",
            "video is unavailable",
            "video is not available",
            "has been removed",
            "playlist does not exist",
            "no longer available",
            "account associated with this video",
            "http error 404",
            "http error 410",
        ],
    ),
    (Causa::EnlaceNoValido, &["is not a valid url"]),
    (
        Causa::SitioNoCompatible,
        &[
            "unsupported url",
            "no video could be found",
            "no video in this",
        ],
    ),
    (
        Causa::FormatoNoDisponible,
        &["requested format is not available"],
    ),
    (
        Causa::EnlaceCaducado,
        &["http error 403", "fragment not found"],
    ),
    (
        Causa::Conversion,
        &[
            "postprocessing:",
            "ffmpeg not found",
            "ffprobe and ffmpeg",
            "conversion failed",
        ],
    ),
    (
        Causa::ExtractorAntiguo,
        &[
            "please report this issue",
            "unable to extract",
            "cannot parse data",
            "failed to extract",
            "signature extraction failed",
            "nsig extraction failed",
            "latest version",
        ],
    ),
];

fn clasificar(texto: &str) -> Causa {
    let texto = texto.to_lowercase();
    // Los avisos previos confunden: si hay errores, solo cuentan ellos.
    let errores: Vec<&str> = texto
        .lines()
        .filter(|l| l.trim_start().starts_with("error"))
        .collect();
    let texto = if errores.is_empty() {
        texto
    } else {
        errores.join("\n")
    };
    PISTAS
        .iter()
        .find(|(_, pistas)| pistas.iter().any(|p| texto.contains(p)))
        .map_or(Causa::Desconocida, |(causa, _)| *causa)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn reconoce_errores_reales_de_ytdlp() {
        let casos = [
            (
                "ERROR: [youtube] abc: Unable to download API page: [Errno 11001] getaddrinfo failed (caused by TransportError)",
                Causa::SinConexion,
            ),
            (
                "ERROR: [download] Got error: 1024 bytes read, 2048 more expected. Giving up after 3 retries",
                Causa::SinConexion,
            ),
            (
                "ERROR: unable to download video data: HTTP Error 403: Forbidden",
                Causa::EnlaceCaducado,
            ),
            (
                "ERROR: unable to download video data: HTTP Error 503: Service Unavailable",
                Causa::ServidorOcupado,
            ),
            (
                "ERROR: [youtube] abc: Private video. Sign in if you've been granted access to this video",
                Causa::Privado,
            ),
            (
                "ERROR: [youtube] abc: Sign in to confirm your age. This video may be inappropriate for some users.",
                Causa::Edad,
            ),
            (
                "ERROR: [youtube] abc: Sign in to confirm you’re not a bot. Use --cookies",
                Causa::PareceRobot,
            ),
            (
                "ERROR: could not find firefox cookies database in 'C:/x'",
                Causa::CookiesNoValidas,
            ),
            (
                "ERROR: [instagram] abc: This content requires login. Use --cookies",
                Causa::PideIniciarSesion,
            ),
            (
                "ERROR: [youtube] abc: Video unavailable. The uploader has not made this video available in your country",
                Causa::Pais,
            ),
            (
                "ERROR: [youtube] abc: Video unavailable",
                Causa::NoDisponible,
            ),
            (
                "ERROR: Unsupported URL: https://example.com/",
                Causa::SitioNoCompatible,
            ),
            (
                "ERROR: [Errno 28] No space left on device",
                Causa::DiscoLleno,
            ),
            (
                "ERROR: [facebook] 1: Cannot parse data; please report this issue on  https://github.com/yt-dlp",
                Causa::ExtractorAntiguo,
            ),
            ("algo nunca visto", Causa::Desconocida),
        ];
        for (texto, causa) in casos {
            assert_eq!(ErrorApp::de_ytdlp(texto).causa, causa, "{texto}");
        }
    }

    #[test]
    fn los_avisos_no_tapan_al_error() {
        let texto = "WARNING: [youtube] timed out, retrying\nERROR: [youtube] abc: Private video.";
        assert_eq!(ErrorApp::de_ytdlp(texto).causa, Causa::Privado);
    }

    #[test]
    fn solo_se_reintenta_lo_pasajero() {
        assert!(Causa::SinConexion.es_pasajera());
        assert!(!Causa::Privado.es_pasajera());
        assert!(!Causa::DiscoLleno.es_pasajera());
        assert!(!Causa::DemasiadasSolicitudes.es_pasajera());
    }
}
