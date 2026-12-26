//! Pruebas con internet y los programas reales. Se piden aparte:
//! `cargo test --test real -- --ignored`

use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

use microcer::descarga::formatos::Calidad;
use microcer::descarga::info::{Video, consultar};
use microcer::descarga::tarea::{Evento, Final, Tarea, ejecutar};
use microcer::errores::Causa;
use microcer::herramientas::{Actualizacion, Herramientas};
use microcer::proceso::Cancelacion;

/// «Me at the zoo», 19 segundos.
const CORTO: &str = "https://www.youtube.com/watch?v=jNQXAC9IVRw";
/// «Big Buck Bunny», de Blender, con licencia libre y hasta 4K.
const LIBRE_4K: &str = "https://www.youtube.com/watch?v=aqz-KE-bpKQ";

fn herramientas() -> &'static Herramientas {
    static UNICA: OnceLock<Herramientas> = OnceLock::new();
    UNICA.get_or_init(|| {
        let h = Herramientas::abrir(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/herramientas-prueba"),
        );
        h.preparar(&Cancelacion::nueva(), |_, _| {}).unwrap();
        h
    })
}

fn video(url: &str) -> Video {
    consultar(
        url,
        &herramientas().programas().unwrap(),
        &Cancelacion::nueva(),
    )
    .unwrap()
    .unwrap()
}

fn descargar(nombre: &str, v: &Video, c: &Calidad) -> (Vec<u8>, Vec<Evento>) {
    let destino = std::env::temp_dir().join(format!("microcer-real-{nombre}"));
    let _ = fs::remove_dir_all(&destino);
    fs::create_dir_all(&destino).unwrap();
    let tarea = Tarea {
        id: "1".into(),
        url: v.url.clone(),
        titulo: v.titulo.clone(),
        autor: v.autor.clone(),
        duracion: v.duracion,
        calidad: c.nombre.clone(),
        pedido: c.pedido.clone(),
        bytes: c.bytes,
        destino: destino.clone(),
    };
    let mut eventos = Vec::new();
    let r = ejecutar(
        &tarea,
        Some(&v.json),
        herramientas(),
        &Cancelacion::nueva(),
        |e| eventos.push(e),
    );
    let Final::Completa { archivo, bytes } = r.unwrap() else {
        panic!("debió completarse")
    };
    println!("{} · {} · {bytes} bytes", archivo.display(), c.nombre);
    let datos = fs::read(archivo).unwrap();
    fs::remove_dir_all(destino).unwrap();
    (datos, eventos)
}

#[test]
#[ignore = "necesita internet"]
fn instala_y_queda_al_dia() {
    let version = herramientas().version_ytdlp().unwrap();
    assert_eq!(
        herramientas()
            .actualizar_ytdlp(&Cancelacion::nueva())
            .unwrap(),
        Actualizacion::AlDia(version)
    );
    assert!(!herramientas().toca_actualizar());
}

#[test]
#[ignore = "necesita internet"]
fn descarga_mp4() {
    let v = video(CORTO);
    assert_eq!(v.titulo, "Me at the zoo");
    let (datos, eventos) = descargar("mp4", &v, &v.mp4[0]);
    assert_eq!(&datos[4..8], b"ftyp");
    assert!(eventos.iter().any(|e| matches!(e, Evento::Avance(_))));
}

#[test]
#[ignore = "necesita internet"]
fn descarga_mp3() {
    let v = video(CORTO);
    let (datos, eventos) = descargar("mp3", &v, &v.mp3[1]);
    assert_eq!(&datos[..3], b"ID3");
    assert!(eventos.contains(&Evento::Convirtiendo));
}

#[test]
#[ignore = "necesita internet"]
fn ofrece_4k_y_miniatura() {
    let v = video(LIBRE_4K);
    for c in &v.mp4 {
        println!("{:<18} {:?} {:?}", c.nombre, c.bytes, c.pedido);
    }
    assert_eq!(v.mp4[0].altura, 2160);
    assert!(v.mp4.iter().all(|c| c.bytes.is_some()));
    assert!(v.miniatura.is_some() && v.duracion.is_some());
}

#[test]
#[ignore = "necesita internet"]
fn explica_un_video_inexistente() {
    let e = consultar(
        "https://www.youtube.com/watch?v=00000000000",
        &herramientas().programas().unwrap(),
        &Cancelacion::nueva(),
    )
    .unwrap_err();
    println!("{e}");
    assert_eq!(e.causa, Causa::NoDisponible);
}
