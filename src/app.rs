//! Une la interfaz con la lógica. Todo lo lento ocurre en otros hilos y vuelve
//! a la interfaz con [`App::pintar`].

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;

use image::RgbImage;
use microcer::actualizador::{self, Actualizador, Version};
use microcer::ajustes::{Ajustes, Apariencia};
use microcer::cola::{self, Arranque, Cola};
use microcer::cookies::{self, Cookies};
use microcer::descarga::formatos::{
    Calidad, Contenedor, Sonido, calidades, calidades_audio, calidades_lista, contenedores,
};
use microcer::descarga::info::{self, Hallado, Lista, Video};
use microcer::descarga::recorte::Recorte;
use microcer::descarga::subtitulos::{self, Eleccion};
use microcer::descarga::tarea::{self, Entorno, Evento, Final, Tarea, nombre_archivo};
use microcer::errores::{Causa, ErrorApp, Resultado};
use microcer::herramientas::{Actualizacion, Herramientas, Programas};
use microcer::historial::{Entrada, Historial};
use microcer::proceso::{self, Cancelacion};
use microcer::registro;
use microcer::reintentos::Reintentos;
use microcer::{almacen, red, sistema, texto};
use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
use slint::{
    ComponentHandle, Image, Model, ModelExt, ModelRc, Rgb8Pixel, SharedPixelBuffer, SharedString,
    VecModel, Weak,
};

use crate::{
    Busqueda, Descarga, Elemento, Estado, Fallo, Ficha, Opcion, Registro, Resumen, Tema, Trabajo,
    Ventana,
};

const MINIATURA_MAXIMA: u64 = 10 * 1024 * 1024;

pub struct App {
    ventana: Weak<Ventana>,
    datos: PathBuf,
    errores: Arc<registro::Registro>,
    herramientas: Herramientas,
    versiones: Actualizador,
    /// Versión nueva encontrada y la señal para detener su descarga.
    nueva: Mutex<(Option<Version>, Cancelacion)>,
    ajustes: Mutex<Ajustes>,
    historial: Mutex<Historial>,
    cola: Mutex<Cola>,
    busqueda: Mutex<Hallazgo>,
    /// La ventana es la que el usuario está usando.
    en_uso: AtomicBool,
    /// Último enlace copiado que se ofreció, para no insistir con él.
    ofrecido: Mutex<String>,
    tanda: Mutex<Tanda>,
}

/// Descargas terminadas desde la última vez que la cola quedó vacía.
#[derive(Default)]
struct Tanda {
    completas: usize,
    fallidas: usize,
    ultima: String,
}

/// Las descargas usan las cookies que estén elegidas en cada momento.
impl Entorno for App {
    fn programas(&self) -> Option<Programas> {
        self.herramientas.programas()
    }

    fn renovar(&self, cancelacion: &Cancelacion) -> Resultado<bool> {
        self.herramientas.renovar(cancelacion)
    }

    fn cookies(&self) -> Cookies {
        self.ajustes().cookies.clone()
    }

    fn limite(&self) -> u32 {
        self.ajustes().limite
    }
}

/// La búsqueda en curso o su resultado.
#[derive(Default)]
struct Hallazgo {
    cancelacion: Cancelacion,
    /// Enlace que espera a que los componentes estén listos.
    en_espera: Option<String>,
    preparando: bool,
    video: Option<Video>,
    lista: Option<Lista>,
    /// Lista a la que pertenece el video encontrado.
    lista_completa: Option<String>,
}

pub fn iniciar(ventana: &Ventana) {
    let datos = sistema::carpeta_datos();
    let errores = Arc::new(registro::Registro::abrir(&datos));
    anotar_interrupciones(errores.clone());
    let app = Arc::new(App {
        ventana: ventana.as_weak(),
        errores,
        versiones: Actualizador::abrir(&datos),
        nueva: Mutex::default(),
        herramientas: Herramientas::abrir(datos.join("herramientas")),
        ajustes: Mutex::new(almacen::leer(&datos.join("ajustes.json"))),
        historial: Mutex::new(Historial::abrir(&datos)),
        cola: Mutex::new(Cola::abrir(&datos)),
        busqueda: Mutex::default(),
        en_uso: AtomicBool::new(false),
        ofrecido: Mutex::default(),
        tanda: Mutex::default(),
        datos,
    });
    cookies::limpiar_copias();
    app.conectar(ventana);
    app.mostrar_ajustes(ventana);
    app.aplicar_colores(ventana);
    app.pintar_cola();
    app.vigilar_ventana(ventana);
    app.ofrecer_enlace();
    if app.herramientas.programas().is_none() {
        app.preparar();
    } else {
        app.buscar_actualizacion(false);
    }
    app.buscar_version(false);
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
        al!(on_cambiar_formato, |app| app.cambiar_formato());
        al!(on_revisar_recorte, |app| app.revisar_recorte());
        al!(on_buscar_lista, |app| app.buscar_lista());
        al!(on_elegir, |app, i| app.elegir(Some(i as usize), None));
        al!(on_elegir_todos, |app, si| app.elegir(None, Some(si)));
        al!(on_descargar_lista, |app| app.descargar_lista());
        al!(on_cancelar, |app, id| app.cambiar_cola(|c| c.detener(&id)));
        al!(on_cancelar_todo, |app| app.cambiar_cola(Cola::detener_todo));
        al!(on_reanudar, |app, id| app.cambiar_cola(|c| c.reanudar(&id)));
        al!(on_reanudar_todo, |app| app
            .cambiar_cola(Cola::reanudar_todo));
        al!(on_descartar, |app, id| app.descartar(&id));
        al!(on_quitar_completas, |app| app
            .cambiar_cola(Cola::quitar_completas));
        al!(on_abrir_descarga, |app, id| app
            .abrir_de_la_cola(&id, sistema::abrir_archivo));
        al!(on_abrir_carpeta_descarga, |app, id| app
            .abrir_de_la_cola(&id, sistema::abrir_carpeta));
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
        al!(on_elegir_cookies, |app, cual| app.elegir_cookies(cual));
        al!(on_buscar_version, |app| app.buscar_version(true));
        al!(on_instalar_version, |app| app.instalar_version());
        al!(on_cancelar_version, |app| app.nueva().1.cancelar());
        al!(on_posponer_version, |app| app.posponer_version());
        al!(on_abrir_registro, |app| app.abrir_registro());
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
        self.errores.anotar("aviso", &error, &[]);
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

    // ---- Avisos ----

    fn vigilar_ventana(self: &Arc<Self>, ventana: &Ventana) {
        let app = self.clone();
        ventana.window().on_winit_window_event(move |_, evento| {
            match evento {
                winit::event::WindowEvent::Focused(si) => {
                    app.en_uso.store(*si, Ordering::Relaxed);
                    if *si {
                        app.ofrecer_enlace();
                    }
                }
                winit::event::WindowEvent::ThemeChanged(_) => {}
                _ => return EventResult::Propagate,
            }
            // Windows devuelve la barra de título a sus colores con algunos cambios.
            app.pintar(|app, v| app.aplicar_colores(v));
            EventResult::Propagate
        });
    }

    fn aplicar_colores(&self, ventana: &Ventana) {
        let oscuros = match self.ajustes().apariencia {
            Apariencia::Sistema => sistema::usa_colores_oscuros(),
            Apariencia::Clara => false,
            Apariencia::Oscura => true,
        };
        ventana.global::<Tema>().set_oscuro(oscuros);
        let barra = if oscuros {
            winit::window::Theme::Dark
        } else {
            winit::window::Theme::Light
        };
        ventana
            .window()
            .with_winit_window(|w| w.set_theme(Some(barra)));
    }

    /// Mira si hay un enlace de video copiado y, si es nuevo, ofrece buscarlo.
    fn ofrecer_enlace(self: &Arc<Self>) {
        if !self.ajustes().ofrecer_enlaces {
            return;
        }
        let app = self.clone();
        // Otro programa puede tener ocupado el portapapeles un momento.
        thread::spawn(move || {
            let copiado = sistema::portapapeles().and_then(|t| info::enlace_copiado(&t));
            let Some(enlace) = copiado else { return };
            {
                let mut ofrecido = app.ofrecido.lock().unwrap();
                if *ofrecido == enlace {
                    return;
                }
                ofrecido.clone_from(&enlace);
            }
            app.pintar(move |_, v| {
                let e = v.global::<Estado>();
                if e.get_enlace() != enlace.as_str() {
                    e.set_copiado(enlace.into());
                }
            });
        });
    }

    /// Anota el final de una descarga y avisa cuando no queda ninguna.
    fn anotar_final(self: &Arc<Self>, titulo: &str, completa: bool) {
        let mut tanda = self.tanda.lock().unwrap();
        if completa {
            tanda.completas += 1;
        } else {
            tanda.fallidas += 1;
        }
        titulo.clone_into(&mut tanda.ultima);
        if self.quedan() > 0 {
            return;
        }
        let tanda = std::mem::take(&mut *tanda);
        if self.en_uso.load(Ordering::Relaxed) || !self.ajustes().avisar_al_terminar {
            return;
        }
        let (titulo, texto) = tanda.mensaje();
        self.pintar(move |_, v| {
            use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            let manija = v.window().window_handle();
            if let Ok(RawWindowHandle::Win32(w)) = manija.window_handle().map(|m| m.as_raw()) {
                let ventana = w.hwnd.get();
                thread::spawn(move || sistema::notificar(ventana, &titulo, &texto));
            }
        });
    }

    /// Descargas activas o esperando su turno.
    fn quedan(&self) -> usize {
        let c = self.cola();
        c.cuantos(cola::Estado::Activa) + c.cuantos(cola::Estado::EnEspera)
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
                Err(e) => {
                    app.errores.anotar("actualizar yt-dlp", &e, &[]);
                    format!("{}. {}", e.titulo(), e.solucion())
                }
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

    // ---- Versiones de la app ----

    fn nueva(&self) -> MutexGuard<'_, (Option<Version>, Cancelacion)> {
        self.nueva.lock().unwrap()
    }

    fn buscar_version(self: &Arc<Self>, a_pedido: bool) {
        let automatica = self.ajustes().buscar_versiones && self.versiones.toca_buscar();
        if !a_pedido && !automatica {
            return;
        }
        self.pintar(|_, v| v.global::<Estado>().set_buscando_version(true));
        let app = self.clone();
        thread::spawn(move || {
            let r = app.versiones.buscar();
            let estado = match &r {
                Ok(Some(v)) => format!("Está disponible la versión {}.", v.version),
                Ok(None) => "Ya tienes la última versión.".to_owned(),
                // Nadie la pidió: sin internet no se molesta con un error.
                Err(e) if !a_pedido && e.causa.es_pasajera() => String::new(),
                Err(e) => {
                    app.errores.anotar("buscar versión", e, &[]);
                    match e.causa {
                        _ if !a_pedido => "",
                        Causa::SinConexion => "No se pudo buscar: revisa tu conexión a internet.",
                        _ => "No se pudo buscar ahora. Inténtalo más tarde.",
                    }
                    .to_owned()
                }
            };
            let nueva = r.ok().flatten();
            app.nueva().0.clone_from(&nueva);
            app.pintar(move |app, v| {
                let e = v.global::<Estado>();
                e.set_buscando_version(false);
                e.set_estado_version(estado.into());
                let Some(nueva) = nueva else { return };
                // Lo que se rechazó una vez solo se vuelve a ofrecer si se busca a mano.
                e.set_avisa_version(!a_pedido && !app.versiones.esta_omitida(&nueva.version));
                e.set_version_nueva(nueva.version.into());
                e.set_novedades(nueva.cambios.into());
            });
        });
    }

    fn posponer_version(self: &Arc<Self>) {
        if let Some(v) = &self.nueva().0 {
            self.versiones.omitir(&v.version);
        }
        self.pintar(|_, v| v.global::<Estado>().set_avisa_version(false));
    }

    fn instalar_version(self: &Arc<Self>) {
        if !sistema::es_instalada() {
            if let Err(e) = sistema::abrir_pagina(actualizador::PAGINA) {
                self.explicar(&e);
            }
            return;
        }
        let (version, cancelacion) = {
            let mut nueva = self.nueva();
            nueva.1 = Cancelacion::nueva();
            nueva.clone()
        };
        let Some(version) = version else { return };
        self.pintar(|_, v| {
            let e = v.global::<Estado>();
            e.set_fallo_version("".into());
            e.set_avance_version(0.0);
        });
        let app = self.clone();
        thread::spawn(move || {
            let r = app.bajar_e_instalar(&version, &cancelacion);
            let cancelada = cancelacion.cancelada();
            let fallo = match r {
                Ok(true) => return app.pintar(|_, _| drop(slint::quit_event_loop())),
                Ok(false) => {
                    "Espera a que terminen tus descargas y vuelve a intentarlo.".to_owned()
                }
                Err(_) if cancelada => String::new(),
                Err(e) => {
                    app.errores.anotar("instalar versión", &e, &[]);
                    format!("{}. {}", e.titulo(), e.solucion())
                }
            };
            app.pintar(move |_, v| {
                let e = v.global::<Estado>();
                e.set_avance_version(-1.0);
                e.set_fallo_version(fallo.into());
            });
        });
    }

    /// Abre el instalador ya comprobado. `false` si hay descargas en marcha.
    fn bajar_e_instalar(
        self: &Arc<Self>,
        version: &Version,
        cancelacion: &Cancelacion,
    ) -> Resultado<bool> {
        let mut ultimo = 0;
        let instalador = self.versiones.descargar(version, cancelacion, |hecho| {
            let porcentaje = hecho * 100 / version.bytes.max(1);
            if porcentaje > ultimo {
                ultimo = porcentaje;
                self.pintar(move |_, v| {
                    let avance = porcentaje as f32 / 100.0;
                    v.global::<Estado>().set_avance_version(avance.min(1.0));
                });
            }
        })?;
        // Pudo empezar alguna mientras tanto: reiniciar la cortaría.
        if self.quedan() > 0 {
            return Ok(false);
        }
        if cancelacion.cancelada() {
            return Err(ErrorApp::nuevo(Causa::Desconocida, "Cancelado"));
        }
        // El instalador espera a que la app se cierre y al terminar la vuelve a abrir.
        proceso::abrir_aparte(
            std::process::Command::new(&instalador).args(["/SILENT", "/ACTUALIZAR=si"]),
        )
        .map_err(|e| ErrorApp::nuevo(Causa::HerramientaFalla, e.to_string()))?;
        Ok(true)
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
            b.lista = None;
            b.en_espera = programas.is_none().then(|| enlace.clone());
            b.cancelacion.clone()
        };
        let limpio = enlace.clone();
        self.pintar(move |_, v| {
            let e = v.global::<Estado>();
            e.set_enlace(limpio.into());
            e.set_fallo(Fallo::default());
            e.set_copiado("".into());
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
                match info::consultar(&enlace, &programas, &app.cookies(), &cancelacion) {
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
                Ok(Some(Hallado::Video(video))) => app.mostrar_video(*video, &cancelacion),
                Ok(Some(Hallado::Lista(lista))) => app.mostrar_lista(lista, &cancelacion),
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
            b.lista_completa = info::lista_de(&video.url);
        }
        self.pintar(move |app, v| {
            let e = v.global::<Estado>();
            e.set_ofrece_lista(app.busqueda().lista_completa.is_some());
            app.mostrar_formatos(&e, true);
            e.set_musica(app.ajustes().musica);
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
        let Some(imagen) = miniatura.and_then(|url| leer_miniatura(&url)) else {
            return;
        };
        if cancelacion.cancelada() {
            return;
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

    fn mostrar_lista(self: &Arc<Self>, lista: Lista, cancelacion: &Cancelacion) {
        {
            let mut b = self.busqueda();
            if cancelacion.cancelada() {
                return;
            }
            b.lista = Some(lista.clone());
        }
        self.pintar(move |app, v| {
            let e = v.global::<Estado>();
            let videos: Vec<_> = lista
                .videos
                .iter()
                .map(|x| Elemento {
                    titulo: x.titulo.as_str().into(),
                    duracion: x.duracion.map(texto::duracion).unwrap_or_default().into(),
                    elegido: true,
                })
                .collect();
            let cuantos = if videos.len() == info::MAXIMO_LISTA {
                format!("Primeros {} videos", videos.len())
            } else {
                format!("{} videos", videos.len())
            };
            let detalle: Vec<_> = [lista.autor, cuantos]
                .into_iter()
                .filter(|t| !t.is_empty())
                .collect();
            app.mostrar_formatos(&e, true);
            e.set_musica(app.ajustes().musica);
            e.set_lista_titulo(lista.titulo.into());
            e.set_lista_detalle(detalle.join(" · ").into());
            e.set_elegidos(videos.len() as i32);
            e.set_lista(ModelRc::new(VecModel::from(videos)));
            e.set_busqueda(Busqueda::Coleccion);
        });
    }

    /// Calidades de video y de música para los tipos de archivo elegidos.
    fn calidades(&self, e: &Estado) -> [Vec<Calidad>; 2] {
        let contenedor = Contenedor::TODOS[e.get_contenedor().clamp(0, 2) as usize];
        let sonido = Sonido::TODOS[e.get_sonido().clamp(0, 4) as usize];
        match &self.busqueda().video {
            Some(v) => [
                calidades(&v.formatos, v.duracion, contenedor),
                calidades_audio(&v.formatos, v.duracion, sonido),
            ],
            None => [
                calidades_lista(contenedor),
                calidades_audio(&[], None, sonido),
            ],
        }
    }

    fn calidad_elegida(&self, e: &Estado) -> Option<Calidad> {
        let [videos, audios] = self.calidades(e);
        let mut calidad = if e.get_musica() {
            audios.into_iter().nth(e.get_audio_elegido() as usize)
        } else {
            videos.into_iter().nth(e.get_video_elegido() as usize)
        }?;
        calidad.pedido = calidad.pedido.con_caratula(e.get_caratula());
        Some(calidad)
    }

    /// Muestra las calidades del tipo de archivo elegido. Con un resultado
    /// nuevo se propone la habitual; si no, se conserva la que estaba marcada.
    fn mostrar_formatos(&self, e: &Estado, nuevo: bool) {
        let posibles = match &self.busqueda().video {
            Some(v) => contenedores(&v.formatos),
            None => Contenedor::TODOS.to_vec(),
        };
        if e.get_contenedor() as usize >= posibles.len() {
            e.set_contenedor(0);
        }
        if nuevo {
            let idiomas = match &self.busqueda().video {
                Some(v) => v.subtitulos.iter().map(|s| s.nombre.clone()).collect(),
                None => subtitulos::PARA_LISTAS
                    .map(|i| subtitulos::nombre(i, None))
                    .to_vec(),
            };
            let todos = std::iter::once("Sin subtítulos".to_owned()).chain(idiomas);
            let todos: Vec<SharedString> = todos.map(Into::into).collect();
            e.set_idiomas(ModelRc::new(VecModel::from(todos)));
            e.set_idioma(0);
            let duracion = self.busqueda().video.as_ref().and_then(|v| v.duracion);
            e.set_recortar(false);
            e.set_desde("0:00".into());
            e.set_hasta(duracion.map(texto::duracion).unwrap_or_default().into());
        }
        e.set_contenedores(nombres(posibles.iter().map(|c| c.extension())));
        e.set_sonidos(nombres(Sonido::TODOS.iter().map(|s| s.extension())));
        e.set_nota_video(Contenedor::TODOS[e.get_contenedor() as usize].nota().into());
        let sonido = Sonido::TODOS[e.get_sonido() as usize];
        e.set_nota_audio(sonido.nota().into());
        e.set_admite_caratula(sonido.admite_caratula());

        let ajustes = self.ajustes().clone();
        let elegir = |calidades: &[Calidad], antes: Option<Opcion>| {
            let misma = antes
                .filter(|_| !nuevo)
                .and_then(|o| calidades.iter().position(|c| o.nombre == c.nombre.as_str()));
            misma.unwrap_or_else(|| ajustes.elegir(calidades)) as i32
        };
        let [videos, audios] = self.calidades(e);
        let video = elegir(
            &videos,
            e.get_videos().row_data(e.get_video_elegido() as usize),
        );
        let audio = elegir(
            &audios,
            e.get_audios().row_data(e.get_audio_elegido() as usize),
        );
        let es_lista = self.busqueda().video.is_none();
        let pie = |c: &Calidad| match c.bytes {
            Some(b) => format!("Aprox. {}", texto::tamano(b)),
            None if !es_lista => "Tamaño desconocido".into(),
            None if c.pedido.es_audio() => "Por canción".into(),
            None => "Como máximo".into(),
        };
        e.set_videos(opciones(&videos, pie));
        e.set_audios(opciones(&audios, pie));
        e.set_video_elegido(video);
        e.set_audio_elegido(audio);
    }

    fn subtitulos_elegidos(&self, e: &Estado) -> Option<Eleccion> {
        let i = usize::try_from(e.get_idioma()).ok()?.checked_sub(1)?;
        if e.get_musica() {
            return None;
        }
        let idioma = match &self.busqueda().video {
            Some(v) => v.subtitulos.get(i)?.codigo.clone(),
            None => (*subtitulos::PARA_LISTAS.get(i)?).to_owned(),
        };
        Some(Eleccion {
            idioma,
            aparte: e.get_srt_aparte(),
        })
    }

    /// Fragmento pedido, o el motivo por el que no sirve lo escrito.
    fn recorte(&self, e: &Estado) -> Option<Result<Recorte, String>> {
        if !e.get_recortar() || !e.get_admite_recorte() {
            return None;
        }
        let duracion = self.busqueda().video.as_ref()?.duracion;
        Some(Recorte::leer(&e.get_desde(), &e.get_hasta(), duracion))
    }

    fn revisar_recorte(&self) {
        let Some(ventana) = self.ventana.upgrade() else {
            return;
        };
        let e = ventana.global::<Estado>();
        let recorte = self.recorte(&e);
        e.set_recorte_valido(!matches!(recorte, Some(Err(_))));
        let nota = match recorte {
            Some(Ok(r)) => format!(
                "Se guardará un fragmento de {}.",
                texto::duracion(r.segundos())
            ),
            Some(Err(motivo)) => motivo,
            None => String::new(),
        };
        e.set_nota_recorte(nota.into());
    }

    fn cambiar_formato(&self) {
        if let Some(ventana) = self.ventana.upgrade() {
            self.mostrar_formatos(&ventana.global::<Estado>(), false);
        }
    }

    fn buscar_lista(self: &Arc<Self>) {
        let lista = self.busqueda().lista_completa.clone();
        if let Some(enlace) = lista {
            self.buscar(enlace);
        }
    }

    /// Marca o desmarca los videos indicados; todos si no se indica ninguno.
    fn elegir(&self, cual: Option<usize>, marcar: Option<bool>) {
        let Some(ventana) = self.ventana.upgrade() else {
            return;
        };
        let e = ventana.global::<Estado>();
        let lista = e.get_lista();
        for i in 0..lista.row_count() {
            if cual.is_none_or(|c| c == i)
                && let Some(mut x) = lista.row_data(i)
            {
                x.elegido = marcar.unwrap_or(!x.elegido);
                lista.set_row_data(i, x);
            }
        }
        e.set_elegidos(lista.iter().filter(|x| x.elegido).count() as i32);
    }

    fn descargar_lista(self: &Arc<Self>) {
        let Some(ventana) = self.ventana.upgrade() else {
            return;
        };
        let e = ventana.global::<Estado>();
        let Some(lista) = self.busqueda().lista.clone() else {
            return;
        };
        let Some(calidad) = self.calidad_elegida(&e) else {
            return;
        };
        let subtitulos = self.subtitulos_elegidos(&e);
        let ahora = chrono::Utc::now().timestamp_millis();
        // Cada lista queda en su propia carpeta, que se crea al empezar.
        let destino = self
            .ajustes()
            .carpeta
            .join(nombre_archivo(&lista.titulo, 60));
        let tareas: Vec<_> = lista
            .videos
            .into_iter()
            .zip(e.get_lista().iter())
            .enumerate()
            .filter(|(_, (_, x))| x.elegido)
            .map(|(i, (video, _))| {
                let tarea = Tarea {
                    id: format!("{ahora}-{i:03}"),
                    url: video.url,
                    titulo: video.titulo,
                    autor: lista.autor.clone(),
                    duracion: video.duracion,
                    calidad: nombre_calidad(&calidad),
                    pedido: calidad.pedido.clone(),
                    bytes: None,
                    destino: destino.clone(),
                    miniatura: video.miniatura,
                    subtitulos: subtitulos.clone(),
                    recorte: None,
                };
                (tarea, None)
            })
            .collect();
        if !tareas.is_empty() {
            self.cambiar_cola(|c| c.agregar(tareas));
            e.set_pagina(1);
        }
    }

    fn limpiar(self: &Arc<Self>) {
        let mut b = self.busqueda();
        b.cancelacion.cancelar();
        b.en_espera = None;
        b.video = None;
        b.lista = None;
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
        let Some(video) = self.busqueda().video.clone() else {
            return;
        };
        let Some(calidad) = self.calidad_elegida(&e) else {
            return;
        };
        let recorte = match self.recorte(&e) {
            Some(Err(_)) => return,
            Some(Ok(r)) => Some(r),
            None => None,
        };
        let mut nombre = nombre_calidad(&calidad);
        let mut bytes = calidad.bytes;
        if let Some(r) = recorte {
            nombre.push_str(&format!(
                " · {} a {}",
                texto::duracion(r.desde),
                texto::duracion(r.hasta)
            ));
            let parte = video.duracion.map(|d| r.segundos() / d);
            bytes = bytes.zip(parte).map(|(b, p)| (b as f64 * p) as u64);
        }
        let tarea = Tarea {
            id: chrono::Utc::now().timestamp_millis().to_string(),
            url: video.url,
            titulo: video.titulo,
            autor: video.autor,
            duracion: video.duracion,
            calidad: nombre,
            pedido: calidad.pedido,
            bytes,
            destino: self.ajustes().carpeta.clone(),
            miniatura: video.miniatura,
            subtitulos: self.subtitulos_elegidos(&e).filter(|_| recorte.is_none()),
            recorte,
        };
        self.cambiar_cola(|c| c.agregar([(tarea, Some(video.json))]));
    }

    fn cola(&self) -> MutexGuard<'_, Cola> {
        self.cola.lock().unwrap()
    }

    /// Cambia la cola, arranca lo que ahora quepa y lo muestra.
    fn cambiar_cola(self: &Arc<Self>, cambio: impl FnOnce(&mut Cola)) {
        let simultaneas = self.ajustes().simultaneas;
        let arranques = {
            let mut cola = self.cola();
            cambio(&mut cola);
            cola.tomar(simultaneas)
        };
        self.pintar_cola();
        for arranque in arranques {
            let app = self.clone();
            thread::spawn(move || app.correr(arranque));
        }
    }

    fn correr(self: &Arc<Self>, arranque: Arranque) {
        let Arranque {
            mut tarea,
            json,
            cancelacion,
        } = arranque;
        // La carpeta de una lista se crea aquí. Si falta el disco o la carpeta
        // principal, se usa la que esté configurada ahora.
        if !tarea.destino.is_dir()
            && std::fs::create_dir(&tarea.destino).is_err()
            && !tarea.destino.is_dir()
        {
            tarea.destino = self.ajustes().carpeta.clone();
        }
        self.guardar_miniatura(&tarea);
        let r = tarea::ejecutar(
            &tarea,
            json.as_deref(),
            self.as_ref(),
            &cancelacion,
            |evento| self.mostrar_evento(&tarea.id, evento),
        );
        self.terminar(tarea, r);
    }

    /// Sin miniatura, el historial sigue funcionando.
    fn guardar_miniatura(&self, tarea: &Tarea) {
        let ruta = self.historial().miniatura(&tarea.id);
        let Some(url) = tarea.miniatura.clone().filter(|_| !ruta.exists()) else {
            return;
        };
        thread::spawn(move || {
            if let (Some(imagen), Some(carpeta)) = (leer_miniatura(&url), ruta.parent()) {
                let _ = std::fs::create_dir_all(carpeta);
                let _ = image::DynamicImage::from(imagen)
                    .thumbnail(320, 320)
                    .save(&ruta);
            }
        });
    }

    /// Lleva la cola a la pantalla tocando solo las filas que cambiaron.
    fn pintar_cola(self: &Arc<Self>) {
        self.pintar(|app, v| {
            let filas: Vec<Trabajo> = app.cola().trabajos().iter().map(fila_de_cola).collect();
            let e = v.global::<Estado>();
            e.set_resumen(resumen(&filas));
            let actual = e.get_cola();
            let mismas = actual.row_count() == filas.len()
                && actual.iter().zip(&filas).all(|(a, b)| a.id == b.id);
            if !mismas {
                e.set_cola(ModelRc::new(VecModel::from(filas)));
                return;
            }
            for (i, fila) in filas.into_iter().enumerate() {
                if actual.row_data(i).as_ref() != Some(&fila) {
                    actual.set_row_data(i, fila);
                }
            }
        });
    }

    fn mostrar_evento(self: &Arc<Self>, id: &str, evento: Evento) {
        let (detalle, avance, medida) = match evento {
            Evento::Preparando => ("Conectando…".to_owned(), None, false),
            Evento::Recortando => ("Descargando la parte elegida…".to_owned(), None, false),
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
        self.cola().mostrar(id, |vista| {
            vista.detalle = detalle;
            vista.medida = medida;
            if let Some(avance) = avance {
                vista.avance = avance;
            }
        });
        self.pintar_cola();
    }

    fn terminar(self: &Arc<Self>, tarea: Tarea, resultado: Resultado<Final>) {
        let id = tarea.id.clone();
        let titulo = tarea.titulo.clone();
        match resultado {
            Ok(Final::Completa {
                archivo,
                bytes,
                sin_subtitulos,
            }) => {
                let detalle = format!(
                    "Terminada{} · {} · {}",
                    if sin_subtitulos {
                        " sin subtítulos (no disponibles)"
                    } else {
                        ""
                    },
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
                self.cambiar_cola(|c| {
                    c.mostrar(&id, |v| {
                        v.detalle = detalle;
                        v.avance = 1.0;
                        v.medida = true;
                    });
                    c.terminar(&id, cola::Estado::Completa, Some(archivo.clone()));
                });
                // Con varias en cola, la carpeta se abre una sola vez, al final.
                self.anotar_final(&titulo, true);
                if self.quedan() == 0 && self.ajustes().abrir_carpeta {
                    let _ = sistema::abrir_carpeta(&archivo);
                }
            }
            Ok(Final::Cancelada) => {
                self.cambiar_cola(|c| c.terminar(&id, cola::Estado::Detenida, None));
                // Quien acaba de detenerla está mirando la app: no hace falta avisar.
                if self.quedan() == 0 {
                    *self.tanda.lock().unwrap() = Tanda::default();
                }
            }
            Err(error) => {
                self.errores.anotar(
                    "descarga",
                    &error,
                    &[&tarea.titulo, &tarea.autor, &tarea.url],
                );
                self.cambiar_cola(|c| {
                    c.mostrar(&id, |v| {
                        v.detalle = format!("{}. {}", error.titulo(), error.solucion());
                        v.tecnico = detalles(&error);
                    });
                    c.terminar(&id, cola::Estado::Fallida, None);
                    // Insistir con las demás solo alargaría el bloqueo.
                    if error.causa.bloquea_el_sitio() {
                        c.pausar_sitio(&tarea.url, "el sitio pidió esperar. Reanúdala más tarde.");
                    }
                });
                self.anotar_final(&titulo, false);
            }
        }
    }

    /// Quita una descarga; si no terminó, borra lo que había bajado.
    fn descartar(self: &Arc<Self>, id: &str) {
        let mut quitado = None;
        self.cambiar_cola(|c| quitado = c.quitar(id));
        let Some(trabajo) = quitado.filter(|t| t.estado != cola::Estado::Completa) else {
            return;
        };
        let _ = std::fs::remove_file(self.historial().miniatura(id));
        thread::spawn(move || trabajo.tarea.descartar());
    }

    fn abrir_de_la_cola(self: &Arc<Self>, id: &str, abrir: fn(&std::path::Path) -> Resultado<()>) {
        let archivo = self.cola().archivo(id);
        if let Some(archivo) = archivo {
            self.abrir(archivo, abrir);
        }
    }

    /// Los fallos al abrir se explican en la ventana de detalles.
    fn abrir(self: &Arc<Self>, archivo: PathBuf, abrir: fn(&std::path::Path) -> Resultado<()>) {
        let app = self.clone();
        thread::spawn(move || {
            if let Err(e) = abrir(&archivo) {
                app.explicar(&e);
            }
        });
    }

    fn explicar(self: &Arc<Self>, e: &ErrorApp) {
        self.errores.anotar("aviso", e, &[]);
        let texto = format!("{}\n{}\n\n{}", e.titulo(), e.solucion(), e.detalles);
        self.pintar(move |_, v| v.global::<Estado>().set_detalles(texto.into()));
    }

    fn abrir_registro(self: &Arc<Self>) {
        let ruta = self.errores.ruta().to_owned();
        if ruta.is_file() {
            self.abrir(ruta, sistema::abrir_archivo);
        } else {
            self.pintar(|_, v| {
                v.global::<Estado>()
                    .set_aviso_registro("Todavía no hay ningún error anotado.".into());
            });
        }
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
        e.set_caratula(a.caratula);
        e.set_simultaneas(a.simultaneas as i32);
        e.set_limite(a.limite as i32);
        e.set_ofrece_enlaces(a.ofrecer_enlaces);
        e.set_avisa_al_terminar(a.avisar_al_terminar);
        e.set_apariencia(a.apariencia as i32);
        e.set_abre_carpeta(a.abrir_carpeta);
        e.set_actualiza_solo(a.actualizar_ytdlp);
        let (cookies, archivo) = match &a.cookies {
            Cookies::Ninguna => (0, String::new()),
            Cookies::Firefox => (1, String::new()),
            Cookies::Archivo(ruta) => (2, ruta.display().to_string()),
        };
        e.set_cookies(cookies);
        e.set_cookies_archivo(archivo.into());
        e.set_busca_versiones(a.buscar_versiones);
        e.set_instalable(sistema::es_instalada());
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
            a.caratula = e.get_caratula();
            a.simultaneas = e.get_simultaneas().clamp(1, 4) as usize;
            a.limite = e.get_limite().max(0) as u32;
            a.ofrecer_enlaces = e.get_ofrece_enlaces();
            a.avisar_al_terminar = e.get_avisa_al_terminar();
            a.apariencia = match e.get_apariencia() {
                1 => Apariencia::Clara,
                2 => Apariencia::Oscura,
                _ => Apariencia::Sistema,
            };
            a.abrir_carpeta = e.get_abre_carpeta();
            a.actualizar_ytdlp = e.get_actualiza_solo();
            a.buscar_versiones = e.get_busca_versiones();
        });
        self.aplicar_colores(&ventana);
        // Puede que ahora quepan más descargas a la vez.
        self.cambiar_cola(|_| {});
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

    fn elegir_cookies(self: &Arc<Self>, cual: i32) {
        let elegidas = match cual {
            0 => Cookies::Ninguna,
            1 => Cookies::Firefox,
            _ => return self.elegir_archivo_de_cookies(),
        };
        self.cambiar_ajustes(|a| a.cookies = elegidas);
        self.pintar(|app, v| app.mostrar_ajustes(v));
    }

    fn elegir_archivo_de_cookies(self: &Arc<Self>) {
        let Some(ventana) = self.ventana.upgrade() else {
            return;
        };
        let dialogo = rfd::FileDialog::new()
            .set_title("Elige tu archivo cookies.txt")
            .add_filter("Archivo de cookies", &["txt"])
            .set_parent(&ventana.window().window_handle());
        let app = self.clone();
        thread::spawn(move || {
            if let Some(archivo) = dialogo.pick_file() {
                match cookies::comprobar(&archivo) {
                    Ok(()) => app.cambiar_ajustes(|a| a.cookies = Cookies::Archivo(archivo)),
                    Err(e) => app.explicar(&e),
                }
            }
            // Si no se eligió nada, la pantalla vuelve a lo que había.
            app.pintar(|app, v| app.mostrar_ajustes(v));
        });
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

/// Un fallo interno no se ve en pantalla: al menos queda anotado.
fn anotar_interrupciones(errores: Arc<registro::Registro>) {
    let anterior = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |interrupcion| {
        errores.anotar_interrupcion(&interrupcion.to_string().replace('\n', " "));
        anterior(interrupcion);
    }));
}

impl Tanda {
    fn mensaje(&self) -> (String, String) {
        let titulo = match (self.completas, self.fallidas) {
            (1, 0) => "Descarga terminada".to_owned(),
            (0, 1) => "No se pudo descargar".to_owned(),
            (n, 0) => format!("{n} descargas terminadas"),
            (n, f) => {
                return (
                    "La cola terminó".to_owned(),
                    format!("Terminadas: {n}. Con problemas: {f}."),
                );
            }
        };
        (titulo, self.ultima.clone())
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

/// Tipos de archivo, tal como se leen en pantalla.
fn nombres<'a>(extensiones: impl Iterator<Item = &'a str>) -> ModelRc<SharedString> {
    let lista: Vec<_> = extensiones.map(|e| e.to_uppercase().into()).collect();
    ModelRc::new(VecModel::from(lista))
}

fn opciones(calidades: &[Calidad], pie: impl Fn(&Calidad) -> String) -> ModelRc<Opcion> {
    let lista: Vec<_> = calidades
        .iter()
        .map(|c| Opcion {
            nombre: c.nombre.as_str().into(),
            tamano: pie(c).into(),
        })
        .collect();
    ModelRc::new(VecModel::from(lista))
}

fn leer_miniatura(url: &str) -> Option<RgbImage> {
    if !url.starts_with("http") {
        return None;
    }
    let bytes = red::leer_bytes(url, MINIATURA_MAXIMA).ok()?;
    let imagen = image::load_from_memory(&bytes).ok()?;
    Some(imagen.thumbnail(640, 640).into_rgb8())
}

fn nombre_calidad(calidad: &Calidad) -> String {
    format!(
        "{} · {}",
        calidad.pedido.extension().to_uppercase(),
        calidad.nombre
    )
}

fn fila_de_cola(t: &cola::Trabajo) -> Trabajo {
    Trabajo {
        id: t.tarea.id.as_str().into(),
        titulo: t.tarea.titulo.as_str().into(),
        calidad: t.tarea.calidad.as_str().into(),
        detalle: t.vista.detalle.as_str().into(),
        tecnico: t.vista.tecnico.as_str().into(),
        avance: t.vista.avance,
        medida: t.vista.medida,
        estado: match t.estado {
            cola::Estado::EnEspera => Descarga::Espera,
            cola::Estado::Activa => Descarga::Activa,
            cola::Estado::Detenida => Descarga::Detenida,
            cola::Estado::Fallida => Descarga::Fallida,
            cola::Estado::Completa => Descarga::Completa,
        },
    }
}

fn resumen(filas: &[Trabajo]) -> Resumen {
    let contar = |estado| filas.iter().filter(|f| f.estado == estado).count();
    let activas = contar(Descarga::Activa);
    let en_espera = contar(Descarga::Espera);
    let por_reanudar = contar(Descarga::Detenida) + contar(Descarga::Fallida);
    let completas = contar(Descarga::Completa);
    let partes: Vec<String> = [
        (activas, "descargando"),
        (en_espera, "en espera"),
        (contar(Descarga::Detenida), "por continuar"),
        (contar(Descarga::Fallida), "con problemas"),
        (
            completas,
            if completas == 1 {
                "terminada"
            } else {
                "terminadas"
            },
        ),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, que)| format!("{n} {que}"))
    .collect();
    let suma: f32 = filas.iter().map(|f| f.avance).sum();
    Resumen {
        texto: partes.join(" · ").into(),
        avance: suma / filas.len().max(1) as f32,
        en_curso: (activas + en_espera) as i32,
        por_reanudar: por_reanudar as i32,
        completas: completas as i32,
    }
}

fn detalles(error: &ErrorApp) -> String {
    format!(
        "{}\n\nMicrocer Downloader {}\n\n{}",
        error.titulo(),
        env!("CARGO_PKG_VERSION"),
        error.detalles
    )
}
