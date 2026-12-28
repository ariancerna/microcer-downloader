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
    /// De dónde salió la lista, si son enlaces sueltos.
    pub(super) varios: Option<Leidos>,
    /// La del perfil aplicado, solo para este resultado.
    pub(super) carpeta: Option<PathBuf>,
    /// Lista a la que pertenece el video encontrado.
    pub(super) lista_completa: Option<String>,
}

impl App {
    pub(super) fn busqueda(&self) -> MutexGuard<'_, Hallazgo> {
        self.busqueda.lock().unwrap()
    }

    pub(super) fn buscar(self: &Arc<Self>, texto: String) {
        let leidos = Some(enlaces::leer(&texto)).filter(Leidos::son_varios);
        let enlace = match (&leidos, info::validar_enlace(&texto)) {
            (Some(_), _) => texto.split_whitespace().collect::<Vec<_>>().join(" "),
            (None, Ok(enlace)) => enlace,
            (None, Err(e)) => return self.mostrar_fallo(e),
        };
        let programas = self.herramientas.programas();
        let cancelacion = {
            let mut b = self.busqueda();
            b.cancelacion.cancelar();
            b.cancelacion = Cancelacion::nueva();
            b.video = None;
            b.lista = None;
            b.varios = None;
            b.carpeta = None;
            b.en_espera = programas.is_none().then(|| texto.clone());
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
        if let Some(leidos) = leidos {
            return self.mostrar_varios(leidos, &cancelacion);
        }
        let app = self.clone();
        thread::spawn(move || {
            let mut reintentos = Reintentos::default();
            let mut renovado = 0;
            let mut reparado = false;
            let mut programas = programas;
            let r = loop {
                let inicio = Instant::now();
                match info::consultar(&enlace, &programas, &app.cookies(), &cancelacion) {
                    // Dos reintentos bastan: aquí hay alguien esperando delante.
                    Err(e) if e.causa.es_pasajera() && reintentos.numero() < 2 => {
                        match reintentos.siguiente() {
                            Some(espera) if cancelacion.dormir(espera) => {}
                            _ => break Ok(None),
                        }
                    }
                    Err(e) if e.causa == Causa::ExtractorAntiguo && renovado < RENOVACIONES => {
                        renovado += 1;
                        match app.herramientas.renovar(&programas.ytdlp, &cancelacion) {
                            Ok(true) => {
                                programas = app.herramientas.programas().unwrap_or(programas);
                            }
                            _ => break Err(e),
                        }
                    }
                    Err(e) if e.causa == Causa::HerramientaFalla && !reparado => {
                        reparado = true;
                        match app.herramientas.reparar(inicio, &cancelacion) {
                            Ok(true) => {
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
            app.poner_musica(&e, app.ajustes().musica);
            app.mostrar_perfiles(&e);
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
            e.set_ya_descargado("".into());
            e.set_busqueda(Busqueda::Lista);
        });
        self.revisar_repetidos();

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
            b.lista = Some(lista);
        }
        self.pintar(|app, v| {
            let Some(lista) = app.busqueda().lista.clone() else {
                return;
            };
            let e = v.global::<Estado>();
            let videos: Vec<_> = lista
                .videos
                .iter()
                .map(|x| Elemento {
                    titulo: sin_adornos(&x.titulo).into(),
                    duracion: x.duracion.map(texto::duracion).unwrap_or_default().into(),
                    elegido: true,
                    repetido: false,
                })
                .collect();
            app.mostrar_formatos(&e, true);
            app.poner_musica(&e, app.ajustes().musica);
            app.mostrar_perfiles(&e);
            app.nombrar_lista(&e);
            e.set_elegidos(videos.len() as i32);
            e.set_repetidos(0);
            e.set_lista(ModelRc::new(VecModel::from(videos)));
            e.set_busqueda(Busqueda::Coleccion);
        });
        self.revisar_repetidos();
    }

    /// Señala lo que ya se descargó, aunque el archivo ya no esté en su sitio.
    pub(super) fn revisar_repetidos(self: &Arc<Self>) {
        let app = self.clone();
        // Aparte: hay que mirar en el disco, y uno de red puede tardar.
        thread::spawn(move || {
            let (videos, cancelacion) = {
                let b = app.busqueda();
                let videos: Vec<_> = match (&b.video, &b.lista) {
                    (Some(v), _) => vec![identidad(&v.url, v.parte)],
                    (_, Some(l)) => {
                        let videos = l.videos.iter();
                        videos.map(|v| identidad(&v.url, v.parte)).collect()
                    }
                    _ => return,
                };
                (videos, b.cancelacion.clone())
            };
            let hechos = app.historial().por_video();
            let hallados: Vec<Option<&Hecho>> = videos.iter().map(|v| hechos.get(v)).collect();
            let repetidos: Vec<bool> = hallados.iter().map(Option::is_some).collect();
            let (texto, id) = match hallados[..] {
                [Some(hecho)] => app.ya_descargado(hecho),
                _ => Default::default(),
            };
            app.pintar(move |app, v| {
                if cancelacion.cancelada() {
                    return;
                }
                let e = v.global::<Estado>();
                if app.busqueda().lista.is_none() {
                    e.set_ya_descargado(texto.into());
                    e.set_ya_id(id.into());
                    return;
                }
                let lista = e.get_lista();
                for (i, repetido) in repetidos.into_iter().enumerate() {
                    if let Some(mut x) = lista.row_data(i)
                        && x.repetido != repetido
                    {
                        x.repetido = repetido;
                        lista.set_row_data(i, x);
                    }
                }
                contar_elegidos(&e);
            });
        });
    }

    /// Qué decir de un video repetido y cuál es en el historial, si se puede abrir.
    fn ya_descargado(&self, hecho: &Hecho) -> (String, String) {
        let archivo = {
            let historial = self.historial();
            let entrada = historial.entradas().iter().find(|e| e.id == hecho.id);
            entrada.map(|e| e.archivo.clone())
        };
        let (fecha, calidad) = (texto::fecha(hecho.fecha), &hecho.calidad);
        let mut texto = trf!(
            "Ya lo descargaste\n{fecha} · {calidad}",
            "You already downloaded it\n{fecha} · {calidad}"
        );
        if archivo.is_some_and(|a| a.is_file()) {
            return (texto, hecho.id.clone());
        }
        texto.push_str(tr!(
            "\nEl archivo ya no está donde se guardó.",
            "\nThe file is no longer where it was saved."
        ));
        (texto, String::new())
    }

    /// Deja sin marcar lo que ya se descargó.
    pub(super) fn quitar_repetidos(&self) {
        self.marcar(|_, x| x.elegido && !x.repetido);
    }

    /// Los enlaces sueltos se muestran como una lista, sin consultar ninguno:
    /// pedirlos todos de golpe haría que el sitio bloqueara la conexión.
    fn mostrar_varios(self: &Arc<Self>, leidos: Leidos, cancelacion: &Cancelacion) {
        let videos = leidos.enlaces.iter().map(|url| info::Elemento {
            url: url.clone(),
            titulo: url.clone(),
            ..Default::default()
        });
        let lista = Lista {
            titulo: String::new(),
            autor: String::new(),
            videos: videos.collect(),
            hay_mas: false,
        };
        self.busqueda().varios = Some(leidos);
        self.mostrar_lista(lista, cancelacion);
    }

    fn nombrar_lista(&self, e: &Estado) {
        let b = self.busqueda();
        let Some(lista) = &b.lista else { return };
        let (titulo, detalle, avisos) = match &b.varios {
            Some(leidos) => (
                tr!("Varios enlaces", "Several links").to_owned(),
                contar(leidos),
                problemas(leidos),
            ),
            None => (lista.titulo.clone(), detalle_de(lista), cortada(lista)),
        };
        e.set_varios(b.varios.is_some());
        e.set_lista_titulo(titulo.into());
        e.set_lista_detalle(detalle.into());
        e.set_lista_avisos(avisos.into());
    }

    /// Busca lo que haya en el portapapeles.
    pub(super) fn pegar(self: &Arc<Self>) {
        let app = self.clone();
        thread::spawn(move || {
            if let Some(texto) = sistema::portapapeles().filter(|t| !t.trim().is_empty()) {
                app.buscar(texto);
            }
        });
    }

    pub(super) fn elegir_archivo_de_enlaces(self: &Arc<Self>) {
        let Some(ventana) = self.ventana.upgrade() else {
            return;
        };
        let dialogo = rfd::FileDialog::new()
            .set_title(tr!(
                "Elige un archivo con enlaces",
                "Choose a file with links"
            ))
            .add_filter(tr!("Archivo de texto", "Text file"), &["txt"])
            .set_parent(&ventana.window().window_handle());
        let app = self.clone();
        thread::spawn(move || {
            if let Some(ruta) = dialogo.pick_file() {
                app.abrir_enlaces(&ruta);
            }
        });
    }

    /// Lee los enlaces de un archivo elegido o arrastrado a la ventana.
    pub(super) fn abrir_enlaces(self: &Arc<Self>, ruta: &std::path::Path) {
        self.pintar(|_, v| v.global::<Estado>().set_pagina(0));
        let leido = enlaces::leer_archivo(ruta).and_then(|texto| {
            let l = enlaces::leer(&texto);
            if l.enlaces.is_empty() && l.listas.is_empty() {
                return Err(ErrorApp::nuevo(
                    Causa::SinEnlaces,
                    ruta.display().to_string(),
                ));
            }
            // Con uno solo se busca como siempre, aunque haya otras líneas.
            Ok(if l.son_varios() {
                texto
            } else {
                [l.enlaces, l.listas].concat().remove(0)
            })
        });
        match leido {
            Ok(texto) => self.buscar(texto),
            Err(e) => self.mostrar_fallo(e),
        }
    }

    /// El resultado que está en pantalla, en el idioma nuevo.
    pub(super) fn traducir_resultado(self: &Arc<Self>, e: &Estado) {
        let (hay_video, hay_lista) = {
            let b = self.busqueda();
            (b.video.is_some(), b.lista.is_some())
        };
        if hay_lista {
            self.nombrar_lista(e);
            // El idioma de la app va primero: español e inglés cambian de lugar.
            if let i @ 1..=2 = e.get_idioma() {
                e.set_idioma(3 - i);
            }
            if let i @ 1..=2 = e.get_voz() {
                e.set_voz(3 - i);
            }
        }
        if hay_video || hay_lista {
            self.nombrar_subtitulos(e);
            self.nombrar_voces(e);
            self.mostrar_formatos(e, false);
            self.revisar_recorte();
        }
        self.revisar_repetidos();
    }

    pub(super) fn buscar_lista(self: &Arc<Self>) {
        let lista = self.busqueda().lista_completa.clone();
        if let Some(enlace) = lista {
            self.buscar(enlace);
        }
    }

    /// Marca o desmarca los videos indicados; todos si no se indica ninguno.
    pub(super) fn elegir(&self, cual: Option<usize>, marcar: Option<bool>) {
        self.marcar(|i, x| {
            if cual.is_none_or(|c| c == i) {
                marcar.unwrap_or(!x.elegido)
            } else {
                x.elegido
            }
        });
    }

    fn marcar(&self, elegir: impl Fn(usize, &Elemento) -> bool) {
        let Some(ventana) = self.ventana.upgrade() else {
            return;
        };
        let e = ventana.global::<Estado>();
        let lista = e.get_lista();
        for i in 0..lista.row_count() {
            if let Some(mut x) = lista.row_data(i) {
                let elegido = elegir(i, &x);
                if x.elegido != elegido {
                    x.elegido = elegido;
                    lista.set_row_data(i, x);
                }
            }
        }
        contar_elegidos(&e);
    }

    pub(super) fn limpiar(self: &Arc<Self>) {
        let mut b = self.busqueda();
        b.cancelacion.cancelar();
        b.en_espera = None;
        b.video = None;
        b.lista = None;
        b.varios = None;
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

fn contar_elegidos(e: &Estado) {
    let elegidos: Vec<_> = e.get_lista().iter().filter(|x| x.elegido).collect();
    e.set_elegidos(elegidos.len() as i32);
    e.set_repetidos(elegidos.iter().filter(|x| x.repetido).count() as i32);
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
    let cuantos = trf!("{n} videos", "{n} videos");
    if lista.autor.is_empty() {
        cuantos
    } else {
        format!("{} · {cuantos}", lista.autor)
    }
}

fn cortada(lista: &Lista) -> String {
    if !lista.hay_mas {
        return String::new();
    }
    let n = lista.videos.len();
    trf!(
        "La lista es más larga: solo se muestran los primeros {n} videos.",
        "The playlist is longer: only the first {n} videos are shown."
    )
}

/// Un enlace se reconoce mejor sin lo que todos tienen en común.
pub(super) fn sin_adornos(titulo: &str) -> &str {
    let t = titulo.trim_start_matches("https://");
    t.trim_start_matches("http://").trim_start_matches("www.")
}

fn contar(l: &Leidos) -> String {
    let n = l.enlaces.len();
    let mut partes = vec![if n == 1 {
        tr!("1 enlace", "1 link").to_owned()
    } else {
        trf!("{n} enlaces", "{n} links")
    }];
    match l.repetidos {
        0 => {}
        1 => partes.push(tr!("1 repetido", "1 duplicate").to_owned()),
        r => partes.push(trf!("{r} repetidos", "{r} duplicates")),
    }
    partes.join(" · ")
}

/// Lo que no se va a descargar, y por qué.
fn problemas(l: &Leidos) -> String {
    let mut avisos = Vec::new();
    if !l.listas.is_empty() {
        let cuales = nombrar(&l.listas);
        avisos.push(trf!(
            "Son listas completas; búscalas por separado: {cuales}",
            "These are full playlists; search for them separately: {cuales}"
        ));
    }
    if !l.malas.is_empty() {
        let cuales = nombrar(&l.malas);
        avisos.push(trf!(
            "No tienen ningún enlace: {cuales}",
            "These have no link: {cuales}"
        ));
    }
    if l.sobran > 0 {
        let (n, maximo) = (l.sobran, info::MAXIMO_LISTA);
        avisos.push(trf!(
            "Quedaron fuera {n}: el máximo es {maximo} a la vez.",
            "{n} were left out: the maximum is {maximo} at a time."
        ));
    }
    avisos.join("\n")
}

/// Las tres primeras, recortadas, y cuántas más hay.
fn nombrar(lineas: &[String]) -> String {
    let mut texto = lineas
        .iter()
        .take(3)
        .map(|l| {
            let corta: String = sin_adornos(l).chars().take(50).collect();
            format!("«{corta}»")
        })
        .collect::<Vec<_>>()
        .join(", ");
    if let Some(mas) = lineas.len().checked_sub(3).filter(|m| *m > 0) {
        texto.push_str(&trf!(" y {mas} más", " and {mas} more"));
    }
    texto
}
