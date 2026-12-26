//! Empezar la cola a una hora elegida.

use std::time::Duration;

use chrono::{Local, Timelike};

use super::*;

/// El reloj puede cambiar, o el equipo suspenderse, durante una espera larga.
const VISTAZO: i64 = 10;

/// «mañana a las 03:00» para la hora que se está eligiendo.
pub(super) fn decir(hora: u32, minuto: u32) -> String {
    let ahora = Local::now();
    horario::cuando(horario::proxima(hora, minuto, ahora), ahora)
}

impl App {
    /// Propone la hora que ya estuviera puesta o la próxima en punto.
    pub(super) fn elegir_hora(self: &Arc<Self>) {
        let puesta = match self.cola().horario() {
            Horario::Espera(inicio) => chrono::DateTime::from_timestamp(inicio, 0),
            _ => None,
        };
        let (hora, minuto) = puesta.map_or_else(
            || ((Local::now().hour() + 1) % 24, 0),
            |p| {
                let p = p.with_timezone(&Local);
                (p.hour(), p.minute())
            },
        );
        self.pintar(move |_, v| {
            let e = v.global::<Estado>();
            e.set_hora_inicial(hora as i32);
            e.set_minuto_inicial(minuto as i32);
            e.set_programando(true);
        });
    }

    pub(super) fn programar(self: &Arc<Self>, hora: u32, minuto: u32) {
        let inicio = horario::proxima(hora, minuto, Local::now());
        self.cambiar_cola(|c| c.programar(inicio));
        self.vigilar_hora();
    }

    /// Mira el reloj cada poco mientras haya una hora puesta.
    pub(super) fn vigilar_hora(self: &Arc<Self>) {
        if self.vigilando.swap(true, Ordering::Relaxed) {
            return;
        }
        let Horario::Espera(inicio) = self.cola().horario() else {
            self.vigilando.store(false, Ordering::Relaxed);
            return;
        };
        let falta = (inicio - Local::now().timestamp()).clamp(1, VISTAZO);
        let app = self.clone();
        slint::Timer::single_shot(Duration::from_secs(falta as u64), move || {
            app.vigilando.store(false, Ordering::Relaxed);
            let mut perdida = false;
            app.cambiar_cola(|c| perdida = c.mirar_reloj(Local::now().timestamp()));
            if perdida {
                app.notificar(
                    tr!(
                        "La cola no empezó a su hora",
                        "The queue did not start on time"
                    )
                    .to_owned(),
                    tr!(
                        "Abre Microcer Downloader para empezarla.",
                        "Open Microcer Downloader to start it."
                    )
                    .to_owned(),
                );
            }
            app.vigilar_hora();
        });
    }
}
