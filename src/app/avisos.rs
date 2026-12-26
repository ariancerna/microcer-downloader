//! Lo que la app cuenta al usuario: errores, notificaciones y enlaces copiados.

use super::*;

/// Descargas terminadas desde la última vez que la cola quedó vacía.
#[derive(Default)]
pub(super) struct Tanda {
    completas: usize,
    fallidas: usize,
    ultima: String,
}

impl App {
    pub(super) fn mostrar_fallo(self: &Arc<Self>, error: ErrorApp) {
        self.errores.anotar("aviso", &error, &[]);
        self.pintar(move |app, v| {
            v.global::<Estado>().set_fallo(fallo(&error));
            *app.fallo.lock().unwrap() = Some(error);
        });
    }

    pub(super) fn explicar(self: &Arc<Self>, e: &ErrorApp) {
        self.errores.anotar("aviso", e, &[]);
        let texto = format!("{}\n{}\n\n{}", e.titulo(), e.solucion(), e.detalles);
        self.pintar(move |_, v| v.global::<Estado>().set_detalles(texto.into()));
    }

    pub(super) fn abrir_registro(self: &Arc<Self>) {
        let ruta = self.errores.ruta().to_owned();
        if ruta.is_file() {
            self.abrir(ruta, sistema::abrir_archivo);
        } else {
            self.pintar(|_, v| {
                v.global::<Estado>().set_aviso_registro(
                    tr!(
                        "Todavía no hay ningún error anotado.",
                        "No errors have been logged yet."
                    )
                    .into(),
                );
            });
        }
    }

    pub(super) fn vigilar_ventana(self: &Arc<Self>, ventana: &Ventana) {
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
                winit::event::WindowEvent::HoveredFile(_) => {
                    app.pintar(|_, v| v.global::<Estado>().set_soltando(true));
                    return EventResult::Propagate;
                }
                winit::event::WindowEvent::HoveredFileCancelled => {
                    app.pintar(|_, v| v.global::<Estado>().set_soltando(false));
                    return EventResult::Propagate;
                }
                winit::event::WindowEvent::DroppedFile(ruta) => {
                    app.pintar(|_, v| v.global::<Estado>().set_soltando(false));
                    let (app, ruta) = (app.clone(), ruta.clone());
                    thread::spawn(move || app.abrir_enlaces(&ruta));
                    return EventResult::Propagate;
                }
                _ => return EventResult::Propagate,
            }
            // Windows devuelve la barra de título a sus colores con algunos cambios.
            app.pintar(|app, v| app.aplicar_colores(v));
            EventResult::Propagate
        });
    }

    pub(super) fn aplicar_colores(&self, ventana: &Ventana) {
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
    pub(super) fn ofrecer_enlace(self: &Arc<Self>) {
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
    pub(super) fn anotar_final(self: &Arc<Self>, titulo: &str, completa: bool) {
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
        if self.ajustes().avisar_al_terminar {
            let (titulo, texto) = tanda.mensaje();
            self.notificar(titulo, texto);
        }
    }

    /// Con la ventana a la vista no hace falta: el usuario ya lo está viendo.
    pub(super) fn notificar(self: &Arc<Self>, titulo: String, texto: String) {
        if self.en_uso.load(Ordering::Relaxed) {
            return;
        }
        self.pintar(move |_, v| {
            use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            let manija = v.window().window_handle();
            if let Ok(RawWindowHandle::Win32(w)) = manija.window_handle().map(|m| m.as_raw()) {
                let ventana = w.hwnd.get();
                thread::spawn(move || sistema::notificar(ventana, &titulo, &texto));
            }
        });
    }
}

/// Un fallo interno no se ve en pantalla: al menos queda anotado.
pub(super) fn anotar_interrupciones(errores: Arc<registro::Registro>) {
    let anterior = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |interrupcion| {
        errores.anotar_interrupcion(&interrupcion.to_string().replace('\n', " "));
        anterior(interrupcion);
    }));
}

impl Tanda {
    fn mensaje(&self) -> (String, String) {
        let titulo = match (self.completas, self.fallidas) {
            (1, 0) => tr!("Descarga terminada", "Download finished").to_owned(),
            (0, 1) => tr!("No se pudo descargar", "Download failed").to_owned(),
            (n, 0) => trf!("{n} descargas terminadas", "{n} downloads finished"),
            (n, f) => {
                return (
                    tr!("La cola terminó", "The queue finished").to_owned(),
                    trf!(
                        "Terminadas: {n}. Con problemas: {f}.",
                        "Finished: {n}. With problems: {f}."
                    ),
                );
            }
        };
        (titulo, self.ultima.clone())
    }
}

pub(super) fn fallo(error: &ErrorApp) -> Fallo {
    Fallo {
        visible: true,
        titulo: error.titulo().into(),
        solucion: error.solucion().into(),
        detalles: detalles(error).into(),
        reintentable: true,
    }
}

pub(super) fn detalles(error: &ErrorApp) -> String {
    format!(
        "{}\n\nMicrocer Downloader {}\n\n{}",
        error.titulo(),
        env!("CARGO_PKG_VERSION"),
        error.detalles
    )
}
