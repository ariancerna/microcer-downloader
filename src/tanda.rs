//! Balance de las descargas desde la última vez que la cola quedó vacía.

use crate::errores::Causa;
use crate::{tr, trf};

#[derive(Default)]
pub struct Tanda {
    completas: usize,
    fallidas: usize,
    /// Fallos que no son del video, como quedarse sin disco: quedó trabajo a medias.
    graves: usize,
    ultima: String,
}

impl Tanda {
    pub fn completa(&mut self, titulo: &str) {
        self.completas += 1;
        titulo.clone_into(&mut self.ultima);
    }

    pub fn fallida(&mut self, titulo: &str, causa: Causa) {
        self.fallidas += 1;
        self.graves += usize::from(!causa.es_del_video());
        titulo.clone_into(&mut self.ultima);
    }

    pub fn vacia(&self) -> bool {
        self.completas + self.fallidas == 0
    }

    /// Se descargó todo lo que se podía: ya se puede suspender o apagar el equipo.
    pub fn cumplida(&self) -> bool {
        self.completas > 0 && self.graves == 0
    }

    /// Título y texto de la notificación.
    pub fn mensaje(&self) -> (String, String) {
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

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn solo_se_cumple_si_no_queda_trabajo_a_medias() {
        let mut t = Tanda::default();
        assert!(t.vacia() && !t.cumplida());
        t.fallida("a", Causa::Privado);
        assert!(!t.vacia() && !t.cumplida(), "no se descargó nada");
        t.completa("b");
        assert!(t.cumplida(), "un video privado no se puede arreglar");
        for causa in [Causa::SinConexion, Causa::DiscoLleno, Causa::PareceRobot] {
            let mut t = Tanda::default();
            t.completa("a");
            t.fallida("b", causa);
            assert!(!t.cumplida(), "{causa:?}");
        }
    }
}
