//! Versiones nuevas de la app.

use super::*;

impl App {
    pub(super) fn nueva(&self) -> MutexGuard<'_, (Option<Version>, Cancelacion)> {
        self.nueva.lock().unwrap()
    }

    pub(super) fn buscar_version(self: &Arc<Self>, a_pedido: bool) {
        let automatica = self.ajustes().buscar_versiones && self.versiones.toca_buscar();
        if !a_pedido && !automatica {
            return;
        }
        self.pintar(|_, v| v.global::<Estado>().set_buscando_version(true));
        let app = self.clone();
        thread::spawn(move || {
            let r = app.versiones.buscar();
            let estado = match &r {
                Ok(Some(v)) => hay_version(v),
                Ok(None) => tr!(
                    "Ya tienes la última versión.",
                    "You already have the latest version."
                )
                .to_owned(),
                // Nadie la pidió: sin internet no se molesta con un error.
                Err(e) if !a_pedido && e.causa.es_pasajera() => String::new(),
                Err(e) => {
                    app.errores.anotar("buscar versión", e, &[]);
                    match e.causa {
                        _ if !a_pedido => "",
                        Causa::SinConexion => tr!(
                            "No se pudo buscar: revisa tu conexión a internet.",
                            "Could not check: review your internet connection."
                        ),
                        _ => tr!(
                            "No se pudo buscar ahora. Inténtalo más tarde.",
                            "Could not check right now. Try again later."
                        ),
                    }
                    .to_owned()
                }
            };
            let nueva = r.ok().flatten();
            app.nueva().0.clone_from(&nueva);
            app.pintar(move |app, v| {
                let e = v.global::<Estado>();
                e.set_buscando_version(false);
                e.set_estado_version(estado.into());
                let Some(nueva) = nueva else { return };
                // Lo que se rechazó una vez solo se vuelve a ofrecer si se busca a mano.
                e.set_avisa_version(!a_pedido && !app.versiones.esta_omitida(&nueva.version));
                e.set_novedades(nueva.novedades().into());
                e.set_version_nueva(nueva.version.into());
            });
        });
    }

    pub(super) fn posponer_version(self: &Arc<Self>) {
        if let Some(v) = &self.nueva().0 {
            self.versiones.omitir(&v.version);
        }
        self.pintar(|_, v| v.global::<Estado>().set_avisa_version(false));
    }

    pub(super) fn instalar_version(self: &Arc<Self>) {
        if !sistema::es_instalada() {
            if let Err(e) = sistema::abrir_pagina(actualizador::PAGINA) {
                self.explicar(&e);
            }
            return;
        }
        let (version, cancelacion) = {
            let mut nueva = self.nueva();
            nueva.1 = Cancelacion::nueva();
            nueva.clone()
        };
        let Some(version) = version else { return };
        self.pintar(|_, v| {
            let e = v.global::<Estado>();
            e.set_fallo_version("".into());
            e.set_avance_version(0.0);
        });
        let app = self.clone();
        thread::spawn(move || {
            let r = app.bajar_e_instalar(&version, &cancelacion);
            let cancelada = cancelacion.cancelada();
            let fallo = match r {
                Ok(true) => return app.pintar(|_, _| drop(slint::quit_event_loop())),
                Ok(false) => tr!(
                    "Espera a que terminen tus descargas y vuelve a intentarlo.",
                    "Wait for your downloads to finish and try again."
                )
                .to_owned(),
                Err(_) if cancelada => String::new(),
                Err(e) => {
                    app.errores.anotar("instalar versión", &e, &[]);
                    format!("{}. {}", e.titulo(), e.solucion())
                }
            };
            app.pintar(move |_, v| {
                let e = v.global::<Estado>();
                e.set_avance_version(-1.0);
                e.set_fallo_version(fallo.into());
            });
        });
    }

    /// Abre el instalador ya comprobado. `false` si hay descargas en marcha.
    pub(super) fn bajar_e_instalar(
        self: &Arc<Self>,
        version: &Version,
        cancelacion: &Cancelacion,
    ) -> Resultado<bool> {
        let mut ultimo = 0;
        let instalador = self.versiones.descargar(version, cancelacion, |hecho| {
            let porcentaje = hecho * 100 / version.bytes.max(1);
            if porcentaje > ultimo {
                ultimo = porcentaje;
                self.pintar(move |_, v| {
                    let avance = porcentaje as f32 / 100.0;
                    v.global::<Estado>().set_avance_version(avance.min(1.0));
                });
            }
        })?;
        // Pudo empezar alguna mientras tanto: reiniciar la cortaría.
        if self.quedan() > 0 {
            return Ok(false);
        }
        if cancelacion.cancelada() {
            return Err(ErrorApp::nuevo(
                Causa::Desconocida,
                tr!("Cancelado", "Canceled"),
            ));
        }
        // El instalador espera a que la app se cierre y al terminar la vuelve a abrir.
        proceso::abrir_aparte(
            std::process::Command::new(&instalador).args(["/SILENT", "/ACTUALIZAR=si"]),
        )
        .map_err(|e| ErrorApp::nuevo(Causa::HerramientaFalla, e.to_string()))?;
        Ok(true)
    }
}

pub(super) fn hay_version(v: &Version) -> String {
    trf!(
        "Está disponible la versión {}.",
        "Version {} is available.",
        v.version
    )
}
