//! Balance de las descargas desde la última vez que la cola quedó vacía.

use std::collections::HashSet;
use std::mem;

use crate::errores::Causa;
use crate::{tr, trf};

#[derive(Default)]
pub struct Tanda {
    completas: usize,
    fallidas: HashSet<String>,
    /// Las que quedaron a medias por algo que no es del video, como la falta de
    /// disco: se pueden arreglar.
    a_medias: HashSet<String>,
    ultima: String,
}

impl Tanda {
    pub fn completa(&mut self, titulo: &str) {
        self.completas += 1;
        titulo.clone_into(&mut self.ultima);
    }

    pub fn fallida(&mut self, id: &str, titulo: &str, causa: Causa) {
        self.fallidas.insert(id.to_owned());
        if !causa.es_del_video() {
            self.a_medias.insert(id.to_owned());
        }
        titulo.clone_into(&mut self.ultima);
    }

    /// Las que la app dejó en pausa por el fallo de otra.
    pub fn en_pausa(&mut self, ids: Vec<String>) {
        self.a_medias.extend(ids);
    }

    /// Lo que le pasó a una descarga deja de contar si se empieza otra vez o se
    /// descarta.
    pub fn olvidar(&mut self, id: &str) {
        self.fallidas.remove(id);
        self.a_medias.remove(id);
    }

    /// Entrega el balance y empieza otro.
    ///
    /// Si aún hay descargas programadas, lo que quedó a medias sigue pendiente:
    /// que terminen ellas no significa que ya esté todo.
    pub fn cerrar(&mut self, programadas: bool) -> Self {
        let mut siguiente = Self::default();
        if programadas {
            siguiente.a_medias.clone_from(&self.a_medias);
        }
        mem::replace(self, siguiente)
    }

    pub fn vacia(&self) -> bool {
        self.completas == 0 && self.fallidas.is_empty()
    }

    /// Se descargó todo lo que se podía: ya se puede suspender o apagar el equipo.
    pub fn cumplida(&self) -> bool {
        self.completas > 0 && self.a_medias.is_empty()
    }

    /// Título y texto de la notificación.
    pub fn mensaje(&self) -> (String, String) {
        let titulo = match (self.completas, self.fallidas.len()) {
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
        t.fallida("1", "a", Causa::Privado);
        assert!(!t.vacia() && !t.cumplida(), "no se descargó nada");
        t.completa("b");
        assert!(t.cumplida(), "un video privado no se puede arreglar");
        for causa in [Causa::SinConexion, Causa::DiscoLleno, Causa::PareceRobot] {
            let mut t = Tanda::default();
            t.completa("a");
            t.fallida("1", "b", causa);
            assert!(!t.cumplida(), "{causa:?}");
        }
    }

    #[test]
    fn un_fallo_resuelto_deja_de_contar() {
        let mut t = Tanda::default();
        t.fallida("1", "a", Causa::DiscoLleno);
        t.en_pausa(vec!["2".into(), "3".into()]);
        t.completa("b");
        t.olvidar("1");
        t.olvidar("2");
        assert!(!t.cumplida(), "queda una en pausa");
        t.olvidar("3");
        t.completa("a");
        assert!(t.cumplida());
        assert_eq!(t.mensaje().0, "2 descargas terminadas");
    }

    #[test]
    fn lo_pendiente_no_se_olvida_si_queda_algo_programado() {
        let mut t = Tanda::default();
        t.fallida("1", "a", Causa::DiscoLleno);
        assert_eq!(t.cerrar(true).mensaje().0, "No se pudo descargar");
        assert!(t.vacia(), "de ese fallo ya se avisó");
        t.completa("b");
        assert!(!t.cumplida(), "la primera sigue sin descargarse");
        assert_eq!(t.cerrar(true).mensaje().0, "Descarga terminada");

        // Se resolvió antes de la hora.
        t.olvidar("1");
        t.completa("a");
        assert!(t.cerrar(true).cumplida());
        t.completa("b");
        assert!(t.cumplida());

        t.fallida("1", "a", Causa::DiscoLleno);
        t.cerrar(false);
        t.completa("b");
        assert!(t.cumplida(), "sin nada programado, cada tanda va aparte");
    }
}
