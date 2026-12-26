//! Calidades, subtítulos y recorte del resultado.

use super::*;

impl App {
    /// Calidades de video y de música para los tipos de archivo elegidos.
    pub(super) fn calidades(&self, e: &Estado) -> [Vec<Calidad>; 2] {
        let contenedor = Contenedor::TODOS[e.get_contenedor().clamp(0, 2) as usize];
        let sonido = Sonido::TODOS[e.get_sonido().clamp(0, 4) as usize];
        match &self.busqueda().video {
            Some(v) => [
                calidades(&v.formatos, v.duracion, contenedor),
                calidades_audio(&v.formatos, v.duracion, sonido),
            ],
            None => [
                calidades_lista(contenedor),
                calidades_audio(&[], None, sonido),
            ],
        }
    }

    pub(super) fn calidad_elegida(&self, e: &Estado) -> Option<Calidad> {
        let [videos, audios] = self.calidades(e);
        let mut calidad = if e.get_musica() {
            audios.into_iter().nth(e.get_audio_elegido() as usize)
        } else {
            videos.into_iter().nth(e.get_video_elegido() as usize)
        }?;
        calidad.pedido = calidad.pedido.con_caratula(e.get_caratula());
        Some(calidad)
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
            let idiomas = match &self.busqueda().video {
                Some(v) => v.subtitulos.iter().map(|s| s.nombre.clone()).collect(),
                None => subtitulos::PARA_LISTAS
                    .map(|i| subtitulos::nombre(i, None))
                    .to_vec(),
            };
            let todos = std::iter::once("Sin subtítulos".to_owned()).chain(idiomas);
            let todos: Vec<SharedString> = todos.map(Into::into).collect();
            e.set_idiomas(ModelRc::new(VecModel::from(todos)));
            e.set_idioma(0);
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
            Some(b) => format!("Aprox. {}", texto::tamano(b)),
            None if !es_lista => "Tamaño desconocido".into(),
            None if c.pedido.es_audio() => "Por canción".into(),
            None => "Como máximo".into(),
        };
        e.set_videos(opciones(&videos, pie));
        e.set_audios(opciones(&audios, pie));
        e.set_video_elegido(video);
        e.set_audio_elegido(audio);
    }

    pub(super) fn subtitulos_elegidos(&self, e: &Estado) -> Option<Eleccion> {
        let i = usize::try_from(e.get_idioma()).ok()?.checked_sub(1)?;
        if e.get_musica() {
            return None;
        }
        let idioma = match &self.busqueda().video {
            Some(v) => v.subtitulos.get(i)?.codigo.clone(),
            None => (*subtitulos::PARA_LISTAS.get(i)?).to_owned(),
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
            Some(Ok(r)) => format!(
                "Se guardará un fragmento de {}.",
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

pub(super) fn nombre_calidad(calidad: &Calidad) -> String {
    format!(
        "{} · {}",
        calidad.pedido.extension().to_uppercase(),
        calidad.nombre
    )
}
