//! Los canales que se siguen: revisarlos, avisar y descargar lo nuevo.

use std::time::Duration;

use microcer::canales::{self, Canal, Canales, Publicado};

use super::*;

/// Cada cuánto se mira si ya toca revisar. Así también se nota enseguida que
/// el equipo despertó o que volvió internet.
const VISTAZO: Duration = Duration::from_secs(5 * 60);
/// El resumen de un canal ocupa unos pocos KB.
const RESUMEN_MAXIMO: u64 = 4 * 1024 * 1024;

fn ahora() -> i64 {
    chrono::Utc::now().timestamp()
}

fn resumen(id: &str) -> Resultado<Vec<Publicado>> {
    let bytes = red::leer_bytes(&canales::direccion(id), RESUMEN_MAXIMO)?;
    let xml = String::from_utf8_lossy(&bytes);
    canales::leer(&xml).ok_or_else(|| {
        ErrorApp::nuevo(
            Causa::ServidorOcupado,
            tr!("Resumen ilegible", "Unreadable feed"),
        )
    })
}

impl App {
    fn canales(&self) -> MutexGuard<'_, Canales> {
        self.canales.lock().unwrap()
    }

    pub(super) fn mostrar_canales(self: &Arc<Self>) {
        self.pintar(|app, v| {
            let c = app.canales();
            let e = v.global::<Estado>();
            let filas: Vec<_> = c.canales().iter().map(fila_de_canal).collect();
            let novedades: Vec<_> = c
                .novedades()
                .iter()
                .map(|n| Novedad {
                    id: n.id.as_str().into(),
                    titulo: sin_adornos(&n.titulo).into(),
                    detalle: format!("{} · {}", n.canal, texto::fecha(n.fecha)).into(),
                })
                .collect();
            let revisado = match c.revisado() {
                0 => String::new(),
                r => trf!("Revisado: {}", "Checked: {}", texto::fecha(r)),
            };
            e.set_canales(ModelRc::new(VecModel::from(filas)));
            e.set_novedades_canales(ModelRc::new(VecModel::from(novedades)));
            e.set_canales_revisado(revisado.into());
            e.set_incluye_cortos(c.con_cortos());
        });
    }

    /// Cambia algo de los canales y lo muestra.
    pub(super) fn cambiar_canales<T>(
        self: &Arc<Self>,
        cambio: impl FnOnce(&mut Canales) -> std::io::Result<T>,
    ) -> Option<T> {
        let r = cambio(&mut self.canales());
        self.mostrar_canales();
        match r {
            Ok(t) => Some(t),
            Err(e) => {
                self.mostrar_fallo(e.into());
                None
            }
        }
    }

    /// Empieza a seguir el canal de un enlace o de un nombre como `@canal`.
    pub(super) fn seguir_canal(self: &Arc<Self>, texto: &str) {
        let texto = texto.trim();
        if texto.is_empty() {
            return;
        }
        let enlace = if texto.starts_with('@') {
            format!("https://www.youtube.com/{texto}")
        } else {
            texto.to_owned()
        };
        self.pintar(|_, v| {
            let e = v.global::<Estado>();
            e.set_siguiendo(true);
            e.set_aviso_canal("".into());
        });
        let app = self.clone();
        thread::spawn(move || {
            let r = app.averiguar_canal(&enlace);
            let (aviso, seguido) = match r {
                Ok(canal) => match app.cambiar_canales(|c| c.seguir(canal)) {
                    Some(false) => (
                        tr!("Ya sigues este canal.", "You already follow this channel.").to_owned(),
                        true,
                    ),
                    otro => (String::new(), otro.is_some()),
                },
                Err(e) => {
                    app.errores.anotar("seguir canal", &e, &[]);
                    (format!("{}. {}", e.titulo(), e.solucion()), false)
                }
            };
            app.pintar(move |_, v| {
                let e = v.global::<Estado>();
                e.set_siguiendo(false);
                e.set_aviso_canal(aviso.into());
                if seguido {
                    e.set_enlace_canal("".into());
                }
            });
        });
    }

    fn averiguar_canal(&self, enlace: &str) -> Resultado<Canal> {
        let enlace = info::validar_enlace(enlace)?;
        if info::servidor(&enlace) != "youtube.com" {
            return Err(ErrorApp::nuevo(Causa::SinCanal, enlace));
        }
        let programas = self.herramientas.programas().ok_or_else(|| {
            ErrorApp::nuevo(
                Causa::HerramientaFalla,
                tr!("Falta un componente", "A component is missing"),
            )
        })?;
        let (id, nombre) =
            info::canal(&enlace, &programas, &self.cookies(), &Cancelacion::nueva())?;
        // Si ahora no responde, se cuenta desde este momento.
        let hay = resumen(&id).ok();
        Ok(Canal::nuevo(id, nombre, hay.as_deref(), ahora()))
    }

    /// Revisa al abrir la app y después cada pocas horas.
    pub(super) fn vigilar_canales(self: &Arc<Self>) {
        self.mostrar_canales();
        let app = self.clone();
        thread::spawn(move || {
            let mut al_abrir = true;
            loop {
                if app.canales().toca(ahora(), al_abrir) {
                    app.revisar_canales();
                }
                al_abrir = false;
                thread::sleep(VISTAZO);
            }
        });
    }

    pub(super) fn revisar_ahora(self: &Arc<Self>) {
        let app = self.clone();
        thread::spawn(move || app.revisar_canales());
    }

    /// Espera a la red: nunca en el hilo de la interfaz.
    fn revisar_canales(self: &Arc<Self>) {
        if self.revisando.swap(true, Ordering::Relaxed) {
            return;
        }
        self.pintar(|_, v| v.global::<Estado>().set_revisando_canales(true));
        let seguidos = self.canales().canales().to_vec();
        let mut avisos = Vec::new();
        let mut leidos = 0;
        for canal in &seguidos {
            let hay = resumen(&canal.id);
            if let Err(e) = &hay
                && !e.causa.es_pasajera()
            {
                self.errores.anotar("canal", e, &[&canal.nombre]);
            }
            leidos += usize::from(hay.is_ok());
            let nuevos = self
                .cambiar_canales(|c| c.revisar(&canal.id, hay.as_deref().ok()))
                .unwrap_or_default();
            for p in nuevos {
                if !canal.descarga {
                    self.cambiar_canales(|c| c.avisar(&canal.id, &p));
                    avisos.push((canal.nombre.clone(), p.titulo));
                } else if !self.bajar_publicado(canal, &p) {
                    // Aún no se puede o el sitio pidió calma: en la próxima.
                    break;
                }
            }
        }
        // Sin internet no cuenta: se vuelve a probar en el próximo vistazo.
        if leidos > 0 || seguidos.is_empty() {
            self.cambiar_canales(|c| c.anotar_revision(ahora()));
        }
        self.revisando.store(false, Ordering::Relaxed);
        self.pintar(|_, v| v.global::<Estado>().set_revisando_canales(false));
        match avisos.as_slice() {
            [] => {}
            [(canal, titulo)] => self.notificar(canal.clone(), titulo.clone()),
            [.., (canal, titulo)] => {
                let n = avisos.len();
                self.notificar(
                    trf!("{n} videos nuevos", "{n} new videos"),
                    format!("{canal}: {titulo}"),
                );
            }
        }
    }

    /// Pone en la cola lo que publicó un canal, con el formato y la calidad de
    /// los ajustes. `false` si no conviene pedir más por ahora.
    fn bajar_publicado(self: &Arc<Self>, canal: &Canal, p: &Publicado) -> bool {
        let quien = identidad(&p.url, None);
        let ya_bajado = self
            .historial()
            .por_video()
            .get(&quien)
            .is_some_and(|e| e.archivo.is_file());
        let en_cola = || {
            let cola = self.cola();
            let mut tareas = cola.trabajos().iter().map(|t| &t.tarea);
            tareas.any(|t| identidad(&t.url, t.parte) == quien)
        };
        if ya_bajado || en_cola() {
            self.cambiar_canales(|c| c.atender(&canal.id, &p.id));
            return true;
        }
        let Some(programas) = self.herramientas.programas() else {
            return false;
        };
        let r = info::consultar(&p.url, &programas, &self.cookies(), &Cancelacion::nueva());
        let video = match r {
            Ok(Some(Hallado::Video(v))) => Some(*v),
            // Un estreno o un directo sin terminar: se intenta en la próxima revisión.
            Err(e) if e.causa == Causa::EnVivo => return true,
            Err(e) if e.causa.es_pasajera() || e.causa.bloquea_el_sitio() => return false,
            // La cola sabe reparar lo demás y, si no puede, explica qué pasó.
            _ => None,
        };
        let Some(calidad) = self.calidad_habitual(video.as_ref()) else {
            return true;
        };
        let (destino, modelo) = {
            let a = self.ajustes();
            (a.carpeta.join(nombre_archivo(&canal.nombre, 60)), a.nombres)
        };
        let tarea = Tarea {
            id: format!("{}-{}", chrono::Utc::now().timestamp_millis(), p.id),
            url: p.url.clone(),
            titulo: p.titulo.clone(),
            autor: canal.nombre.clone(),
            duracion: video.as_ref().and_then(|v| v.duracion),
            calidad: nombre_calidad(&calidad),
            pedido: calidad.pedido,
            bytes: calidad.bytes,
            destino,
            miniatura: video.as_ref().and_then(|v| v.miniatura.clone()),
            subtitulos: None,
            recorte: None,
            parte: None,
            modelo,
            numero: String::new(),
            sin_patrocinios: self.sin_patrocinios(&p.url),
        };
        // Primero a la cola: si algo falla en medio, es mejor repetir que perderlo.
        self.cambiar_cola(|c| c.agregar(vec![(tarea, video.map(|v| v.json))]));
        self.cambiar_canales(|c| c.atender(&canal.id, &p.id));
        true
    }

    /// Lleva un video nuevo a la búsqueda, para elegir cómo descargarlo.
    pub(super) fn abrir_novedad(self: &Arc<Self>, id: &str) {
        let Some(novedad) = self.cambiar_canales(|c| c.quitar(id)).flatten() else {
            return;
        };
        self.pintar(|_, v| v.global::<Estado>().set_pagina(0));
        self.buscar(novedad.url);
    }
}

fn fila_de_canal(c: &Canal) -> FilaCanal {
    let detalle = if c.fallo {
        tr!(
            "No se pudo revisar la última vez. Se volverá a intentar.",
            "It could not be checked last time. The app will try again."
        )
        .to_owned()
    } else {
        match c.ultimo {
            Some(f) => trf!("Último video: {}", "Latest video: {}", texto::fecha(f)),
            None => tr!("Todavía sin videos", "No videos yet").to_owned(),
        }
    };
    FilaCanal {
        id: c.id.as_str().into(),
        nombre: c.nombre.as_str().into(),
        detalle: detalle.into(),
        descarga: c.descarga,
    }
}
