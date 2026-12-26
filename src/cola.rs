//! Cola de descargas: qué espera, qué corre y qué quedó pendiente.

use std::path::{Path, PathBuf};

use crate::almacen;
use crate::descarga::info::servidor;
use crate::descarga::tarea::{Datos, Tarea};
use crate::horario::{Horario, MARGEN};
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
    /// Se detuvo solo para esperar la hora elegida.
    continuar: bool,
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
    horario: Horario,
    ruta_horario: PathBuf,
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
            continuar: false,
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
    /// Recupera lo que quedó sin terminar; nada arranca sin que se pida, salvo
    /// que se haya elegido una hora y todavía no llegue.
    pub fn abrir(datos: &Path, ahora: i64) -> Self {
        let ruta = datos.join("pendientes.json");
        let ruta_horario = datos.join("horario.json");
        let tareas: Vec<Tarea> = almacen::leer(&ruta);
        let horario = match almacen::leer::<Option<i64>>(&ruta_horario) {
            Some(_) if tareas.is_empty() => Horario::Libre,
            Some(inicio) if ahora < inicio => Horario::Espera(inicio),
            Some(inicio) => Horario::Perdida(inicio),
            None => Horario::Libre,
        };
        let estado = match horario {
            Horario::Espera(_) => Estado::EnEspera,
            _ => Estado::Detenida,
        };
        let trabajos = tareas
            .into_iter()
            .map(|t| Trabajo::nuevo(t, None, estado))
            .collect();
        Self {
            ruta,
            trabajos,
            horario,
            ruta_horario,
        }
    }

    pub fn horario(&self) -> Horario {
        self.horario
    }

    /// Deja todo lo pendiente para una hora. Lo que se está descargando se
    /// detiene y continúa entonces.
    pub fn programar(&mut self, inicio: i64) {
        self.cambiar_horario(Horario::Espera(inicio));
        for t in &mut self.trabajos {
            if t.se_puede_reanudar() {
                t.pasar_a(Estado::EnEspera);
            } else if t.estado == Estado::Activa {
                t.continuar = true;
                t.cancelacion.cancelar();
            }
        }
    }

    /// Olvida la hora sin empezar: lo pendiente queda detenido.
    pub fn quitar_horario(&mut self) {
        self.frenar();
        self.cambiar_horario(Horario::Libre);
    }

    /// Empieza sin esperar la hora, o aunque ya haya pasado.
    pub fn empezar(&mut self) {
        if matches!(self.horario, Horario::Perdida(_)) {
            self.reanudar_todo();
        }
        self.cambiar_horario(Horario::Libre);
    }

    /// Compara la hora elegida con el reloj. `true` si se acaba de pasar.
    pub fn mirar_reloj(&mut self, ahora: i64) -> bool {
        let Horario::Espera(inicio) = self.horario else {
            return false;
        };
        if ahora < inicio {
            return false;
        }
        if ahora - inicio <= MARGEN {
            self.cambiar_horario(Horario::Libre);
            return false;
        }
        self.frenar();
        self.cambiar_horario(Horario::Perdida(inicio));
        true
    }

    fn cambiar_horario(&mut self, nuevo: Horario) {
        if self.horario == nuevo {
            return;
        }
        self.horario = nuevo;
        let inicio = match nuevo {
            Horario::Libre => None,
            Horario::Espera(inicio) | Horario::Perdida(inicio) => Some(inicio),
        };
        // Si no se puede guardar, vale igual mientras la app siga abierta.
        let _ = almacen::guardar(&self.ruta_horario, &inicio);
    }

    /// Detiene lo que espera y evita que continúe lo que se está deteniendo.
    fn frenar(&mut self) {
        for t in &mut self.trabajos {
            t.continuar = false;
            if t.estado == Estado::EnEspera {
                t.pasar_a(Estado::Detenida);
            }
        }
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
        if matches!(self.horario, Horario::Espera(_)) {
            if self.cuantos(Estado::EnEspera) + self.cuantos(Estado::Activa) == 0 {
                self.cambiar_horario(Horario::Libre);
            }
            return Vec::new();
        }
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
                Estado::Activa => {
                    t.continuar = false;
                    t.cancelacion.cancelar();
                }
                Estado::EnEspera => t.pasar_a(Estado::Detenida),
                _ => {}
            }
        }
    }

    pub fn detener_todo(&mut self) {
        // Primero las que esperan, para que no ocupen el lugar de las activas.
        self.quitar_horario();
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
        if matches!(self.horario, Horario::Perdida(_)) {
            self.cambiar_horario(Horario::Libre);
        }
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
            let continuar = std::mem::take(&mut t.continuar) && estado == Estado::Detenida;
            t.pasar_a(if continuar { Estado::EnEspera } else { estado });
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
                voz: None,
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
        let mut cola = Cola::abrir(&datos, 0);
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
        let otra = Cola::abrir(&datos, 0);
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

    #[test]
    fn nada_empieza_hasta_la_hora() {
        let (mut c, datos) = cola("hora");
        let activas = c.tomar(1);
        c.programar(1000);
        assert!(activas[0].cancelacion.cancelada());
        assert!(c.tomar(4).is_empty());
        c.terminar("a", Estado::Detenida, None);
        assert_eq!(c.cuantos(Estado::EnEspera), 4, "la activa también continúa");
        // La que se cancela mientras espera ya no empieza.
        c.detener("b");
        assert!(!c.mirar_reloj(999));
        assert!(c.tomar(4).is_empty());
        assert!(!c.mirar_reloj(1010));
        assert_eq!(c.horario(), Horario::Libre);
        assert_eq!(ids(&c.tomar(4)), ["a", "c", "d"]);
        std::fs::remove_dir_all(datos).unwrap();
    }

    #[test]
    fn con_mucho_retraso_pregunta_antes_de_empezar() {
        let (mut c, datos) = cola("retraso");
        c.programar(1000);
        assert!(c.mirar_reloj(1001 + MARGEN));
        assert_eq!(c.horario(), Horario::Perdida(1000));
        assert!(c.tomar(4).is_empty());
        // Una descarga nueva no tiene que esperar la respuesta.
        c.agregar([tarea("e")]);
        assert_eq!(ids(&c.tomar(1)), ["e"]);
        c.empezar();
        assert_eq!(c.horario(), Horario::Libre);
        assert_eq!(ids(&c.tomar(5)), ["a", "b", "c", "d"]);
        std::fs::remove_dir_all(datos).unwrap();
    }

    #[test]
    fn recuerda_la_hora_al_volver_a_abrir() {
        let (mut c, datos) = cola("reabrir");
        c.programar(1000);
        let mut antes = Cola::abrir(&datos, 500);
        assert_eq!(antes.horario(), Horario::Espera(1000));
        assert_eq!(antes.cuantos(Estado::EnEspera), 4);
        assert!(antes.tomar(4).is_empty());
        let mut despues = Cola::abrir(&datos, 1001);
        assert_eq!(despues.horario(), Horario::Perdida(1000));
        assert_eq!(despues.cuantos(Estado::Detenida), 4);
        despues.quitar_horario();
        assert_eq!(Cola::abrir(&datos, 1002).horario(), Horario::Libre);
        std::fs::remove_dir_all(datos).unwrap();
    }

    #[test]
    fn pausar_todo_olvida_la_hora() {
        let (mut c, datos) = cola("pausar");
        c.tomar(1);
        c.programar(1000);
        c.detener_todo();
        c.terminar("a", Estado::Detenida, None);
        assert_eq!(c.horario(), Horario::Libre);
        assert_eq!(c.cuantos(Estado::Detenida), 4);
        // Sin nada que esperar, la hora tampoco sirve.
        c.programar(1000);
        for id in ["a", "b", "c", "d"] {
            c.detener(id);
        }
        c.tomar(4);
        assert_eq!(c.horario(), Horario::Libre);
        std::fs::remove_dir_all(datos).unwrap();
    }
}
