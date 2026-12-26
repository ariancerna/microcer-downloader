//! Aplicar, reconocer, guardar y borrar perfiles.

use microcer::perfiles::{self, Perfil};

use super::*;

/// Un perfil llevado a las opciones que hay en pantalla.
#[derive(PartialEq)]
struct Puesto {
    musica: bool,
    /// Lugar del tipo de archivo y de la calidad; los del otro formato no cuentan.
    tipo: i32,
    calidad: i32,
    caratula: Option<bool>,
    idioma: i32,
    aparte: Option<bool>,
    voz: i32,
    carpeta: PathBuf,
}

impl App {
    pub(super) fn perfiles(&self) -> Vec<Perfil> {
        let guardados = self.ajustes().perfiles.clone();
        guardados.unwrap_or_else(perfiles::ejemplos)
    }

    /// Carpeta de esta descarga: la del perfil o, si no tiene, la habitual.
    pub(super) fn destino(&self) -> PathBuf {
        let propia = self.busqueda().carpeta.clone();
        propia.unwrap_or_else(|| self.ajustes().carpeta.clone())
    }

    pub(super) fn mostrar_perfiles(&self, e: &Estado) {
        let nombres: Vec<SharedString> = self
            .perfiles()
            .into_iter()
            .map(|p| p.nombre.into())
            .collect();
        e.set_perfiles(ModelRc::new(VecModel::from(nombres)));
        e.set_destino(self.destino().display().to_string().into());
        self.reconocer_perfil(e);
    }

    /// Dónde queda cada opción del perfil con el video o la lista de ahora.
    fn llevar(&self, p: &Perfil, e: &Estado) -> Puesto {
        let carpeta = p.carpeta.clone();
        let carpeta = carpeta.unwrap_or_else(|| self.ajustes().carpeta.clone());
        let preferidas = Ajustes {
            altura: p.altura,
            kbps: p.kbps,
            ..self.ajustes().clone()
        };
        let [videos, audios] = self.calidades_de(self.admitido(p.contenedor), p.sonido, None);
        let voz = p.voz.as_deref().map_or(0, |v| self.lugar_de_voz(v));
        if p.musica {
            let tipo = Sonido::TODOS.iter().position(|s| *s == p.sonido);
            return Puesto {
                musica: true,
                tipo: tipo.unwrap_or(0) as i32,
                calidad: preferidas.elegir(&audios) as i32,
                caratula: p.sonido.admite_caratula().then_some(p.caratula),
                idioma: 0,
                aparte: None,
                voz,
                carpeta,
            };
        }
        let idioma = p.subtitulos.as_ref().map_or(0, |s| self.lugar_de(s));
        let contenedor = self.admitido(p.contenedor);
        let tipo = Contenedor::TODOS.iter().position(|c| *c == contenedor);
        Puesto {
            musica: false,
            tipo: tipo.unwrap_or(0) as i32,
            calidad: preferidas.elegir(&videos) as i32,
            caratula: None,
            idioma,
            aparte: p
                .subtitulos
                .as_ref()
                .filter(|_| idioma > 0)
                .map(|s| s.aparte),
            voz,
            carpeta,
        }
        .sin_subtitulos_si(e.get_recortar() && e.get_admite_recorte())
    }

    fn puesto(&self, e: &Estado) -> Puesto {
        let musica = e.get_musica();
        let sonido = Sonido::TODOS[e.get_sonido().clamp(0, 4) as usize];
        Puesto {
            musica,
            tipo: if musica {
                e.get_sonido()
            } else {
                e.get_contenedor()
            },
            calidad: if musica {
                e.get_audio_elegido()
            } else {
                e.get_video_elegido()
            },
            caratula: (musica && sonido.admite_caratula()).then(|| e.get_caratula()),
            idioma: if musica { 0 } else { e.get_idioma() },
            aparte: (!musica && e.get_idioma() > 0).then(|| e.get_srt_aparte()),
            voz: e.get_voz(),
            carpeta: self.destino(),
        }
        .sin_subtitulos_si(e.get_recortar() && e.get_admite_recorte())
    }

    pub(super) fn aplicar_perfil(&self, cual: i32) {
        let Some(ventana) = self.ventana.upgrade() else {
            return;
        };
        let e = ventana.global::<Estado>();
        let perfiles = self.perfiles();
        let Some(perfil) = usize::try_from(cual).ok().and_then(|i| perfiles.get(i)) else {
            return;
        };
        let puesto = self.llevar(perfil, &e);
        self.busqueda().carpeta.clone_from(&perfil.carpeta);
        self.poner_musica(&e, puesto.musica);
        if puesto.musica {
            e.set_sonido(puesto.tipo);
        } else {
            e.set_contenedor(puesto.tipo);
            e.set_idioma(puesto.idioma);
        }
        e.set_voz(puesto.voz);
        // La lista de calidades depende del tipo de archivo: primero va ella.
        self.mostrar_formatos(&e, false);
        if puesto.musica {
            e.set_audio_elegido(puesto.calidad);
        } else {
            e.set_video_elegido(puesto.calidad);
        }
        if let Some(caratula) = puesto.caratula {
            e.set_caratula(caratula);
        }
        if let Some(aparte) = puesto.aparte {
            e.set_srt_aparte(aparte);
        }
        self.mostrar_perfiles(&e);
    }

    /// Señala el perfil que coincide con lo elegido, si hay alguno.
    pub(super) fn reconocer_perfil(&self, e: &Estado) {
        let puesto = self.puesto(e);
        let cual = self
            .perfiles()
            .iter()
            .position(|p| self.llevar(p, e) == puesto);
        e.set_perfil(cual.map_or(-1, |i| i as i32));
    }

    pub(super) fn revisar_perfil(&self) {
        if let Some(ventana) = self.ventana.upgrade() {
            self.reconocer_perfil(&ventana.global::<Estado>());
        }
    }

    /// Guarda lo elegido con ese nombre. Si ya existe, lo reemplaza.
    pub(super) fn guardar_perfil(self: &Arc<Self>, nombre: &str) {
        let Some(ventana) = self.ventana.upgrade() else {
            return;
        };
        let e = ventana.global::<Estado>();
        let Some(calidad) = self.calidad_elegida(&e) else {
            return;
        };
        let habitual = self.ajustes().clone();
        let subtitulos = self.subtitulos_elegidos(&e).map(|s| Eleccion {
            // Solo el idioma: el próximo video puede tener otra variante.
            idioma: s.idioma.split(['-', '_']).next().unwrap_or("").to_owned(),
            ..s
        });
        let mut perfil = Perfil {
            nombre: nombre.to_owned(),
            musica: e.get_musica(),
            contenedor: Contenedor::TODOS[e.get_contenedor().clamp(0, 2) as usize],
            sonido: Sonido::TODOS[e.get_sonido().clamp(0, 4) as usize],
            altura: habitual.altura,
            kbps: habitual.kbps,
            caratula: e.get_caratula(),
            carpeta: Some(self.destino()).filter(|c| *c != habitual.carpeta),
            subtitulos,
            voz: self.voz_elegida(&e),
        };
        match &calidad.pedido {
            Pedido::Video { .. } if calidad.altura > 0 => perfil.altura = calidad.altura,
            Pedido::Audio { kbps, sonido, .. } if *sonido == Sonido::Mp3 => perfil.kbps = *kbps,
            _ => {}
        }
        let mut perfiles = self.perfiles();
        if perfiles::guardar(&mut perfiles, perfil) {
            self.cambiar_ajustes(|a| a.perfiles = Some(perfiles));
            e.set_nombrando(false);
        }
        self.mostrar_perfiles(&e);
    }

    pub(super) fn borrar_perfil(self: &Arc<Self>, cual: i32) {
        let mut perfiles = self.perfiles();
        let Some(i) = usize::try_from(cual).ok().filter(|i| *i < perfiles.len()) else {
            return;
        };
        perfiles.remove(i);
        self.cambiar_ajustes(|a| a.perfiles = Some(perfiles));
        self.pintar(|app, v| app.mostrar_perfiles(&v.global::<Estado>()));
    }

    pub(super) fn renombrar_perfil(self: &Arc<Self>, cual: i32, nombre: &str) {
        let mut perfiles = self.perfiles();
        if perfiles::renombrar(&mut perfiles, cual as usize, nombre) {
            self.cambiar_ajustes(|a| a.perfiles = Some(perfiles));
        }
        self.pintar(|app, v| app.mostrar_perfiles(&v.global::<Estado>()));
    }

    pub(super) fn nombre_libre(&self, cual: i32, nombre: &str) -> bool {
        perfiles::nombre_libre(&self.perfiles(), cual as usize, nombre)
    }

    /// Los perfiles de ejemplo que se guardaron con su nombre anterior.
    pub(super) fn actualizar_perfiles(self: &Arc<Self>) {
        let guardados = self.ajustes().perfiles.clone();
        if let Some(mut perfiles) = guardados
            && perfiles::actualizar_nombres(&mut perfiles)
        {
            self.cambiar_ajustes(|a| a.perfiles = Some(perfiles));
        }
    }

    pub(super) fn existe_perfil(&self, nombre: &str) -> bool {
        perfiles::buscar(&self.perfiles(), nombre).is_some()
    }

    /// El tipo de archivo del perfil, si este video lo admite.
    fn admitido(&self, contenedor: Contenedor) -> Contenedor {
        match &self.busqueda().video {
            Some(v) if !contenedores(&v.formatos).contains(&contenedor) => Contenedor::Mp4,
            _ => contenedor,
        }
    }

    /// Lugar de un idioma en el menú, donde el primero es «Sin subtítulos».
    fn lugar_de(&self, eleccion: &Eleccion) -> i32 {
        let lugar = match &self.busqueda().video {
            Some(v) => subtitulos::buscar(&v.subtitulos, &eleccion.idioma)
                .and_then(|s| v.subtitulos.iter().position(|x| x == s)),
            None => subtitulos::para_listas()
                .iter()
                .position(|i| *i == eleccion.idioma),
        };
        lugar.map_or(0, |i| i as i32 + 1)
    }

    /// Lugar de un idioma en el menú del audio, donde el primero es el habitual.
    fn lugar_de_voz(&self, voz: &str) -> i32 {
        let base = subtitulos::base;
        let otras: Vec<String> = match &self.busqueda().video {
            Some(v)
                if base(&v.voces.habitual) == base(voz)
                    && !v.voces.otras.iter().any(|o| o == voz) =>
            {
                return 0;
            }
            Some(v) => v.voces.otras.clone(),
            None => subtitulos::para_listas().map(str::to_owned).to_vec(),
        };
        let lugar = otras
            .iter()
            .position(|o| o == voz)
            .or_else(|| otras.iter().position(|o| base(o) == base(voz)));
        lugar.map_or(0, |i| i as i32 + 1)
    }
}

impl Puesto {
    /// Al bajar solo una parte no hay subtítulos, así que no distinguen perfiles.
    fn sin_subtitulos_si(mut self, recortando: bool) -> Self {
        if recortando {
            self.idioma = 0;
            self.aparte = None;
        }
        self
    }
}
