//! Une la interfaz con la lógica. Todo lo lento ocurre en otros hilos y vuelve
//! a la interfaz con [`App::pintar`].

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;

use image::RgbImage;
use microcer::ajustes::Ajustes;
use microcer::descarga::formatos::Calidad;
use microcer::descarga::info::{self, Video};
use microcer::descarga::tarea::{self, Evento, Final, Tarea};
use microcer::errores::{Causa, ErrorApp, Resultado};
use microcer::herramientas::{Actualizacion, Herramientas};
use microcer::historial::{Entrada, Historial};
use microcer::proceso::Cancelacion;
use microcer::reintentos::Reintentos;
use microcer::{almacen, red, sistema, texto};
use slint::{
    ComponentHandle, Image, ModelExt, ModelRc, Rgb8Pixel, SharedPixelBuffer, VecModel, Weak,
};

use crate::{Busqueda, Descarga, Estado, Fallo, Ficha, Opcion, Registro, Ventana};

const MINIATURA_MAXIMA: u64 = 10 * 1024 * 1024;

pub struct App {
    ventana: Weak<Ventana>,
    datos: PathBuf,
    herramientas: Herramientas,
    ajustes: Mutex<Ajustes>,
    historial: Mutex<Historial>,
    /// Descargas sin terminar; la última es la que se muestra.
    pendientes: Mutex<Vec<Tarea>>,
    busqueda: Mutex<Hallazgo>,
    descarga: Mutex<Option<Cancelacion>>,
    /// Último archivo terminado, para los botones de la barra inferior.
    terminado: Mutex<Option<PathBuf>>,
}

/// La búsqueda en curso o su resultado.
#[derive(Default)]
struct Hallazgo {
    cancelacion: Cancelacion,
    /// Enlace que espera a que los componentes estén listos.
    en_espera: Option<String>,
    preparando: bool,
    video: Option<Video>,
    miniatura: Option<RgbImage>,
}

pub fn iniciar(ventana: &Ventana) {
    let datos = sistema::carpeta_datos();
    let app = Arc::new(App {
        ventana: ventana.as_weak(),
        herramientas: Herramientas::abrir(datos.join("herramientas")),
        ajustes: Mutex::new(almacen::leer(&datos.join("ajustes.json"))),
        historial: Mutex::new(Historial::abrir(&datos)),
        pendientes: Mutex::new(almacen::leer(&datos.join("pendientes.json"))),
        busqueda: Mutex::default(),
        descarga: Mutex::default(),
        terminado: Mutex::default(),
        datos,
    });
    app.conectar(ventana);
    app.mostrar_ajustes(ventana);
    app.mostrar_pendiente(ventana);
    if app.herramientas.programas().is_none() {
        app.preparar();
    } else {
        app.buscar_actualizacion(false);
    }
}

impl App {
    fn conectar(self: &Arc<Self>, ventana: &Ventana) {
        let estado = ventana.global::<Estado>();
        macro_rules! al {
            ($registrar:ident, |$app:ident $(, $arg:ident)*| $cuerpo:expr) => {{
                let $app = self.clone();
                estado.$registrar(move |$($arg),*| { $cuerpo; });
            }};
        }
        al!(on_buscar, |app, enlace| app.buscar(enlace.to_string()));
        al!(on_limpiar, |app| app.limpiar());
        al!(on_reintentar, |app| app.reintentar());
        al!(on_cambiar_carpeta, |app| app.cambiar_carpeta());
        al!(on_descargar, |app| app.descargar());
        al!(on_cancelar, |app| app.cancelar());
        al!(on_reanudar, |app| app.reanudar());
        al!(on_descartar, |app| app.descartar());
        al!(on_abrir_descarga, |app| app
            .abrir_terminado(sistema::abrir_archivo));
        al!(on_abrir_carpeta_descarga, |app| app
            .abrir_terminado(sistema::abrir_carpeta));
        al!(on_cerrar_descarga, |app| app
            .pintar(|app, v| app.mostrar_pendiente(v)));
        al!(on_cargar_historial, |app| app.cargar_historial());
        al!(on_abrir, |app, id| app
            .abrir_del_historial(&id, sistema::abrir_archivo));
        al!(on_abrir_carpeta, |app, id| app
            .abrir_del_historial(&id, sistema::abrir_carpeta));
        al!(on_quitar, |app, id| app
            .cambiar_historial(|h| h.quitar(&id)));
        al!(on_vaciar_historial, |app| app
            .cambiar_historial(Historial::vaciar));
        al!(on_guardar_ajustes, |app| app.leer_ajustes());
        al!(on_actualizar_ytdlp, |app| app.buscar_actualizacion(true));
    }

    /// Ejecuta algo en el hilo de la interfaz.
    fn pintar(self: &Arc<Self>, dibujo: impl FnOnce(&Arc<Self>, &Ventana) + Send + 'static) {
        let app = self.clone();
        // Solo falla si la ventana ya se cerró, y entonces no hay nada que pintar.
        let _ = self
            .ventana
            .upgrade_in_event_loop(move |ventana| dibujo(&app, &ventana));
    }

    fn mostrar_fallo(self: &Arc<Self>, error: ErrorApp) {
        self.pintar(move |_, v| {
            v.global::<Estado>().set_fallo(Fallo {
                visible: true,
                titulo: error.titulo().into(),
                solucion: error.solucion().into(),
                detalles: detalles(&error).into(),
                reintentable: true,
            });
        });
    }

    // ---- Componentes ----

    fn preparar(self: &Arc<Self>) {
        {
            let mut b = self.busqueda();
            if b.preparando {
                return;
            }
            b.preparando = true;
        }
        self.pintar(|_, v| {
            let e = v.global::<Estado>();
            e.set_fallo(Fallo::default());
            e.set_preparado(0.0);
            e.set_preparando(true);
        });
        let app = self.clone();
        thread::spawn(move || {
            let ultimo = Mutex::new(0);
            let r = app
                .herramientas
                .preparar(&Cancelacion::nueva(), |hecho, total| {
                    // Solo se repinta cuando cambia el porcentaje.
                    let porcentaje = hecho * 100 / total.max(1);
                    let mut ultimo = ultimo.lock().unwrap();
                    if porcentaje > *ultimo {
                        *ultimo = porcentaje;
                        app.pintar(move |_, v| {
                            v.global::<Estado>()
                                .set_preparado(porcentaje as f32 / 100.0);
                        });
                    }
                });
            let en_espera = {
                let mut b = app.busqueda();
                b.preparando = false;
                b.en_espera.take()
            };
            app.pintar(|app, v| {
                v.global::<Estado>().set_preparando(false);
                app.mostrar_version(v);
            });
            match (r, en_espera) {
                (Ok(()), Some(enlace)) => app.buscar(enlace),
                (Ok(()), None) => {}
                (Err(e), _) => {
                    app.pintar(|_, v| v.global::<Estado>().set_busqueda(Busqueda::Vacia));
                    app.mostrar_fallo(e);
                }
            }
        });
    }

    fn buscar_actualizacion(self: &Arc<Self>, a_pedido: bool) {
        let automatica = self.ajustes().actualizar_ytdlp && self.herramientas.toca_actualizar();
        if !a_pedido && !automatica {
            return;
        }
        self.pintar(|_, v| v.global::<Estado>().set_actualizando(true));
        let app = self.clone();
        thread::spawn(move || {
            let aviso = match app.herramientas.actualizar_ytdlp(&Cancelacion::nueva()) {
                Ok(Actualizacion::AlDia(_)) => "Ya tienes la última versión.".to_owned(),
                Ok(Actualizacion::Instalada(v)) => format!("Se instaló la versión {v}."),
                Err(e) => format!("{}. {}", e.titulo(), e.solucion()),
            };
            app.pintar(move |app, v| {
                let e = v.global::<Estado>();
                e.set_actualizando(false);
                e.set_aviso_ytdlp(aviso.into());
                app.mostrar_version(v);
            });
        });
    }

    fn mostrar_version(&self, ventana: &Ventana) {
        let version = self.herramientas.version_ytdlp().unwrap_or_default();
        ventana.global::<Estado>().set_version_ytdlp(version.into());
    }

    // ---- Búsqueda ----

    fn busqueda(&self) -> MutexGuard<'_, Hallazgo> {
        self.busqueda.lock().unwrap()
    }

    fn buscar(self: &Arc<Self>, enlace: String) {
        let enlace = match info::validar_enlace(&enlace) {
            Ok(enlace) => enlace,
            Err(e) => return self.mostrar_fallo(e),
        };
        let programas = self.herramientas.programas();
        let cancelacion = {
            let mut b = self.busqueda();
            b.cancelacion.cancelar();
            b.cancelacion = Cancelacion::nueva();
            b.video = None;
            b.miniatura = None;
            b.en_espera = programas.is_none().then(|| enlace.clone());
            b.cancelacion.clone()
        };
        let limpio = enlace.clone();
        self.pintar(move |_, v| {
            let e = v.global::<Estado>();
            e.set_enlace(limpio.into());
            e.set_fallo(Fallo::default());
            e.set_busqueda(Busqueda::Buscando);
        });
        let Some(programas) = programas else {
            return self.preparar();
        };
        let app = self.clone();
        thread::spawn(move || {
            let mut reintentos = Reintentos::default();
            let mut renovado = false;
            let mut programas = programas;
            let r = loop {
                match info::consultar(&enlace, &programas, &cancelacion) {
                    // Dos reintentos bastan: aquí hay alguien esperando delante.
                    Err(e) if e.causa.es_pasajera() && reintentos.numero() < 2 => {
                        match reintentos.siguiente() {
                            Some(espera) if cancelacion.dormir(espera) => {}
                            _ => break Ok(None),
                        }
                    }
                    Err(e) if e.causa == Causa::ExtractorAntiguo && !renovado => {
                        renovado = true;
                        match app.herramientas.actualizar_ytdlp(&cancelacion) {
                            Ok(Actualizacion::Instalada(_)) => {
                                programas = app.herramientas.programas().unwrap_or(programas);
                            }
                            _ => break Err(e),
                        }
                    }
                    otro => break otro,
                }
            };
            if cancelacion.cancelada() {
                return;
            }
            match r {
                Ok(Some(video)) => app.mostrar_video(video, &cancelacion),
                Ok(None) => {}
                Err(e) => {
                    app.pintar(|_, v| v.global::<Estado>().set_busqueda(Busqueda::Vacia));
                    app.mostrar_fallo(e);
                }
            }
        });
    }

    fn mostrar_video(self: &Arc<Self>, video: Video, cancelacion: &Cancelacion) {
        let miniatura = video.miniatura.clone();
        {
            let mut b = self.busqueda();
            if cancelacion.cancelada() {
                return;
            }
            b.video = Some(video.clone());
        }
        self.pintar(move |app, v| {
            let e = v.global::<Estado>();
            let ajustes = app.ajustes().clone();
            e.set_videos(opciones(&video.mp4));
            e.set_audios(opciones(&video.mp3));
            e.set_video_elegido(ajustes.elegir(&video.mp4) as i32);
            e.set_audio_elegido(ajustes.elegir(&video.mp3) as i32);
            e.set_musica(ajustes.musica);
            let detalle: Vec<_> = [video.autor, video.sitio]
                .into_iter()
                .filter(|t| !t.is_empty())
                .collect();
            e.set_ficha(Ficha {
                titulo: video.titulo.into(),
                detalle: detalle.join(" · ").into(),
                duracion: video
                    .duracion
                    .map(texto::duracion)
                    .unwrap_or_default()
                    .into(),
                miniatura: Image::default(),
            });
            e.set_busqueda(Busqueda::Lista);
        });

        // La miniatura llega después para no retrasar lo demás.
        let imagen = miniatura
            .filter(|url| url.starts_with("http"))
            .and_then(|url| red::leer_bytes(&url, MINIATURA_MAXIMA).ok())
            .and_then(|bytes| image::load_from_memory(&bytes).ok())
            .map(|i| i.thumbnail(640, 640).into_rgb8());
        let Some(imagen) = imagen else { return };
        {
            let mut b = self.busqueda();
            if cancelacion.cancelada() {
                return;
            }
            b.miniatura = Some(imagen.clone());
        }
        self.pintar(move |_, v| {
            let e = v.global::<Estado>();
            let mut ficha = e.get_ficha();
            ficha.miniatura = Image::from_rgb8(SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(
                imagen.as_raw(),
                imagen.width(),
                imagen.height(),
            ));
            e.set_ficha(ficha);
        });
    }

    fn limpiar(self: &Arc<Self>) {
        let mut b = self.busqueda();
        b.cancelacion.cancelar();
        b.en_espera = None;
        b.video = None;
        b.miniatura = None;
        drop(b);
        self.pintar(|_, v| {
            let e = v.global::<Estado>();
            e.set_enlace("".into());
            e.set_fallo(Fallo::default());
            e.set_busqueda(Busqueda::Vacia);
        });
    }

    fn reintentar(self: &Arc<Self>) {
        self.pintar(|app, v| {
            let enlace = v.global::<Estado>().get_enlace().to_string();
            if app.herramientas.programas().is_none() {
                app.preparar();
            } else if !enlace.is_empty() {
                app.buscar(enlace);
            } else {
                v.global::<Estado>().set_fallo(Fallo::default());
            }
        });
    }

    // ---- Descarga ----

    fn descargar(self: &Arc<Self>) {
        let Some(ventana) = self.ventana.upgrade() else {
            return;
        };
        let e = ventana.global::<Estado>();
        let b = self.busqueda();
        let Some(video) = b.video.clone() else { return };
        let (lista, elegida) = if e.get_musica() {
            (&video.mp3, e.get_audio_elegido())
        } else {
            (&video.mp4, e.get_video_elegido())
        };
        let Some(calidad) = lista.get(elegida as usize) else {
            return;
        };
        let tarea = Tarea {
            id: chrono::Utc::now().timestamp_millis().to_string(),
            url: video.url.clone(),
            titulo: video.titulo.clone(),
            autor: video.autor.clone(),
            duracion: video.duracion,
            calidad: format!(
                "{} · {}",
                calidad.pedido.extension().to_uppercase(),
                calidad.nombre
            ),
            pedido: calidad.pedido.clone(),
            bytes: calidad.bytes,
            destino: self.ajustes().carpeta.clone(),
        };
        let miniatura = b.miniatura.clone();
        drop(b);
        let ruta_miniatura = self.historial().miniatura(&tarea.id);
        thread::spawn(move || {
            // Sin miniatura, el historial sigue funcionando.
            if let (Some(imagen), Some(carpeta)) = (miniatura, ruta_miniatura.parent()) {
                let _ = std::fs::create_dir_all(carpeta);
                let _ = image::DynamicImage::from(imagen)
                    .thumbnail(320, 320)
                    .save(&ruta_miniatura);
            }
        });
        self.empezar(tarea, Some(video.json));
    }

    fn reanudar(self: &Arc<Self>) {
        let tarea = self.pendientes().last().cloned();
        if let Some(mut tarea) = tarea {
            // Si la carpeta ya no existe, se usa la que esté configurada ahora.
            if !tarea.destino.is_dir() {
                tarea.destino = self.ajustes().carpeta.clone();
            }
            self.empezar(tarea, None);
        }
    }

    fn empezar(self: &Arc<Self>, tarea: Tarea, json: Option<String>) {
        let cancelacion = Cancelacion::nueva();
        {
            let mut descarga = self.descarga.lock().unwrap();
            if descarga.is_some() {
                return;
            }
            *descarga = Some(cancelacion.clone());
        }
        self.cambiar_pendientes(|p| {
            p.retain(|t| t.id != tarea.id);
            p.push(tarea.clone());
        });
        let titulo = tarea.titulo.clone();
        self.pintar(move |_, v| {
            let e = v.global::<Estado>();
            e.set_descarga_titulo(titulo.into());
            e.set_descarga_detalle("Preparando la descarga…".into());
            e.set_descarga_avance(0.0);
            e.set_descarga_medida(false);
            e.set_descarga(Descarga::Activa);
        });

        let app = self.clone();
        thread::spawn(move || {
            let r = tarea::ejecutar(
                &tarea,
                json.as_deref(),
                &app.herramientas,
                &cancelacion,
                |evento| app.mostrar_evento(evento),
            );
            *app.descarga.lock().unwrap() = None;
            app.terminar(tarea, r);
        });
    }

    fn mostrar_evento(self: &Arc<Self>, evento: Evento) {
        let (detalle, avance, medida) = match evento {
            Evento::Preparando => ("Conectando…".to_owned(), None, false),
            Evento::Uniendo => ("Uniendo video y audio…".to_owned(), Some(1.0), false),
            Evento::Convirtiendo => ("Preparando el archivo final…".to_owned(), Some(1.0), false),
            Evento::RenovandoYtdlp => (
                "El sitio cambió: actualizando yt-dlp…".to_owned(),
                None,
                false,
            ),
            Evento::Esperando {
                segundos,
                intento,
                causa,
            } => (
                format!(
                    "{}. Reintento {intento} de {} en {segundos} s",
                    causa.mensaje().0,
                    Reintentos::MAXIMO
                ),
                None,
                true,
            ),
            Evento::Avance(a) => {
                let mut partes = Vec::new();
                if let Some(f) = a.fraccion {
                    partes.push(format!("{:.0} %", (f * 100.0).floor()));
                }
                partes.push(match a.total {
                    Some(t) => format!("{} de {}", texto::tamano(a.hecho), texto::tamano(t)),
                    None => texto::tamano(a.hecho),
                });
                if let Some(v) = a.velocidad {
                    partes.push(format!("{}/s", texto::tamano(v as u64)));
                }
                if let Some(s) = a.segundos {
                    partes.push(format!("faltan {}", texto::espera(s)));
                }
                (partes.join(" · "), a.fraccion, a.fraccion.is_some())
            }
        };
        self.pintar(move |_, v| {
            let e = v.global::<Estado>();
            e.set_descarga_detalle(detalle.into());
            e.set_descarga_medida(medida);
            if let Some(avance) = avance {
                e.set_descarga_avance(avance);
            }
        });
    }

    fn terminar(self: &Arc<Self>, tarea: Tarea, resultado: Resultado<Final>) {
        match resultado {
            Ok(Final::Completa { archivo, bytes }) => {
                self.cambiar_pendientes(|p| p.retain(|t| t.id != tarea.id));
                let detalle = format!(
                    "Lista · {} · {}",
                    texto::tamano(bytes),
                    archivo.file_name().unwrap_or_default().to_string_lossy()
                );
                self.cambiar_historial(|h| {
                    h.agregar(Entrada {
                        id: tarea.id,
                        fecha: chrono::Utc::now().timestamp(),
                        url: tarea.url,
                        titulo: tarea.titulo,
                        calidad: tarea.calidad,
                        archivo: archivo.clone(),
                        bytes,
                    })
                });
                if self.ajustes().abrir_carpeta {
                    let _ = sistema::abrir_carpeta(&archivo);
                }
                *self.terminado.lock().unwrap() = Some(archivo);
                self.pintar(move |_, v| {
                    let e = v.global::<Estado>();
                    e.set_descarga_detalle(detalle.into());
                    e.set_descarga_avance(1.0);
                    e.set_descarga(Descarga::Completa);
                });
            }
            Ok(Final::Cancelada) => self.pintar(|app, v| app.mostrar_pendiente(v)),
            Err(error) => self.pintar(move |_, v| {
                let e = v.global::<Estado>();
                e.set_descarga_detalle(format!("{}. {}", error.titulo(), error.solucion()).into());
                e.set_descarga_tecnico(detalles(&error).into());
                e.set_descarga(Descarga::Fallida);
            }),
        }
    }

    fn cancelar(&self) {
        if let Some(cancelacion) = &*self.descarga.lock().unwrap() {
            cancelacion.cancelar();
        }
    }

    fn descartar(self: &Arc<Self>) {
        let Some(tarea) = self.pendientes().last().cloned() else {
            return;
        };
        self.cambiar_pendientes(|p| p.retain(|t| t.id != tarea.id));
        let _ = std::fs::remove_file(self.historial().miniatura(&tarea.id));
        thread::spawn(move || tarea.descartar());
        self.pintar(|app, v| app.mostrar_pendiente(v));
    }

    /// Muestra la última descarga sin terminar o esconde la barra inferior.
    fn mostrar_pendiente(&self, ventana: &Ventana) {
        if self.descarga.lock().unwrap().is_some() {
            return;
        }
        let e = ventana.global::<Estado>();
        match self.pendientes().last() {
            Some(tarea) => {
                e.set_descarga_titulo(tarea.titulo.as_str().into());
                e.set_descarga_detalle("Descarga detenida. Puedes continuarla donde quedó.".into());
                e.set_descarga(Descarga::Pausada);
            }
            None => e.set_descarga(Descarga::Ninguna),
        }
    }

    fn pendientes(&self) -> MutexGuard<'_, Vec<Tarea>> {
        self.pendientes.lock().unwrap()
    }

    fn cambiar_pendientes(&self, cambio: impl FnOnce(&mut Vec<Tarea>)) {
        let mut pendientes = self.pendientes();
        cambio(&mut pendientes);
        // Si no se puede guardar, la descarga continúa igual en esta sesión.
        let _ = almacen::guardar(&self.datos.join("pendientes.json"), &*pendientes);
    }

    fn abrir_terminado(self: &Arc<Self>, abrir: fn(&std::path::Path) -> Resultado<()>) {
        let archivo = self.terminado.lock().unwrap().clone();
        if let Some(archivo) = archivo {
            self.abrir(archivo, abrir);
        }
    }

    /// Los fallos al abrir se explican en la ventana de detalles.
    fn abrir(self: &Arc<Self>, archivo: PathBuf, abrir: fn(&std::path::Path) -> Resultado<()>) {
        let app = self.clone();
        thread::spawn(move || {
            if let Err(e) = abrir(&archivo) {
                let texto = format!("{}\n{}\n\n{}", e.titulo(), e.solucion(), e.detalles);
                app.pintar(move |_, v| v.global::<Estado>().set_detalles(texto.into()));
            }
        });
    }

    // ---- Historial ----

    fn historial(&self) -> MutexGuard<'_, Historial> {
        self.historial.lock().unwrap()
    }

    fn cargar_historial(self: &Arc<Self>) {
        let app = self.clone();
        thread::spawn(move || {
            let filas: Vec<Fila> = {
                let historial = app.historial();
                let entradas = historial.entradas().iter();
                entradas
                    .map(|e| Fila {
                        miniatura: historial.miniatura(&e.id),
                        existe: false,
                        entrada: e.clone(),
                    })
                    .collect()
            };
            // Fuera del candado: un disco de red puede tardar en responder.
            let filas: Vec<Fila> = filas
                .into_iter()
                .map(|f| Fila {
                    existe: f.entrada.archivo.is_file(),
                    ..f
                })
                .collect();
            app.pintar(move |_, v| {
                // Cada miniatura se lee solo cuando su fila aparece en pantalla.
                let modelo = VecModel::from(filas).map(Fila::registro);
                v.global::<Estado>().set_historial(Rc::new(modelo).into());
            });
        });
    }

    fn abrir_del_historial(
        self: &Arc<Self>,
        id: &str,
        abrir: fn(&std::path::Path) -> Resultado<()>,
    ) {
        let archivo = self
            .historial()
            .entradas()
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.archivo.clone());
        if let Some(archivo) = archivo {
            self.abrir(archivo, abrir);
        }
    }

    fn cambiar_historial(
        self: &Arc<Self>,
        cambio: impl FnOnce(&mut Historial) -> std::io::Result<()>,
    ) {
        let r = cambio(&mut self.historial());
        self.cargar_historial();
        if let Err(e) = r {
            self.mostrar_fallo(e.into());
        }
    }

    // ---- Ajustes ----

    fn ajustes(&self) -> MutexGuard<'_, Ajustes> {
        self.ajustes.lock().unwrap()
    }

    fn mostrar_ajustes(&self, ventana: &Ventana) {
        let e = ventana.global::<Estado>();
        let a = self.ajustes();
        e.set_carpeta(a.carpeta.display().to_string().into());
        e.set_prefiere_musica(a.musica);
        e.set_altura_preferida(a.altura as i32);
        e.set_kbps_preferidos(a.kbps as i32);
        e.set_abre_carpeta(a.abrir_carpeta);
        e.set_actualiza_solo(a.actualizar_ytdlp);
        e.set_version_app(env!("CARGO_PKG_VERSION").into());
        drop(a);
        self.mostrar_version(ventana);
    }

    fn leer_ajustes(self: &Arc<Self>) {
        let Some(ventana) = self.ventana.upgrade() else {
            return;
        };
        let e = ventana.global::<Estado>();
        self.cambiar_ajustes(|a| {
            a.musica = e.get_prefiere_musica();
            a.altura = e.get_altura_preferida() as u32;
            a.kbps = e.get_kbps_preferidos() as u32;
            a.abrir_carpeta = e.get_abre_carpeta();
            a.actualizar_ytdlp = e.get_actualiza_solo();
        });
    }

    fn cambiar_ajustes(self: &Arc<Self>, cambio: impl FnOnce(&mut Ajustes)) {
        let mut ajustes = self.ajustes();
        cambio(&mut ajustes);
        let r = almacen::guardar(&self.datos.join("ajustes.json"), &*ajustes);
        drop(ajustes);
        if let Err(e) = r {
            self.mostrar_fallo(e.into());
        }
    }

    fn cambiar_carpeta(self: &Arc<Self>) {
        let Some(ventana) = self.ventana.upgrade() else {
            return;
        };
        let dialogo = rfd::FileDialog::new()
            .set_title("Elige dónde guardar tus descargas")
            .set_directory(&self.ajustes().carpeta)
            .set_parent(&ventana.window().window_handle());
        let app = self.clone();
        thread::spawn(move || {
            if let Some(carpeta) = dialogo.pick_folder() {
                app.cambiar_ajustes(|a| a.carpeta = carpeta);
                app.pintar(|app, v| app.mostrar_ajustes(v));
            }
        });
    }
}

#[derive(Clone)]
struct Fila {
    entrada: Entrada,
    miniatura: PathBuf,
    existe: bool,
}

impl Fila {
    fn registro(self) -> Registro {
        Registro {
            id: self.entrada.id.into(),
            titulo: self.entrada.titulo.into(),
            detalle: format!(
                "{} · {} · {}",
                self.entrada.calidad,
                texto::tamano(self.entrada.bytes),
                texto::fecha(self.entrada.fecha)
            )
            .into(),
            existe: self.existe,
            miniatura: Image::load_from_path(&self.miniatura).unwrap_or_default(),
        }
    }
}

fn opciones(calidades: &[Calidad]) -> ModelRc<Opcion> {
    let lista: Vec<_> = calidades
        .iter()
        .map(|c| Opcion {
            nombre: c.nombre.as_str().into(),
            tamano: match c.bytes {
                Some(b) => format!("Aprox. {}", texto::tamano(b)),
                None => "Tamaño desconocido".into(),
            }
            .into(),
        })
        .collect();
    ModelRc::new(VecModel::from(lista))
}

fn detalles(error: &ErrorApp) -> String {
    format!(
        "{}\n\nMicrocer Downloader {}\n\n{}",
        error.titulo(),
        env!("CARGO_PKG_VERSION"),
        error.detalles
    )
}
