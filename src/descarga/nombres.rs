//! Cómo se llaman los archivos descargados.

use serde::{Deserialize, Serialize};

use crate::texto::simple;

/// Lo que va delante del título.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Modelo {
    #[default]
    Titulo,
    Autor,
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
    /// Si falta el dato, queda solo el título.
    pub fn componer(self, p: &Partes) -> String {
        let antes = match self {
            Self::Titulo => String::new(),
            Self::Autor => autor(p),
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
fn autor(p: &Partes) -> String {
    // YouTube llama así a los canales que crea para cada artista.
    let autor = p.autor.trim().trim_end_matches(" - Topic");
    let repetido = simple(p.titulo)
        .strip_prefix(&simple(autor))
        .is_some_and(|resto| !resto.starts_with(char::is_alphanumeric));
    if repetido {
        return String::new();
    }
    let corto: String = autor.chars().take(AUTOR_MAXIMO).collect();
    corto.trim().to_owned()
}

fn fecha(f: &str) -> Option<String> {
    let valida = f.len() == 8 && f.bytes().all(|b| b.is_ascii_digit());
    valida.then(|| format!("{}-{}-{}", &f[..4], &f[4..6], &f[6..]))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn pone_lo_elegido_delante_del_titulo() {
        let p = Partes {
            titulo: "Canción",
            autor: "Grupo Ñ - Topic",
            fecha: "20091025",
            numero: "07",
        };
        assert_eq!(Modelo::Titulo.componer(&p), "Canción");
        assert_eq!(Modelo::Autor.componer(&p), "Grupo Ñ - Canción");
        assert_eq!(Modelo::Fecha.componer(&p), "2009-10-25 - Canción");
        assert_eq!(Modelo::Numero.componer(&p), "07 - Canción");
    }

    #[test]
    fn sin_el_dato_queda_solo_el_titulo() {
        let p = Partes {
            titulo: "Canción",
            fecha: "ayer",
            ..Default::default()
        };
        for modelo in [Modelo::Autor, Modelo::Fecha, Modelo::Numero] {
            assert_eq!(modelo.componer(&p), "Canción");
        }
    }

    #[test]
    fn no_repite_al_autor() {
        let con = |titulo, autor| {
            Modelo::Autor.componer(&Partes {
                titulo,
                autor,
                ..Default::default()
            })
        };
        assert_eq!(con("ROSALÍA - DESPECHÁ", "Rosalia"), "ROSALÍA - DESPECHÁ");
        assert_eq!(con("Amor", "A"), "A - Amor");
        assert_eq!(con("x", &"a".repeat(90)).len(), 64);
    }
}
