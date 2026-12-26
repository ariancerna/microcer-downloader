//! Registro de errores: un archivo de texto que nunca sale del equipo.
//!
//! Está pensado para que el usuario pueda enseñarlo al pedir ayuda, así que se
//! escribe sin enlaces, títulos, rutas ni nombre de usuario.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::errores::{Causa, ErrorApp};
use crate::tr;

/// Al llegar aquí se olvida la mitad más antigua.
const MAXIMO: u64 = 256 * 1024;
const LARGO_LINEA: usize = 600;

pub struct Registro {
    ruta: PathBuf,
    turno: Mutex<()>,
}

fn cabecera() -> &'static str {
    tr!(
        "Microcer Downloader: registro de errores\r\n\
         Este archivo se queda en tu equipo. No contiene enlaces, títulos ni tu nombre de usuario.\r\n\r\n",
        "Microcer Downloader: error log\r\n\
         This file stays on your computer. It has no links, titles or your user name.\r\n\r\n"
    )
}

impl Registro {
    pub fn abrir(datos: &Path) -> Self {
        Self {
            ruta: datos.join("errores.txt"),
            turno: Mutex::new(()),
        }
    }

    pub fn ruta(&self) -> &Path {
        &self.ruta
    }

    /// Anota un error. `ocultar` son textos privados que podrían aparecer en él,
    /// como el título del video.
    pub fn anotar(&self, donde: &str, error: &ErrorApp, ocultar: &[&str]) {
        // Un enlace mal copiado no es un fallo, y su detalle es lo que se pegó.
        if error.causa != Causa::EnlaceNoValido {
            self.escribir(
                donde,
                &format!("{:?}", error.causa),
                &error.detalles,
                ocultar,
            );
        }
    }

    /// Anota un cierre inesperado de una parte de la app.
    pub fn anotar_interrupcion(&self, detalles: &str) {
        self.escribir("interno", "Interrupcion", detalles, &[]);
    }

    fn escribir(&self, donde: &str, causa: &str, detalles: &str, ocultar: &[&str]) {
        let linea = format!(
            "{} | {} | {donde} | {causa} | {}\r\n",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
            env!("CARGO_PKG_VERSION"),
            limpiar(detalles, ocultar)
        );
        // Aunque otro hilo se haya interrumpido aquí, el archivo sigue sirviendo.
        let _turno = self.turno.lock().unwrap_or_else(|e| e.into_inner());
        // Si el registro no se puede escribir, la app sigue igual.
        let _ = agregar(&self.ruta, &linea);
    }
}

fn agregar(ruta: &Path, linea: &str) -> io::Result<()> {
    if let Some(carpeta) = ruta.parent() {
        fs::create_dir_all(carpeta)?;
    }
    let tamano = fs::metadata(ruta).map_or(0, |m| m.len());
    if tamano > MAXIMO {
        let texto = String::from_utf8_lossy(&fs::read(ruta)?).into_owned();
        let mitad = (texto.len() / 2..texto.len())
            .find(|i| texto.as_bytes()[i - 1] == b'\n')
            .unwrap_or(texto.len());
        fs::write(ruta, format!("{}{}", cabecera(), &texto[mitad..]))?;
    }
    let mut archivo = OpenOptions::new().create(true).append(true).open(ruta)?;
    if tamano == 0 {
        archivo.write_all(cabecera().as_bytes())?;
    }
    archivo.write_all(linea.as_bytes())
}

/// Deja solo lo que sirve para entender el fallo.
fn limpiar(texto: &str, ocultar: &[&str]) -> String {
    let mut texto = texto.to_owned();
    for privado in ocultar.iter().filter(|p| p.chars().count() > 2) {
        texto = texto.replace(privado, "<oculto>");
    }
    let lineas: Vec<&str> = texto.lines().filter(|l| !l.trim().is_empty()).collect();
    let errores: Vec<&str> = lineas
        .iter()
        .copied()
        .filter(|l| l.trim_start().to_lowercase().starts_with("error"))
        .collect();
    // Sin una línea de error clara, lo último escrito es lo más cercano al fallo.
    let utiles = if errores.is_empty() {
        &lineas[lineas.len().saturating_sub(3)..]
    } else {
        &errores[errores.len().saturating_sub(3)..]
    };
    let usuario = std::env::var("USERNAME").unwrap_or_default();
    let limpio = utiles
        .iter()
        .map(|l| limpiar_linea(l, &usuario))
        .collect::<Vec<_>>()
        .join(" / ");
    limpio.chars().take(LARGO_LINEA).collect()
}

fn limpiar_linea(linea: &str, usuario: &str) -> String {
    // «[youtube] abc123: mensaje»: el identificador equivale al enlace.
    let id = linea
        .split_once("] ")
        .and_then(|(_, resto)| resto.split_once(": "))
        .map(|(id, _)| id)
        .filter(|id| id.len() > 2 && !id.contains(' '));
    let mut linea = linea.to_owned();
    if let Some(id) = id {
        linea = linea.replace(id, "<id>");
    }
    let linea = sin_rutas(&sin_comillas(&linea));
    let limpia = linea
        .split_whitespace()
        .map(|p| if parece_enlace(p) { "<enlace>" } else { p })
        .collect::<Vec<_>>()
        .join(" ");
    sin_usuario(&limpia, usuario)
}

/// Entre comillas suelen ir nombres de archivo, servidores y títulos.
fn sin_comillas(texto: &str) -> String {
    let letras: Vec<char> = texto.chars().collect();
    let mut salida = String::new();
    let mut i = 0;
    while i < letras.len() {
        let cierre = match letras[i] {
            '"' => '"',
            '«' => '»',
            '“' => '”',
            // En «isn't» no abre nada.
            '\'' if i == 0 || !letras[i - 1].is_alphanumeric() => '\'',
            otra => {
                salida.push(otra);
                i += 1;
                continue;
            }
        };
        let fin = (i + 1..letras.len()).find(|&j| {
            letras[j] == cierre
                && (cierre != '\'' || letras.get(j + 1).is_none_or(|c| !c.is_alphanumeric()))
        });
        salida.push_str("<oculto>");
        // Si no se cierran, puede que el texto venga cortado: se oculta el resto.
        i = fin.map_or(letras.len(), |f| f + 1);
    }
    salida
}

/// Una ruta puede llevar espacios: no se sabe dónde acaba, así que se corta ahí.
fn sin_rutas(texto: &str) -> String {
    let disco = texto
        .match_indices(":\\")
        .chain(texto.match_indices(":/"))
        .map(|(i, _)| i)
        .filter(|&i| {
            let antes = &texto.as_bytes()[..i];
            antes.last().is_some_and(u8::is_ascii_alphabetic)
                && (i < 2 || !antes[i - 2].is_ascii_alphanumeric())
        })
        .map(|i| i - 1);
    match disco.chain(texto.find("\\\\")).min() {
        Some(inicio) => format!("{}<ruta>", &texto[..inicio]),
        None => texto.to_owned(),
    }
}

fn parece_enlace(palabra: &str) -> bool {
    palabra.contains("://")
        || palabra.contains("www.")
        || palabra
            .split_once('/')
            .is_some_and(|(servidor, _)| servidor.contains('.'))
}

fn sin_usuario(texto: &str, usuario: &str) -> String {
    if usuario.chars().count() < 3 {
        return texto.to_owned();
    }
    let mut salida = texto.to_owned();
    // El nombre completo y cada una de sus partes.
    for parte in std::iter::once(usuario).chain(usuario.split_whitespace()) {
        if parte.chars().count() > 2 {
            salida = salida.replace(parte, "<usuario>");
            salida = salida.replace(&parte.to_lowercase(), "<usuario>");
        }
    }
    salida
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn no_guarda_nada_privado() {
        let casos = [
            (
                "WARNING: algo\nERROR: [youtube] aqz-KE-bpKQ: Video unavailable. aqz-KE-bpKQ",
                "ERROR: [youtube] <id>: Video unavailable. <id>",
            ),
            (
                "ERROR: Unable to download https://a.com/v?x=1 (host='rr3.a.com', it isn't up): HTTP Error 403",
                "ERROR: Unable to download <enlace> (host=<oculto>, it isn't up): HTTP Error 403",
            ),
            (
                r"No existe C:\Users\Ana María\Videos\Mi boda.mp4",
                "No existe <ruta>",
            ),
            (r"No existe \\servidor\fotos de Ana", "No existe <ruta>"),
            ("vimeo.com/123 no redirige", "<enlace> no redirige"),
            ("Falló Mi boda en la playa", "Falló <oculto>"),
            ("ERROR: abriendo 'Mi viaje a", "ERROR: abriendo <oculto>"),
            ("Hola ana maría, código 5", "Hola <usuario>, código 5"),
        ];
        for (texto, esperado) in casos {
            let texto = texto.replace("Mi boda en la playa", "<oculto>");
            let ultima = texto.lines().last().unwrap();
            assert_eq!(limpiar_linea(ultima, "Ana María"), esperado);
        }
    }

    #[test]
    fn oculta_el_titulo_y_se_queda_con_los_errores() {
        let texto = "[info] Mi boda: descargando\nERROR: falló Mi boda (429)\nfin";
        assert_eq!(
            limpiar(texto, &["Mi boda", ""]),
            "ERROR: falló <oculto> (429)"
        );
    }

    #[test]
    fn el_archivo_no_crece_sin_fin() {
        let datos = std::env::temp_dir().join(format!("microcer-registro-{}", std::process::id()));
        let registro = Registro::abrir(&datos);
        let error = ErrorApp::nuevo(Causa::SinConexion, "ñ ".repeat(290));
        for _ in 0..700 {
            registro.anotar("descarga", &error, &[]);
        }
        registro.anotar(
            "búsqueda",
            &ErrorApp::nuevo(Causa::EnlaceNoValido, "secreto"),
            &[],
        );
        registro.anotar("final", &error, &[]);
        let texto = fs::read_to_string(registro.ruta()).unwrap();
        fs::remove_dir_all(&datos).unwrap();
        assert!((texto.len() as u64) < MAXIMO + 2000);
        assert!(texto.starts_with(cabecera()) && !texto.contains("secreto"));
        assert_eq!(texto.matches("registro de errores").count(), 1);
        assert!(
            texto
                .lines()
                .last()
                .unwrap()
                .contains("| final | SinConexion |")
        );
        assert!(texto.lines().nth(3).unwrap().starts_with("20"));
    }
}
