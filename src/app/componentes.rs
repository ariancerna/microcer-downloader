//! Preparación y actualización de yt-dlp, ffmpeg y Deno.

use super::*;

impl App {
    pub(super) fn preparar(self: &Arc<Self>) {
        {
            let mut b = self.busqueda();
            if b.preparando {
                return;
            }
            b.preparando = true;
        }
        self.pintar(|_, v| {
            let e = v.global::<Estado>();
            e.set_fallo(Fallo::default());
            e.set_preparado(0.0);
            e.set_preparando(true);
        });
        let app = self.clone();
        thread::spawn(move || {
            let ultimo = Mutex::new(0);
            let r = app
                .herramientas
                .preparar(&Cancelacion::nueva(), |hecho, total| {
                    // Solo se repinta cuando cambia el porcentaje.
                    let porcentaje = hecho * 100 / total.max(1);
                    let mut ultimo = ultimo.lock().unwrap();
                    if porcentaje > *ultimo {
                        *ultimo = porcentaje;
                        app.pintar(move |_, v| {
                            v.global::<Estado>()
                                .set_preparado(porcentaje as f32 / 100.0);
                        });
                    }
                });
            let en_espera = {
                let mut b = app.busqueda();
                b.preparando = false;
                b.en_espera.take()
            };
            app.pintar(|app, v| {
                v.global::<Estado>().set_preparando(false);
                app.mostrar_version(v);
            });
            match (r, en_espera) {
                (Ok(()), Some(enlace)) => app.buscar(enlace),
                (Ok(()), None) => {}
                (Err(e), _) => {
                    app.pintar(|_, v| v.global::<Estado>().set_busqueda(Busqueda::Vacia));
                    app.mostrar_fallo(e);
                }
            }
        });
    }

    pub(super) fn buscar_actualizacion(self: &Arc<Self>, a_pedido: bool) {
        let automatica = self.ajustes().actualizar_ytdlp && self.herramientas.toca_actualizar();
        if !a_pedido && !automatica {
            return;
        }
        self.pintar(|_, v| v.global::<Estado>().set_actualizando(true));
        let app = self.clone();
        thread::spawn(move || {
            let aviso = match app.herramientas.actualizar_ytdlp(&Cancelacion::nueva()) {
                Ok(Actualizacion::AlDia(_)) => tr!(
                    "Ya tienes la última versión.",
                    "You already have the latest version."
                )
                .to_owned(),
                Ok(Actualizacion::Instalada(v)) => {
                    let v = decir_version(&v);
                    trf!("Se instaló la versión {v}.", "Version {v} was installed.")
                }
                Err(e) => {
                    app.errores.anotar("actualizar yt-dlp", &e, &[]);
                    format!("{}. {}", e.titulo(), e.solucion())
                }
            };
            app.pintar(move |app, v| {
                let e = v.global::<Estado>();
                e.set_actualizando(false);
                e.set_aviso_ytdlp(aviso.into());
                app.mostrar_version(v);
            });
        });
    }

    pub(super) fn mostrar_version(&self, ventana: &Ventana) {
        let version = self.herramientas.version_ytdlp().unwrap_or_default();
        let version = decir_version(&version);
        ventana.global::<Estado>().set_version_ytdlp(version.into());
    }
}

/// La hora de las versiones diarias no le dice nada a nadie.
fn decir_version(version: &str) -> String {
    match version.rsplit_once('.') {
        Some((fecha, _)) if es_diaria(version) => trf!("{fecha} (diaria)", "{fecha} (nightly)"),
        _ => version.to_owned(),
    }
}
