//! Las descargas y su aspecto en pantalla.

use microcer::cola;

use super::*;

impl App {
    pub(super) fn descargar(self: &Arc<Self>) {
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
                " · {} a {}",
                texto::duracion(r.desde),
                texto::duracion(r.hasta)
            ));
            let parte = video.duracion.map(|d| r.segundos() / d);
            bytes = bytes.zip(parte).map(|(b, p)| (b as f64 * p) as u64);
        }
        let tarea = Tarea {
            id: chrono::Utc::now().timestamp_millis().to_string(),
            url: video.url,
            titulo: video.titulo,
            autor: video.autor,
            duracion: video.duracion,
            calidad: nombre,
            pedido: calidad.pedido,
            bytes,
            destino: self.ajustes().carpeta.clone(),
            miniatura: video.miniatura,
            subtitulos: self.subtitulos_elegidos(&e).filter(|_| recorte.is_none()),
            recorte,
        };
        self.cambiar_cola(|c| c.agregar([(tarea, Some(video.json))]));
    }

    pub(super) fn descargar_lista(self: &Arc<Self>) {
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
        let destino = self
            .ajustes()
            .carpeta
            .join(nombre_archivo(&lista.titulo, 60));
        let tareas: Vec<_> = lista
            .videos
            .into_iter()
            .zip(e.get_lista().iter())
            .enumerate()
            .filter(|(_, (_, x))| x.elegido)
            .map(|(i, (video, _))| {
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
                };
                (tarea, None)
            })
            .collect();
        if !tareas.is_empty() {
            self.cambiar_cola(|c| c.agregar(tareas));
            e.set_pagina(1);
        }
    }

    pub(super) fn cola(&self) -> MutexGuard<'_, Cola> {
        self.cola.lock().unwrap()
    }

    /// Descargas activas o esperando su turno.
    pub(super) fn quedan(&self) -> usize {
        let c = self.cola();
        c.cuantos(cola::Estado::Activa) + c.cuantos(cola::Estado::EnEspera)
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
            let app = self.clone();
            thread::spawn(move || app.correr(arranque));
        }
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
            let filas: Vec<Trabajo> = app.cola().trabajos().iter().map(fila_de_cola).collect();
            let e = v.global::<Estado>();
            e.set_resumen(resumen(&filas));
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

    pub(super) fn mostrar_evento(self: &Arc<Self>, id: &str, evento: Evento) {
        let (detalle, avance, medida) = match evento {
            Evento::Preparando => ("Conectando…".to_owned(), None, false),
            Evento::Recortando => ("Descargando la parte elegida…".to_owned(), None, false),
            Evento::Uniendo => ("Uniendo video y audio…".to_owned(), Some(1.0), false),
            Evento::Convirtiendo => ("Preparando el archivo final…".to_owned(), Some(1.0), false),
            Evento::RenovandoYtdlp => (
                "El sitio cambió: actualizando yt-dlp…".to_owned(),
                None,
                false,
            ),
            Evento::Esperando {
                segundos,
                intento,
                causa,
            } => (
                format!(
                    "{}. Reintento {intento} de {} en {segundos} s",
                    causa.mensaje().0,
                    Reintentos::MAXIMO
                ),
                None,
                true,
            ),
            Evento::Avance(a) => {
                let mut partes = Vec::new();
                if let Some(f) = a.fraccion {
                    partes.push(format!("{:.0} %", (f * 100.0).floor()));
                }
                partes.push(match a.total {
                    Some(t) => format!("{} de {}", texto::tamano(a.hecho), texto::tamano(t)),
                    None => texto::tamano(a.hecho),
                });
                if let Some(v) = a.velocidad {
                    partes.push(format!("{}/s", texto::tamano(v as u64)));
                }
                if let Some(s) = a.segundos {
                    partes.push(format!("faltan {}", texto::espera(s)));
                }
                (partes.join(" · "), a.fraccion, a.fraccion.is_some())
            }
        };
        self.cola().mostrar(id, |vista| {
            vista.detalle = detalle;
            vista.medida = medida;
            if let Some(avance) = avance {
                vista.avance = avance;
            }
        });
        self.pintar_cola();
    }

    pub(super) fn terminar(self: &Arc<Self>, tarea: Tarea, resultado: Resultado<Final>) {
        let id = tarea.id.clone();
        let titulo = tarea.titulo.clone();
        match resultado {
            Ok(Final::Completa {
                archivo,
                bytes,
                sin_subtitulos,
            }) => {
                let detalle = format!(
                    "Terminada{} · {} · {}",
                    if sin_subtitulos {
                        " sin subtítulos (no disponibles)"
                    } else {
                        ""
                    },
                    texto::tamano(bytes),
                    archivo.file_name().unwrap_or_default().to_string_lossy()
                );
                self.cambiar_historial(|h| {
                    h.agregar(Entrada {
                        id: tarea.id,
                        fecha: chrono::Utc::now().timestamp(),
                        url: tarea.url,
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
                self.anotar_final(&titulo, true);
                if self.quedan() == 0 && self.ajustes().abrir_carpeta {
                    let _ = sistema::abrir_carpeta(&archivo);
                }
            }
            Ok(Final::Cancelada) => {
                self.cambiar_cola(|c| c.terminar(&id, cola::Estado::Detenida, None));
                // Quien acaba de detenerla está mirando la app: no hace falta avisar.
                if self.quedan() == 0 {
                    *self.tanda.lock().unwrap() = Tanda::default();
                }
            }
            Err(error) => {
                self.errores.anotar(
                    "descarga",
                    &error,
                    &[&tarea.titulo, &tarea.autor, &tarea.url],
                );
                self.cambiar_cola(|c| {
                    c.mostrar(&id, |v| {
                        v.detalle = format!("{}. {}", error.titulo(), error.solucion());
                        v.tecnico = detalles(&error);
                    });
                    c.terminar(&id, cola::Estado::Fallida, None);
                    // Insistir con las demás solo alargaría el bloqueo.
                    if error.causa.bloquea_el_sitio() {
                        c.pausar_sitio(&tarea.url, "el sitio pidió esperar. Reanúdala más tarde.");
                    }
                });
                self.anotar_final(&titulo, false);
            }
        }
    }

    /// Quita una descarga; si no terminó, borra lo que había bajado.
    pub(super) fn descartar(self: &Arc<Self>, id: &str) {
        let mut quitado = None;
        self.cambiar_cola(|c| quitado = c.quitar(id));
        let Some(trabajo) = quitado.filter(|t| t.estado != cola::Estado::Completa) else {
            return;
        };
        let _ = std::fs::remove_file(self.historial().miniatura(id));
        thread::spawn(move || trabajo.tarea.descartar());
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

pub(super) fn fila_de_cola(t: &cola::Trabajo) -> Trabajo {
    Trabajo {
        id: t.tarea.id.as_str().into(),
        titulo: t.tarea.titulo.as_str().into(),
        calidad: t.tarea.calidad.as_str().into(),
        detalle: t.vista.detalle.as_str().into(),
        tecnico: t.vista.tecnico.as_str().into(),
        avance: t.vista.avance,
        medida: t.vista.medida,
        estado: match t.estado {
            cola::Estado::EnEspera => Descarga::Espera,
            cola::Estado::Activa => Descarga::Activa,
            cola::Estado::Detenida => Descarga::Detenida,
            cola::Estado::Fallida => Descarga::Fallida,
            cola::Estado::Completa => Descarga::Completa,
        },
    }
}

pub(super) fn resumen(filas: &[Trabajo]) -> Resumen {
    let contar = |estado| filas.iter().filter(|f| f.estado == estado).count();
    let activas = contar(Descarga::Activa);
    let en_espera = contar(Descarga::Espera);
    let por_reanudar = contar(Descarga::Detenida) + contar(Descarga::Fallida);
    let completas = contar(Descarga::Completa);
    let partes: Vec<String> = [
        (activas, "descargando"),
        (en_espera, "en espera"),
        (contar(Descarga::Detenida), "por continuar"),
        (contar(Descarga::Fallida), "con problemas"),
        (
            completas,
            if completas == 1 {
                "terminada"
            } else {
                "terminadas"
            },
        ),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, que)| format!("{n} {que}"))
    .collect();
    let suma: f32 = filas.iter().map(|f| f.avance).sum();
    Resumen {
        texto: partes.join(" · ").into(),
        avance: suma / filas.len().max(1) as f32,
        en_curso: (activas + en_espera) as i32,
        por_reanudar: por_reanudar as i32,
        completas: completas as i32,
    }
}
