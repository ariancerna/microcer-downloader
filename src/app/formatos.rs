//! Calidades, subtítulos y recorte del resultado.

use super::*;

impl App {
    /// Calidades de video y de música para los tipos de archivo elegidos.
    pub(super) fn calidades(&self, e: &Estado) -> [Vec<Calidad>; 2] {
        self.calidades_de(
            Contenedor::TODOS[e.get_contenedor().clamp(0, 2) as usize],
            Sonido::TODOS[e.get_sonido().clamp(0, 4) as usize],
            self.voz_elegida(e).as_deref(),
        )
    }

    pub(super) fn calidades_de(
        &self,
        contenedor: Contenedor,
        sonido: Sonido,
        voz: Option<&str>,
    ) -> [Vec<Calidad>; 2] {
        match &self.busqueda().video {
            Some(v) => [
                calidades(&v.formatos, v.duracion, contenedor, voz),
                calidades_audio(&v.formatos, v.duracion, sonido, voz),
            ],
            None => [
                calidades_lista(contenedor),
                calidades_audio(&[], None, sonido, voz),
            ],
        }
    }

    /// La que se propondría para un video o, sin él, la de las listas.
    pub(super) fn calidad_habitual(&self, video: Option<&Video>) -> Option<Calidad> {
        let a = self.ajustes();
        let nada = Vec::new();
        let formatos = video.map_or(&nada, |v| &v.formatos);
        let duracion = video.and_then(|v| v.duracion);
        let calidades = if sin_imagen(formatos) || (a.musica && !sin_sonido(formatos)) {
            calidades_audio(formatos, duracion, Sonido::Mp3, None)
        } else if video.is_some() {
            calidades(formatos, duracion, Contenedor::Mp4, None)
        } else {
            calidades_lista(Contenedor::Mp4)
        };
        let mut calidad = calidades.get(a.elegir(&calidades))?.clone();
        calidad.pedido = calidad.pedido.con_caratula(a.caratula);
        Some(calidad)
    }

    pub(super) fn calidad_elegida(&self, e: &Estado) -> Option<Calidad> {
        let [videos, audios] = self.calidades(e);
        let mut calidad = if e.get_musica() {
            audios.into_iter().nth(e.get_audio_elegido() as usize)
        } else {
            videos.into_iter().nth(e.get_video_elegido() as usize)
        }?;
        calidad.pedido = calidad
            .pedido
            .con_caratula(e.get_caratula())
            .con_voz(self.voz_elegida(e));
        Some(calidad)
    }

    /// Elige música o video. Si el resultado solo trae uno de los dos, es ese.
    pub(super) fn poner_musica(&self, e: &Estado, musica: bool) {
        let (sin_imagen, sin_sonido) = match &self.busqueda().video {
            Some(v) => (sin_imagen(&v.formatos), sin_sonido(&v.formatos)),
            None => (false, false),
        };
        e.set_sin_imagen(sin_imagen);
        e.set_sin_sonido(sin_sonido);
        e.set_musica(sin_imagen || (musica && !sin_sonido));
    }

    /// Muestra las calidades del tipo de archivo elegido. Con un resultado
    /// nuevo se propone la habitual; si no, se conserva la que estaba marcada.
    pub(super) fn mostrar_formatos(&self, e: &Estado, nuevo: bool) {
        let posibles = match &self.busqueda().video {
            Some(v) => contenedores(&v.formatos),
            None => Contenedor::TODOS.to_vec(),
        };
        if e.get_contenedor() as usize >= posibles.len() {
            e.set_contenedor(0);
        }
        if nuevo {
            self.nombrar_subtitulos(e);
            e.set_idioma(0);
            self.nombrar_voces(e);
            e.set_voz(0);
            let duracion = self.busqueda().video.as_ref().and_then(|v| v.duracion);
            e.set_recortar(false);
            e.set_desde("0:00".into());
            e.set_hasta(duracion.map(texto::duracion).unwrap_or_default().into());
        }
        e.set_contenedores(nombres(posibles.iter().map(|c| c.extension())));
        e.set_sonidos(nombres(Sonido::TODOS.iter().map(|s| s.extension())));
        e.set_nota_video(Contenedor::TODOS[e.get_contenedor() as usize].nota().into());
        let sonido = Sonido::TODOS[e.get_sonido() as usize];
        e.set_nota_audio(sonido.nota().into());
        e.set_admite_caratula(sonido.admite_caratula());

        let ajustes = self.ajustes().clone();
        let elegir = |calidades: &[Calidad], antes: Option<Opcion>| {
            let misma = antes
                .filter(|_| !nuevo)
                .and_then(|o| calidades.iter().position(|c| o.nombre == c.nombre.as_str()));
            misma.unwrap_or_else(|| ajustes.elegir(calidades)) as i32
        };
        let [videos, audios] = self.calidades(e);
        let video = elegir(
            &videos,
            e.get_videos().row_data(e.get_video_elegido() as usize),
        );
        let audio = elegir(
            &audios,
            e.get_audios().row_data(e.get_audio_elegido() as usize),
        );
        let es_lista = self.busqueda().video.is_none();
        let pie = |c: &Calidad| match c.bytes {
            Some(b) => trf!("Aprox. {}", "About {}", texto::tamano(b)),
            None if !es_lista => tr!("Tamaño desconocido", "Unknown size").into(),
            None if c.pedido.es_audio() => tr!("Por canción", "Per song").into(),
            None => tr!("Como máximo", "At most").into(),
        };
        e.set_videos(opciones(&videos, pie));
        e.set_audios(opciones(&audios, pie));
        e.set_video_elegido(video);
        e.set_audio_elegido(audio);
    }

    pub(super) fn nombrar_subtitulos(&self, e: &Estado) {
        let idiomas = match &self.busqueda().video {
            Some(v) => v.subtitulos.iter().map(|s| s.nombre()).collect(),
            None => subtitulos::para_listas()
                .map(|i| subtitulos::nombre(i, None))
                .to_vec(),
        };
        let ninguno = tr!("Sin subtítulos", "No subtitles").to_owned();
        let todos = std::iter::once(ninguno).chain(idiomas);
        let todos: Vec<SharedString> = todos.map(Into::into).collect();
        e.set_idiomas(ModelRc::new(VecModel::from(todos)));
    }

    /// Con un solo idioma no hay nada que elegir y la lista queda vacía.
    pub(super) fn nombrar_voces(&self, e: &Estado) {
        let nombrar = |codigo: &str| subtitulos::nombre(codigo, None);
        let (primera, otras) = match &self.busqueda().video {
            Some(v) if v.voces.otras.is_empty() => {
                return e.set_voces(ModelRc::default());
            }
            Some(v) => {
                let habitual = nombrar(&v.voces.habitual);
                let primera = if v.voces.es_original {
                    trf!("{habitual} · original", "{habitual} · original")
                } else {
                    habitual
                };
                (primera, v.voces.otras.iter().map(|v| nombrar(v)).collect())
            }
            None => (
                tr!("Original", "Original").to_owned(),
                subtitulos::para_listas().map(nombrar).to_vec(),
            ),
        };
        let todas = std::iter::once(primera).chain::<Vec<String>>(otras);
        let todas: Vec<SharedString> = todas.map(Into::into).collect();
        e.set_voces(ModelRc::new(VecModel::from(todas)));
    }

    /// Idioma del audio, si no es el que suena sin elegir nada.
    pub(super) fn voz_elegida(&self, e: &Estado) -> Option<String> {
        let i = usize::try_from(e.get_voz()).ok()?.checked_sub(1)?;
        match &self.busqueda().video {
            Some(v) => v.voces.otras.get(i).cloned(),
            None => subtitulos::para_listas().get(i).map(|v| (*v).to_owned()),
        }
    }

    pub(super) fn subtitulos_elegidos(&self, e: &Estado) -> Option<Eleccion> {
        let i = usize::try_from(e.get_idioma()).ok()?.checked_sub(1)?;
        if e.get_musica() {
            return None;
        }
        let idioma = match &self.busqueda().video {
            Some(v) => v.subtitulos.get(i)?.codigo.clone(),
            None => (*subtitulos::para_listas().get(i)?).to_owned(),
        };
        Some(Eleccion {
            idioma,
            aparte: e.get_srt_aparte(),
        })
    }

    /// Fragmento pedido, o el motivo por el que no sirve lo escrito.
    pub(super) fn recorte(&self, e: &Estado) -> Option<Result<Recorte, String>> {
        if !e.get_recortar() || !e.get_admite_recorte() {
            return None;
        }
        let duracion = self.busqueda().video.as_ref()?.duracion;
        Some(Recorte::leer(&e.get_desde(), &e.get_hasta(), duracion))
    }

    pub(super) fn revisar_recorte(&self) {
        let Some(ventana) = self.ventana.upgrade() else {
            return;
        };
        let e = ventana.global::<Estado>();
        let recorte = self.recorte(&e);
        e.set_recorte_valido(!matches!(recorte, Some(Err(_))));
        let nota = match recorte {
            Some(Ok(r)) => trf!(
                "Se guardará un fragmento de {}.",
                "A clip of {} will be saved.",
                texto::duracion(r.segundos())
            ),
            Some(Err(motivo)) => motivo,
            None => String::new(),
        };
        e.set_nota_recorte(nota.into());
    }

    pub(super) fn cambiar_formato(&self) {
        if let Some(ventana) = self.ventana.upgrade() {
            self.mostrar_formatos(&ventana.global::<Estado>(), false);
        }
    }
}

/// Tipos de archivo, tal como se leen en pantalla.
pub(super) fn nombres<'a>(extensiones: impl Iterator<Item = &'a str>) -> ModelRc<SharedString> {
    let lista: Vec<_> = extensiones.map(|e| e.to_uppercase().into()).collect();
    ModelRc::new(VecModel::from(lista))
}

pub(super) fn opciones(calidades: &[Calidad], pie: impl Fn(&Calidad) -> String) -> ModelRc<Opcion> {
    let lista: Vec<_> = calidades
        .iter()
        .map(|c| Opcion {
            nombre: c.nombre.as_str().into(),
            tamano: pie(c).into(),
        })
        .collect();
    ModelRc::new(VecModel::from(lista))
}

/// Queda guardado con la descarga, así que solo lleva lo que no cambia de idioma.
pub(super) fn nombre_calidad(calidad: &Calidad) -> String {
    let extension = calidad.pedido.extension().to_uppercase();
    let sin_medida = match &calidad.pedido {
        Pedido::Video { .. } => calidad.altura == 0,
        Pedido::Audio { sonido, .. } => *sonido != Sonido::Mp3,
    };
    if sin_medida {
        extension
    } else {
        format!("{extension} · {}", calidad.nombre)
    }
}
