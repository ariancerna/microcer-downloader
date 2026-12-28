//! Convierte fallos técnicos en mensajes claros: qué pasó, cómo resolverlo y
//! los detalles para quien los necesite.

use std::io;

use crate::tr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Causa {
    SinConexion,
    /// La conexión no es de fiar: un certificado que nadie reconoce o la hora mal.
    Certificado,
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
    /// El archivo no es de texto o no trae ningún enlace.
    SinEnlaces,
    /// El enlace no lleva a ningún canal de YouTube.
    SinCanal,
    ListaVacia,
    FormatoNoDisponible,
    DiscoLleno,
    SinPermiso,
    CarpetaNoExiste,
    RutaLarga,
    ArchivoNoExiste,
    Conversion,
    SinSonido,
    DescargaDanada,
    HerramientaFalla,
    /// Windows no dejó suspender o apagar el equipo.
    Energia,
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

    /// Es cosa de ese video: a los demás no les pasará lo mismo.
    pub fn es_del_video(self) -> bool {
        matches!(
            self,
            Self::PideIniciarSesion
                | Self::Edad
                | Self::Privado
                | Self::SoloMiembros
                | Self::NoDisponible
                | Self::Pais
                | Self::EnVivo
                | Self::Protegido
                | Self::EnlaceNoValido
                | Self::SitioNoCompatible
                | Self::ListaVacia
                | Self::FormatoNoDisponible
                | Self::SinSonido
        )
    }

    /// Título y solución que ve el usuario.
    pub fn mensaje(self) -> (&'static str, &'static str) {
        match self {
            Self::SinConexion => (
                tr!(
                    "Se perdió la conexión a internet",
                    "The internet connection was lost"
                ),
                tr!(
                    "Revisa tu wifi o cable de red. Lo descargado se conserva y podrás continuar donde quedó.",
                    "Check your Wi-Fi or network cable. What was downloaded is kept and you can continue where it stopped."
                ),
            ),
            Self::Certificado => (
                tr!(
                    "No se pudo comprobar que la conexión sea segura",
                    "The connection could not be verified as secure"
                ),
                tr!(
                    "Revisa que la fecha y la hora del equipo sean correctas. Si estás en la red de un colegio o trabajo, o tu antivirus revisa las conexiones, prueba con otra red.",
                    "Check that your computer's date and time are correct. If you are on a school or work network, or your antivirus inspects connections, try another network."
                ),
            ),
            Self::ServidorOcupado => (
                tr!(
                    "El sitio no responde bien en este momento",
                    "The site is not responding properly right now"
                ),
                tr!(
                    "Suele ser pasajero. Espera unos minutos y vuelve a intentarlo.",
                    "This is usually temporary. Wait a few minutes and try again."
                ),
            ),
            Self::EnlaceCaducado => (
                tr!(
                    "El sitio cortó la descarga",
                    "The site cut off the download"
                ),
                tr!(
                    "Vuelve a intentarlo: se pedirá un enlace nuevo y continuará donde quedó.",
                    "Try again: a new link will be requested and it will continue where it stopped."
                ),
            ),
            Self::ExtractorAntiguo => (
                tr!(
                    "El sitio cambió y yt-dlp aún no lo entiende",
                    "The site changed and yt-dlp doesn't understand it yet"
                ),
                tr!(
                    "La app ya probó con la versión más nueva y no bastó. Inténtalo de nuevo mañana.",
                    "The app already tried the newest version and it was not enough. Try again tomorrow."
                ),
            ),
            Self::DemasiadasSolicitudes => (
                tr!("El sitio pide una pausa", "The site is asking for a break"),
                tr!(
                    "Se hicieron demasiadas consultas seguidas. Espera entre 15 y 30 minutos antes de reintentar.",
                    "Too many requests were made in a row. Wait 15 to 30 minutes before trying again."
                ),
            ),
            Self::PareceRobot => (
                tr!(
                    "El sitio bloqueó tu conexión por un tiempo",
                    "The site blocked your connection for a while"
                ),
                tr!(
                    "Recibió muchas consultas desde tu red y sospecha que es un robot. El video está bien: espera unas horas o prueba con otra red, como los datos del celular. Si usas una VPN, desactívala. También puedes activar las cookies en Ajustes.",
                    "It received many requests from your network and suspects a robot. The video is fine: wait a few hours or try another network, such as your phone's mobile data. If you use a VPN, turn it off. You can also turn on cookies in Settings."
                ),
            ),
            Self::PideIniciarSesion => (
                tr!(
                    "El sitio pide iniciar sesión",
                    "The site asks you to sign in"
                ),
                tr!(
                    "Este video solo se ve con una cuenta. Si tienes una, activa las cookies en Ajustes.",
                    "This video can only be watched with an account. If you have one, turn on cookies in Settings."
                ),
            ),
            Self::CookiesNoValidas => (
                tr!(
                    "No se pudieron leer las cookies",
                    "The cookies could not be read"
                ),
                tr!(
                    "Abre Ajustes y revisa esa opción: elige otra vez el archivo cookies.txt o entra al sitio desde Firefox. También puedes desactivarlas.",
                    "Open Settings and check that option: choose the cookies.txt file again or sign in to the site in Firefox. You can also turn them off."
                ),
            ),
            Self::Edad => (
                tr!(
                    "El video tiene restricción de edad",
                    "The video is age-restricted"
                ),
                tr!(
                    "El sitio exige una cuenta que confirme la edad. Si tienes una, activa las cookies en Ajustes.",
                    "The site requires an account that confirms your age. If you have one, turn on cookies in Settings."
                ),
            ),
            Self::Privado => (
                tr!("El video es privado", "The video is private"),
                tr!(
                    "Pide a quien lo publicó que lo haga público. Si tu cuenta tiene acceso, activa las cookies en Ajustes.",
                    "Ask whoever posted it to make it public. If your account has access, turn on cookies in Settings."
                ),
            ),
            Self::SoloMiembros => (
                tr!(
                    "El video es solo para miembros",
                    "The video is for members only"
                ),
                tr!(
                    "Está reservado a suscriptores de pago del canal. Si lo eres, activa las cookies en Ajustes.",
                    "It is reserved for the channel's paying members. If you are one, turn on cookies in Settings."
                ),
            ),
            Self::NoDisponible => (
                tr!("El video no está disponible", "The video is not available"),
                tr!(
                    "Ábrelo en tu navegador para comprobar que existe. Puede que lo hayan eliminado.",
                    "Open it in your browser to check that it exists. It may have been removed."
                ),
            ),
            Self::Pais => (
                tr!(
                    "El video no está disponible en tu país",
                    "The video is not available in your country"
                ),
                tr!(
                    "Quien lo publicó limitó los países donde se puede ver. Busca otra publicación del mismo video.",
                    "Whoever posted it limited the countries where it can be watched. Look for another post of the same video."
                ),
            ),
            Self::EnVivo => (
                tr!(
                    "Es una transmisión en vivo o un estreno",
                    "It is a live stream or a premiere"
                ),
                tr!(
                    "Podrás descargarlo cuando termine y el sitio publique la grabación.",
                    "You can download it once it ends and the site publishes the recording."
                ),
            ),
            Self::Protegido => (
                tr!(
                    "El video está protegido contra copia",
                    "The video is copy-protected"
                ),
                tr!(
                    "Usa DRM, como las plataformas de streaming de pago, y no se puede descargar.",
                    "It uses DRM, like paid streaming platforms, and can't be downloaded."
                ),
            ),
            Self::EnlaceNoValido => (
                tr!("El enlace no es válido", "The link is not valid"),
                tr!(
                    "Copia la dirección completa del video; debe empezar por https://",
                    "Copy the full address of the video; it must start with https://"
                ),
            ),
            Self::SitioNoCompatible => (
                tr!(
                    "No se encontró ningún video en ese enlace",
                    "No video was found at that link"
                ),
                tr!(
                    "Abre el video y copia su dirección, no la de la portada o el perfil. También puede que el sitio no sea compatible.",
                    "Open the video and copy its address, not the home page or profile. The site may also be unsupported."
                ),
            ),
            Self::SinEnlaces => (
                tr!("No se encontró ningún enlace", "No links were found"),
                tr!(
                    "Usa un archivo de texto (.txt) con un enlace en cada línea.",
                    "Use a text file (.txt) with one link per line."
                ),
            ),
            Self::SinCanal => (
                tr!(
                    "Ese enlace no es de un canal de YouTube",
                    "That link is not from a YouTube channel"
                ),
                tr!(
                    "Abre el canal en YouTube, copia su dirección y pégala aquí.",
                    "Open the channel on YouTube, copy its address and paste it here."
                ),
            ),
            Self::ListaVacia => (
                tr!(
                    "La lista no tiene videos disponibles",
                    "The playlist has no available videos"
                ),
                tr!(
                    "Puede estar vacía o ser privada. Pide a quien la creó que la haga pública.",
                    "It may be empty or private. Ask whoever created it to make it public."
                ),
            ),
            Self::FormatoNoDisponible => (
                tr!(
                    "Esa calidad ya no está disponible",
                    "That quality is no longer available"
                ),
                tr!(
                    "Vuelve a buscar el enlace y elige otra calidad.",
                    "Search for the link again and choose another quality."
                ),
            ),
            Self::DiscoLleno => (
                tr!(
                    "No hay espacio suficiente en el disco",
                    "There is not enough disk space"
                ),
                tr!(
                    "Libera espacio y reanuda la descarga, o descárgalo de nuevo en una carpeta de otro disco.",
                    "Free up space and resume the download, or download it again to a folder on another disk."
                ),
            ),
            Self::SinPermiso => (
                tr!(
                    "No se pudo guardar el archivo",
                    "The file could not be saved"
                ),
                tr!(
                    "Elige otra carpeta, como Descargas. Si el archivo está abierto en otro programa, ciérralo. El antivirus también puede bloquearlo.",
                    "Choose another folder, such as Downloads. If the file is open in another program, close it. Your antivirus may also be blocking it."
                ),
            ),
            Self::CarpetaNoExiste => (
                tr!(
                    "La carpeta de descarga no existe",
                    "The download folder does not exist"
                ),
                tr!(
                    "Elige otra carpeta. Si está en una memoria USB o disco externo, vuelve a conectarlo.",
                    "Choose another folder. If it is on a USB drive or external disk, reconnect it."
                ),
            ),
            Self::RutaLarga => (
                tr!(
                    "La carpeta tiene una ruta demasiado larga",
                    "The folder path is too long"
                ),
                tr!(
                    "Windows no podría abrir el archivo ahí dentro. Elige una carpeta con menos carpetas por encima, como Descargas.",
                    "Windows could not open the file in there. Choose a folder that is not so deeply nested, such as Downloads."
                ),
            ),
            Self::ArchivoNoExiste => (
                tr!(
                    "El archivo ya no está en su sitio",
                    "The file is no longer there"
                ),
                tr!(
                    "Puede que lo hayas movido, renombrado o borrado. Puedes descargarlo de nuevo.",
                    "You may have moved, renamed or deleted it. You can download it again."
                ),
            ),
            Self::Conversion => (
                tr!(
                    "No se pudo preparar el archivo final",
                    "The final file could not be prepared"
                ),
                tr!(
                    "Inténtalo otra vez o elige otra calidad.",
                    "Try again or choose another quality."
                ),
            ),
            Self::SinSonido => (
                tr!("El video no tiene sonido", "The video has no sound"),
                tr!(
                    "Se publicó así, y no hay música que guardar. Descárgalo como video.",
                    "It was posted that way, so there is no music to save. Download it as a video."
                ),
            ),
            Self::DescargaDanada => (
                tr!("Un componente llegó dañado", "A component arrived damaged"),
                tr!(
                    "No se instaló, por seguridad. Vuelve a intentarlo; si se repite, prueba con otra red.",
                    "It was not installed, for safety. Try again; if it keeps happening, try another network."
                ),
            ),
            Self::HerramientaFalla => (
                tr!(
                    "No se pudo iniciar un componente",
                    "A component could not be started"
                ),
                tr!(
                    "Puede que el antivirus lo haya bloqueado. Cierra la app, ábrela de nuevo y permite Microcer Downloader.",
                    "Your antivirus may have blocked it. Close the app, open it again and allow Microcer Downloader."
                ),
            ),
            Self::Energia => (
                tr!(
                    "No se pudo suspender o apagar el equipo",
                    "The computer could not be put to sleep or shut down"
                ),
                tr!(
                    "Tus descargas no se vieron afectadas. Puede que este equipo no admita suspenderse o que tu cuenta no tenga permiso.",
                    "Your downloads were not affected. This computer may not support sleep, or your account may not have permission."
                ),
            ),
            Self::Desconocida => (
                tr!("Algo salió mal", "Something went wrong"),
                tr!(
                    "Vuelve a intentarlo. Si se repite, copia los detalles para pedir ayuda.",
                    "Try again. If it keeps happening, copy the details to ask for help."
                ),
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
        Causa::Certificado,
        &["certificate_verify_failed", "certificate verify failed"],
    ),
    // yt-dlp no llegó a arrancar: le falta alguno de sus archivos.
    (
        Causa::HerramientaFalla,
        &[
            "[pyi-",
            "fatal python error",
            "modulenotfounderror",
            "no module named",
        ],
    ),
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
            // Así responde TikTok por un video que no muestra a cualquiera.
            "blocked from accessing this post",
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
    (Causa::SinSonido, &["unable to obtain file audio codec"]),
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
                "ERROR: Postprocessing: WARNING: unable to obtain file audio codec with ffprobe",
                Causa::SinSonido,
            ),
            (
                "ERROR: [TikTok] 1: Your IP address is blocked from accessing this post",
                Causa::NoDisponible,
            ),
            (
                "ERROR: [Errno 28] No space left on device",
                Causa::DiscoLleno,
            ),
            (
                "ERROR: [facebook] 1: Cannot parse data; please report this issue on  https://github.com/yt-dlp",
                Causa::ExtractorAntiguo,
            ),
            (
                "ERROR: [generic] x: Unable to download webpage: [SSL: CERTIFICATE_VERIFY_FAILED] certificate verify failed: self-signed certificate; please report this issue on  https://github.com/yt-dlp",
                Causa::Certificado,
            ),
            (
                "[PYI-6660:ERROR] Failed to load Python DLL 'C:\\x\\_internal\\python314.dll'.\nLoadLibrary: x",
                Causa::HerramientaFalla,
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
