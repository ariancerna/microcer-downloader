//! Espera creciente entre reintentos.

use std::time::Duration;

const ESPERAS: [u64; 6] = [2, 4, 8, 16, 30, 60];

#[derive(Debug, Default)]
pub struct Reintentos {
    usados: usize,
}

impl Reintentos {
    pub const MAXIMO: usize = ESPERAS.len();

    /// Tiempo a esperar antes del próximo intento, o `None` si ya se agotaron.
    pub fn siguiente(&mut self) -> Option<Duration> {
        let espera = ESPERAS.get(self.usados)?;
        self.usados += 1;
        Some(Duration::from_secs(*espera))
    }

    /// Hubo avance: los próximos cortes empiezan a contar desde cero.
    pub fn reiniciar(&mut self) {
        self.usados = 0;
    }

    pub fn numero(&self) -> usize {
        self.usados
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn la_espera_crece_y_se_agota() {
        let mut r = Reintentos::default();
        let esperas: Vec<_> = std::iter::from_fn(|| r.siguiente()).collect();
        assert_eq!(esperas.len(), Reintentos::MAXIMO);
        assert!(esperas.is_sorted());
        r.reiniciar();
        assert_eq!(r.siguiente(), Some(Duration::from_secs(2)));
    }
}
