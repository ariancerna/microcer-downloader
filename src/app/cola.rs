//! Las descargas y su aspecto en pantalla.

use microcer::cola;

use super::*;

impl App {
    /// Descarga lo elegido enseguida o, si se da una hora, entonces.
    pub(super) fn descargar(self: &Arc<Self>, inicio: Option<i64>) {
        let Some(ventana) = self.ventana.upgrade() else {
            return;
        };
        let e = ventana.global::<Estado>();
        let Some(video) = self.busqueda().video.clone() else {
            return;
        };
        let Some(calidad) = self.calidad_elegida(&e) else {
            return;
        };
        let recorte = match self.recorte(&e) {
            Some(Err(_)) => return,
            Some(Ok(r)) => Some(r),
            None => None,
        };
        let mut nombre = nombre_calidad(&calidad);
        let mut bytes = calidad.bytes;
        if let Some(r) = recorte {
            nombre.push_str(&format!(
                " · {}–{}",
                texto::duracion(r.desde),
                texto::duracion(r.hasta)
            ));
            let parte = video.duracion.map(|d| r.segundos() / d);
            bytes = bytes.zip(parte).map(|(b, p)| (b as f64 * p) as u64);
        }
        let sin_patrocinios = recorte.is_none() && self.sin_patrocinios(&video.url);
        let tarea = Tarea {
            id: chrono::Utc::now().timestamp_millis().to_string(),
            url: video.url,
            titulo: video.titulo,
            autor: video.autor,
            duracion: video.duracion,
            calidad: nombre,
            pedido: calidad.pedido,
            bytes,
            destino: self.destino(),
            miniatura: video.miniatura,
            subtitulos: self.subtitulos_elegidos(&e).filter(|_| recorte.is_none()),
            recorte,
            parte: video.parte,
            modelo: self.ajustes().nombres,
            numero: String::new(),
            sin_patrocinios,
        };
        self.encolar(vec![(tarea, Some(video.json))], inicio);
    }

    pub(super) fn descargar_lista(self: &Arc<Self>, inicio: Option<i64>) {
        let Some(ventana) = self.ventana.upgrade() else {
            return;
        };
        let e = ventana.global::<Estado>();
        let Some(lista) = self.busqueda().lista.clone() else {
            return;
        };
        let Some(calidad) = self.calidad_elegida(&e) else {
            return;
        };
        let subtitulos = self.subtitulos_elegidos(&e);
        let ahora = chrono::Utc::now().timestamp_millis();
        // Cada lista queda en su propia carpeta, que se crea al empezar.
        let mut destino = self.destino();
        let es_lista = self.busqueda().varios.is_none();
        if es_lista {
            destino.push(nombre_archivo(&lista.titulo, 60));
        }
        let modelo = self.ajustes().nombres;
        // Con ceros delante, Windows los muestra en orden.
        let cifras = lista.videos.len().to_string().len().max(2);
        let tareas: Vec<_> = lista
            .videos
            .into_iter()
            .zip(e.get_lista().iter())
            .enumerate()
            .filter(|(_, (_, x))| x.elegido)
            .map(|(i, (video, _))| {
                let sin_patrocinios = self.sin_patrocinios(&video.url);
                let tarea = Tarea {
                    id: format!("{ahora}-{i:03}"),
                    url: video.url,
                    titulo: video.titulo,
                    autor: lista.autor.clone(),
                    duracion: video.duracion,
                    calidad: nombre_calidad(&calidad),
                    pedido: calidad.pedido.clone(),
                    bytes: None,
                    destino: destino.clone(),
                    miniatura: video.miniatura,
                    subtitulos: subtitulos.clone(),
                    recorte: None,
                    parte: video.parte,
                    modelo,
                    numero: if es_lista {
                        format!("{:0cifras$}", i + 1)
                    } else {
                        String::new()
                    },
                    sin_patrocinios,
                };
                (tarea, video.json)
            })
            .collect();
        if !tareas.is_empty() {
            self.encolar(tareas, inicio);
            e.set_pagina(1);
        }
    }

    /// SponsorBlock solo conoce los videos de YouTube.
    pub(super) fn sin_patrocinios(&self, url: &str) -> bool {
        self.ajustes().sin_patrocinios && info::servidor(url) == "youtube.com"
    }

    fn encolar(self: &Arc<Self>, tareas: Vec<(Tarea, Option<String>)>, inicio: Option<i64>) {
        self.cambiar_cola(|c| match inicio {
            Some(inicio) => c.agregar_programadas(tareas.into_iter().map(|(t, _)| t), inicio),
            None => c.agregar(tareas),
        });
    }

    pub(super) fn cola(&self) -> MutexGuard<'_, Cola> {
        self.cola.lock().unwrap()
    }

    /// Descargas activas o esperando su turno, sin las que esperan una hora.
    pub(super) fn quedan(&self) -> usize {
        let c = self.cola();
        c.cuantos(cola::Estado::Activa) + c.cuantos(cola::Estado::EnEspera)
    }

    /// El balance de lo descargado, si ya no queda ninguna por hacer ahora.
    pub(super) fn cerrar_tanda(&self) -> Option<Tanda> {
        if self.quedan() > 0 {
            return None;
        }
        let programadas = self.cola().cuantos(cola::Estado::Programada) > 0;
        Some(self.tanda.lock().unwrap().cerrar(programadas))
    }

    /// Cambia la cola, arranca lo que ahora quepa y lo muestra.
    pub(super) fn cambiar_cola(self: &Arc<Self>, cambio: impl FnOnce(&mut Cola)) {
        let simultaneas = self.ajustes().simultaneas;
        let arranques = {
            let mut cola = self.cola();
            cambio(&mut cola);
            cola.tomar(simultaneas)
        };
        self.pintar_cola();
        for arranque in arranques {
            self.tanda.lock().unwrap().olvidar(&arranque.tarea.id);
            let app = self.clone();
            thread::spawn(move || app.correr(arranque));
        }
    }

    /// Lo que detiene el usuario, que por tanto está delante del equipo.
    pub(super) fn detener(self: &Arc<Self>, cambio: impl FnOnce(&mut Cola)) {
        self.cumplida.store(false, Ordering::Relaxed);
        self.cambiar_cola(cambio);
        // Sin nada por hacer, lo que falló antes ya no cuenta para la próxima vez.
        self.cerrar_tanda();
    }

    pub(super) fn correr(self: &Arc<Self>, arranque: Arranque) {
        let Arranque {
            mut tarea,
            json,
            cancelacion,
        } = arranque;
        // La carpeta de una lista se crea aquí. Si falta el disco o la carpeta
        // principal, se usa la que esté configurada ahora.
        if !tarea.destino.is_dir()
            && std::fs::create_dir(&tarea.destino).is_err()
            && !tarea.destino.is_dir()
        {
            tarea.destino = self.ajustes().carpeta.clone();
        }
        self.guardar_miniatura(&tarea);
        let r = tarea::ejecutar(
            &tarea,
            json.as_deref(),
            self.as_ref(),
            &cancelacion,
            |evento| self.mostrar_evento(&tarea.id, evento),
        );
        self.reservas.soltar(&tarea.id);
        self.terminar(tarea, r);
    }

    /// Sin miniatura, el historial sigue funcionando.
    pub(super) fn guardar_miniatura(&self, tarea: &Tarea) {
        let ruta = self.historial().miniatura(&tarea.id);
        let Some(url) = tarea.miniatura.clone().filter(|_| !ruta.exists()) else {
            return;
        };
        thread::spawn(move || {
            if let (Some(imagen), Some(carpeta)) = (leer_miniatura(&url), ruta.parent()) {
                let _ = std::fs::create_dir_all(carpeta);
                let _ = image::DynamicImage::from(imagen)
                    .thumbnail(320, 320)
                    .save(&ruta);
            }
        });
    }

    /// Lleva la cola a la pantalla tocando solo las filas que cambiaron.
    pub(super) fn pintar_cola(self: &Arc<Self>) {
        self.pintar(|app, v| {
            let e = v.global::<Estado>();
            let (mut filas, resumen): (Vec<Trabajo>, _) = {
                let cola = app.cola();
                let ahora = chrono::Local::now();
                let (espera, perdida) = match cola.horario() {
                    Horario::Libre => (String::new(), String::new()),
                    Horario::Espera(m) => (horario::cuando(m, ahora), String::new()),
                    Horario::Perdida(m) => (String::new(), horario::cuando(m, ahora)),
                };
                let filas: Vec<Trabajo> = cola
                    .trabajos()
                    .iter()
                    .map(|t| fila_de_cola(t, &espera))
                    .collect();
                let resumen = resumen(&filas, cola.avance());
                e.set_hora_puesta(espera.into());
                e.set_hora_perdida(perdida.into());
                (filas, resumen)
            };
            let esperan = filas.iter_mut().filter(|f| f.estado == Descarga::Espera);
            esperan.skip(1).for_each(|f| f.adelantable = true);
            bandeja::mostrar_resumen(&resumen);
            let antes = e.get_resumen().en_curso;
            let ahora = resumen.en_curso;
            e.set_resumen(resumen);
            app.cuidar_equipo(&e, antes, ahora);
            let actual = e.get_cola();
            let mismas = actual.row_count() == filas.len()
                && actual.iter().zip(&filas).all(|(a, b)| a.id == b.id);
            if !mismas {
                e.set_cola(ModelRc::new(VecModel::from(filas)));
                return;
            }
            for (i, fila) in filas.into_iter().enumerate() {
                if actual.row_data(i).as_ref() != Some(&fila) {
                    actual.set_row_data(i, fila);
                }
            }
        });
    }

    /// Cambia una sola fila y el avance total: repasar una cola larga con cada
    /// avance se notaría.
    fn pintar_trabajo(self: &Arc<Self>, id: String) {
        self.pintar(move |app, v| {
            let e = v.global::<Estado>();
            let filas = e.get_cola();
            let mut resumen = e.get_resumen();
            let hallada = {
                let cola = app.cola();
                resumen.avance = cola.avance();
                let mut trabajos = cola.trabajos().iter().enumerate();
                let hallado = trabajos.find(|(_, t)| t.tarea.id == id);
                hallado.map(|(i, t)| (i, fila_de_cola(t, "")))
            };
            e.set_resumen(resumen);
            // Si no coincide, es que la cola cambió y ya se va a pintar entera.
            if let Some((i, fila)) = hallada
                && let Some(actual) = filas.row_data(i)
                && actual.id == fila.id
                && actual != fila
            {
                filas.set_row_data(i, fila);
            }
        });
    }

    pub(super) fn mostrar_evento(self: &Arc<Self>, id: &str, evento: Evento) {
        if let Evento::Datos(datos) = evento {
            let completa = self.cola().completar(id, datos);
            if let Some(tarea) = completa {
                self.guardar_miniatura(&tarea);
            }
            return self.pintar_cola();
        }
        if let Evento::Tamano(bytes) = evento {
            return self.cola().anotar_tamano(id, bytes);
        }
        let (avance, medida) = match &evento {
            Evento::Uniendo | Evento::Convirtiendo => (Some(1.0), false),
            Evento::Esperando { .. } | Evento::SinInternet => (None, true),
            Evento::Avance(a) => (a.fraccion, a.fraccion.is_some()),
            _ => (None, false),
        };
        let detalle = Frase::nueva(move || describir(&evento));
        self.cola().mostrar(id, |vista| {
            vista.detalle = detalle;
            vista.medida = medida;
            if let Some(avance) = avance {
                vista.avance = avance;
            }
        });
        self.pintar_trabajo(id.to_owned());
    }

    pub(super) fn terminar(self: &Arc<Self>, mut tarea: Tarea, resultado: Resultado<Final>) {
        let id = tarea.id.clone();
        // El título pudo llegar durante la descarga.
        if let Some(t) = self.cola().trabajos().iter().find(|t| t.tarea.id == id) {
            tarea.titulo.clone_from(&t.tarea.titulo);
            tarea.autor.clone_from(&t.tarea.autor);
            tarea.duracion = t.tarea.duracion;
            tarea.bytes = t.tarea.bytes;
        }
        let titulo = tarea.titulo.clone();
        // Antes de tocar la cola: al vaciarse se decide si apagar el equipo.
        {
            let mut tanda = self.tanda.lock().unwrap();
            match &resultado {
                Ok(Final::Completa { .. }) => tanda.completa(&titulo),
                Err(e) => tanda.fallida(&id, &titulo, e.causa),
                Ok(Final::Cancelada) => {}
            }
            let sola = !matches!(resultado, Ok(Final::Cancelada));
            self.cumplida
                .store(sola && tanda.cumplida(), Ordering::Relaxed);
        }
        match resultado {
            Ok(Final::Completa {
                archivo,
                bytes,
                sin_subtitulos,
                con_patrocinios,
                restantes,
            }) => {
                let nombre = archivo.file_name().unwrap_or_default();
                let nombre = nombre.to_string_lossy().into_owned();
                let detalle = Frase::nueva(move || {
                    let que = if sin_subtitulos {
                        tr!(
                            "Terminada sin subtítulos (no disponibles)",
                            "Finished without subtitles (not available)"
                        )
                    } else {
                        tr!("Terminada", "Finished")
                    };
                    let mut detalle = format!("{que} · {} · {nombre}", texto::tamano(bytes));
                    if con_patrocinios {
                        detalle.push_str(tr!(
                            " · Con patrocinios: SponsorBlock no respondió",
                            " · With sponsors: SponsorBlock did not respond"
                        ));
                    }
                    if restantes > 0 {
                        detalle.push_str(" · ");
                        detalle.push_str(&if restantes == 1 {
                            tr!(
                                "El enlace trae otro video: búscalo por separado para elegirlo",
                                "The link has another video: search for it separately to choose it"
                            )
                            .to_owned()
                        } else {
                            trf!(
                                "El enlace trae otros {restantes} videos: búscalo por separado para elegirlos",
                                "The link has {restantes} more videos: search for it separately to choose them"
                            )
                        });
                    }
                    detalle
                });
                self.cambiar_historial(|h| {
                    h.agregar(Entrada {
                        id: tarea.id,
                        fecha: chrono::Utc::now().timestamp(),
                        url: tarea.url,
                        parte: tarea.parte,
                        titulo: tarea.titulo,
                        calidad: tarea.calidad,
                        archivo: archivo.clone(),
                        bytes,
                    })
                });
                self.cambiar_cola(|c| {
                    c.mostrar(&id, |v| {
                        v.detalle = detalle;
                        v.avance = 1.0;
                        v.medida = true;
                    });
                    c.terminar(&id, cola::Estado::Completa, Some(archivo.clone()));
                });
                // Con varias en cola, la carpeta se abre una sola vez, al final.
                self.avisar_final();
                if self.quedan() == 0 && self.ajustes().abrir_carpeta {
                    let _ = sistema::abrir_carpeta(&archivo);
                }
            }
            Ok(Final::Cancelada) => {
                self.cambiar_cola(|c| c.terminar(&id, cola::Estado::Detenida, None));
                // Quien acaba de detenerla está mirando la app: no hace falta avisar.
                self.cerrar_tanda();
            }
            Err(error) => {
                self.errores.anotar(
                    "descarga",
                    &error,
                    &[&tarea.titulo, &tarea.autor, &tarea.url],
                );
                let sin_sitio = if error.causa == Causa::DiscoLleno {
                    self.no_caben(&tarea)
                } else {
                    Vec::new()
                };
                let mut pausadas = Vec::new();
                self.cambiar_cola(|c| {
                    c.mostrar(&id, |v| {
                        let (e, otro) = (error.clone(), error.clone());
                        v.detalle =
                            Frase::nueva(move || format!("{}. {}", e.titulo(), e.solucion()));
                        v.tecnico = Frase::nueva(move || detalles(&otro));
                    });
                    c.terminar(&id, cola::Estado::Fallida, None);
                    // Insistir con las demás solo alargaría el bloqueo.
                    if error.causa.bloquea_el_sitio() {
                        let motivo = Frase::nueva(|| {
                            tr!(
                                "En pausa: el sitio pidió esperar. Reanúdala más tarde.",
                                "Paused: the site asked to wait. Resume it later."
                            )
                            .to_owned()
                        });
                        let sitio = info::servidor(&tarea.url);
                        pausadas = c.pausar(&motivo, |t| info::servidor(&t.url) == sitio);
                    }
                    if !sin_sitio.is_empty() {
                        let motivo = Frase::nueva(|| {
                            tr!(
                                "En pausa: queda poco espacio en el disco. Libera espacio y reanúdala.",
                                "Paused: the disk is almost full. Free up space and resume it."
                            )
                            .to_owned()
                        });
                        pausadas = c.pausar(&motivo, |t| sin_sitio.contains(&t.id));
                    }
                });
                self.tanda.lock().unwrap().en_pausa(pausadas);
                self.avisar_final();
            }
        }
    }

    /// Las que esperan su turno y ya no caben. Las más pequeñas quizá sí.
    fn no_caben(&self, fallida: &Tarea) -> Vec<String> {
        // Fuera del candado: un disco de red puede tardar en responder.
        let esperan = self.cola().tareas(cola::Estado::EnEspera);
        let reservadas = self.reservas.todas();
        let llenas = esperan
            .into_iter()
            .filter(|t| t.tampoco_cabe(fallida, &reservadas));
        llenas.map(|t| t.id).collect()
    }

    /// Quita una descarga; si no terminó, borra lo que había bajado.
    pub(super) fn descartar(self: &Arc<Self>, id: &str) {
        let mut quitado = None;
        self.detener(|c| quitado = c.quitar(id));
        self.tanda.lock().unwrap().olvidar(id);
        let Some(trabajo) = quitado.filter(|t| t.estado != cola::Estado::Completa) else {
            return;
        };
        let _ = std::fs::remove_file(self.historial().miniatura(id));
        thread::spawn(move || trabajo.tarea.descartar());
    }

    /// Quita todo lo que está en pausa o falló y borra lo que había bajado.
    pub(super) fn descartar_todo(self: &Arc<Self>) {
        let mut quitados = Vec::new();
        self.detener(|c| quitados = c.quitar_detenidas());
        for t in &quitados {
            self.tanda.lock().unwrap().olvidar(&t.tarea.id);
        }
        let app = self.clone();
        // Aparte: pueden ser miles de carpetas.
        thread::spawn(move || {
            for t in quitados {
                let miniatura = app.historial().miniatura(&t.tarea.id);
                let _ = std::fs::remove_file(miniatura);
                let _ = t.tarea.descartar();
            }
        });
    }

    pub(super) fn abrir_de_la_cola(
        self: &Arc<Self>,
        id: &str,
        abrir: fn(&std::path::Path) -> Resultado<()>,
    ) {
        let archivo = self.cola().archivo(id);
        if let Some(archivo) = archivo {
            self.abrir(archivo, abrir);
        }
    }
}

/// `hora` es cuándo empieza lo programado.
fn fila_de_cola(t: &cola::Trabajo, hora: &str) -> Trabajo {
    let detalle = if t.estado == cola::Estado::Programada {
        trf!("Empezará {hora}", "Will start {hora}")
    } else {
        t.vista.detalle.leer()
    };
    let mut calidad = t.tarea.calidad.clone();
    if let Some(voz) = t.tarea.pedido.voz() {
        calidad.push_str(" · audio: ");
        calidad.push_str(&subtitulos::nombre(voz, None));
    }
    Trabajo {
        id: t.tarea.id.as_str().into(),
        titulo: sin_adornos(&t.tarea.titulo).into(),
        calidad: calidad.into(),
        detalle: detalle.into(),
        tecnico: t.vista.tecnico.leer().into(),
        avance: t.vista.avance,
        medida: t.vista.medida,
        estado: match t.estado {
            cola::Estado::Programada => Descarga::Programada,
            cola::Estado::EnEspera => Descarga::Espera,
            cola::Estado::Activa => Descarga::Activa,
            cola::Estado::Detenida => Descarga::Detenida,
            cola::Estado::Fallida => Descarga::Fallida,
            cola::Estado::Completa => Descarga::Completa,
        },
        adelantable: false,
    }
}

pub(super) fn describir(evento: &Evento) -> String {
    let fijo = match evento {
        Evento::Preparando | Evento::Datos(_) | Evento::Tamano(_) => {
            tr!("Conectando…", "Connecting…")
        }
        Evento::Recortando => tr!(
            "Descargando la parte elegida…",
            "Downloading the chosen part…"
        ),
        Evento::Uniendo => tr!("Uniendo video y audio…", "Joining video and audio…"),
        Evento::Convirtiendo => tr!("Preparando el archivo final…", "Preparing the final file…"),
        Evento::RenovandoYtdlp => tr!(
            "El sitio cambió: actualizando yt-dlp…",
            "The site changed: updating yt-dlp…"
        ),
        Evento::Reparando => tr!("Reparando un componente…", "Repairing a component…"),
        Evento::SinInternet => tr!(
            "Esperando internet. Seguirá sola cuando vuelva.",
            "Waiting for the internet. It will continue by itself."
        ),
        Evento::Esperando {
            segundos,
            intento,
            causa,
        } => {
            let (titulo, total) = (causa.mensaje().0, Reintentos::MAXIMO);
            return trf!(
                "{titulo}. Reintento {intento} de {total} en {segundos} s",
                "{titulo}. Retry {intento} of {total} in {segundos} s"
            );
        }
        Evento::Avance(a) => {
            let mut partes = Vec::new();
            if let Some(f) = a.fraccion {
                let f = (f * 100.0).floor();
                partes.push(trf!("{f:.0} %", "{f:.0}%"));
            }
            let hecho = texto::tamano(a.hecho);
            partes.push(match a.total.map(texto::tamano) {
                Some(total) => trf!("{hecho} de {total}", "{hecho} of {total}"),
                None => hecho,
            });
            if let Some(v) = a.velocidad {
                partes.push(format!("{}/s", texto::tamano(v as u64)));
            }
            if let Some(s) = a.segundos.map(texto::espera) {
                partes.push(trf!("faltan {s}", "{s} left"));
            }
            return partes.join(" · ");
        }
    };
    fijo.to_owned()
}

fn resumen(filas: &[Trabajo], avance: f32) -> Resumen {
    let contar = |estado| filas.iter().filter(|f| f.estado == estado).count();
    let activas = contar(Descarga::Activa);
    let en_espera = contar(Descarga::Espera);
    let programadas = contar(Descarga::Programada);
    let por_reanudar = contar(Descarga::Detenida) + contar(Descarga::Fallida);
    let completas = contar(Descarga::Completa);
    let partes: Vec<String> = [
        (activas, tr!("descargando", "downloading")),
        (en_espera, tr!("en espera", "waiting")),
        (
            programadas,
            if programadas == 1 {
                tr!("programada", "scheduled")
            } else {
                tr!("programadas", "scheduled")
            },
        ),
        (
            contar(Descarga::Detenida),
            tr!("por continuar", "to resume"),
        ),
        (
            contar(Descarga::Fallida),
            tr!("con problemas", "with problems"),
        ),
        (
            completas,
            if completas == 1 {
                tr!("terminada", "finished")
            } else {
                tr!("terminadas", "finished")
            },
        ),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, que)| format!("{n} {que}"))
    .collect();
    Resumen {
        texto: partes.join(" · ").into(),
        avance,
        en_curso: (activas + en_espera + programadas) as i32,
        programadas: programadas as i32,
        por_reanudar: por_reanudar as i32,
        completas: completas as i32,
    }
}
