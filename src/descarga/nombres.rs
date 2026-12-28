//! Cómo se llaman los archivos descargados.

use serde::{Deserialize, Serialize};

use crate::texto::simple;

/// Qué acompaña al título.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Modelo {
    #[default]
    Titulo,
    Autor,
    TituloAutor,
    /// La de publicación, escrita de forma que los archivos queden en orden.
    Fecha,
    /// El lugar del video en su lista.
    Numero,
}

/// Lo que se sabe de un video para ponerle nombre.
#[derive(Debug, Clone, Copy, Default)]
pub struct Partes<'a> {
    pub titulo: &'a str,
    pub autor: &'a str,
    /// Como la da yt-dlp: `20091025`.
    pub fecha: &'a str,
    pub numero: &'a str,
}

/// Un autor larguísimo no debe dejar sin sitio al título.
const AUTOR_MAXIMO: usize = 60;

impl Modelo {
    /// Si falta el dato, queda solo el título. Pasado el máximo se acorta el
    /// título, para que el autor no se pierda si va detrás.
    pub fn componer(self, p: &Partes, maximo: usize) -> String {
        let antes = match self {
            Self::Titulo => String::new(),
            Self::Autor => autor(p, maximo),
            Self::TituloAutor => {
                let autor = autor(p, maximo);
                if autor.is_empty() || termina_en(p.titulo, &autor) {
                    return p.titulo.to_owned();
                }
                let cola = format!(" - {autor}");
                let cabe = maximo.saturating_sub(cola.encode_utf16().count());
                return format!("{}{cola}", recortar(p.titulo, cabe).trim_end());
            }
            Self::Fecha => fecha(p.fecha).unwrap_or_default(),
            Self::Numero => p.numero.to_owned(),
        };
        if antes.is_empty() {
            p.titulo.to_owned()
        } else {
            format!("{antes} - {}", p.titulo)
        }
    }
}

/// Vacío si el título ya empieza por el autor, como en casi toda la música.
fn autor(p: &Partes, maximo: usize) -> String {
    // YouTube llama así a los canales que crea para cada artista.
    let autor = p.autor.trim().trim_end_matches(" - Topic");
    let repetido = simple(p.titulo)
        .strip_prefix(&simple(autor))
        .is_some_and(|resto| !resto.starts_with(char::is_alphanumeric));
    if repetido {
        return String::new();
    }
    recortar(autor, AUTOR_MAXIMO.min(maximo / 2))
        .trim()
        .to_owned()
}

fn termina_en(titulo: &str, autor: &str) -> bool {
    simple(titulo.trim_end())
        .strip_suffix(&simple(autor))
        .is_some_and(|resto| !resto.ends_with(char::is_alphanumeric))
}

/// El comienzo de un texto, contado como lo hace Windows.
pub(super) fn recortar(texto: &str, maximo: usize) -> &str {
    let mut unidades = 0;
    let sobra = texto.char_indices().find(|(_, c)| {
        unidades += c.len_utf16();
        unidades > maximo
    });
    &texto[..sobra.map_or(texto.len(), |(i, _)| i)]
}

fn fecha(f: &str) -> Option<String> {
    let valida = f.len() == 8 && f.bytes().all(|b| b.is_ascii_digit());
    valida.then(|| format!("{}-{}-{}", &f[..4], &f[4..6], &f[6..]))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn acompana_al_titulo_con_lo_elegido() {
        let p = Partes {
            titulo: "Canción",
            autor: "Grupo Ñ - Topic",
            fecha: "20091025",
            numero: "07",
        };
        for (modelo, esperado) in [
            (Modelo::Titulo, "Canción"),
            (Modelo::Autor, "Grupo Ñ - Canción"),
            (Modelo::TituloAutor, "Canción - Grupo Ñ"),
            (Modelo::Fecha, "2009-10-25 - Canción"),
            (Modelo::Numero, "07 - Canción"),
        ] {
            assert_eq!(modelo.componer(&p, 150), esperado);
        }
    }

    #[test]
    fn sin_el_dato_queda_solo_el_titulo() {
        let p = Partes {
            titulo: "Canción",
            fecha: "ayer",
            ..Default::default()
        };
        for modelo in [
            Modelo::Autor,
            Modelo::TituloAutor,
            Modelo::Fecha,
            Modelo::Numero,
        ] {
            assert_eq!(modelo.componer(&p, 150), "Canción");
        }
    }

    #[test]
    fn no_repite_al_autor() {
        let con = |modelo: Modelo, titulo, autor| {
            let p = Partes {
                titulo,
                autor,
                ..Default::default()
            };
            modelo.componer(&p, 150)
        };
        use Modelo::{Autor, TituloAutor};
        for modelo in [Autor, TituloAutor] {
            let titulo = "ROSALÍA - DESPECHÁ";
            assert_eq!(con(modelo, titulo, "Rosalia"), titulo);
        }
        let titulo = "DESPECHÁ - ROSALÍA";
        assert_eq!(con(TituloAutor, titulo, "Rosalia"), titulo);
        assert_eq!(con(Autor, "Amor", "A"), "A - Amor");
        assert_eq!(con(TituloAutor, "Amor", "r"), "Amor - r");
        assert_eq!(con(Autor, "x", &"a".repeat(90)).len(), 64);
    }

    #[test]
    fn un_titulo_largo_no_deja_fuera_al_autor() {
        let p = Partes {
            titulo: &"ñ 🎵".repeat(60),
            autor: "Grupo",
            ..Default::default()
        };
        for maximo in [20, 81, 150] {
            let nombre = Modelo::TituloAutor.componer(&p, maximo);
            assert!(nombre.ends_with(" - Grupo"), "{nombre}");
            assert!(nombre.encode_utf16().count() <= maximo);
        }
    }
}
