//! El icono junto al reloj, que deja la app abierta al cerrar la ventana.

use std::cell::RefCell;

use slint::CloseRequestResponse;

use crate::Bandeja;

use super::*;

thread_local! {
    /// Solo existe con la opción activa. Como todo lo de Slint, vive en el
    /// hilo de la interfaz.
    static BANDEJA: RefCell<Option<Bandeja>> = const { RefCell::new(None) };
}

impl App {
    /// Pone o quita el icono según los ajustes.
    pub(super) fn aplicar_bandeja(self: &Arc<Self>, ventana: &Ventana) {
        let activa = self.ajustes().bandeja;
        BANDEJA.with_borrow_mut(|bandeja| {
            if !activa {
                *bandeja = None;
            } else if bandeja.is_none() {
                match self.crear_bandeja() {
                    Ok(nueva) => *bandeja = Some(nueva),
                    // Sin icono, la X cierra la app como siempre.
                    Err(e) => {
                        let e = ErrorApp::nuevo(Causa::Desconocida, e.to_string());
                        self.errores.anotar("bandeja", &e, &[]);
                    }
                }
            }
        });
        mostrar_resumen(&ventana.global::<Estado>().get_resumen());
    }

    fn crear_bandeja(self: &Arc<Self>) -> Result<Bandeja, slint::PlatformError> {
        let bandeja = Bandeja::new()?;
        let app = self.clone();
        bandeja.on_abrir(move || app.mostrar_ventana());
        let app = self.clone();
        bandeja.on_pausar_todo(move || app.cambiar_cola(Cola::detener_todo));
        let app = self.clone();
        bandeja.on_reanudar_todo(move || app.cambiar_cola(Cola::reanudar_todo));
        bandeja.on_salir(|| drop(slint::quit_event_loop()));
        bandeja.show()?;
        Ok(bandeja)
    }

    /// Sin el icono, cerrar la ventana cierra la app: antes se pregunta si eso
    /// dejaría descargas sin terminar.
    pub(super) fn vigilar_cierre(self: &Arc<Self>, ventana: &Ventana) {
        let app = self.clone();
        ventana.window().on_close_requested(move || {
            let con_icono = BANDEJA.with_borrow(Option::is_some);
            let Some(ventana) = app.ventana.upgrade().filter(|_| !con_icono) else {
                return CloseRequestResponse::HideWindow;
            };
            let e = ventana.global::<Estado>();
            // Quien insiste con la X ya ha decidido.
            if e.get_cerrando() || e.get_resumen().en_curso == 0 {
                return CloseRequestResponse::HideWindow;
            }
            e.set_cerrando(true);
            // Se pudo cerrar desde la barra de tareas, con la ventana minimizada.
            app.mostrar_ventana();
            CloseRequestResponse::KeepWindowShown
        });
    }

    /// Trae la ventana al frente, esté oculta, minimizada o detrás de otras.
    pub(super) fn mostrar_ventana(self: &Arc<Self>) {
        self.pintar(|_, v| {
            let _ = v.show();
            v.window().with_winit_window(|w| {
                w.set_minimized(false);
                w.focus_window();
            });
        });
    }
}

pub(super) fn mostrar_resumen(resumen: &Resumen) {
    BANDEJA.with_borrow(|bandeja| {
        if let Some(bandeja) = bandeja {
            bandeja.set_resumen(resumen.clone());
        }
    });
}
