//! Cola de descargas: qué espera, qué corre y qué quedó pendiente.

use std::path::{Path, PathBuf};

use crate::almacen;
use crate::descarga::info::servidor;
use crate::descarga::tarea::{Datos, Tarea};
use crate::idioma::Frase;
use crate::proceso::Cancelacion;
use crate::tr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Estado {
    EnEspera,
    Activa,
    Detenida,
    Fallida,
    Completa,
}

/// Lo que se muestra de una descarga.
#[derive(Clone, Default)]
pub struct Vista {
    pub detalle: Frase,
    pub tecnico: Frase,
    /// De 0 a 1.
    pub avance: f32,
    pub medida: bool,
}

#[derive(Clone)]
pub struct Trabajo {
    pub tarea: Tarea,
    pub estado: Estado,
    pub vista: Vista,
    pub archivo: Option<PathBuf>,
    /// Consulta previa del video; solo sirve para el primer intento.
    json: Option<String>,
    cancelacion: Cancelacion,
}

/// Una descarga lista para empezar.
pub struct Arranque {
    pub tarea: Tarea,
    pub json: Option<String>,
    pub cancelacion: Cancelacion,
}

pub struct Cola {
    ruta: PathBuf,
    trabajos: Vec<Trabajo>,
}

impl Trabajo {
    fn nuevo(tarea: Tarea, json: Option<String>, estado: Estado) -> Self {
        let mut trabajo = Self {
            tarea,
            estado,
            vista: Vista::default(),
            archivo: None,
            json,
            cancelacion: Cancelacion::nueva(),
        };
        trabajo.pasar_a(estado);
        trabajo
    }

    fn pasar_a(&mut self, estado: Estado) {
        self.estado = estado;
        let detalle = move || match estado {
            Estado::EnEspera => tr!("En espera", "Waiting"),
            Estado::Detenida => tr!(
                "Descarga detenida. Puedes continuarla donde quedó.",
                "Download stopped. You can continue where it left off."
            ),
            _ => tr!("Preparando la descarga…", "Preparing the download…"),
        };
        match estado {
            // Quien la termina ya puso el resultado.
            Estado::Fallida | Estado::Completa => return,
            Estado::Activa => self.vista.medida = false,
            Estado::EnEspera | Estado::Detenida => {}
        }
        self.vista.detalle = Frase::nueva(move || detalle().to_owned());
    }

    fn se_puede_reanudar(&self) -> bool {
        matches!(self.estado, Estado::Detenida | Estado::Fallida)
    }
}

impl Cola {
    /// Recupera lo que quedó sin terminar; nada arranca sin que se pida.
    pub fn abrir(datos: &Path) -> Self {
        let ruta = datos.join("pendientes.json");
        let trabajos = almacen::leer::<Vec<Tarea>>(&ruta)
            .into_iter()
            .map(|t| Trabajo::nuevo(t, None, Estado::Detenida))
            .collect();
        Self { ruta, trabajos }
    }

    pub fn trabajos(&self) -> &[Trabajo] {
        &self.trabajos
    }

    pub fn cuantos(&self, estado: Estado) -> usize {
        self.trabajos.iter().filter(|t| t.estado == estado).count()
    }

    pub fn agregar(&mut self, nuevas: impl IntoIterator<Item = (Tarea, Option<String>)>) {
        self.trabajos.extend(
            nuevas
                .into_iter()
                .map(|(t, json)| Trabajo::nuevo(t, json, Estado::EnEspera)),
        );
        self.guardar();
    }

    /// Toma, en orden, las descargas que caben sin pasar de `maximo` a la vez.
    pub fn tomar(&mut self, maximo: usize) -> Vec<Arranque> {
        let libres = maximo.saturating_sub(self.cuantos(Estado::Activa));
        self.trabajos
            .iter_mut()
            .filter(|t| t.estado == Estado::EnEspera)
            .take(libres)
            .map(|t| {
                t.pasar_a(Estado::Activa);
                t.cancelacion = Cancelacion::nueva();
                Arranque {
                    tarea: t.tarea.clone(),
                    json: t.json.take(),
                    cancelacion: t.cancelacion.clone(),
                }
            })
            .collect()
    }

    /// Una activa pasa a detenida cuando su hilo termina, no antes.
    pub fn detener(&mut self, id: &str) {
        if let Some(t) = self.buscar(id) {
            match t.estado {
                Estado::Activa => t.cancelacion.cancelar(),
                Estado::EnEspera => t.pasar_a(Estado::Detenida),
                _ => {}
            }
        }
    }

    pub fn detener_todo(&mut self) {
        // Primero las que esperan, para que no ocupen el lugar de las activas.
        for t in &mut self.trabajos {
            if t.estado == Estado::EnEspera {
                t.pasar_a(Estado::Detenida);
            }
        }
        for t in &self.trabajos {
            if t.estado == Estado::Activa {
                t.cancelacion.cancelar();
            }
        }
    }

    /// Deja en pausa lo que espera del mismo sitio. Devuelve cuántas eran.
    pub fn pausar_sitio(&mut self, url: &str, motivo: &Frase) -> usize {
        let mut cuantas = 0;
        for t in &mut self.trabajos {
            if t.estado == Estado::EnEspera && servidor(&t.tarea.url) == servidor(url) {
                t.pasar_a(Estado::Detenida);
                t.vista.detalle = motivo.clone();
                cuantas += 1;
            }
        }
        cuantas
    }

    pub fn reanudar(&mut self, id: &str) {
        if let Some(t) = self.buscar(id)
            && t.se_puede_reanudar()
        {
            t.pasar_a(Estado::EnEspera);
        }
    }

    pub fn reanudar_todo(&mut self) {
        for t in &mut self.trabajos {
            if t.se_puede_reanudar() {
                t.pasar_a(Estado::EnEspera);
            }
        }
    }

    /// Añade el título y lo demás a una descarga de la que solo se tenía el enlace.
    pub fn completar(&mut self, id: &str, datos: Datos) -> Option<Tarea> {
        let t = self.buscar(id)?;
        t.tarea.completar(datos);
        let tarea = t.tarea.clone();
        self.guardar();
        Some(tarea)
    }

    pub fn mostrar(&mut self, id: &str, cambio: impl FnOnce(&mut Vista)) {
        if let Some(t) = self.buscar(id) {
            cambio(&mut t.vista);
        }
    }

    /// Cierra una descarga activa con su resultado.
    pub fn terminar(&mut self, id: &str, estado: Estado, archivo: Option<PathBuf>) {
        if let Some(t) = self.buscar(id) {
            t.archivo = archivo;
            t.pasar_a(estado);
        }
        self.guardar();
    }

    /// Saca de la lista una descarga que no esté activa.
    pub fn quitar(&mut self, id: &str) -> Option<Trabajo> {
        let i = self
            .trabajos
            .iter()
            .position(|t| t.tarea.id == id && t.estado != Estado::Activa)?;
        let trabajo = self.trabajos.remove(i);
        self.guardar();
        Some(trabajo)
    }

    pub fn quitar_completas(&mut self) {
        self.trabajos.retain(|t| t.estado != Estado::Completa);
    }

    pub fn archivo(&self, id: &str) -> Option<PathBuf> {
        let t = self.trabajos.iter().find(|t| t.tarea.id == id)?;
        t.archivo.clone()
    }

    fn buscar(&mut self, id: &str) -> Option<&mut Trabajo> {
        self.trabajos.iter_mut().find(|t| t.tarea.id == id)
    }

    fn guardar(&self) {
        let pendientes: Vec<&Tarea> = self
            .trabajos
            .iter()
            .filter(|t| t.estado != Estado::Completa)
            .map(|t| &t.tarea)
            .collect();
        // Si no se puede guardar, las descargas continúan igual en esta sesión.
        let _ = almacen::guardar(&self.ruta, &pendientes);
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::descarga::formatos::Pedido;

    fn tarea(id: &str) -> (Tarea, Option<String>) {
        let tarea = Tarea {
            id: id.into(),
            url: String::new(),
            titulo: id.into(),
            autor: String::new(),
            duracion: None,
            calidad: String::new(),
            pedido: Pedido::Audio {
                kbps: 192,
                sonido: Default::default(),
                caratula: false,
            },
            bytes: None,
            destino: PathBuf::new(),
            miniatura: None,
            subtitulos: None,
            recorte: None,
        };
        (tarea, None)
    }

    fn cola(nombre: &str) -> (Cola, PathBuf) {
        let datos =
            std::env::temp_dir().join(format!("microcer-cola-{nombre}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&datos);
        let mut cola = Cola::abrir(&datos);
        cola.agregar(["a", "b", "c", "d"].map(tarea));
        (cola, datos)
    }

    fn ids(arranques: &[Arranque]) -> Vec<&str> {
        arranques.iter().map(|a| a.tarea.id.as_str()).collect()
    }

    #[test]
    fn respeta_el_orden_y_el_maximo() {
        let (mut c, datos) = cola("orden");
        assert_eq!(ids(&c.tomar(2)), ["a", "b"]);
        assert!(c.tomar(2).is_empty());
        c.terminar("a", Estado::Fallida, None);
        assert_eq!(ids(&c.tomar(2)), ["c"], "un fallo no frena a las demás");
        c.reanudar("a");
        c.terminar("b", Estado::Completa, None);
        assert_eq!(ids(&c.tomar(2)), ["a"]);
        std::fs::remove_dir_all(datos).unwrap();
    }

    #[test]
    fn detener_todo_no_deja_arrancar_otras() {
        let (mut c, datos) = cola("detener");
        let activas = c.tomar(2);
        c.detener_todo();
        assert!(activas.iter().all(|a| a.cancelacion.cancelada()));
        c.terminar("a", Estado::Detenida, None);
        c.terminar("b", Estado::Detenida, None);
        assert!(c.tomar(2).is_empty());
        c.reanudar_todo();
        let otra_vez = c.tomar(1);
        assert_eq!(ids(&otra_vez), ["a"]);
        assert!(!otra_vez[0].cancelacion.cancelada());
        std::fs::remove_dir_all(datos).unwrap();
    }

    #[test]
    fn recuerda_solo_lo_pendiente() {
        let (mut c, datos) = cola("recuerda");
        c.tomar(2);
        c.terminar("a", Estado::Completa, None);
        assert!(c.quitar("b").is_none(), "una activa no se puede quitar");
        c.quitar("d");
        let otra = Cola::abrir(&datos);
        let titulos: Vec<_> = otra.trabajos().iter().map(|t| &t.tarea.id).collect();
        assert_eq!(titulos, ["b", "c"]);
        assert_eq!(otra.cuantos(Estado::Detenida), 2);
        std::fs::remove_dir_all(datos).unwrap();
    }

    #[test]
    fn un_bloqueo_pausa_solo_ese_sitio() {
        let (mut c, datos) = cola("bloqueo");
        for (t, url) in c.trabajos.iter_mut().zip([
            "https://www.youtube.com/watch?v=1",
            "https://youtu.be/2",
            "https://vimeo.com/3",
            "https://m.youtube.com/watch?v=4",
        ]) {
            t.tarea.url = url.into();
        }
        c.tomar(1);
        let motivo = Frase::nueva(|| "En pausa".to_owned());
        assert_eq!(c.pausar_sitio("https://youtube.com/watch?v=1", &motivo), 2);
        assert_eq!(c.trabajos()[2].estado, Estado::EnEspera);
        assert_eq!(c.trabajos()[3].vista.detalle.leer(), "En pausa");
        std::fs::remove_dir_all(datos).unwrap();
    }
}
