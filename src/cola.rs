//! Cola de descargas: qué espera, qué corre y qué quedó pendiente.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::almacen;
use crate::descarga::tarea::{Datos, Tarea};
use crate::horario::{Horario, MARGEN};
use crate::idioma::Frase;
use crate::proceso::Cancelacion;
use crate::tr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Estado {
    /// Espera la hora elegida; las demás no la esperan.
    Programada,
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
    /// Es de las que empiezan a la hora elegida, aunque todavía se esté deteniendo.
    con_hora: bool,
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
    /// Lo último que se guardó en `ruta_horario`.
    anotado: Option<Cita>,
}

/// La hora elegida y las descargas que la esperan, como quedan en el disco.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Cita {
    hora: i64,
    descargas: Vec<String>,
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
            con_hora: false,
        };
        trabajo.pasar_a(estado);
        trabajo
    }

    fn pasar_a(&mut self, estado: Estado) {
        self.estado = estado;
        let detalle = move || match estado {
            Estado::EnEspera => tr!("En espera", "Waiting"),
            Estado::Detenida => tr!(
                "En pausa. Puedes continuarla donde quedó.",
                "Paused. You can continue where it left off."
            ),
            _ => tr!("Preparando la descarga…", "Preparing the download…"),
        };
        match estado {
            // Quien la termina ya puso el resultado.
            // La hora se muestra aparte, porque puede cambiar.
            Estado::Fallida | Estado::Completa | Estado::Programada => return,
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
        let anotado: Option<Cita> = almacen::leer(&ruta_horario);
        let horario = match &anotado {
            Some(c) if ahora < c.hora => Horario::Espera(c.hora),
            Some(c) => Horario::Perdida(c.hora),
            None => Horario::Libre,
        };
        let trabajos = tareas
            .into_iter()
            .map(|t| {
                let con_hora = anotado
                    .as_ref()
                    .is_some_and(|c| c.descargas.contains(&t.id));
                let estado = match horario {
                    Horario::Espera(_) if con_hora => Estado::Programada,
                    _ => Estado::Detenida,
                };
                let mut trabajo = Trabajo::nuevo(t, None, estado);
                trabajo.con_hora = con_hora;
                trabajo
            })
            .collect();
        let mut cola = Self {
            ruta,
            trabajos,
            horario,
            ruta_horario,
            anotado,
        };
        cola.anotar_hora();
        cola
    }

    pub fn horario(&self) -> Horario {
        self.horario
    }

    /// Deja todo lo pendiente para una hora. Lo que se está descargando se
    /// detiene y continúa entonces.
    pub fn programar_todo(&mut self, inicio: i64) {
        for t in &mut self.trabajos {
            t.con_hora = t.estado != Estado::Completa;
            if t.estado == Estado::Activa {
                t.cancelacion.cancelar();
            }
        }
        self.poner_hora(inicio);
    }

    /// Agrega descargas para una hora sin tocar las demás. Solo hay una hora:
    /// si ya había otras programadas, pasan también a esta.
    pub fn agregar_programadas(&mut self, nuevas: impl IntoIterator<Item = Tarea>, inicio: i64) {
        self.trabajos.extend(nuevas.into_iter().map(|t| {
            let mut trabajo = Trabajo::nuevo(t, None, Estado::Programada);
            trabajo.con_hora = true;
            trabajo
        }));
        self.guardar();
        self.poner_hora(inicio);
    }

    /// Cambia la hora de lo que ya estaba programado.
    pub fn poner_hora(&mut self, inicio: i64) {
        self.horario = Horario::Espera(inicio);
        for t in &mut self.trabajos {
            if t.con_hora && t.estado != Estado::Activa {
                t.pasar_a(Estado::Programada);
                // Los enlaces de la consulta previa caducan en unas horas.
                t.json = None;
            }
        }
        self.anotar_hora();
    }

    /// Olvida la hora sin empezar: lo programado queda detenido.
    pub fn quitar_horario(&mut self) {
        self.soltar_programadas(Estado::Detenida);
        for t in &mut self.trabajos {
            t.con_hora = false;
        }
        self.horario = Horario::Libre;
        self.anotar_hora();
    }

    /// Empieza lo programado sin esperar la hora, o aunque ya haya pasado.
    pub fn empezar(&mut self) {
        self.soltar_programadas(Estado::EnEspera);
        self.horario = Horario::Libre;
        self.anotar_hora();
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
            self.empezar();
            return false;
        }
        for t in &mut self.trabajos {
            if t.estado == Estado::Programada {
                t.pasar_a(Estado::Detenida);
            }
        }
        self.horario = Horario::Perdida(inicio);
        self.anotar_hora();
        true
    }

    /// Las que esperaban la hora dejan de hacerlo. Una activa que se está
    /// deteniendo conserva la marca, para saber qué hacer cuando acabe.
    fn soltar_programadas(&mut self, estado: Estado) {
        for t in &mut self.trabajos {
            if t.con_hora && t.estado != Estado::Activa {
                t.con_hora = false;
                t.pasar_a(estado);
            }
        }
    }

    /// Sin descargas que la esperen, la hora se olvida. Escribe solo si cambió.
    fn anotar_hora(&mut self) {
        let descargas: Vec<String> = self
            .trabajos
            .iter()
            .filter(|t| t.con_hora)
            .map(|t| t.tarea.id.clone())
            .collect();
        if descargas.is_empty() {
            self.horario = Horario::Libre;
        }
        let cita = match self.horario {
            Horario::Libre => None,
            Horario::Espera(hora) | Horario::Perdida(hora) => Some(Cita { hora, descargas }),
        };
        if self.anotado != cita {
            // Si no se puede guardar, vale igual mientras la app siga abierta.
            let _ = almacen::guardar(&self.ruta_horario, &cita);
            self.anotado = cita;
        }
    }

    pub fn trabajos(&self) -> &[Trabajo] {
        &self.trabajos
    }

    /// Cuánto va de toda la cola, de 0 a 1.
    pub fn avance(&self) -> f32 {
        let suma: f32 = self.trabajos.iter().map(|t| t.vista.avance).sum();
        suma / self.trabajos.len().max(1) as f32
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
        // Pudo quitarse o detenerse la última que esperaba la hora.
        self.anotar_hora();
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

    /// Pone una que espera su turno delante de las demás que lo esperan.
    pub fn priorizar(&mut self, id: &str) {
        let espera = |t: &Trabajo| t.estado == Estado::EnEspera;
        let primera = self.trabajos.iter().position(espera);
        let elegida = self
            .trabajos
            .iter()
            .position(|t| espera(t) && t.tarea.id == id);
        if let (Some(primera), Some(elegida)) = (primera, elegida) {
            self.trabajos[primera..=elegida].rotate_right(1);
            self.guardar();
        }
    }

    /// Una activa pasa a detenida cuando su hilo termina, no antes.
    pub fn detener(&mut self, id: &str) {
        if let Some(t) = self.buscar(id) {
            t.con_hora = false;
            match t.estado {
                Estado::Activa => t.cancelacion.cancelar(),
                Estado::EnEspera | Estado::Programada => t.pasar_a(Estado::Detenida),
                _ => {}
            }
        }
    }

    pub fn detener_todo(&mut self) {
        self.quitar_horario();
        for t in &mut self.trabajos {
            match t.estado {
                Estado::Activa => t.cancelacion.cancelar(),
                Estado::EnEspera => t.pasar_a(Estado::Detenida),
                _ => {}
            }
        }
    }

    /// Deja en pausa las que esperan su turno y cumplen algo. Dice cuáles eran.
    pub fn pausar(&mut self, motivo: &Frase, cuales: impl Fn(&Tarea) -> bool) -> Vec<String> {
        let mut pausadas = Vec::new();
        for t in &mut self.trabajos {
            if t.estado == Estado::EnEspera && cuales(&t.tarea) {
                t.pasar_a(Estado::Detenida);
                t.vista.detalle = motivo.clone();
                pausadas.push(t.tarea.id.clone());
            }
        }
        pausadas
    }

    pub fn reanudar(&mut self, id: &str) {
        if let Some(t) = self.buscar(id)
            && t.se_puede_reanudar()
        {
            t.con_hora = false;
            t.pasar_a(Estado::EnEspera);
        }
    }

    /// Lo programado no está detenido: sigue esperando su hora.
    pub fn reanudar_todo(&mut self) {
        for t in &mut self.trabajos {
            if t.se_puede_reanudar() {
                t.con_hora = false;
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

    /// Guarda lo que ocupará una descarga, si no se sabía.
    pub fn anotar_tamano(&mut self, id: &str, bytes: u64) {
        if let Some(t) = self.buscar(id) {
            t.tarea.bytes.get_or_insert(bytes);
        }
    }

    /// Las tareas que están en un estado.
    pub fn tareas(&self, estado: Estado) -> Vec<Tarea> {
        let trabajos = self.trabajos.iter().filter(|t| t.estado == estado);
        trabajos.map(|t| t.tarea.clone()).collect()
    }

    pub fn mostrar(&mut self, id: &str, cambio: impl FnOnce(&mut Vista)) {
        if let Some(t) = self.buscar(id) {
            cambio(&mut t.vista);
        }
    }

    /// Cierra una descarga activa con su resultado.
    pub fn terminar(&mut self, id: &str, estado: Estado, archivo: Option<PathBuf>) {
        let horario = self.horario;
        if let Some(t) = self.buscar(id) {
            t.archivo = archivo;
            // Si se detuvo solo para esperar la hora, no queda detenida.
            t.con_hora &= estado == Estado::Detenida;
            let queda = match horario {
                Horario::Espera(_) if t.con_hora => Estado::Programada,
                Horario::Libre if t.con_hora => {
                    t.con_hora = false;
                    Estado::EnEspera
                }
                _ => estado,
            };
            t.pasar_a(queda);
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

    /// Saca de la lista todo lo que está en pausa o falló.
    pub fn quitar_detenidas(&mut self) -> Vec<Trabajo> {
        let quitados = self
            .trabajos
            .extract_if(.., |t| t.se_puede_reanudar())
            .collect();
        self.guardar();
        quitados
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
            parte: None,
            modelo: Default::default(),
            numero: String::new(),
            sin_patrocinios: false,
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
    fn el_avance_total_sigue_a_cada_descarga() {
        let (mut c, datos) = cola("avance");
        assert_eq!(c.avance(), 0.0);
        c.mostrar("a", |v| v.avance = 1.0);
        c.mostrar("b", |v| v.avance = 0.5);
        assert_eq!(c.avance(), 0.375);
        assert_eq!(Cola::abrir(&datos.join("otra"), 0).avance(), 0.0);
        std::fs::remove_dir_all(datos).unwrap();
    }

    #[test]
    fn se_puede_adelantar_una_que_espera() {
        let (mut c, datos) = cola("adelantar");
        c.tomar(1);
        c.priorizar("d");
        let orden = |c: &Cola| -> String { c.trabajos().iter().map(|t| &*t.tarea.id).collect() };
        assert_eq!(orden(&c), "adbc");
        // La activa y las que no existen se quedan donde están.
        c.priorizar("a");
        c.priorizar("x");
        assert_eq!(orden(&c), "adbc");
        assert_eq!(ids(&c.tomar(2)), ["d"]);
        assert_eq!(orden(&Cola::abrir(&datos, 0)), "adbc");
        std::fs::remove_dir_all(datos).unwrap();
    }

    #[test]
    fn descartar_todo_no_toca_lo_que_sigue() {
        let (mut c, datos) = cola("descartar");
        c.tomar(3);
        c.terminar("a", Estado::Completa, None);
        c.terminar("b", Estado::Fallida, None);
        c.detener("d");
        let quitados = c.quitar_detenidas();
        let quitados: Vec<_> = quitados.iter().map(|t| &*t.tarea.id).collect();
        assert_eq!(quitados, ["b", "d"]);
        assert_eq!(c.trabajos().len(), 2);
        let guardados = Cola::abrir(&datos, 0);
        assert_eq!(guardados.trabajos().len(), 1, "solo la activa");
        assert_eq!(guardados.trabajos()[0].tarea.id, "c");
        std::fs::remove_dir_all(datos).unwrap();
    }

    #[test]
    fn un_bloqueo_pausa_solo_ese_sitio() {
        let (mut c, datos) = cola("bloqueo");
        for (t, url) in c.trabajos.iter_mut().zip(["y", "y", "otro", "y"]) {
            t.tarea.url = url.into();
        }
        c.tomar(1);
        let motivo = Frase::nueva(|| "En pausa".to_owned());
        assert_eq!(c.pausar(&motivo, |t| t.url == "y"), ["b", "d"]);
        let estados: Vec<_> = c.trabajos().iter().map(|t| t.estado).collect();
        use Estado::*;
        assert_eq!(estados, [Activa, Detenida, EnEspera, Detenida]);
        assert_eq!(c.trabajos()[3].vista.detalle.leer(), "En pausa");
        std::fs::remove_dir_all(datos).unwrap();
    }

    #[test]
    fn lo_programado_espera_la_hora() {
        let (mut c, datos) = cola("hora");
        let activas = c.tomar(1);
        c.programar_todo(1000);
        assert!(activas[0].cancelacion.cancelada());
        assert!(c.tomar(4).is_empty());
        c.terminar("a", Estado::Detenida, None);
        assert_eq!(c.cuantos(Estado::Programada), 4, "la activa también");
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
    fn programar_una_no_toca_las_demas() {
        let (mut c, datos) = cola("una");
        let activas = c.tomar(1);
        c.agregar_programadas([tarea("e").0], 1000);
        assert!(!activas[0].cancelacion.cancelada());
        c.terminar("a", Estado::Completa, None);
        assert_eq!(ids(&c.tomar(4)), ["b", "c", "d"], "siguen su turno");
        c.agregar([tarea("f")]);
        assert_eq!(ids(&c.tomar(4)), ["f"], "descargar no espera la hora");
        c.terminar("b", Estado::Fallida, None);
        c.poner_hora(2000);
        assert!(!c.mirar_reloj(1500));
        assert_eq!(c.trabajos()[1].estado, Estado::Fallida);
        c.mirar_reloj(2000);
        assert_eq!(ids(&c.tomar(4)), ["e"]);
        std::fs::remove_dir_all(datos).unwrap();
    }

    #[test]
    fn la_hora_puede_llegar_mientras_se_detiene() {
        let (mut c, datos) = cola("justo");
        c.tomar(1);
        c.programar_todo(1000);
        c.mirar_reloj(1000);
        assert_eq!(ids(&c.tomar(2)), ["b"]);
        c.terminar("a", Estado::Detenida, None);
        assert_eq!(ids(&c.tomar(2)), ["a"]);
        std::fs::remove_dir_all(datos).unwrap();
    }

    #[test]
    fn con_mucho_retraso_pregunta_antes_de_empezar() {
        let (mut c, datos) = cola("retraso");
        c.programar_todo(1000);
        c.detener("b");
        assert!(c.mirar_reloj(1001 + MARGEN));
        assert_eq!(c.horario(), Horario::Perdida(1000));
        assert!(c.tomar(4).is_empty());
        // Una descarga nueva no tiene que esperar la respuesta.
        c.agregar([tarea("e")]);
        assert_eq!(ids(&c.tomar(1)), ["e"]);
        c.empezar();
        assert_eq!(c.horario(), Horario::Libre);
        assert_eq!(ids(&c.tomar(5)), ["a", "c", "d"], "solo lo programado");
        std::fs::remove_dir_all(datos).unwrap();
    }

    #[test]
    fn recuerda_la_hora_al_volver_a_abrir() {
        let (mut c, datos) = cola("reabrir");
        c.agregar_programadas([tarea("e").0, tarea("f").0], 1000);
        let mut antes = Cola::abrir(&datos, 500);
        assert_eq!(antes.horario(), Horario::Espera(1000));
        assert_eq!(antes.cuantos(Estado::Programada), 2);
        assert_eq!(antes.cuantos(Estado::Detenida), 4);
        assert!(antes.tomar(4).is_empty());
        let mut despues = Cola::abrir(&datos, 1001);
        assert_eq!(despues.horario(), Horario::Perdida(1000));
        assert_eq!(despues.cuantos(Estado::Detenida), 6);
        // La pregunta sigue mientras quede alguna sin respuesta.
        despues.reanudar("e");
        assert_eq!(ids(&despues.tomar(4)), ["e"]);
        assert_eq!(despues.horario(), Horario::Perdida(1000));
        despues.quitar_horario();
        assert_eq!(Cola::abrir(&datos, 500).horario(), Horario::Libre);
        std::fs::remove_dir_all(datos).unwrap();
    }

    #[test]
    fn pausar_todo_olvida_la_hora() {
        let (mut c, datos) = cola("pausar");
        c.tomar(1);
        c.programar_todo(1000);
        c.agregar([tarea("e")]);
        c.detener_todo();
        c.terminar("a", Estado::Detenida, None);
        assert_eq!(c.horario(), Horario::Libre);
        assert_eq!(c.cuantos(Estado::Detenida), 5);
        // Sin nada que esperar, la hora tampoco sirve.
        c.programar_todo(1000);
        for id in ["a", "b", "c", "d", "e"] {
            c.detener(id);
        }
        c.tomar(4);
        assert_eq!(c.horario(), Horario::Libre);
        std::fs::remove_dir_all(datos).unwrap();
    }
}
