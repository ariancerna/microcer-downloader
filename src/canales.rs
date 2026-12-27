//! Canales de YouTube que se siguen y lo que publicaron desde entonces.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::almacen;

/// Cuánto se espera entre una revisión y la siguiente.
pub const CADA: i64 = 3 * 60 * 60;
/// Al abrir la app varias veces seguidas no hace falta revisar en cada una.
const AL_ABRIR: i64 = 10 * 60;
const MAXIMO_NOVEDADES: usize = 100;
const MAXIMO_VISTOS: usize = 100;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Canal {
    /// El que le da YouTube: `UC…`.
    pub id: String,
    pub nombre: String,
    /// Bajar solo lo que publique, en vez de avisar.
    pub descarga: bool,
    /// Solo cuenta lo publicado después. Es una fecha de YouTube, no del
    /// equipo, que puede tener mal el reloj.
    desde: i64,
    /// Lo publicado después que ya se atendió.
    vistos: Vec<String>,
    /// Cuándo publicó por última vez.
    pub ultimo: Option<i64>,
    /// La última revisión no se pudo hacer.
    #[serde(skip)]
    pub fallo: bool,
}

/// Un video en el resumen de un canal.
#[derive(Debug, Clone, PartialEq)]
pub struct Publicado {
    pub id: String,
    pub url: String,
    pub titulo: String,
    pub fecha: i64,
    pub corto: bool,
}

/// Un video nuevo del que hay que avisar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Novedad {
    pub id: String,
    pub url: String,
    pub titulo: String,
    pub canal: String,
    pub fecha: i64,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Guardado {
    canales: Vec<Canal>,
    novedades: Vec<Novedad>,
    cortos: bool,
    revisado: i64,
}

pub struct Canales {
    ruta: PathBuf,
    datos: Guardado,
}

/// YouTube publica un resumen de cada canal con sus últimos quince videos. Es
/// pequeño y está hecho para esto, así que no molesta que se consulte a menudo.
pub fn direccion(id: &str) -> String {
    format!("https://www.youtube.com/feeds/videos.xml?channel_id={id}")
}

/// Los identificadores acaban en direcciones: solo se aceptan los de siempre.
pub fn es_id(id: &str, largo: usize) -> bool {
    id.len() == largo
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// Lee el resumen de un canal. `None` si no es uno.
pub fn leer(xml: &str) -> Option<Vec<Publicado>> {
    let mut entradas = xml.split("<entry>");
    if !entradas.next()?.contains("<feed") {
        return None;
    }
    let videos = entradas.filter_map(|e| {
        let id = entre(e, "<yt:videoId>", "</")?;
        let fecha = entre(e, "<published>", "</")?;
        let corto = e.contains(&format!("/shorts/{id}\""));
        es_id(id, 11).then_some(Publicado {
            id: id.to_owned(),
            url: if corto {
                format!("https://www.youtube.com/shorts/{id}")
            } else {
                format!("https://www.youtube.com/watch?v={id}")
            },
            titulo: descifrar(entre(e, "<title>", "</title>")?),
            fecha: chrono::DateTime::parse_from_rfc3339(fecha)
                .ok()?
                .timestamp(),
            corto,
        })
    });
    Some(videos.collect())
}

fn entre<'a>(texto: &'a str, desde: &str, hasta: &str) -> Option<&'a str> {
    let resto = texto.split_once(desde)?.1;
    Some(resto.split_once(hasta)?.0.trim())
}

/// Los signos que XML no deja escribir tal cual.
fn descifrar(texto: &str) -> String {
    texto
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        // El último: si no, «&amp;lt;» acabaría siendo «<».
        .replace("&amp;", "&")
}

impl Canal {
    /// `ahora` solo se usa si no se pudo leer nada del canal.
    pub fn nuevo(id: String, nombre: String, hay: Option<&[Publicado]>, ahora: i64) -> Self {
        let ultimo = hay.and_then(|h| h.iter().map(|p| p.fecha).max());
        Self {
            id,
            nombre,
            desde: match hay {
                Some(_) => ultimo.unwrap_or(0),
                None => ahora,
            },
            ultimo,
            ..Default::default()
        }
    }

    fn ver(&mut self, id: String) {
        self.vistos.push(id);
        let sobran = self.vistos.len().saturating_sub(MAXIMO_VISTOS);
        self.vistos.drain(..sobran);
    }

    fn nuevos(&self, hay: &[Publicado]) -> Vec<Publicado> {
        hay.iter()
            .filter(|p| p.fecha > self.desde && !self.vistos.contains(&p.id))
            .cloned()
            .collect()
    }
}

impl Canales {
    pub fn abrir(datos: &Path) -> Self {
        let ruta = datos.join("canales.json");
        Self {
            datos: almacen::leer(&ruta),
            ruta,
        }
    }

    pub fn canales(&self) -> &[Canal] {
        &self.datos.canales
    }

    /// Las últimas, primero.
    pub fn novedades(&self) -> &[Novedad] {
        &self.datos.novedades
    }

    pub fn con_cortos(&self) -> bool {
        self.datos.cortos
    }

    pub fn poner_cortos(&mut self, si: bool) -> io::Result<()> {
        self.datos.cortos = si;
        self.guardar()
    }

    /// Si toca revisar por su cuenta. Al abrir se revisa antes.
    pub fn toca(&self, ahora: i64, al_abrir: bool) -> bool {
        let pasado = ahora - self.datos.revisado;
        let espera = if al_abrir { AL_ABRIR } else { CADA };
        // Negativo si el reloj estaba adelantado.
        !self.datos.canales.is_empty() && !(0..espera).contains(&pasado)
    }

    pub fn anotar_revision(&mut self, ahora: i64) -> io::Result<()> {
        self.datos.revisado = ahora;
        self.guardar()
    }

    pub fn revisado(&self) -> i64 {
        self.datos.revisado
    }

    /// `false` si ya se seguía.
    pub fn seguir(&mut self, canal: Canal) -> io::Result<bool> {
        if self.datos.canales.iter().any(|c| c.id == canal.id) {
            return Ok(false);
        }
        self.datos.canales.push(canal);
        self.guardar()?;
        Ok(true)
    }

    /// Lo que ya se avisó de él se conserva.
    pub fn dejar(&mut self, id: &str) -> io::Result<()> {
        self.datos.canales.retain(|c| c.id != id);
        self.guardar()
    }

    pub fn poner_descarga(&mut self, id: &str, si: bool) -> io::Result<()> {
        if let Some(c) = self.canal(id) {
            c.descarga = si;
        }
        self.guardar()
    }

    fn canal(&mut self, id: &str) -> Option<&mut Canal> {
        self.datos.canales.iter_mut().find(|c| c.id == id)
    }

    /// Anota una revisión y devuelve lo que hay que atender, lo más antiguo
    /// primero. `None` si no se pudo leer.
    pub fn revisar(&mut self, id: &str, hay: Option<&[Publicado]>) -> io::Result<Vec<Publicado>> {
        let cortos = self.datos.cortos;
        let Some(canal) = self.canal(id) else {
            // Se dejó de seguir mientras se revisaba.
            return Ok(Vec::new());
        };
        canal.fallo = hay.is_none();
        let Some(hay) = hay else {
            return Ok(Vec::new());
        };
        canal.ultimo = hay.iter().map(|p| p.fecha).max().or(canal.ultimo);
        let (mut nuevos, omitidos): (Vec<_>, Vec<_>) = canal
            .nuevos(hay)
            .into_iter()
            .partition(|p| cortos || !p.corto);
        for p in omitidos {
            canal.ver(p.id);
        }
        nuevos.sort_by_key(|p| p.fecha);
        self.guardar()?;
        Ok(nuevos)
    }

    /// Ya se avisó de él o ya está en la cola: no vuelve a salir.
    pub fn atender(&mut self, canal: &str, video: &str) -> io::Result<()> {
        if let Some(c) = self.canal(canal) {
            c.ver(video.to_owned());
        }
        self.guardar()
    }

    pub fn avisar(&mut self, canal: &str, p: &Publicado) -> io::Result<()> {
        let nombre = self.canal(canal).map(|c| c.nombre.clone());
        let novedad = Novedad {
            id: p.id.clone(),
            url: p.url.clone(),
            titulo: p.titulo.clone(),
            canal: nombre.unwrap_or_default(),
            fecha: p.fecha,
        };
        let novedades = &mut self.datos.novedades;
        novedades.push(novedad);
        novedades.sort_by_key(|n| -n.fecha);
        novedades.truncate(MAXIMO_NOVEDADES);
        self.atender(canal, &p.id)
    }

    /// Quita una novedad de la lista y la devuelve.
    pub fn quitar(&mut self, id: &str) -> io::Result<Option<Novedad>> {
        let novedades = &mut self.datos.novedades;
        let cual = novedades.iter().position(|n| n.id == id);
        let quitada = cual.map(|i| novedades.remove(i));
        self.guardar()?;
        Ok(quitada)
    }

    pub fn quitar_todas(&mut self) -> io::Result<()> {
        self.datos.novedades.clear();
        self.guardar()
    }

    fn guardar(&self) -> io::Result<()> {
        almacen::guardar(&self.ruta, &self.datos)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const RESUMEN: &str = r#"<?xml version="1.0"?><feed xmlns:yt="x">
        <title>Canal</title><published>2008-05-29T10:18:59+00:00</published>
        <entry><yt:videoId>aaaaaaaaaaa</yt:videoId><title>Uno &amp; «dos» &amp;lt;</title>
          <link rel="alternate" href="https://www.youtube.com/watch?v=aaaaaaaaaaa"/>
          <published>2026-11-24T17:49:58+00:00</published>
          <media:title>Otro</media:title></entry>
        <entry><yt:videoId>bbbbbbbbb-_</yt:videoId><title>Corto</title>
          <link rel="alternate" href="https://www.youtube.com/shorts/bbbbbbbbb-_"/>
          <published>2026-11-17T17:04:39+00:00</published></entry>
        <entry><yt:videoId>../../malo</yt:videoId><title>x</title>
          <published>2026-11-17T17:04:39+00:00</published></entry></feed>"#;

    fn publicado(id: &str, fecha: i64) -> Publicado {
        Publicado {
            id: id.into(),
            url: format!("https://www.youtube.com/watch?v={id}"),
            titulo: id.into(),
            fecha,
            corto: id.starts_with("corto"),
        }
    }

    fn ids(videos: &[Publicado]) -> Vec<&str> {
        videos.iter().map(|p| &*p.id).collect()
    }

    fn con_canales(nombre: &str, prueba: impl FnOnce(&Path, Canales)) {
        let datos =
            std::env::temp_dir().join(format!("microcer-canales-{nombre}-{}", std::process::id()));
        prueba(&datos, Canales::abrir(&datos));
        let _ = std::fs::remove_dir_all(datos);
    }

    #[test]
    fn lee_el_resumen_de_youtube() {
        let hay = leer(RESUMEN).unwrap();
        assert_eq!(ids(&hay), ["aaaaaaaaaaa", "bbbbbbbbb-_"]);
        assert_eq!(hay[0].titulo, "Uno & «dos» &lt;");
        assert_eq!(hay[0].fecha, 1_795_542_598);
        assert!(!hay[0].corto && hay[1].corto);
        assert!(hay[1].url.ends_with("/shorts/bbbbbbbbb-_"));
        assert_eq!(leer("<html>Error</html>"), None);
        assert_eq!(leer(r#"<feed xmlns="x"></feed>"#).unwrap(), []);
    }

    #[test]
    fn solo_cuenta_lo_publicado_desde_que_se_sigue() {
        con_canales("nuevos", |datos, mut c| {
            let antes = [publicado("b", 20), publicado("a", 10)];
            let canal = |hay| Canal::nuevo("UC1".into(), "Canal".into(), hay, 99);
            assert!(c.seguir(canal(Some(&antes))).unwrap());
            assert!(!c.seguir(canal(None)).unwrap(), "ya se sigue");
            assert!(c.revisar("UC1", Some(&antes)).unwrap().is_empty());

            // YouTube no los da en orden, y uno viejo puede reaparecer.
            let hay = [
                publicado("d", 40),
                publicado("corto", 35),
                publicado("c", 30),
                publicado("viejo", 5),
            ];
            let nuevos = c.revisar("UC1", Some(&hay)).unwrap();
            assert_eq!(ids(&nuevos), ["c", "d"]);
            c.avisar("UC1", &nuevos[0]).unwrap();
            // El otro no se pudo atender: vuelve a salir.
            assert_eq!(ids(&c.revisar("UC1", Some(&hay)).unwrap()), ["d"]);
            c.atender("UC1", "d").unwrap();

            // Los cortos que se pasaron por alto no salen de golpe al activarlos.
            c.poner_cortos(true).unwrap();
            assert!(c.revisar("UC1", Some(&hay)).unwrap().is_empty());
            assert!(c.revisar("UC1", None).unwrap().is_empty());
            assert!(c.canales()[0].fallo);

            let mut c = Canales::abrir(datos);
            assert_eq!(c.novedades()[0].canal, "Canal");
            assert_eq!(c.quitar("c").unwrap().unwrap().id, "c");
            assert!(c.novedades().is_empty());
            assert!(c.revisar("UC1", Some(&hay)).unwrap().is_empty());
        });
    }

    #[test]
    fn un_canal_vacio_o_ilegible_empieza_bien() {
        let canal = |hay| Canal::nuevo("UC1".into(), "Canal".into(), hay, 99);
        assert_eq!(ids(&canal(Some(&[])).nuevos(&[publicado("a", 5)])), ["a"]);
        let hay = [publicado("a", 50), publicado("b", 100)];
        assert_eq!(ids(&canal(None).nuevos(&hay)), ["b"]);
    }

    #[test]
    fn revisa_al_abrir_y_cada_pocas_horas() {
        con_canales("cuando", |_, mut c| {
            assert!(!c.toca(1_000_000, true), "no hay ningún canal");
            c.seguir(Canal::nuevo("UC1".into(), String::new(), None, 0))
                .unwrap();
            c.anotar_revision(1_000_000).unwrap();
            assert!(!c.toca(1_000_060, true));
            assert!(c.toca(1_000_000 + AL_ABRIR, true));
            assert!(!c.toca(1_000_000 + AL_ABRIR, false));
            assert!(c.toca(1_000_000 + CADA, false));
            assert!(c.toca(5, false), "el reloj estaba adelantado");
        });
    }
}
