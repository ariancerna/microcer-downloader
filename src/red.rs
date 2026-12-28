//! Descargas HTTP propias (componentes y miniaturas), con reanudación.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use sha2::{Digest, Sha256};
use ureq::http::Response;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::{Agent, Body};

use crate::errores::{Causa, ErrorApp, Resultado};
use crate::proceso::Cancelacion;
use crate::reintentos::Reintentos;
use crate::{tr, trf};

/// Tiempo máximo por conexión. Si vence a mitad de una descarga grande no se
/// pierde nada: se abre otra conexión y se continúa desde el mismo byte.
const TIEMPO_CUERPO: Duration = Duration::from_secs(45);

fn cliente(redirecciones: u32) -> Agent {
    Agent::config_builder()
        .user_agent(concat!("MicrocerDownloader/", env!("CARGO_PKG_VERSION")))
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .max_redirects(redirecciones)
        .max_redirects_will_error(redirecciones > 0)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(TIEMPO_CUERPO))
        .build()
        .into()
}

impl From<ureq::Error> for ErrorApp {
    fn from(e: ureq::Error) -> Self {
        let causa = match &e {
            ureq::Error::StatusCode(429) => Causa::DemasiadasSolicitudes,
            ureq::Error::StatusCode(500..=599) => Causa::ServidorOcupado,
            ureq::Error::StatusCode(_) => Causa::Desconocida,
            ureq::Error::NativeTls(t) if certificado_rechazado(&t.to_string()) => {
                Causa::Certificado
            }
            _ => Causa::SinConexion,
        };
        Self::nuevo(causa, e.to_string())
    }
}

/// El texto cambia con el idioma de Windows; el código que lleva al final, no.
fn certificado_rechazado(texto: &str) -> bool {
    let codigo = texto
        .rsplit_once("(os error ")
        .and_then(|(_, r)| r.trim_end_matches(')').parse::<i32>().ok());
    // Los fallos de certificados (CERT_E_*) y los que da la conexión segura por ellos.
    codigo.is_some_and(|c| {
        matches!(
            c as u32,
            0x800B_0100..=0x800B_01FF | 0x8009_0322 | 0x8009_0325 | 0x8009_0327 | 0x8009_0328
        )
    })
}

/// Repite una operación mientras el fallo sea pasajero.
fn insistir<T>(
    cancelacion: &Cancelacion,
    mut operacion: impl FnMut() -> Resultado<T>,
) -> Resultado<T> {
    let mut reintentos = Reintentos::default();
    loop {
        match operacion() {
            Err(e) if e.causa.es_pasajera() => match reintentos.siguiente() {
                Some(espera) if cancelacion.dormir(espera) => {}
                _ => return Err(e),
            },
            otro => return otro,
        }
    }
}

/// Si se llega al sitio de un enlace o, por si el caído es él, a GitHub.
///
/// Pregunta desde otro hilo: con la red a medias, la respuesta puede tardar
/// medio minuto y cancelar no debe esperarla.
pub fn hay_internet(url: &str, cancelacion: &Cancelacion) -> bool {
    let inicio = url.find("://").map_or(0, |i| i + 3);
    let fin = url[inicio..]
        .find(['/', '?', '#'])
        .map_or(url.len(), |i| i + inicio);
    let sitio = url[..fin].to_owned();
    let (avisar, aviso) = mpsc::channel();
    thread::spawn(move || {
        let _ = avisar.send(responde(&sitio) || responde("https://github.com"));
    });
    while !cancelacion.cancelada() {
        match aviso.recv_timeout(Duration::from_millis(100)) {
            Err(RecvTimeoutError::Timeout) => {}
            respuesta => return respuesta.unwrap_or(false),
        }
    }
    false
}

/// Vale cualquier respuesta, también un error del sitio.
fn responde(sitio: &str) -> bool {
    match cliente(0).head(sitio).call() {
        Ok(_) => true,
        Err(e) => ErrorApp::from(e).causa != Causa::SinConexion,
    }
}

pub fn leer_texto(url: &str, cancelacion: &Cancelacion) -> Resultado<String> {
    insistir(cancelacion, || {
        let mut respuesta = cliente(5).get(url).call()?;
        Ok(respuesta.body_mut().read_to_string()?)
    })
}

/// Descarga algo pequeño en memoria, sin insistir.
pub fn leer_bytes(url: &str, maximo: u64) -> Resultado<Vec<u8>> {
    let mut respuesta = cliente(5).get(url).call()?;
    Ok(respuesta
        .body_mut()
        .with_config()
        .limit(maximo)
        .read_to_vec()?)
}

/// Dirección a la que apunta un enlace que redirige.
pub fn destino_de(url: &str, cancelacion: &Cancelacion) -> Resultado<String> {
    insistir(cancelacion, || {
        let respuesta = cliente(0).get(url).call()?;
        respuesta
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
            .ok_or_else(|| {
                ErrorApp::nuevo(
                    Causa::Desconocida,
                    trf!("{url} no redirige", "{url} does not redirect"),
                )
            })
    })
}

/// Descarga un archivo, continúa si se corta y comprueba su SHA-256.
pub fn descargar(
    url: &str,
    destino: &Path,
    sha256: &str,
    cancelacion: &Cancelacion,
    mut al_avanzar: impl FnMut(u64),
) -> Resultado<()> {
    let mut reintentos = Reintentos::default();
    loop {
        let antes = tamano(destino);
        let Err(e) = tramo(url, destino, cancelacion, &mut al_avanzar) else {
            break;
        };
        if cancelacion.cancelada() || !e.causa.es_pasajera() {
            return Err(e);
        }
        if tamano(destino) > antes {
            reintentos.reiniciar();
        }
        match reintentos.siguiente() {
            Some(espera) if cancelacion.dormir(espera) => {}
            _ => return Err(e),
        }
    }

    let obtenido = suma(destino)?;
    if !obtenido.eq_ignore_ascii_case(sha256) {
        fs::remove_file(destino)?;
        return Err(ErrorApp::nuevo(
            Causa::DescargaDanada,
            trf!(
                "{url}\nSHA-256 esperado: {sha256}\nSHA-256 obtenido: {obtenido}",
                "{url}\nExpected SHA-256: {sha256}\nReceived SHA-256: {obtenido}"
            ),
        ));
    }
    Ok(())
}

fn tamano(ruta: &Path) -> u64 {
    fs::metadata(ruta).map_or(0, |m| m.len())
}

fn tramo(
    url: &str,
    destino: &Path,
    cancelacion: &Cancelacion,
    al_avanzar: &mut impl FnMut(u64),
) -> Resultado<()> {
    let mut hecho = tamano(destino);
    let mut peticion = cliente(5).get(url);
    if hecho > 0 {
        peticion = peticion.header("Range", format!("bytes={hecho}-"));
    }
    let mut respuesta = match peticion.call() {
        // Ya estaba completo (o sobra algo): lo decide la comprobación final.
        Err(ureq::Error::StatusCode(416)) if hecho > 0 => return Ok(()),
        otra => otra?,
    };
    let continua = respuesta.status() == 206;
    if !continua {
        hecho = 0;
    }
    let total = longitud(&respuesta).map(|l| l + hecho);
    let mut archivo = if continua {
        OpenOptions::new().append(true).open(destino)?
    } else {
        File::create(destino)?
    };
    let mut lector = respuesta.body_mut().as_reader();
    let mut bloque = vec![0; 128 * 1024];
    loop {
        if cancelacion.cancelada() {
            return Err(ErrorApp::nuevo(
                Causa::Desconocida,
                tr!("Cancelado", "Canceled"),
            ));
        }
        let n = lector.read(&mut bloque).map_err(|e| {
            // Cualquier fallo de lectura aquí es de la conexión.
            ErrorApp::nuevo(Causa::SinConexion, e.to_string())
        })?;
        if n == 0 {
            break;
        }
        archivo.write_all(&bloque[..n])?;
        hecho += n as u64;
        al_avanzar(hecho);
    }
    match total {
        Some(total) if hecho < total => Err(ErrorApp::nuevo(
            Causa::SinConexion,
            trf!(
                "Llegaron {hecho} de {total} bytes",
                "Received {hecho} of {total} bytes"
            ),
        )),
        _ => Ok(()),
    }
}

fn longitud(respuesta: &Response<Body>) -> Option<u64> {
    respuesta
        .headers()
        .get("content-length")?
        .to_str()
        .ok()?
        .parse()
        .ok()
}

fn suma(ruta: &Path) -> Resultado<String> {
    let mut archivo = File::open(ruta)?;
    let mut resumen = Sha256::new();
    let mut bloque = vec![0; 256 * 1024];
    loop {
        let n = archivo.read(&mut bloque)?;
        if n == 0 {
            break;
        }
        resumen.update(&bloque[..n]);
    }
    Ok(resumen
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use std::thread;

    #[test]
    fn distingue_un_certificado_rechazado_de_un_corte() {
        // Lo que dice Windows, en cualquier idioma: caducado, sin raíz y otro nombre.
        for codigo in [-2146762495, -2146762487, -2146762481] {
            assert!(certificado_rechazado(&format!("x. (os error {codigo})")));
        }
        assert!(!certificado_rechazado("x. (os error 10054)"));
        assert!(!certificado_rechazado("handshake"));
    }

    /// Servidor que corta la primera conexión a la mitad.
    fn servidor_que_corta(datos: Vec<u8>) -> (String, Arc<Mutex<Vec<Option<usize>>>>) {
        let escucha = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/archivo", escucha.local_addr().unwrap());
        let pedidos = Arc::new(Mutex::new(Vec::new()));
        let registro = pedidos.clone();
        thread::spawn(move || {
            for conexion in escucha.incoming() {
                let mut conexion = conexion.unwrap();
                let mut desde = None;
                for linea in BufReader::new(&conexion).lines() {
                    let linea = linea.unwrap().to_lowercase();
                    if linea.is_empty() {
                        break;
                    }
                    if let Some(r) = linea.strip_prefix("range: bytes=") {
                        desde = r.trim_end_matches('-').parse::<usize>().ok();
                    }
                }
                let primera = registro.lock().unwrap().is_empty();
                registro.lock().unwrap().push(desde);
                let resto = &datos[desde.unwrap_or(0)..];
                let estado = if desde.is_some() {
                    "206 Partial Content"
                } else {
                    "200 OK"
                };
                let _ = write!(
                    conexion,
                    "HTTP/1.1 {estado}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    resto.len()
                );
                let enviar = if primera {
                    resto.len() / 2
                } else {
                    resto.len()
                };
                let _ = conexion.write_all(&resto[..enviar]);
            }
        });
        (url, pedidos)
    }

    fn datos() -> (Vec<u8>, String) {
        let datos: Vec<u8> = (0..500_000u32).map(|i| (i % 251) as u8).collect();
        let suma = Sha256::digest(&datos)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        (datos, suma)
    }

    fn archivo_temporal(nombre: &str) -> std::path::PathBuf {
        let ruta = std::env::temp_dir().join(format!("microcer-{}-{nombre}", std::process::id()));
        let _ = fs::remove_file(&ruta);
        ruta
    }

    #[test]
    fn continua_tras_un_corte() {
        let (datos, suma) = datos();
        let (url, pedidos) = servidor_que_corta(datos.clone());
        let destino = archivo_temporal("corte");
        descargar(&url, &destino, &suma, &Cancelacion::nueva(), |_| {}).unwrap();
        assert_eq!(fs::read(&destino).unwrap(), datos);
        let pedidos = pedidos.lock().unwrap();
        assert_eq!(pedidos[0], None);
        assert!(
            pedidos[1].unwrap() > 0,
            "debe continuar, no empezar de cero"
        );
        fs::remove_file(destino).unwrap();
    }

    #[test]
    fn rechaza_un_archivo_alterado() {
        let (datos, _) = datos();
        let (url, _) = servidor_que_corta(datos);
        let destino = archivo_temporal("alterado");
        let e = descargar(
            &url,
            &destino,
            &"0".repeat(64),
            &Cancelacion::nueva(),
            |_| {},
        )
        .unwrap_err();
        assert_eq!(e.causa, Causa::DescargaDanada);
        assert!(!destino.exists());
    }
}
