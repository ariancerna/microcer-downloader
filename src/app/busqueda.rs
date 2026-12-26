//! Del enlace pegado al video o la lista encontrados.

use super::*;

const MINIATURA_MAXIMA: u64 = 10 * 1024 * 1024;

/// La búsqueda en curso o su resultado.
#[derive(Default)]
pub(super) struct Hallazgo {
    pub(super) cancelacion: Cancelacion,
    /// Enlace que espera a que los componentes estén listos.
    pub(super) en_espera: Option<String>,
    pub(super) preparando: bool,
    pub(super) video: Option<Video>,
    pub(super) lista: Option<Lista>,
    /// Lista a la que pertenece el video encontrado.
    pub(super) lista_completa: Option<String>,
}

impl App {
    pub(super) fn busqueda(&self) -> MutexGuard<'_, Hallazgo> {
        self.busqueda.lock().unwrap()
    }

    pub(super) fn buscar(self: &Arc<Self>, enlace: String) {
        let enlace = match info::validar_enlace(&enlace) {
            Ok(enlace) => enlace,
            Err(e) => return self.mostrar_fallo(e),
        };
        let programas = self.herramientas.programas();
        let cancelacion = {
            let mut b = self.busqueda();
            b.cancelacion.cancelar();
            b.cancelacion = Cancelacion::nueva();
            b.video = None;
            b.lista = None;
            b.en_espera = programas.is_none().then(|| enlace.clone());
            b.cancelacion.clone()
        };
        let limpio = enlace.clone();
        self.pintar(move |_, v| {
            let e = v.global::<Estado>();
            e.set_enlace(limpio.into());
            e.set_fallo(Fallo::default());
            e.set_copiado("".into());
            e.set_busqueda(Busqueda::Buscando);
        });
        let Some(programas) = programas else {
            return self.preparar();
        };
        let app = self.clone();
        thread::spawn(move || {
            let mut reintentos = Reintentos::default();
            let mut renovado = false;
            let mut programas = programas;
            let r = loop {
                match info::consultar(&enlace, &programas, &app.cookies(), &cancelacion) {
                    // Dos reintentos bastan: aquí hay alguien esperando delante.
                    Err(e) if e.causa.es_pasajera() && reintentos.numero() < 2 => {
                        match reintentos.siguiente() {
                            Some(espera) if cancelacion.dormir(espera) => {}
                            _ => break Ok(None),
                        }
                    }
                    Err(e) if e.causa == Causa::ExtractorAntiguo && !renovado => {
                        renovado = true;
                        match app.herramientas.actualizar_ytdlp(&cancelacion) {
                            Ok(Actualizacion::Instalada(_)) => {
                                programas = app.herramientas.programas().unwrap_or(programas);
                            }
                            _ => break Err(e),
                        }
                    }
                    otro => break otro,
                }
            };
            if cancelacion.cancelada() {
                return;
            }
            match r {
                Ok(Some(Hallado::Video(video))) => app.mostrar_video(*video, &cancelacion),
                Ok(Some(Hallado::Lista(lista))) => app.mostrar_lista(lista, &cancelacion),
                Ok(None) => {}
                Err(e) => {
                    app.pintar(|_, v| v.global::<Estado>().set_busqueda(Busqueda::Vacia));
                    app.mostrar_fallo(e);
                }
            }
        });
    }

    pub(super) fn mostrar_video(self: &Arc<Self>, video: Video, cancelacion: &Cancelacion) {
        let miniatura = video.miniatura.clone();
        {
            let mut b = self.busqueda();
            if cancelacion.cancelada() {
                return;
            }
            b.video = Some(video.clone());
            b.lista_completa = info::lista_de(&video.url);
        }
        self.pintar(move |app, v| {
            let e = v.global::<Estado>();
            e.set_ofrece_lista(app.busqueda().lista_completa.is_some());
            app.mostrar_formatos(&e, true);
            e.set_musica(app.ajustes().musica);
            let detalle: Vec<_> = [video.autor, video.sitio]
                .into_iter()
                .filter(|t| !t.is_empty())
                .collect();
            e.set_ficha(Ficha {
                titulo: video.titulo.into(),
                detalle: detalle.join(" · ").into(),
                duracion: video
                    .duracion
                    .map(texto::duracion)
                    .unwrap_or_default()
                    .into(),
                miniatura: Image::default(),
            });
            e.set_busqueda(Busqueda::Lista);
        });

        // La miniatura llega después para no retrasar lo demás.
        let Some(imagen) = miniatura.and_then(|url| leer_miniatura(&url)) else {
            return;
        };
        if cancelacion.cancelada() {
            return;
        }
        self.pintar(move |_, v| {
            let e = v.global::<Estado>();
            let mut ficha = e.get_ficha();
            ficha.miniatura = Image::from_rgb8(SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(
                imagen.as_raw(),
                imagen.width(),
                imagen.height(),
            ));
            e.set_ficha(ficha);
        });
    }

    pub(super) fn mostrar_lista(self: &Arc<Self>, lista: Lista, cancelacion: &Cancelacion) {
        {
            let mut b = self.busqueda();
            if cancelacion.cancelada() {
                return;
            }
            b.lista = Some(lista.clone());
        }
        self.pintar(move |app, v| {
            let e = v.global::<Estado>();
            let videos: Vec<_> = lista
                .videos
                .iter()
                .map(|x| Elemento {
                    titulo: x.titulo.as_str().into(),
                    duracion: x.duracion.map(texto::duracion).unwrap_or_default().into(),
                    elegido: true,
                })
                .collect();
            let detalle = detalle_de(&lista);
            app.mostrar_formatos(&e, true);
            e.set_musica(app.ajustes().musica);
            e.set_lista_titulo(lista.titulo.into());
            e.set_lista_detalle(detalle.into());
            e.set_elegidos(videos.len() as i32);
            e.set_lista(ModelRc::new(VecModel::from(videos)));
            e.set_busqueda(Busqueda::Coleccion);
        });
    }

    /// El resultado que está en pantalla, en el idioma nuevo.
    pub(super) fn traducir_resultado(&self, e: &Estado) {
        let (hay_video, lista) = {
            let b = self.busqueda();
            (b.video.is_some(), b.lista.clone())
        };
        if let Some(lista) = &lista {
            e.set_lista_detalle(detalle_de(lista).into());
            // El idioma de la app va primero: español e inglés cambian de lugar.
            if let i @ 1..=2 = e.get_idioma() {
                e.set_idioma(3 - i);
            }
        }
        if hay_video || lista.is_some() {
            self.nombrar_subtitulos(e);
            self.mostrar_formatos(e, false);
            self.revisar_recorte();
        }
    }

    pub(super) fn buscar_lista(self: &Arc<Self>) {
        let lista = self.busqueda().lista_completa.clone();
        if let Some(enlace) = lista {
            self.buscar(enlace);
        }
    }

    /// Marca o desmarca los videos indicados; todos si no se indica ninguno.
    pub(super) fn elegir(&self, cual: Option<usize>, marcar: Option<bool>) {
        let Some(ventana) = self.ventana.upgrade() else {
            return;
        };
        let e = ventana.global::<Estado>();
        let lista = e.get_lista();
        for i in 0..lista.row_count() {
            if cual.is_none_or(|c| c == i)
                && let Some(mut x) = lista.row_data(i)
            {
                x.elegido = marcar.unwrap_or(!x.elegido);
                lista.set_row_data(i, x);
            }
        }
        e.set_elegidos(lista.iter().filter(|x| x.elegido).count() as i32);
    }

    pub(super) fn limpiar(self: &Arc<Self>) {
        let mut b = self.busqueda();
        b.cancelacion.cancelar();
        b.en_espera = None;
        b.video = None;
        b.lista = None;
        drop(b);
        self.pintar(|_, v| {
            let e = v.global::<Estado>();
            e.set_enlace("".into());
            e.set_fallo(Fallo::default());
            e.set_busqueda(Busqueda::Vacia);
        });
    }

    pub(super) fn reintentar(self: &Arc<Self>) {
        self.pintar(|app, v| {
            let enlace = v.global::<Estado>().get_enlace().to_string();
            if app.herramientas.programas().is_none() {
                app.preparar();
            } else if !enlace.is_empty() {
                app.buscar(enlace);
            } else {
                v.global::<Estado>().set_fallo(Fallo::default());
            }
        });
    }
}

pub(super) fn leer_miniatura(url: &str) -> Option<RgbImage> {
    if !url.starts_with("http") {
        return None;
    }
    let bytes = red::leer_bytes(url, MINIATURA_MAXIMA).ok()?;
    let imagen = image::load_from_memory(&bytes).ok()?;
    Some(imagen.thumbnail(640, 640).into_rgb8())
}

fn detalle_de(lista: &Lista) -> String {
    let n = lista.videos.len();
    let cuantos = if n == info::MAXIMO_LISTA {
        trf!("Primeros {n} videos", "First {n} videos")
    } else {
        trf!("{n} videos", "{n} videos")
    };
    if lista.autor.is_empty() {
        cuantos
    } else {
        format!("{} · {cuantos}", lista.autor)
    }
}
