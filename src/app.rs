//! Une la interfaz con la lógica. Todo lo lento ocurre en otros hilos y vuelve
//! a la interfaz con [`App::pintar`].

mod ajustes;
mod avisos;
mod bandeja;
mod busqueda;
mod canales;
mod cola;
mod componentes;
mod energia;
mod formatos;
mod historial;
mod hora;
mod perfiles;
mod versiones;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Instant;

use image::RgbImage;
use microcer::actualizador::{self, Actualizador, Version};
use microcer::ajustes::{Ajustes, Apariencia};
use microcer::canales::Canales;
use microcer::cola::{Arranque, Cola};
use microcer::cookies::{self, Cookies};
use microcer::descarga::formatos::{
    Calidad, Contenedor, Pedido, Sonido, calidades, calidades_audio, calidades_lista, contenedores,
    sin_imagen, sin_sonido,
};
use microcer::descarga::info::{self, Hallado, Lista, Video};
use microcer::descarga::nombres::Modelo;
use microcer::descarga::recorte::Recorte;
use microcer::descarga::reservas::Reservas;
use microcer::descarga::subtitulos::{self, Eleccion};
use microcer::descarga::tarea::{
    self, Entorno, Evento, Falta, Final, RENOVACIONES, Tarea, nombre_archivo,
};
use microcer::enlaces::{self, Leidos};
use microcer::errores::{Causa, ErrorApp, Resultado};
use microcer::herramientas::{Actualizacion, Herramientas, Programas, es_diaria};
use microcer::historial::{Entrada, Hecho, Historial, identidad};
use microcer::horario::{self, Horario};
use microcer::idioma::{Frase, Idioma, es_ingles};
use microcer::proceso::{self, Cancelacion};
use microcer::registro;
use microcer::reintentos::Reintentos;
use microcer::tanda::Tanda;
use microcer::{almacen, red, sistema, texto, tr, trf};
use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
use slint::{
    ComponentHandle, Image, Model, ModelExt, ModelRc, Rgb8Pixel, SharedPixelBuffer, SharedString,
    VecModel, Weak,
};

use crate::{
    Busqueda, Carpeta, Descarga, Elemento, Estado, Fallo, Ficha, FilaCanal, Novedad, Opcion,
    Programa, Registro, Resumen, Tema, Trabajo, Ventana,
};
use avisos::{anotar_interrupciones, detalles, fallo};
use busqueda::{Hallazgo, leer_miniatura, sin_adornos};
use formatos::nombre_calidad;
use historial::Fila;
use versiones::hay_version;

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
    /// El historial listo para la pantalla, sin filtrar.
    filas: Mutex<Vec<Fila>>,
    cola: Mutex<Cola>,
    reservas: Reservas,
    canales: Mutex<Canales>,
    /// Hay una revisión de los canales en marcha.
    revisando: AtomicBool,
    busqueda: Mutex<Hallazgo>,
    /// Ya hay un temporizador pendiente de la hora de la cola.
    vigilando: AtomicBool,
    /// La cola acabó por sí misma y descargó todo lo que se podía.
    cumplida: AtomicBool,
    /// La ventana es la que el usuario está usando.
    en_uso: AtomicBool,
    /// Último enlace copiado que se ofreció, para no insistir con él.
    ofrecido: Mutex<String>,
    tanda: Mutex<Tanda>,
    /// Error a la vista, por si hay que volver a escribirlo en otro idioma.
    fallo: Mutex<Option<ErrorApp>>,
}

/// Las descargas usan las cookies que estén elegidas en cada momento.
impl Entorno for App {
    fn programas(&self) -> Option<Programas> {
        self.herramientas.programas()
    }

    fn renovar(&self, usado: &Path, cancelacion: &Cancelacion) -> Resultado<bool> {
        self.herramientas.renovar(usado, cancelacion)
    }

    fn reparar(&self, desde: Instant, cancelacion: &Cancelacion) -> Resultado<bool> {
        self.herramientas.reparar(desde, cancelacion)
    }

    fn apartar(&self, tarea: &Tarea) -> Option<Falta> {
        self.reservas.apartar(tarea)
    }

    fn cookies(&self) -> Cookies {
        self.ajustes().cookies.clone()
    }

    /// yt-dlp solo sabe limitar cada descarga: el total se reparte entre las
    /// que van a coincidir.
    fn limite(&self) -> u32 {
        let (limite, simultaneas) = {
            let a = self.ajustes();
            (a.limite, a.simultaneas)
        };
        limite.div_ceil(self.quedan().clamp(1, simultaneas.max(1)) as u32)
    }
}

pub fn iniciar(ventana: &Ventana, llamadas: sistema::Llamadas) {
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
        filas: Mutex::default(),
        cola: Mutex::new(Cola::abrir(&datos, chrono::Utc::now().timestamp())),
        reservas: Reservas::default(),
        canales: Mutex::new(Canales::abrir(&datos)),
        revisando: AtomicBool::new(false),
        busqueda: Mutex::default(),
        vigilando: AtomicBool::new(false),
        cumplida: AtomicBool::new(false),
        en_uso: AtomicBool::new(false),
        ofrecido: Mutex::default(),
        tanda: Mutex::default(),
        fallo: Mutex::default(),
        datos,
    });
    cookies::limpiar_copias();
    app.aplicar_idioma();
    app.actualizar_perfiles();
    app.conectar(ventana);
    app.mostrar_ajustes(ventana);
    app.aplicar_colores(ventana);
    app.aplicar_bandeja(ventana);
    app.pintar_cola();
    app.vigilar_hora();
    app.vigilar_ventana(ventana);
    app.vigilar_cierre(ventana);
    app.ofrecer_enlace();
    let otra = app.clone();
    thread::spawn(move || {
        while llamadas.esperar() {
            otra.mostrar_ventana();
        }
    });
    if app.herramientas.programas().is_none() {
        app.preparar();
    } else {
        app.buscar_actualizacion(false);
    }
    app.buscar_version(false);
    app.vigilar_canales();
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
        al!(on_pegar, |app| app.pegar());
        al!(on_abrir_enlaces, |app| app.elegir_archivo_de_enlaces());
        al!(on_limpiar, |app| app.limpiar());
        al!(on_reintentar, |app| app.reintentar());
        al!(on_cambiar_carpeta, |app, cual| app.cambiar_carpeta(cual));
        al!(on_descargar, |app| app.descargar(None));
        al!(on_cambiar_formato, |app| app.cambiar_formato());
        al!(on_aplicar_perfil, |app, cual| app.aplicar_perfil(cual));
        al!(on_guardar_perfil, |app, nombre| app.guardar_perfil(&nombre));
        al!(on_borrar_perfil, |app, cual| app.borrar_perfil(cual));
        al!(on_renombrar_perfil, |app, cual, nombre| app
            .renombrar_perfil(cual, &nombre));
        let app = self.clone();
        estado.on_nombre_libre(move |cual, nombre| app.nombre_libre(cual, &nombre));
        al!(on_revisar_perfil, |app| app.revisar_perfil());
        let app = self.clone();
        estado.on_existe_perfil(move |nombre| app.existe_perfil(&nombre));
        al!(on_revisar_recorte, |app| app.revisar_recorte());
        al!(on_buscar_lista, |app| app.buscar_lista());
        al!(on_elegir, |app, i| app.elegir(Some(i as usize), None));
        al!(on_elegir_todos, |app, si| app.elegir(None, Some(si)));
        al!(on_quitar_repetidos, |app| app.quitar_repetidos());
        al!(on_descargar_lista, |app| app.descargar_lista(None));
        al!(on_hacer_ya, |app| app.hacer_ya());
        al!(on_priorizar, |app, id| app
            .cambiar_cola(|c| c.priorizar(&id)));
        al!(on_pausar, |app, id| app.detener(|c| c.detener(&id)));
        al!(on_pausar_todo, |app| app.detener(Cola::detener_todo));
        al!(on_reanudar, |app, id| app.cambiar_cola(|c| c.reanudar(&id)));
        al!(on_reanudar_todo, |app| app
            .cambiar_cola(Cola::reanudar_todo));
        al!(on_elegir_hora, |app, para| app.elegir_hora(para));
        al!(on_programar, |app, que, h, m| app
            .programar(que, h as u32, m as u32));
        al!(on_quitar_hora, |app| app.detener(Cola::quitar_horario));
        al!(on_empezar_ya, |app| app.cambiar_cola(Cola::empezar));
        estado.on_decir_hora(|h, m| hora::decir(h as u32, m as u32).into());
        al!(on_descartar, |app, id| app.descartar(&id));
        al!(on_descartar_todo, |app| app.descartar_todo());
        al!(on_quitar_completas, |app| app
            .cambiar_cola(Cola::quitar_completas));
        al!(on_abrir_descarga, |app, id| app
            .abrir_de_la_cola(&id, sistema::abrir_archivo));
        al!(on_abrir_carpeta_descarga, |app, id| app
            .abrir_de_la_cola(&id, sistema::abrir_carpeta));
        al!(on_cargar_historial, |app| app.cargar_historial());
        al!(on_filtrar_historial, |app| app.filtrar_historial());
        al!(on_abrir, |app, id| app
            .abrir_del_historial(&id, sistema::abrir_archivo));
        al!(on_abrir_carpeta, |app, id| app
            .abrir_del_historial(&id, sistema::abrir_carpeta));
        al!(on_quitar, |app, id| app
            .cambiar_historial(|h| h.quitar(&id)));
        al!(on_vaciar_historial, |app| app
            .cambiar_historial(Historial::vaciar));
        al!(on_seguir_canal, |app, enlace| app.seguir_canal(&enlace));
        al!(on_dejar_canal, |app, id| app
            .cambiar_canales(|c| c.dejar(&id)));
        al!(on_cambiar_canal, |app, id, si| app
            .cambiar_canales(|c| c.poner_descarga(&id, si)));
        al!(on_revisar_canales, |app| app.revisar_ahora());
        al!(on_cambiar_cortos, |app, si| app
            .cambiar_canales(|c| c.poner_cortos(si)));
        al!(on_abrir_novedad, |app, id| app.abrir_novedad(&id));
        al!(on_quitar_novedad, |app, id| app
            .cambiar_canales(|c| c.quitar(&id)));
        al!(on_quitar_novedades, |app| app
            .cambiar_canales(Canales::quitar_todas));
        al!(on_guardar_ajustes, |app| app.leer_ajustes());
        al!(on_elegir_cookies, |app, cual| app.elegir_cookies(cual));
        al!(on_buscar_version, |app| app.buscar_version(true));
        al!(on_instalar_version, |app| app.instalar_version());
        al!(on_cancelar_version, |app| app.nueva().1.cancelar());
        al!(on_posponer_version, |app| app.posponer_version());
        al!(on_abrir_registro, |app| app.abrir_registro());
        estado.on_salir(|| drop(slint::quit_event_loop()));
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
}
