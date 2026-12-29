//! Una descarga de principio a fin: intentos, esperas, reanudación y archivo final.

use std::fs;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_HIDDEN, MOVEFILE_WRITE_THROUGH, MoveFileExW, SetFileAttributesW,
};

use super::formatos::Pedido;
use super::info::{self, Hallado};
use super::nombres::{Modelo, Partes, recortar};
use super::progreso::{
    self, Avance, Contador, MARCA_ARCHIVO, MARCA_AVANCE, MARCA_DATOS, MARCA_ESTADO, MARCA_PROCESO,
};
use super::recorte::Recorte;
use super::subtitulos::{self, Subtitulo};
use crate::cookies::Cookies;
use crate::errores::{Causa, ErrorApp, Resultado};
use crate::herramientas::{Herramientas, Programas};
use crate::proceso::{self, Cancelacion, Fin, Linea};
use crate::reintentos::Reintentos;
use crate::{red, sistema, texto, tr, trf};

/// Carpeta oculta, junto al destino, con lo que aún no termina.
const PARCIALES: &str = ".microcer";
/// Casi ningún programa abre archivos de más de 260 letras, contando su carpeta.
const CARPETA_MAXIMA: usize = 220;
/// Espacio que se pide cuando no se sabe cuánto ocupará.
const RESERVA: u64 = 100 * 1024 * 1024;
/// Cada cuánto se mira si volvió internet.
const SONDEO: Duration = Duration::from_secs(3);
/// La barra se ve fluida con diez cambios por segundo; más solo gasta CPU.
const REFRESCO: Duration = Duration::from_millis(100);

/// Datos para empezar una descarga o continuarla otro día.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tarea {
    pub id: String,
    pub url: String,
    pub titulo: String,
    pub autor: String,
    pub duracion: Option<f64>,
    pub calidad: String,
    pub pedido: Pedido,
    pub bytes: Option<u64>,
    pub destino: PathBuf,
    #[serde(default)]
    pub miniatura: Option<String>,
    #[serde(default)]
    pub subtitulos: Option<subtitulos::Eleccion>,
    #[serde(default)]
    pub recorte: Option<Recorte>,
    /// Qué video del enlace es, si trae varios; sin él, el primero.
    #[serde(default)]
    pub parte: Option<u32>,
    #[serde(default)]
    pub modelo: Modelo,
    /// Su lugar en la lista, ya escrito: `07`.
    #[serde(default)]
    pub numero: String,
    /// Quitar la publicidad del propio autor. Solo sirve en YouTube, y no al
    /// recortar, porque los tiempos ya no serían los del video completo.
    #[serde(default)]
    pub sin_patrocinios: bool,
}

/// Lo que se averigua al empezar: da nombre al archivo y, si solo se tenía el
/// enlace, también a la descarga.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Datos {
    title: Option<String>,
    uploader: Option<String>,
    channel: Option<String>,
    artist: Option<String>,
    /// Cuándo se publicó: `20091025`.
    upload_date: Option<String>,
    duration: Option<f64>,
    thumbnail: Option<String>,
    /// Cuántos videos trae el enlace, si son varios.
    playlist_count: Option<usize>,
    /// Lo que ocupan todas sus pistas.
    filesize: Option<f64>,
    filesize_approx: Option<f64>,
}

impl Datos {
    fn bytes(&self) -> Option<u64> {
        let bytes = self.filesize.or(self.filesize_approx)?;
        (bytes > 0.0).then_some(bytes as u64)
    }
}

/// Por qué no cabe una descarga, en bytes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Falta {
    pub hacen_falta: u64,
    pub libre: u64,
    /// Lo que todavía van a ocupar las que se están descargando.
    pub reservado: u64,
}

impl From<Falta> for ErrorApp {
    fn from(f: Falta) -> Self {
        let (hacen_falta, libre) = (texto::tamano(f.hacen_falta), texto::tamano(f.libre));
        let mut detalles = trf!(
            "Hacen falta unos {hacen_falta} y quedan {libre} libres",
            "About {hacen_falta} are needed and {libre} are free"
        );
        if f.reservado > 0 {
            let reservado = texto::tamano(f.reservado);
            detalles.push_str(&trf!(
                ", pero las otras descargas ocuparán {reservado}",
                ", but the other downloads will take {reservado}"
            ));
        }
        ErrorApp::nuevo(Causa::DiscoLleno, detalles)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Evento {
    Preparando,
    Datos(Datos),
    /// Cuántos bytes ocupará lo que se va a descargar.
    Tamano(u64),
    /// Baja solo una parte; ffmpeg no informa cuánto lleva.
    Recortando,
    Avance(Avance),
    Uniendo,
    Convirtiendo,
    Esperando {
        segundos: u64,
        intento: usize,
        causa: Causa,
    },
    /// No hay conexión con nada: espera lo que haga falta.
    SinInternet,
    RenovandoYtdlp,
    /// Un componente no arranca y se está instalando otra vez.
    Reparando,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Final {
    Completa {
        archivo: PathBuf,
        bytes: u64,
        /// Se pidieron subtítulos, pero el sitio no los tiene o no los entregó.
        sin_subtitulos: bool,
        /// Se pidió quitar los patrocinios, pero no se pudo saber dónde están.
        con_patrocinios: bool,
        /// Otros videos que trae el mismo enlace y no se descargaron.
        restantes: usize,
    },
    Cancelada,
}

/// Lo que la descarga necesita del resto de la app.
pub trait Entorno {
    fn programas(&self) -> Option<Programas>;
    /// Busca otra versión de yt-dlp porque `usado` no entiende el sitio. `true`
    /// si vale la pena probar otra vez.
    fn renovar(&self, usado: &Path, cancelacion: &Cancelacion) -> Resultado<bool>;
    /// Vuelve a poner lo que falte o esté dañado. `desde` es cuándo empezó el
    /// intento que falló. `true` si vale la pena probar otra vez.
    fn reparar(&self, _desde: Instant, _cancelacion: &Cancelacion) -> Resultado<bool> {
        Ok(false)
    }
    /// Distingue un corte de internet de un sitio que no responde.
    fn hay_internet(&self, url: &str, cancelacion: &Cancelacion) -> bool {
        red::hay_internet(url, cancelacion)
    }
    /// Las que se están descargando a la vez: también van a ocupar espacio.
    fn en_curso(&self) -> Vec<Tarea> {
        Vec::new()
    }
    fn cookies(&self) -> Cookies {
        Cookies::Ninguna
    }
    /// Velocidad máxima en KB/s; 0 es sin límite.
    fn limite(&self) -> u32 {
        0
    }
}

impl Entorno for Herramientas {
    fn programas(&self) -> Option<Programas> {
        self.programas()
    }

    fn renovar(&self, usado: &Path, cancelacion: &Cancelacion) -> Resultado<bool> {
        self.renovar(usado, cancelacion)
    }

    fn reparar(&self, desde: Instant, cancelacion: &Cancelacion) -> Resultado<bool> {
        self.reparar(desde, cancelacion)
    }
}

impl Tarea {
    /// Los enlaces sueltos se agregan sin consultarlos: el título llega después.
    pub fn sin_titulo(&self) -> bool {
        self.titulo == self.url
    }

    fn nombre(&self, datos: &Datos, maximo: usize) -> String {
        let conocidos = [&datos.artist, &datos.uploader, &datos.channel];
        let autor = conocidos.into_iter().flatten().find(|a| !a.is_empty());
        let partes = Partes {
            titulo: &self.titulo,
            autor: autor.unwrap_or(&self.autor),
            fecha: datos.upload_date.as_deref().unwrap_or_default(),
            numero: &self.numero,
        };
        nombre_archivo(&self.modelo.componer(&partes, maximo), maximo)
    }

    pub fn completar(&mut self, datos: Datos) {
        if let Some(titulo) = datos.title.filter(|t| !t.trim().is_empty()) {
            self.titulo = titulo;
        }
        self.autor = datos.uploader.or(datos.channel).unwrap_or_default();
        self.duracion = datos.duration;
        self.miniatura = datos.thumbnail;
    }

    fn carpeta(&self) -> PathBuf {
        self.destino.join(PARCIALES).join(&self.id)
    }

    /// Dice cuánto falta si se sabe que no cabe, contando con las otras.
    pub fn falta_espacio(&self, otras: &[Self]) -> Option<Falta> {
        let libre = sistema::espacio_libre(&self.destino)?;
        // Al unir o convertir hay un momento con dos copias.
        let hacen_falta = self
            .bytes
            .map_or(RESERVA, |total| total + self.por_bajar(total));
        let otras = otras
            .iter()
            .filter(|t| t.id != self.id && self.comparte_disco(t));
        let reservado = otras.filter_map(|t| Some(t.por_bajar(t.bytes?))).sum();
        (libre < hacen_falta + reservado).then_some(Falta {
            hacen_falta,
            libre,
            reservado,
        })
    }

    fn por_bajar(&self, total: u64) -> u64 {
        total.saturating_sub(ocupado(&self.carpeta()))
    }

    fn comparte_disco(&self, otra: &Self) -> bool {
        let disco = |t: &Self| {
            let unidad = t.destino.components().next();
            unidad.map(|c| c.as_os_str().to_ascii_uppercase())
        };
        disco(self) == disco(otra)
    }

    /// Otra no cupo en el disco. Si no se sabe lo que ocupa esta, se calcula por
    /// su duración: las de una misma lista suelen parecerse.
    pub fn tampoco_cabe(&self, fallida: &Self, otras: &[Self]) -> bool {
        if !self.comparte_disco(fallida) {
            return false;
        }
        let parecido = || {
            let (bytes, segundos) = (fallida.bytes?, fallida.duracion.filter(|s| *s > 0.0)?);
            Some((bytes as f64 / segundos * self.duracion?) as u64)
        };
        let esta = Self {
            bytes: self.bytes.or_else(parecido),
            ..self.clone()
        };
        esta.bytes.is_none() || esta.falta_espacio(otras).is_some()
    }

    /// Borra lo descargado a medias.
    pub fn descartar(&self) -> io::Result<()> {
        match fs::remove_dir_all(self.carpeta()) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        // Solo se borra si no quedan otras descargas pendientes.
        let _ = fs::remove_dir(self.destino.join(PARCIALES));
        Ok(())
    }
}

/// Si el sitio cambió, se prueba con la última versión estable y con la diaria.
pub const RENOVACIONES: u32 = 2;

/// Descarga hasta terminar, cancelar o toparse con un error sin arreglo.
///
/// `json` es la consulta previa del video y ahorra repetirla al empezar.
pub fn ejecutar(
    tarea: &Tarea,
    json: Option<&str>,
    entorno: &dyn Entorno,
    cancelacion: &Cancelacion,
    mut al_cambiar: impl FnMut(Evento),
) -> Resultado<Final> {
    let carpeta = tarea.carpeta();
    preparar_carpeta(tarea, &carpeta)?;
    if let Some(falta) = tarea.falta_espacio(&entorno.en_curso()) {
        return Err(falta.into());
    }
    let consulta = carpeta.join("consulta.json");
    match json {
        Some(json) => fs::write(&consulta, json)?,
        // Los enlaces guardados caducan: al reanudar se piden otros.
        None => olvidar(&consulta)?,
    }

    let mut intento = Intento {
        tarea,
        carpeta: &carpeta,
        consulta: &consulta,
        entorno,
        cancelacion,
        contador: Contador::nuevo(tarea.bytes, tarea.pedido.partes()),
        sin_subtitulos: false,
        con_patrocinios: false,
        datos: None,
    };
    let mut reintentos = Reintentos::default();
    let mut renovado = 0;
    let mut reparado = false;
    loop {
        al_cambiar(Evento::Preparando);
        let antes = ocupado(&carpeta);
        let inicio = Instant::now();
        let usado = entorno.programas().map(|p| p.ytdlp);
        let error = match info::con_certificados(|| intento.correr(&mut al_cambiar)) {
            Ok(Some(archivo)) => {
                let bytes = fs::metadata(&archivo)?.len();
                let mut tarea = tarea.clone();
                let mut restantes = 0;
                let datos = intento.datos.take().unwrap_or_default();
                if tarea.sin_titulo() {
                    restantes = datos.playlist_count.unwrap_or(1).saturating_sub(1);
                    tarea.completar(datos.clone());
                }
                let archivo = entregar(&archivo, &carpeta, &tarea, &datos)?;
                let _ = tarea.descartar();
                return Ok(Final::Completa {
                    archivo,
                    bytes,
                    sin_subtitulos: intento.sin_subtitulos,
                    con_patrocinios: intento.con_patrocinios,
                    restantes,
                });
            }
            // La consulta puede llevar datos de la sesión: no se deja en el disco.
            Ok(None) => {
                olvidar(&consulta)?;
                return Ok(Final::Cancelada);
            }
            Err(e) => e,
        };
        olvidar(&consulta)?;

        if error.causa == Causa::ExtractorAntiguo
            && renovado < RENOVACIONES
            && let Some(usado) = usado
        {
            renovado += 1;
            al_cambiar(Evento::RenovandoYtdlp);
            match entorno.renovar(&usado, cancelacion) {
                Ok(true) => continue,
                _ if cancelacion.cancelada() => return Ok(Final::Cancelada),
                _ => return Err(error),
            }
        }
        if error.causa == Causa::HerramientaFalla && !reparado {
            reparado = true;
            al_cambiar(Evento::Reparando);
            match entorno.reparar(inicio, cancelacion) {
                Ok(true) => continue,
                _ if cancelacion.cancelada() => return Ok(Final::Cancelada),
                _ => return Err(error),
            }
        }
        if !error.causa.es_pasajera() {
            return Err(error);
        }
        if error.causa == Causa::SinConexion && !entorno.hay_internet(&tarea.url, cancelacion) {
            al_cambiar(Evento::SinInternet);
            loop {
                if !cancelacion.dormir(SONDEO) {
                    return Ok(Final::Cancelada);
                }
                if entorno.hay_internet(&tarea.url, cancelacion) {
                    break;
                }
            }
            reintentos.reiniciar();
            continue;
        }
        if ocupado(&carpeta) > antes {
            reintentos.reiniciar();
        }
        let Some(espera) = reintentos.siguiente() else {
            return Err(error);
        };
        for segundos in (1..=espera.as_secs()).rev() {
            al_cambiar(Evento::Esperando {
                segundos,
                intento: reintentos.numero(),
                causa: error.causa,
            });
            if !cancelacion.dormir(Duration::from_secs(1)) {
                return Ok(Final::Cancelada);
            }
        }
    }
}

struct Intento<'a> {
    tarea: &'a Tarea,
    carpeta: &'a Path,
    consulta: &'a Path,
    entorno: &'a dyn Entorno,
    cancelacion: &'a Cancelacion,
    contador: Contador,
    sin_subtitulos: bool,
    con_patrocinios: bool,
    datos: Option<Datos>,
}

impl Intento<'_> {
    /// Un intento con yt-dlp. `None` si se canceló.
    fn correr(&mut self, al_cambiar: &mut impl FnMut(Evento)) -> Resultado<Option<PathBuf>> {
        let programas = self.entorno.programas().ok_or_else(|| {
            ErrorApp::nuevo(
                Causa::HerramientaFalla,
                tr!("Falta un componente", "A component is missing"),
            )
        })?;
        let subtitulo = self.elegir_subtitulo(&programas)?;
        if self.cancelacion.cancelada() {
            return Ok(None);
        }
        let cookies = self.entorno.cookies().preparar()?;
        let mut comando = info::comando(&programas, &cookies);
        comando
            .args(self.tarea.pedido.argumentos())
            .args(progreso::argumentos())
            .args(["--retries", "2", "--fragment-retries", "3"])
            // Sin esto, un corte dejaría huecos en el video en vez de dar error.
            .arg("--abort-on-unavailable-fragments")
            .arg("--continue")
            // Un directo no termina nunca: se grabaría hasta llenar el disco.
            .args(["--match-filters", "!is_live"])
            .args([
                "--print",
                &format!("pre_process:{MARCA_ESTADO}%(live_status)s"),
            ])
            .args(["--output", "archivo.%(ext)s", "--paths"])
            .arg(sin_limite(self.carpeta))
            .arg("--print")
            .arg(format!(
                "before_dl:{MARCA_DATOS}%(.{{title,uploader,channel,artist,upload_date,duration,thumbnail,playlist_count,filesize,filesize_approx}})j"
            ));
        match self.entorno.limite() {
            0 => comando.args(["--concurrent-fragments", "4"]),
            // Con varios fragmentos a la vez, el límite se aplicaría a cada uno.
            kb => comando.args(["--limit-rate", &format!("{kb}K")]),
        };
        if let (Some(eleccion), Some(s)) = (&self.tarea.subtitulos, &subtitulo) {
            comando.args(eleccion.argumentos(s, &self.tarea.pedido));
        }
        let limpiar = self.tarea.sin_patrocinios && !self.con_patrocinios;
        if limpiar {
            comando.args(["--sponsorblock-remove", "sponsor"]);
        }
        if let Some(recorte) = &self.tarea.recorte {
            comando.args(recorte.argumentos());
            al_cambiar(Evento::Recortando);
        }
        if self.consulta.is_file() {
            comando
                .arg("--load-info-json")
                .arg(sin_limite(self.consulta));
        } else {
            if let Some(parte) = self.tarea.parte {
                comando.args(["--playlist-items", &parte.to_string()]);
            }
            comando.arg("--").arg(&self.tarea.url);
        }

        let mut archivo = None;
        let mut ultimo: Option<Instant> = None;
        let mut errores = String::new();
        let mut en_vivo = false;
        let mut falta = None;
        let contador = &mut self.contador;
        let recibidos = &mut self.datos;
        let sin_titulo = self.tarea.sin_titulo();
        let fin = proceso::ejecutar(&mut comando, self.cancelacion, None, |linea| {
            // yt-dlp reparte sus avisos entre las dos salidas.
            let (Linea::Salida(l) | Linea::Error(l)) = &linea;
            if let Some(datos) = l.strip_prefix(MARCA_AVANCE) {
                if let Some(avance) = contador.anotar(datos)
                    && ultimo.is_none_or(|u| u.elapsed() >= REFRESCO)
                {
                    ultimo = Some(Instant::now());
                    al_cambiar(Evento::Avance(avance));
                }
            } else if let Some(paso) = l.strip_prefix(MARCA_PROCESO) {
                match paso {
                    "Merger" => al_cambiar(Evento::Uniendo),
                    "ExtractAudio" | "VideoRemuxer" | "ModifyChapters" | "Metadata" => {
                        al_cambiar(Evento::Convirtiendo)
                    }
                    _ => {}
                }
            } else if let Some(datos) = l.strip_prefix(MARCA_DATOS) {
                if let Ok(datos) = serde_json::from_str::<Datos>(datos) {
                    *recibidos = Some(datos.clone());
                    // De los videos de una lista no se sabe hasta ahora. Al recortar,
                    // el tamaño es el del video entero.
                    if let Some(bytes) = datos.bytes().filter(|_| self.tarea.recorte.is_none()) {
                        al_cambiar(Evento::Tamano(bytes));
                        let tarea = Tarea {
                            bytes: Some(bytes),
                            ..self.tarea.clone()
                        };
                        falta = tarea.falta_espacio(&self.entorno.en_curso());
                        if falta.is_some() {
                            self.cancelacion.cerrar_programa();
                        }
                    }
                    if sin_titulo {
                        al_cambiar(Evento::Datos(datos));
                    }
                }
            } else if let Some(estado) = l.strip_prefix(MARCA_ESTADO) {
                en_vivo = estado == "is_live";
            } else if let Some(ruta) = l.strip_prefix(MARCA_ARCHIVO) {
                archivo = serde_json::from_str::<PathBuf>(ruta).ok();
            } else if let Linea::Error(l) = linea {
                errores.push_str(&l);
                errores.push('\n');
            }
        })
        .map_err(|e| ErrorApp::nuevo(Causa::HerramientaFalla, e.to_string()))?;

        if let Some(falta) = falta
            && !matches!(fin, Fin::Cancelado)
        {
            return Err(falta.into());
        }
        match (fin, archivo) {
            (Fin::Cancelado, _) => Ok(None),
            (Fin::Terminado(estado), Some(archivo)) if estado.success() && archivo.is_file() => {
                if let Some(recorte) = &self.tarea.recorte
                    && !recorte.completo(&archivo, &programas)
                {
                    // Si se quedara, yt-dlp lo daría por bueno en el próximo intento.
                    fs::remove_file(&archivo)?;
                    return Err(ErrorApp::nuevo(
                        Causa::SinConexion,
                        tr!(
                            "El fragmento llegó incompleto",
                            "The clip arrived incomplete"
                        ),
                    ));
                }
                Ok(Some(archivo))
            }
            (Fin::Terminado(estado), None) if estado.success() && en_vivo => {
                Err(ErrorApp::nuevo(Causa::EnVivo, &self.tarea.url))
            }
            (fin, _) => {
                let mut error = match fin {
                    Fin::Terminado(estado) => info::fallo(estado, &errores),
                    _ => ErrorApp::de_ytdlp(&errores),
                };
                // Al recortar es ffmpeg quien lee de la red, y no explica sus fallos.
                if self.tarea.recorte.is_some()
                    && error.causa == Causa::Desconocida
                    && errores.contains("ffmpeg exited")
                {
                    error.causa = Causa::SinConexion;
                }
                // SponsorBlock no es del sitio: que falle no debe impedir la descarga.
                if limpiar && errores.contains("SponsorBlock API") {
                    self.con_patrocinios = true;
                    let r = self.correr(al_cambiar);
                    // Si lo que falta es internet, al volver se le pregunta otra vez.
                    self.con_patrocinios = r.is_ok();
                    return r;
                }
                // Más vale el video sin subtítulos que quedarse sin nada.
                if subtitulo.is_some()
                    && error.causa != Causa::SinConexion
                    && errores.contains("video subtitles")
                {
                    self.sin_subtitulos = true;
                    return self.correr(al_cambiar);
                }
                Err(error)
            }
        }
    }

    /// Busca los subtítulos pedidos entre los que tiene el video.
    fn elegir_subtitulo(&mut self, programas: &Programas) -> Resultado<Option<Subtitulo>> {
        let Some(eleccion) = &self.tarea.subtitulos else {
            return Ok(None);
        };
        if self.sin_subtitulos {
            return Ok(None);
        }
        if !self.consulta.is_file()
            && let Some(Hallado::Video(video)) = info::consultar(
                &self.tarea.url,
                programas,
                &self.entorno.cookies(),
                self.cancelacion,
            )?
        {
            fs::write(self.consulta, video.json)?;
        }
        let json = fs::read_to_string(self.consulta).unwrap_or_default();
        let elegido = subtitulos::buscar(&subtitulos::leer(&json), &eleccion.idioma).cloned();
        self.sin_subtitulos = elegido.is_none();
        Ok(elegido)
    }
}

fn preparar_carpeta(tarea: &Tarea, carpeta: &Path) -> Resultado<()> {
    let largo = tarea.destino.as_os_str().encode_wide().count();
    if largo > CARPETA_MAXIMA {
        return Err(ErrorApp::nuevo(
            Causa::RutaLarga,
            format!("{largo}: {}", tarea.destino.display()),
        ));
    }
    if !tarea.destino.is_dir() {
        return Err(ErrorApp::nuevo(
            Causa::CarpetaNoExiste,
            tarea.destino.display().to_string(),
        ));
    }
    fs::create_dir_all(carpeta)?;
    let oculta = ancha(&tarea.destino.join(PARCIALES));
    // SAFETY: `oculta` es una cadena UTF-16 terminada en cero.
    unsafe { SetFileAttributesW(oculta.as_ptr(), FILE_ATTRIBUTE_HIDDEN) };
    Ok(())
}

fn olvidar(ruta: &Path) -> io::Result<()> {
    match fs::remove_file(ruta) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Bytes de video y audio que hay en la carpeta de la descarga.
fn ocupado(carpeta: &Path) -> u64 {
    fs::read_dir(carpeta).map_or(0, |entradas| {
        entradas
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("archivo."))
            .filter_map(|e| e.metadata().ok())
            .map(|m| m.len())
            .sum()
    })
}

/// Lleva el archivo final a su carpeta y, si los hay, sus subtítulos al lado.
fn entregar(origen: &Path, carpeta: &Path, tarea: &Tarea, datos: &Datos) -> Resultado<PathBuf> {
    // La extensión real puede cambiar: lo que no cabe en WebM llega en MKV.
    let extension = origen
        .extension()
        .map_or(tarea.pedido.extension().into(), |e| e.to_string_lossy());
    let libre = 245usize.saturating_sub(tarea.destino.as_os_str().encode_wide().count());
    let nombre = tarea.nombre(datos, libre.clamp(20, 150));
    let archivo = colocar(origen, &tarea.destino, &nombre, &extension)?;

    if tarea.subtitulos.as_ref().is_some_and(|s| s.aparte) {
        // Con el mismo nombre que el video, los reproductores los cargan solos.
        let nombre = archivo.file_stem().unwrap_or_default().to_string_lossy();
        for entrada in fs::read_dir(carpeta)?.flatten() {
            let ruta = entrada.path();
            if let Some(idioma) = entrada
                .file_name()
                .to_string_lossy()
                .strip_prefix("archivo.")
                .and_then(|n| n.strip_suffix(".srt"))
            {
                let idioma = idioma.trim_end_matches("-orig");
                colocar(&ruta, &tarea.destino, &nombre, &format!("{idioma}.srt"))?;
            }
        }
    }
    Ok(archivo)
}

/// Mueve un archivo sin pisar ninguno existente.
fn colocar(origen: &Path, destino: &Path, nombre: &str, extension: &str) -> Resultado<PathBuf> {
    const YA_EXISTE: [i32; 2] = [80, 183];
    let origen_ancho = ancha(origen);
    for n in 1.. {
        let nombre = if n == 1 {
            format!("{nombre}.{extension}")
        } else {
            format!("{nombre} ({n}).{extension}")
        };
        let destino = destino.join(nombre);
        let destino_ancho = ancha(&destino);
        // SAFETY: ambas rutas son cadenas UTF-16 terminadas en cero. Sin la
        // opción de reemplazar, Windows falla si el archivo ya existe.
        let ok = unsafe {
            MoveFileExW(
                origen_ancho.as_ptr(),
                destino_ancho.as_ptr(),
                MOVEFILE_WRITE_THROUGH,
            )
        };
        if ok != 0 {
            return Ok(destino);
        }
        let e = io::Error::last_os_error();
        if !e.raw_os_error().is_some_and(|c| YA_EXISTE.contains(&c)) {
            return Err(e.into());
        }
    }
    unreachable!("siempre hay un número libre")
}

/// La misma ruta, escrita de la forma en que Windows no la limita a 260 letras.
/// Lo que está a medias vive en una carpeta más honda que el archivo final.
fn sin_limite(ruta: &Path) -> PathBuf {
    let larga = ruta.as_os_str().encode_wide().count() > 150;
    let texto = ruta.to_string_lossy().replace('/', "\\");
    if !larga || texto.starts_with(r"\\?\") {
        ruta.to_owned()
    } else if let Some(red) = texto.strip_prefix(r"\\") {
        PathBuf::from(format!(r"\\?\UNC\{red}"))
    } else {
        PathBuf::from(format!(r"\\?\{texto}"))
    }
}

fn ancha(ruta: &Path) -> Vec<u16> {
    sin_limite(ruta)
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect()
}

/// Convierte un título en un nombre de archivo válido en Windows.
pub fn nombre_archivo(titulo: &str, maximo: usize) -> String {
    let limpio: String = titulo
        .chars()
        .map(|c| match c {
            '<' | '>' | '"' | '/' | '\\' | '|' | '?' | '*' | ':' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let junto = limpio.split_whitespace().collect::<Vec<_>>().join(" ");
    let nombre = recortar(&junto, maximo).trim_matches([' ', '.']);
    let base = nombre.split('.').next().unwrap_or("").to_uppercase();
    let reservado = matches!(base.trim(), "CON" | "PRN" | "AUX" | "NUL")
        || (base.len() == 4
            && (base.starts_with("COM") || base.starts_with("LPT"))
            && base.ends_with(|c: char| c.is_ascii_digit()));
    if nombre.is_empty() {
        "video".into()
    } else if reservado {
        format!("_{nombre}")
    } else {
        nombre.into()
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn crea_nombres_validos() {
        assert_eq!(nombre_archivo("¿Qué: es / esto?", 150), "¿Qué es esto");
        assert_eq!(nombre_archivo("...", 150), "video");
        assert_eq!(nombre_archivo("..\\..\\Windows", 150), "Windows");
        assert_eq!(nombre_archivo("con", 150), "_con");
        assert_eq!(nombre_archivo("COM1.algo", 150), "_COM1.algo");
        assert_eq!(nombre_archivo("canción 🎵", 150), "canción 🎵");
        assert_eq!(nombre_archivo(&"a".repeat(400), 100).len(), 100);
    }
}
