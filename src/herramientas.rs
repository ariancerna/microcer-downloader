//! Instala y actualiza yt-dlp, ffmpeg y Deno en la carpeta de datos de la app.
//!
//! Cada versión vive en su propia carpeta: una actualización nunca toca los
//! archivos que una descarga en curso está usando.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::almacen;
use crate::errores::{Causa, ErrorApp, Resultado};
use crate::proceso::{self, Cancelacion, Fin, Linea};
use crate::red;
use crate::trf;

const YTDLP: &str = "https://github.com/yt-dlp/yt-dlp/releases";
/// La versión de cada día, de los mismos autores: arregla antes los sitios que
/// cambian, a cambio de estar menos probada.
const YTDLP_DIARIA: &str = "https://github.com/yt-dlp/yt-dlp-nightly-builds/releases";
/// Tamaño orientativo, solo para la barra de progreso.
const YTDLP_BYTES: u64 = 23_000_000;
const DIA: i64 = 24 * 60 * 60;

/// Componente con versión fija: se actualiza junto con la app.
struct Fijo {
    carpeta: &'static str,
    url: &'static str,
    sha256: &'static str,
    bytes: u64,
    archivos: &'static [&'static str],
}

const FFMPEG: Fijo = Fijo {
    carpeta: "ffmpeg-9.1",
    url: "https://github.com/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-essentials_build.7z",
    sha256: "835b9a733445ba7a56a37a26cf7bde84e2f3ce7da2a8ec984276bb2abb1b922c",
    bytes: 35_700_000,
    archivos: &["ffmpeg.exe", "ffprobe.exe"],
};

const DENO: Fijo = Fijo {
    carpeta: "deno-2.9.10",
    url: "https://github.com/denoland/deno/releases/download/v2.9.10/deno-x86_64-pc-windows-msvc.zip",
    sha256: "a450f28de01bcad49005eb4a1963883e871c19a0a1f642292882e5d079f3482d",
    bytes: 44_500_000,
    archivos: &["deno.exe"],
};

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Registro {
    ytdlp: Option<String>,
    ytdlp_anterior: Option<String>,
    ultima_busqueda: i64,
}

pub struct Herramientas {
    base: PathBuf,
    registro: Mutex<Registro>,
    /// Evita dos instalaciones o actualizaciones a la vez.
    instalando: Mutex<()>,
    /// Cuándo se reparó algo por última vez.
    reparado: Mutex<Option<Instant>>,
}

/// Rutas listas para usar en una descarga.
#[derive(Debug, Clone)]
pub struct Programas {
    pub ytdlp: PathBuf,
    pub ffmpeg: PathBuf,
    pub deno: PathBuf,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Actualizacion {
    AlDia(String),
    Instalada(String),
}

impl Herramientas {
    pub fn abrir(base: PathBuf) -> Self {
        let registro = almacen::leer(&base.join("versiones.json"));
        let nuevas = Self {
            base,
            registro: Mutex::new(registro),
            instalando: Mutex::new(()),
            reparado: Mutex::new(None),
        };
        nuevas.limpiar();
        nuevas
    }

    /// `None` si falta algún componente.
    pub fn programas(&self) -> Option<Programas> {
        let programas = Programas {
            ytdlp: self.exe_ytdlp()?,
            ffmpeg: self.base.join(FFMPEG.carpeta),
            deno: self.base.join(DENO.carpeta).join("deno.exe"),
        };
        (self.completo(&FFMPEG) && self.completo(&DENO)).then_some(programas)
    }

    pub fn version_ytdlp(&self) -> Option<String> {
        self.registro().ytdlp.clone()
    }

    /// Descarga a la vez todo lo que falte. Informa de bytes hechos y totales.
    pub fn preparar(
        &self,
        cancelacion: &Cancelacion,
        al_avanzar: impl Fn(u64, u64) + Sync,
    ) -> Resultado<()> {
        let _turno = self.instalando.lock().unwrap();
        fs::create_dir_all(&self.base)?;

        let fijos: Vec<&Fijo> = [&FFMPEG, &DENO]
            .into_iter()
            .filter(|f| !self.completo(f))
            .collect();
        let falta_ytdlp = self.exe_ytdlp().is_none();
        let total =
            fijos.iter().map(|f| f.bytes).sum::<u64>() + if falta_ytdlp { YTDLP_BYTES } else { 0 };

        let hechos = [const { AtomicU64::new(0) }; 3];
        let anotar = |i: usize, bytes: u64| {
            hechos[i].store(bytes, Ordering::Relaxed);
            let suma: u64 = hechos.iter().map(|h| h.load(Ordering::Relaxed)).sum();
            al_avanzar(suma.min(total), total);
        };
        let anotar = &anotar;

        thread::scope(|s| {
            let mut tareas: Vec<_> = fijos
                .iter()
                .enumerate()
                .map(|(i, f)| s.spawn(move || self.instalar_fijo(f, cancelacion, |b| anotar(i, b))))
                .collect();
            if falta_ytdlp {
                tareas.push(s.spawn(move || {
                    let version = ultima_ytdlp(YTDLP, cancelacion)?;
                    self.instalar_ytdlp(&version, cancelacion, |b| anotar(2, b))
                }));
            }
            tareas
                .into_iter()
                .map(|t| t.join().expect("instalación interrumpida"))
                .collect::<Resultado<Vec<()>>>()
        })?;
        Ok(())
    }

    /// ¿Pasó ya un día desde la última búsqueda de actualizaciones?
    pub fn toca_actualizar(&self) -> bool {
        let pasado = chrono::Utc::now().timestamp() - self.registro().ultima_busqueda;
        !(0..DIA).contains(&pasado)
    }

    /// Pone la última versión estable, salvo que ya se use una diaria posterior.
    pub fn actualizar_ytdlp(&self, cancelacion: &Cancelacion) -> Resultado<Actualizacion> {
        let _turno = self.instalando.lock().unwrap();
        let estable = ultima_ytdlp(YTDLP, cancelacion)?;
        let version = self
            .version_ytdlp()
            .filter(|actual| es_posterior(actual, &estable))
            .unwrap_or(estable);
        let igual = self.version_ytdlp().as_deref() == Some(version.as_str());
        // La que ya está puede haber perdido algún archivo, por ejemplo por el antivirus.
        let sana = igual && self.exe_ytdlp().is_some_and(|exe| comprobar(&exe).is_ok());
        if !sana {
            self.instalar_ytdlp(&version, cancelacion, |_| {})?;
        }
        self.cambiar_registro(|r| r.ultima_busqueda = chrono::Utc::now().timestamp())?;
        Ok(if sana {
            Actualizacion::AlDia(version)
        } else {
            Actualizacion::Instalada(version)
        })
    }

    /// Busca un yt-dlp que entienda un sitio que cambió: primero la última
    /// estable y, si ya es esa la que falla, la diaria. `true` si hay otro que
    /// probar en vez de `usado`.
    pub fn renovar(&self, usado: &Path, cancelacion: &Cancelacion) -> Resultado<bool> {
        let _turno = self.instalando.lock().unwrap();
        // Otra descarga simultánea pudo cambiarlo ya.
        if self.exe_ytdlp().is_none_or(|exe| exe != usado) {
            return Ok(true);
        }
        let actual = self.version_ytdlp().unwrap_or_default();
        for origen in [YTDLP, YTDLP_DIARIA] {
            let version = ultima_ytdlp(origen, cancelacion)?;
            if es_posterior(&version, &actual) {
                self.instalar_ytdlp(&version, cancelacion, |_| {})?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Instala otra vez lo que no arranca. No hace nada si otra descarga ya lo
    /// reparó después de `desde`.
    pub fn reparar(&self, desde: Instant, cancelacion: &Cancelacion) -> Resultado<bool> {
        if self.programas().is_none() {
            self.preparar(cancelacion, |_, _| {})?;
            return Ok(true);
        }
        let _turno = self.instalando.lock().unwrap();
        if self.reparado.lock().unwrap().is_some_and(|r| r > desde) {
            return Ok(true);
        }
        let version = match self.version_ytdlp() {
            Some(version) => version,
            None => ultima_ytdlp(YTDLP, cancelacion)?,
        };
        self.instalar_ytdlp(&version, cancelacion, |_| {})?;
        *self.reparado.lock().unwrap() = Some(Instant::now());
        Ok(true)
    }

    fn registro(&self) -> MutexGuard<'_, Registro> {
        self.registro.lock().unwrap()
    }

    fn cambiar_registro(&self, cambio: impl FnOnce(&mut Registro)) -> Resultado<()> {
        let mut registro = self.registro();
        cambio(&mut registro);
        Ok(almacen::guardar(
            &self.base.join("versiones.json"),
            &*registro,
        )?)
    }

    fn completo(&self, fijo: &Fijo) -> bool {
        let carpeta = self.base.join(fijo.carpeta);
        fijo.archivos.iter().all(|a| carpeta.join(a).is_file())
    }

    /// La versión activa o, si desapareció (por ejemplo, por el antivirus), la anterior.
    fn exe_ytdlp(&self) -> Option<PathBuf> {
        let registro = self.registro();
        [&registro.ytdlp, &registro.ytdlp_anterior]
            .into_iter()
            .flatten()
            .map(|v| self.carpeta_ytdlp(v).join("yt-dlp.exe"))
            .find(|exe| exe.is_file())
    }

    fn carpeta_ytdlp(&self, version: &str) -> PathBuf {
        self.base.join(format!("yt-dlp-{version}"))
    }

    fn instalar_fijo(
        &self,
        fijo: &Fijo,
        cancelacion: &Cancelacion,
        al_avanzar: impl FnMut(u64),
    ) -> Resultado<()> {
        let paquete = self.base.join(format!("{}.descarga", fijo.carpeta));
        red::descargar(fijo.url, &paquete, fijo.sha256, cancelacion, al_avanzar)?;
        self.colocar(&paquete, &self.base.join(fijo.carpeta), |carpeta| {
            if fijo.url.ends_with(".7z") {
                extraer_7z(&paquete, carpeta, fijo.archivos)
            } else {
                extraer_zip(&paquete, carpeta)
            }
        })
    }

    fn instalar_ytdlp(
        &self,
        version: &str,
        cancelacion: &Cancelacion,
        al_avanzar: impl FnMut(u64),
    ) -> Resultado<()> {
        const ARCHIVO: &str = "yt-dlp_win.zip";
        let origen = if es_diaria(version) {
            YTDLP_DIARIA
        } else {
            YTDLP
        };
        let base = format!("{origen}/download/{version}");
        let sumas = red::leer_texto(&format!("{base}/SHA2-256SUMS"), cancelacion)?;
        let sha256 = suma_de(&sumas, ARCHIVO).ok_or_else(|| {
            ErrorApp::nuevo(
                Causa::DescargaDanada,
                trf!(
                    "La versión {version} no publica la suma de {ARCHIVO}",
                    "Version {version} does not publish the checksum of {ARCHIVO}"
                ),
            )
        })?;
        let paquete = self.base.join(format!("yt-dlp-{version}.descarga"));
        red::descargar(
            &format!("{base}/{ARCHIVO}"),
            &paquete,
            sha256,
            cancelacion,
            al_avanzar,
        )?;
        let carpeta = self.carpeta_ytdlp(version);
        self.colocar(&paquete, &carpeta, |temporal| {
            extraer_zip(&paquete, temporal)?;
            // No se activa una versión que no arranca.
            comprobar(&temporal.join("yt-dlp.exe"))
        })?;
        self.cambiar_registro(|r| {
            let anterior = r.ytdlp.replace(version.to_owned());
            if anterior.as_deref() != Some(version) {
                r.ytdlp_anterior = anterior;
            }
        })
    }

    /// Extrae en una carpeta temporal y la pone en su sitio de un solo paso.
    fn colocar(
        &self,
        paquete: &Path,
        destino: &Path,
        extraer: impl FnOnce(&Path) -> Resultado<()>,
    ) -> Resultado<()> {
        let temporal = destino.with_added_extension("nueva");
        borrar_carpeta(&temporal)?;
        fs::create_dir_all(&temporal)?;
        extraer(&temporal)?;
        // Si alguien la está usando, se queda entera en vez de borrarse a medias.
        let vieja = destino.with_added_extension("vieja");
        borrar_carpeta(&vieja)?;
        match renombrar(destino, &vieja) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        if let Err(e) = renombrar(&temporal, destino) {
            let _ = fs::rename(&vieja, destino);
            return Err(e.into());
        }
        // Lo que no se pueda borrar ahora se borra al abrir la app.
        let _ = borrar_carpeta(&vieja);
        fs::remove_file(paquete)?;
        Ok(())
    }

    /// Borra versiones que ya nadie usa. Si algo falla, se intentará otro día.
    fn limpiar(&self) {
        let registro = self.registro().clone();
        let vigentes: Vec<String> = [&registro.ytdlp, &registro.ytdlp_anterior]
            .into_iter()
            .flatten()
            .map(|v| format!("yt-dlp-{v}"))
            .chain([FFMPEG.carpeta.to_owned(), DENO.carpeta.to_owned()])
            .collect();
        let Ok(entradas) = fs::read_dir(&self.base) else {
            return;
        };
        for entrada in entradas.flatten() {
            let nombre = entrada.file_name().to_string_lossy().into_owned();
            let propia = ["yt-dlp-", "ffmpeg-", "deno-"]
                .iter()
                .any(|p| nombre.starts_with(p));
            if propia && entrada.path().is_dir() && !vigentes.contains(&nombre) {
                let _ = fs::remove_dir_all(entrada.path());
            }
        }
    }
}

fn ultima_ytdlp(origen: &str, cancelacion: &Cancelacion) -> Resultado<String> {
    let destino = red::destino_de(&format!("{origen}/latest"), cancelacion)?;
    version_de(&destino).map(str::to_owned).ok_or_else(|| {
        ErrorApp::nuevo(
            Causa::ServidorOcupado,
            trf!(
                "Respuesta inesperada: {destino}",
                "Unexpected response: {destino}"
            ),
        )
    })
}

/// Las diarias llevan también la hora: `2026.12.22.232701`.
pub fn es_diaria(version: &str) -> bool {
    version
        .split('.')
        .nth(3)
        .is_some_and(|hora| hora.len() == 6)
}

/// Las versiones son fechas, así que se comparan número a número.
fn es_posterior(una: &str, otra: &str) -> bool {
    let numeros = |v: &str| -> Vec<u32> { v.split('.').map(|n| n.parse().unwrap_or(0)).collect() };
    numeros(una) > numeros(otra)
}

/// La versión acaba en una ruta de disco: solo se aceptan números y puntos.
fn version_de(url: &str) -> Option<&str> {
    let version = url.rsplit_once("/tag/")?.1;
    let valida = version.starts_with(|c: char| c.is_ascii_digit())
        && version.chars().all(|c| c.is_ascii_digit() || c == '.');
    valida.then_some(version)
}

fn suma_de<'a>(sumas: &'a str, archivo: &str) -> Option<&'a str> {
    sumas.lines().find_map(|linea| {
        let (suma, nombre) = linea.split_once(char::is_whitespace)?;
        (nombre.trim_start_matches([' ', '*']) == archivo && suma.len() == 64).then_some(suma)
    })
}

fn comprobar(exe: &Path) -> Resultado<()> {
    let mut texto = String::new();
    let fin = proceso::ejecutar(
        Command::new(exe).arg("--version"),
        &Cancelacion::nueva(),
        Some(Duration::from_secs(60)),
        |l| {
            let (Linea::Salida(l) | Linea::Error(l)) = l;
            texto.push_str(&l);
            texto.push('\n');
        },
    );
    match fin {
        Ok(Fin::Terminado(estado)) if estado.success() => Ok(()),
        Ok(otro) => Err(ErrorApp::nuevo(
            Causa::HerramientaFalla,
            format!("{}: {otro:?}\n{texto}", exe.display()),
        )),
        Err(e) => Err(ErrorApp::nuevo(
            Causa::HerramientaFalla,
            format!("{}: {e}", exe.display()),
        )),
    }
}

fn extraer_zip(paquete: &Path, carpeta: &Path) -> Resultado<()> {
    zip::ZipArchive::new(fs::File::open(paquete)?)
        .and_then(|mut z| z.extract(carpeta))
        .map_err(|e| match e {
            zip::result::ZipError::Io(e) => e.into(),
            otro => ErrorApp::nuevo(Causa::DescargaDanada, otro.to_string()),
        })
}

/// Extrae solo los archivos pedidos, sin sus carpetas.
fn extraer_7z(paquete: &Path, carpeta: &Path, archivos: &[&str]) -> Resultado<()> {
    let sin_clave = sevenz_rust2::Password::empty();
    sevenz_rust2::ArchiveReader::open(paquete, sin_clave)
        .and_then(|mut paquete| {
            paquete.for_each_entries(|entrada, lector| {
                let nombre = entrada.name().rsplit(['/', '\\']).next().unwrap_or("");
                if !entrada.is_directory() && archivos.contains(&nombre) {
                    io::copy(lector, &mut fs::File::create(carpeta.join(nombre))?)?;
                } else {
                    // El paquete es continuo: hay que leerlo para llegar al siguiente.
                    io::copy(lector, &mut io::sink())?;
                }
                Ok(true)
            })
        })
        .map_err(|e| match e {
            sevenz_rust2::Error::Io(e, _) => e.into(),
            otro => ErrorApp::nuevo(Causa::DescargaDanada, otro.to_string()),
        })
}

fn borrar_carpeta(ruta: &Path) -> io::Result<()> {
    match fs::remove_dir_all(ruta) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// El antivirus suele retener unos instantes los archivos recién creados.
fn renombrar(origen: &Path, destino: &Path) -> io::Result<()> {
    for _ in 0..20 {
        match fs::rename(origen, destino) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                thread::sleep(Duration::from_millis(250));
            }
            otro => return otro,
        }
    }
    fs::rename(origen, destino)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn lee_la_version_de_la_redireccion() {
        let base = "https://github.com/yt-dlp/yt-dlp/releases/tag/";
        assert_eq!(version_de(&format!("{base}2026.12.12")), Some("2026.12.12"));
        assert_eq!(version_de(&format!("{base}../../otro")), None);
        assert_eq!(version_de(&format!("{base}..")), None);
        assert_eq!(version_de("https://github.com/login"), None);
    }

    #[test]
    fn ordena_las_versiones_por_fecha() {
        assert!(es_posterior("2026.12.22.232701", "2026.12.12"));
        assert!(es_posterior("2026.12.23", "2026.12.22.232701"));
        assert!(es_posterior("2026.12.12.1", "2026.12.12"));
        assert!(!es_posterior("2026.12.12", "2026.12.12"));
        assert!(!es_posterior("2026.9.30", "2026.12.1"));
        assert!(es_diaria("2026.12.22.232701"));
        assert!(!es_diaria("2026.12.12") && !es_diaria("2026.12.12.1"));
    }

    #[test]
    fn busca_la_suma_del_archivo_exacto() {
        let a = "a".repeat(64);
        let b = "b".repeat(64);
        let sumas = format!("{a}  yt-dlp.exe\n{b}  yt-dlp_win.zip\n");
        assert_eq!(suma_de(&sumas, "yt-dlp_win.zip"), Some(b.as_str()));
        assert_eq!(suma_de(&sumas, "yt-dlp"), None);
    }

    #[test]
    fn sin_componentes_no_hay_programas() {
        let base = std::env::temp_dir().join("microcer-no-existe");
        assert!(Herramientas::abrir(base).programas().is_none());
    }
}
