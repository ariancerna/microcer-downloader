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

/// Los que trae la app, hasta que el usuario guarda o borra alguno. Se llaman
/// por su uso para no confundirlos con los formatos, que son video y música.
pub fn ejemplos() -> Vec<Perfil> {
    let base = Perfil {
        altura: 1080,
        kbps: 320,
        caratula: true,
        ..Perfil::default()
    };
    vec![
        Perfil {
            nombre: tr!("Para escuchar", "To listen").into(),
            musica: true,
            ..base.clone()
        },
        Perfil {
            nombre: tr!("Para ver", "To watch").into(),
            ..base
        },
    ]
}

/// Hasta la 1.1.0, los de ejemplo se llamaban como los formatos. Cambia el
/// nombre a los que siguen guardados sin tocar. `true` si cambió alguno.
pub fn actualizar_nombres(perfiles: &mut [Perfil]) -> bool {
    const ANTES: [&[&str]; 2] = [&["Música", "Music"], &["Video"]];
    let mut cambio = false;
    for (ejemplo, antes) in ejemplos().into_iter().zip(ANTES) {
        if buscar(perfiles, &ejemplo.nombre).is_some() {
            continue;
        }
        let intacto = perfiles.iter_mut().find(|p| {
            antes.contains(&p.nombre.as_str())
                && **p
                    == Perfil {
                        nombre: p.nombre.clone(),
                        ..ejemplo.clone()
                    }
        });
        if let Some(p) = intacto {
            p.nombre = ejemplo.nombre;
            cambio = true;
        }
    }
    cambio
}

/// Cambia el nombre de un perfil. `false` si queda vacío o ya lo tiene otro.
pub fn renombrar(perfiles: &mut [Perfil], cual: usize, nombre: &str) -> bool {
    let libre = nombre_libre(perfiles, cual, nombre);
    if libre && let Some(p) = perfiles.get_mut(cual) {
        p.nombre = limpiar_nombre(nombre);
    }
    libre
}

pub fn nombre_libre(perfiles: &[Perfil], cual: usize, nombre: &str) -> bool {
    !limpiar_nombre(nombre).is_empty() && buscar(perfiles, nombre).is_none_or(|i| i == cual)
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
            ..perfil("  para  escuchar \n")
        };
        assert!(guardar(&mut p, nuevo));
        assert_eq!(p.len(), 2);
        assert_eq!((&*p[0].nombre, p[0].kbps), ("para escuchar", 128));
        assert!(!guardar(&mut p, perfil("  ")));
        for i in p.len()..MAXIMO {
            assert!(guardar(&mut p, perfil(&i.to_string())));
        }
        assert!(!guardar(&mut p, perfil("uno más")));
        assert!(
            guardar(&mut p, perfil("PARA VER")),
            "reemplazar siempre cabe"
        );
    }

    #[test]
    fn cambia_el_nombre_si_esta_libre() {
        let mut p = ejemplos();
        assert!(!renombrar(&mut p, 0, " para VER "), "ya lo tiene otro");
        assert!(!renombrar(&mut p, 0, "  "));
        assert!(renombrar(&mut p, 0, "PARA ESCUCHAR"), "el suyo sí vale");
        assert!(renombrar(&mut p, 1, " Tele  del salón "));
        assert_eq!(p[1].nombre, "Tele del salón");
    }

    #[test]
    fn renueva_solo_los_ejemplos_sin_tocar() {
        let mut p = ejemplos();
        p[0].nombre = "Música".into();
        p[1].nombre = "Video".into();
        p[1].altura = 720;
        p.push(perfil("Podcast"));
        assert!(actualizar_nombres(&mut p));
        let nombres: Vec<_> = p.iter().map(|p| p.nombre.as_str()).collect();
        assert_eq!(nombres, ["Para escuchar", "Video", "Podcast"]);
        assert!(!actualizar_nombres(&mut p));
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
