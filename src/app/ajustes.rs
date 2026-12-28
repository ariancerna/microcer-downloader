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
        e.set_nombres(a.nombres as i32);
        e.set_sin_patrocinios(a.sin_patrocinios);
        e.set_simultaneas(a.simultaneas as i32);
        e.set_limite(a.limite as i32);
        e.set_ofrece_enlaces(a.ofrecer_enlaces);
        e.set_avisa_al_terminar(a.avisar_al_terminar);
        e.set_lengua(a.idioma as i32);
        e.set_apariencia(a.apariencia as i32);
        e.set_abre_carpeta(a.abrir_carpeta);
        e.set_usa_bandeja(a.bandeja);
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
        self.mostrar_perfiles(&e);
        self.mostrar_version(ventana);
    }

    pub(super) fn leer_ajustes(self: &Arc<Self>) {
        let Some(ventana) = self.ventana.upgrade() else {
            return;
        };
        let e = ventana.global::<Estado>();
        let antes = self.ajustes().idioma;
        self.cambiar_ajustes(|a| {
            a.musica = e.get_prefiere_musica();
            a.altura = e.get_altura_preferida() as u32;
            a.kbps = e.get_kbps_preferidos() as u32;
            a.caratula = e.get_caratula();
            a.nombres = match e.get_nombres() {
                1 => Modelo::Autor,
                2 => Modelo::TituloAutor,
                3 => Modelo::Fecha,
                4 => Modelo::Numero,
                _ => Modelo::Titulo,
            };
            a.sin_patrocinios = e.get_sin_patrocinios();
            a.simultaneas = e.get_simultaneas().clamp(1, 4) as usize;
            a.limite = e.get_limite().max(0) as u32;
            a.ofrecer_enlaces = e.get_ofrece_enlaces();
            a.avisar_al_terminar = e.get_avisa_al_terminar();
            a.idioma = match e.get_lengua() {
                1 => Idioma::Espanol,
                2 => Idioma::Ingles,
                _ => Idioma::Sistema,
            };
            a.apariencia = match e.get_apariencia() {
                1 => Apariencia::Clara,
                2 => Apariencia::Oscura,
                _ => Apariencia::Sistema,
            };
            a.abrir_carpeta = e.get_abre_carpeta();
            a.bandeja = e.get_usa_bandeja();
            a.actualizar_ytdlp = e.get_actualiza_solo();
            a.buscar_versiones = e.get_busca_versiones();
        });
        self.aplicar_colores(&ventana);
        self.aplicar_bandeja(&ventana);
        if self.ajustes().idioma != antes {
            self.traducir(&e);
        }
        // Puede que ahora quepan más descargas a la vez.
        self.cambiar_cola(|_| {});
    }

    pub(super) fn aplicar_idioma(&self) {
        self.ajustes().idioma.aplicar();
        // El idioma sin traducir, el español, no tiene nombre para Slint.
        let nombre = if es_ingles() { "en" } else { "" };
        if let Err(e) = slint::select_bundled_translation(nombre) {
            let e = ErrorApp::nuevo(Causa::Desconocida, e.to_string());
            self.errores.anotar("idioma", &e, &[]);
        }
    }

    /// Vuelve a escribir en el idioma nuevo lo que ya estaba en pantalla.
    fn traducir(self: &Arc<Self>, e: &Estado) {
        let antes = es_ingles();
        self.aplicar_idioma();
        if antes == es_ingles() {
            return;
        }
        e.set_aviso_ytdlp("".into());
        e.set_aviso_registro("".into());
        e.set_fallo_version("".into());
        let nueva = self.nueva().0.clone();
        e.set_estado_version(nueva.as_ref().map(hay_version).unwrap_or_default().into());
        e.set_novedades(nueva.as_ref().map_or("", Version::novedades).into());
        if e.get_fallo().visible
            && let Some(error) = &*self.fallo.lock().unwrap()
        {
            e.set_fallo(fallo(error));
        }
        self.traducir_resultado(e);
        self.mostrar_perfiles(e);
        self.pintar_cola();
        self.cargar_historial();
        self.mostrar_canales();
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
            .set_title(tr!(
                "Elige tu archivo cookies.txt",
                "Choose your cookies.txt file"
            ))
            .add_filter(tr!("Archivo de cookies", "Cookies file"), &["txt"])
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

    /// La de un perfil no cambia la habitual.
    pub(super) fn cambiar_carpeta(self: &Arc<Self>, cual: Carpeta) {
        let Some(ventana) = self.ventana.upgrade() else {
            return;
        };
        let dialogo = rfd::FileDialog::new()
            .set_title(tr!(
                "Elige dónde guardar tus descargas",
                "Choose where to save your downloads"
            ))
            .set_directory(if cual == Carpeta::Habitual {
                self.ajustes().carpeta.clone()
            } else {
                self.destino()
            })
            .set_parent(&ventana.window().window_handle());
        let app = self.clone();
        thread::spawn(move || {
            if let Some(carpeta) = dialogo.pick_folder() {
                {
                    let mut b = app.busqueda();
                    let propia = match cual {
                        Carpeta::Habitual => false,
                        Carpeta::Actual => b.carpeta.is_some(),
                        Carpeta::Perfil => true,
                    };
                    if propia {
                        b.carpeta = Some(carpeta);
                    } else {
                        drop(b);
                        app.cambiar_ajustes(|a| a.carpeta = carpeta);
                    }
                }
                app.pintar(|app, v| app.mostrar_ajustes(v));
            }
        });
    }
}
