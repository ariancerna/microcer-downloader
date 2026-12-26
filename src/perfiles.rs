//! Perfiles: formato, calidad, carpeta y subtítulos que se ponen con un clic.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::descarga::formatos::{Contenedor, Sonido};
use crate::descarga::subtitulos::Eleccion;
use crate::tr;

/// Los que caben en pantalla sin estorbar.
pub const MAXIMO: usize = 6;
const LARGO_NOMBRE: usize = 24;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Perfil {
    pub nombre: String,
    pub musica: bool,
    pub contenedor: Contenedor,
    pub sonido: Sonido,
    pub altura: u32,
    pub kbps: u32,
    pub caratula: bool,
    /// Sin carpeta propia se usa la de Ajustes.
    pub carpeta: Option<PathBuf>,
    pub subtitulos: Option<Eleccion>,
    /// Idioma del audio; sin él, el original.
    pub voz: Option<String>,
}

/// Los que trae la app, hasta que el usuario guarda o borra alguno.
pub fn ejemplos() -> Vec<Perfil> {
    let base = Perfil {
        altura: 1080,
        kbps: 320,
        caratula: true,
        ..Perfil::default()
    };
    vec![
        Perfil {
            nombre: tr!("Música", "Music").into(),
            musica: true,
            ..base.clone()
        },
        Perfil {
            nombre: "Video".into(),
            ..base
        },
    ]
}

/// Nombre listo para guardar: sin espacios de más ni saltos de línea.
pub fn limpiar_nombre(nombre: &str) -> String {
    let nombre = nombre.split_whitespace().collect::<Vec<_>>().join(" ");
    nombre.chars().take(LARGO_NOMBRE).collect()
}

/// Lugar del perfil con ese nombre, sin distinguir mayúsculas.
pub fn buscar(perfiles: &[Perfil], nombre: &str) -> Option<usize> {
    let nombre = limpiar_nombre(nombre).to_lowercase();
    perfiles
        .iter()
        .position(|p| p.nombre.to_lowercase() == nombre)
}

/// Agrega el perfil o reemplaza al que tenga su nombre. `false` si no cabe.
pub fn guardar(perfiles: &mut Vec<Perfil>, mut perfil: Perfil) -> bool {
    perfil.nombre = limpiar_nombre(&perfil.nombre);
    if perfil.nombre.is_empty() {
        return false;
    }
    match buscar(perfiles, &perfil.nombre) {
        Some(i) => perfiles[i] = perfil,
        None if perfiles.len() < MAXIMO => perfiles.push(perfil),
        None => return false,
    }
    true
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn perfil(nombre: &str) -> Perfil {
        Perfil {
            nombre: nombre.into(),
            ..Perfil::default()
        }
    }

    #[test]
    fn reemplaza_por_nombre_y_respeta_el_maximo() {
        let mut p = ejemplos();
        let nuevo = Perfil {
            kbps: 128,
            ..perfil("  música \n")
        };
        assert!(guardar(&mut p, nuevo));
        assert_eq!(p.len(), 2);
        assert_eq!((&*p[0].nombre, p[0].kbps), ("música", 128));
        assert!(!guardar(&mut p, perfil("  ")));
        for i in p.len()..MAXIMO {
            assert!(guardar(&mut p, perfil(&i.to_string())));
        }
        assert!(!guardar(&mut p, perfil("uno más")));
        assert!(guardar(&mut p, perfil("VIDEO")), "reemplazar siempre cabe");
    }

    #[test]
    fn lee_un_perfil_incompleto() {
        let p: Perfil = serde_json::from_str(r#"{"nombre":"x","musica":true}"#).unwrap();
        assert!(p.musica && p.carpeta.is_none());
        let todo = serde_json::to_string(&ejemplos()).unwrap();
        assert_eq!(
            serde_json::from_str::<Vec<Perfil>>(&todo).unwrap(),
            ejemplos()
        );
    }
}
