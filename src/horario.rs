//! La hora a la que debe empezar la cola.

use chrono::{DateTime, Days, Local, NaiveTime, TimeZone};

use crate::{texto, trf};

/// Con más retraso que este, en segundos, se pregunta antes de empezar: el
/// equipo estuvo apagado o suspendido y quizá ya no convenga.
pub const MARGEN: i64 = 15 * 60;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Horario {
    /// Las descargas empiezan en cuanto les toca.
    #[default]
    Libre,
    Espera(i64),
    /// La hora pasó con la app cerrada o el equipo suspendido.
    Perdida(i64),
}

/// La próxima vez que el reloj marque esa hora: hoy o, si ya pasó, mañana.
pub fn proxima(hora: u32, minuto: u32, ahora: DateTime<Local>) -> i64 {
    let reloj = NaiveTime::from_hms_opt(hora, minuto, 0).unwrap_or_default();
    // Tres días bastan aunque un cambio de horario se salte esa hora en uno.
    (0..3)
        .filter_map(|dias| {
            let fecha = ahora.date_naive().checked_add_days(Days::new(dias))?;
            Local.from_local_datetime(&fecha.and_time(reloj)).earliest()
        })
        .find(|momento| *momento > ahora)
        .unwrap_or(ahora)
        .timestamp()
}

/// «hoy a las 23:00», «mañana a las 03:00»…
pub fn cuando(momento: i64, ahora: DateTime<Local>) -> String {
    let Some(m) = DateTime::from_timestamp(momento, 0).map(|m| m.with_timezone(&Local)) else {
        return String::new();
    };
    let hora = m.format("%H:%M");
    match (m.date_naive() - ahora.date_naive()).num_days() {
        0 => trf!("hoy a las {hora}", "today at {hora}"),
        1 => trf!("mañana a las {hora}", "tomorrow at {hora}"),
        -1 => trf!("ayer a las {hora}", "yesterday at {hora}"),
        _ => {
            let fecha = texto::fecha(momento);
            trf!("el {fecha}", "on {fecha}")
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn local(dia: u32, hora: u32, minuto: u32) -> DateTime<Local> {
        Local
            .with_ymd_and_hms(2026, 6, dia, hora, minuto, 0)
            .unwrap()
    }

    #[test]
    fn la_hora_es_hoy_o_manana() {
        let ahora = local(10, 22, 30);
        assert_eq!(proxima(23, 0, ahora), local(10, 23, 0).timestamp());
        assert_eq!(proxima(3, 15, ahora), local(11, 3, 15).timestamp());
        // La hora exacta de ahora mismo ya es la de mañana.
        assert_eq!(proxima(22, 30, ahora), local(11, 22, 30).timestamp());
    }

    #[test]
    fn dice_el_dia_con_palabras() {
        let ahora = local(10, 22, 30);
        let decir = |m: DateTime<Local>| cuando(m.timestamp(), ahora);
        assert_eq!(decir(local(10, 23, 0)), "hoy a las 23:00");
        assert_eq!(decir(local(11, 3, 5)), "mañana a las 03:05");
        assert_eq!(decir(local(9, 23, 0)), "ayer a las 23:00");
        assert!(decir(local(2, 9, 0)).ends_with(", 09:00"));
    }
}
