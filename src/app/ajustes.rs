//! Preferencias del usuario.

use super::*;

impl App {
    pub(super) fn ajustes(&self) -> MutexGuard<'_, Ajustes> {
        self.ajustes.lock().unwrap()
    }

    pub(super) fn mostrar_ajustes(&self, ventana: &Ventana) {
        let e = ventana.global::<Estado>();
        let a = self.ajustes();
        e.set_carpeta(a.carpeta.display().to_string().into());
        e.set_prefiere_musica(a.musica);
        e.set_altura_preferida(a.altura as i32);
        e.set_kbps_preferidos(a.kbps as i32);
        e.set_caratula(a.caratula);
        e.set_simultaneas(a.simultaneas as i32);
        e.set_limite(a.limite as i32);
        e.set_ofrece_enlaces(a.ofrecer_enlaces);
        e.set_avisa_al_terminar(a.avisar_al_terminar);
        e.set_apariencia(a.apariencia as i32);
        e.set_abre_carpeta(a.abrir_carpeta);
        e.set_actualiza_solo(a.actualizar_ytdlp);
        let (cookies, archivo) = match &a.cookies {
            Cookies::Ninguna => (0, String::new()),
            Cookies::Firefox => (1, String::new()),
            Cookies::Archivo(ruta) => (2, ruta.display().to_string()),
        };
        e.set_cookies(cookies);
        e.set_cookies_archivo(archivo.into());
        e.set_busca_versiones(a.buscar_versiones);
        e.set_instalable(sistema::es_instalada());
        e.set_version_app(env!("CARGO_PKG_VERSION").into());
        drop(a);
        self.mostrar_version(ventana);
    }

    pub(super) fn leer_ajustes(self: &Arc<Self>) {
        let Some(ventana) = self.ventana.upgrade() else {
            return;
        };
        let e = ventana.global::<Estado>();
        self.cambiar_ajustes(|a| {
            a.musica = e.get_prefiere_musica();
            a.altura = e.get_altura_preferida() as u32;
            a.kbps = e.get_kbps_preferidos() as u32;
            a.caratula = e.get_caratula();
            a.simultaneas = e.get_simultaneas().clamp(1, 4) as usize;
            a.limite = e.get_limite().max(0) as u32;
            a.ofrecer_enlaces = e.get_ofrece_enlaces();
            a.avisar_al_terminar = e.get_avisa_al_terminar();
            a.apariencia = match e.get_apariencia() {
                1 => Apariencia::Clara,
                2 => Apariencia::Oscura,
                _ => Apariencia::Sistema,
            };
            a.abrir_carpeta = e.get_abre_carpeta();
            a.actualizar_ytdlp = e.get_actualiza_solo();
            a.buscar_versiones = e.get_busca_versiones();
        });
        self.aplicar_colores(&ventana);
        // Puede que ahora quepan más descargas a la vez.
        self.cambiar_cola(|_| {});
    }

    pub(super) fn cambiar_ajustes(self: &Arc<Self>, cambio: impl FnOnce(&mut Ajustes)) {
        let mut ajustes = self.ajustes();
        cambio(&mut ajustes);
        let r = almacen::guardar(&self.datos.join("ajustes.json"), &*ajustes);
        drop(ajustes);
        if let Err(e) = r {
            self.mostrar_fallo(e.into());
        }
    }

    pub(super) fn elegir_cookies(self: &Arc<Self>, cual: i32) {
        let elegidas = match cual {
            0 => Cookies::Ninguna,
            1 => Cookies::Firefox,
            _ => return self.elegir_archivo_de_cookies(),
        };
        self.cambiar_ajustes(|a| a.cookies = elegidas);
        self.pintar(|app, v| app.mostrar_ajustes(v));
    }

    pub(super) fn elegir_archivo_de_cookies(self: &Arc<Self>) {
        let Some(ventana) = self.ventana.upgrade() else {
            return;
        };
        let dialogo = rfd::FileDialog::new()
            .set_title("Elige tu archivo cookies.txt")
            .add_filter("Archivo de cookies", &["txt"])
            .set_parent(&ventana.window().window_handle());
        let app = self.clone();
        thread::spawn(move || {
            if let Some(archivo) = dialogo.pick_file() {
                match cookies::comprobar(&archivo) {
                    Ok(()) => app.cambiar_ajustes(|a| a.cookies = Cookies::Archivo(archivo)),
                    Err(e) => app.explicar(&e),
                }
            }
            // Si no se eligió nada, la pantalla vuelve a lo que había.
            app.pintar(|app, v| app.mostrar_ajustes(v));
        });
    }

    pub(super) fn cambiar_carpeta(self: &Arc<Self>) {
        let Some(ventana) = self.ventana.upgrade() else {
            return;
        };
        let dialogo = rfd::FileDialog::new()
            .set_title("Elige dónde guardar tus descargas")
            .set_directory(&self.ajustes().carpeta)
            .set_parent(&ventana.window().window_handle());
        let app = self.clone();
        thread::spawn(move || {
            if let Some(carpeta) = dialogo.pick_folder() {
                app.cambiar_ajustes(|a| a.carpeta = carpeta);
                app.pintar(|app, v| app.mostrar_ajustes(v));
            }
        });
    }
}
