//! Comprueba que no quede ningún texto sin su traducción al inglés.
//! Va aparte de las demás pruebas porque cambia el idioma de todo el proceso.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use microcer::idioma::Idioma;
use microcer::{descarga::subtitulos, errores::Causa, texto, tr};

const TRADUCCIONES: &str = "idiomas/en/LC_MESSAGES/microcer-downloader.po";

/// Lo único que se lee igual en los dos idiomas.
const SIN_TRADUCIR: [&str; 3] = ["Microcer Downloader", "Segoe UI", "yt-dlp"];

/// Textos entre comillas de una línea, y si van dentro de `@tr`.
fn textos(linea: &str) -> Vec<(&str, bool)> {
    let mut hallados = Vec::new();
    let mut inicio = None;
    let mut escapada = false;
    for (i, c) in linea.char_indices() {
        match c {
            _ if escapada => escapada = false,
            '\\' => escapada = true,
            '"' => match inicio.take() {
                Some(desde) => hallados.push((
                    &linea[desde..i],
                    linea[..desde - 1].trim_end().ends_with("@tr("),
                )),
                None => inicio = Some(i + 1),
            },
            _ => {}
        }
    }
    hallados
}

#[test]
fn las_pantallas_estan_traducidas() {
    let po = fs::read_to_string(TRADUCCIONES).unwrap();
    let mut traducidos = BTreeMap::new();
    let mut original = "";
    for linea in po.lines() {
        if let Some(t) = linea.strip_prefix("msgid ") {
            original = t.trim_matches('"');
        } else if let Some(t) = linea.strip_prefix("msgstr ") {
            traducidos.insert(original, t.trim_matches('"'));
        }
    }
    traducidos.remove("");

    let mut usados = BTreeSet::new();
    let mut problemas = Vec::new();
    for archivo in fs::read_dir("ui").unwrap() {
        let ruta = archivo.unwrap().path();
        if ruta.extension().is_none_or(|e| e != "slint") {
            continue;
        }
        let nombre = ruta.display().to_string();
        for linea in fs::read_to_string(&ruta).unwrap().lines() {
            let recortada = linea.trim_start();
            if ["import", "export {", "//"]
                .iter()
                .any(|p| recortada.starts_with(p))
                || linea.contains("@image-url")
                || linea.contains("commands:")
            {
                continue;
            }
            for (t, marcado) in textos(linea) {
                let palabras = t
                    .split(|c: char| !c.is_alphabetic())
                    .any(|p| p.chars().count() > 2 && p != "kbps");
                if marcado {
                    usados.insert(t.to_owned());
                } else if palabras
                    && !SIN_TRADUCIR.contains(&t.trim())
                    && !t.starts_with("https://")
                {
                    problemas.push(format!("{nombre}: falta @tr en «{t}»"));
                }
            }
        }
    }
    for t in &usados {
        match traducidos.get(t.as_str()) {
            None | Some(&"") => problemas.push(format!("sin traducción: «{t}»")),
            Some(en) if en.matches('{').count() != t.matches('{').count() => {
                problemas.push(format!("faltan datos en la traducción de «{t}»"));
            }
            _ => {}
        }
    }
    for t in traducidos.keys().filter(|t| !usados.contains(**t)) {
        problemas.push(format!("ya no se usa: «{t}»"));
    }
    assert!(usados.len() > 100, "no se leyeron las pantallas");
    assert!(problemas.is_empty(), "{}", problemas.join("\n"));
}

#[test]
fn los_textos_de_la_logica_cambian_de_idioma() {
    Idioma::Espanol.aplicar();
    assert_eq!(tr!("Cola", "Queue"), "Cola");
    assert_eq!(subtitulos::nombre("pt-BR", None), "Portugués (Brasil)");
    assert_eq!(subtitulos::para_listas()[0], "es");
    let espanol = Causa::SinConexion.mensaje();
    // Mediodía en UTC: el mismo día en casi todo el mundo.
    assert!(texto::fecha(1_798_286_400).starts_with("26 dic 2026, "));

    Idioma::Ingles.aplicar();
    assert_eq!(tr!("Cola", "Queue"), "Queue");
    assert_eq!(subtitulos::nombre("pt-BR", None), "Portuguese (Brazil)");
    assert_eq!(subtitulos::para_listas()[0], "en");
    assert_ne!(Causa::SinConexion.mensaje(), espanol);
    assert!(texto::fecha(1_798_286_400).starts_with("Dec 26, 2026, "));
}
