//! Reparto del disco entre las descargas que coinciden.

use std::sync::Mutex;

use super::tarea::{Falta, Tarea};

/// Las descargas que ya tienen sitio, por orden de llegada.
#[derive(Default)]
pub struct Reservas(Mutex<Vec<Tarea>>);

impl Reservas {
    /// Aparta sitio para una descarga, o dice cuánto falta.
    ///
    /// Solo cuentan las que lo apartaron antes: si contaran todas, dos que
    /// empiezan a la vez se rechazarían entre sí aunque una cupiera. Mientras no
    /// se sepa cuánto ocupa, no guarda turno.
    pub fn apartar(&self, tarea: &Tarea) -> Option<Falta> {
        // El candado también cubre la consulta al disco, para que no se decidan
        // dos a la vez.
        let mut reservadas = self.0.lock().unwrap();
        let turno = reservadas.iter().position(|t| t.id == tarea.id);
        let falta = tarea.falta_espacio(&reservadas[..turno.unwrap_or(reservadas.len())]);
        if falta.is_none() && tarea.bytes.is_some() {
            match turno {
                Some(i) => reservadas[i] = tarea.clone(),
                None => reservadas.push(tarea.clone()),
            }
        }
        falta
    }

    /// La descarga terminó, falló o se detuvo: su sitio queda para las demás.
    pub fn soltar(&self, id: &str) {
        self.0.lock().unwrap().retain(|t| t.id != id);
    }

    pub fn todas(&self) -> Vec<Tarea> {
        self.0.lock().unwrap().clone()
    }
}
