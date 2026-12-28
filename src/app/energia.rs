//! Lo que pasa con el equipo mientras hay descargas y cuando se acaban.

use std::time::Duration;

use microcer::energia::{self, Accion};

use super::*;

/// Segundos para arrepentirse antes de suspender o apagar.
const AVISO: i32 = 60;

impl App {
    /// Se llama en el hilo de la interfaz cada vez que cambia la cola.
    pub(super) fn cuidar_equipo(self: &Arc<Self>, e: &Estado, antes: i32, ahora: i32) {
        if (antes > 0) == (ahora > 0) {
            return;
        }
        energia::mantener_despierto(ahora > 0);
        if ahora > 0 {
            // Hay algo nuevo por descargar: ya no toca.
            e.set_cuenta_atras(0);
            return;
        }
        let elegida = e.get_al_terminar();
        e.set_al_terminar(0);
        // Si alguien la detuvo, ese alguien está delante; y si quedó trabajo a
        // medias, apagar solo retrasaría que se arregle.
        if self.cumplida.swap(false, Ordering::Relaxed) && elegida != 0 {
            e.set_accion_final(elegida);
            e.set_cuenta_atras(AVISO);
            self.mostrar_ventana();
            self.contar();
        }
    }

    fn contar(self: &Arc<Self>) {
        let app = self.clone();
        slint::Timer::single_shot(Duration::from_secs(1), move || {
            let Some(ventana) = app.ventana.upgrade() else {
                return;
            };
            let e = ventana.global::<Estado>();
            match e.get_cuenta_atras() {
                // Lo canceló.
                0 => {}
                1 => app.hacer_ya(),
                n => {
                    e.set_cuenta_atras(n - 1);
                    app.contar();
                }
            }
        });
    }

    pub(super) fn hacer_ya(self: &Arc<Self>) {
        let Some(ventana) = self.ventana.upgrade() else {
            return;
        };
        let e = ventana.global::<Estado>();
        e.set_cuenta_atras(0);
        let accion = match e.get_accion_final() {
            1 => Accion::Suspender,
            _ => Accion::Apagar,
        };
        let app = self.clone();
        thread::spawn(move || {
            if let Err(e) = accion.hacer() {
                app.explicar(&e);
            }
        });
    }
}
