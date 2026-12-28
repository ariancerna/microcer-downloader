//! Pruebas con internet y los programas reales. Se piden aparte:
//! `cargo test --test real -- --ignored`

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use microcer::canales;
use microcer::cookies::Cookies;
use microcer::descarga::formatos::{
    Calidad, Contenedor, Sonido, calidades, calidades_audio, contenedores,
};
use microcer::descarga::info::{self, Hallado, Video, consultar};
use microcer::descarga::recorte::Recorte;
use microcer::descarga::subtitulos::Eleccion;
use microcer::descarga::tarea::{Evento, Final, Tarea, ejecutar};
use microcer::errores::Causa;
use microcer::herramientas::{Actualizacion, Herramientas, es_diaria};
use microcer::proceso::Cancelacion;
use microcer::red;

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

fn hallar(url: &str) -> Hallado {
    consultar(
        url,
        &herramientas().programas().unwrap(),
        &Cookies::Ninguna,
        &Cancelacion::nueva(),
    )
    .unwrap()
    .unwrap()
}

fn video(url: &str) -> Video {
    match hallar(url) {
        Hallado::Video(v) => *v,
        Hallado::Lista(_) => panic!("debía ser un video"),
    }
}

#[test]
#[ignore = "necesita internet"]
fn lee_una_lista() {
    let Hallado::Lista(l) =
        hallar("https://www.youtube.com/playlist?list=PLav47HAVZMjlu7rq1hyY8oqW2ycceNfbY")
    else {
        panic!("debía ser una lista")
    };
    println!("{} · {}", l.titulo, l.videos.len());
    assert!(l.videos.len() > 1);
}

fn mp4(v: &Video) -> Vec<Calidad> {
    calidades(&v.formatos, v.duracion, Contenedor::Mp4, None)
}

fn contiene(datos: &[u8], buscado: &[u8]) -> bool {
    datos.windows(buscado.len()).any(|v| v == buscado)
}

fn descargar(nombre: &str, v: &Video, c: &Calidad) -> (Vec<u8>, Vec<Evento>) {
    descargar_con(nombre, v, c, None)
}

fn descargar_con(
    nombre: &str,
    v: &Video,
    c: &Calidad,
    subtitulos: Option<Eleccion>,
) -> (Vec<u8>, Vec<Evento>) {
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
        miniatura: None,
        subtitulos: subtitulos.clone(),
        recorte: None,
        parte: None,
        modelo: Default::default(),
        numero: String::new(),
        sin_patrocinios: false,
    };
    let mut eventos = Vec::new();
    let r = ejecutar(
        &tarea,
        Some(&v.json),
        herramientas(),
        &Cancelacion::nueva(),
        |e| eventos.push(e),
    );
    let Final::Completa {
        archivo,
        bytes,
        sin_subtitulos,
        ..
    } = r.unwrap()
    else {
        panic!("debió completarse")
    };
    assert!(!sin_subtitulos, "debió encontrar los subtítulos");
    if let Some(s) = subtitulos.filter(|s| s.aparte) {
        let srt = fs::read_to_string(archivo.with_extension(format!("{}.srt", s.idioma))).unwrap();
        assert!(srt.contains(" --> "));
    }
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
fn prueba_la_diaria_si_la_estable_no_basta() {
    let base = std::env::temp_dir().join(format!("microcer-diaria-{}", std::process::id()));
    fs::create_dir_all(&base).unwrap();
    let h = Herramientas::abrir(base.clone());
    let nada = Cancelacion::nueva();
    let en_uso = || {
        let version = h.version_ytdlp().unwrap();
        base.join(format!("yt-dlp-{version}")).join("yt-dlp.exe")
    };
    h.actualizar_ytdlp(&nada).unwrap();
    let estable = en_uso();
    assert!(!es_diaria(&h.version_ytdlp().unwrap()));

    if h.renovar(&estable, &nada).unwrap() {
        let diaria = h.version_ytdlp().unwrap();
        assert!(es_diaria(&diaria) && en_uso().is_file());
        // Quien fallaba con la estable ya tiene otra que probar, sin instalar nada.
        assert!(h.renovar(&estable, &nada).unwrap());
        assert!(
            !h.renovar(&en_uso(), &nada).unwrap(),
            "no hay otra más nueva"
        );
        // La búsqueda de cada día no vuelve a una anterior.
        assert_eq!(
            h.actualizar_ytdlp(&nada).unwrap(),
            Actualizacion::AlDia(diaria)
        );
    } // Si no, la estable acaba de salir y todavía no hay una diaria posterior.
    fs::remove_dir_all(base).unwrap();
}

#[test]
#[ignore = "necesita internet"]
fn descarga_mp4() {
    let v = video(CORTO);
    assert_eq!(v.titulo, "Me at the zoo");
    let (datos, eventos) = descargar("mp4", &v, &mp4(&v)[0]);
    assert_eq!(&datos[4..8], b"ftyp");
    assert!(contiene(&datos, b"Me at the zoo"), "debe llevar su título");
    assert!(eventos.iter().any(|e| matches!(e, Evento::Avance(_))));
}

#[test]
#[ignore = "necesita internet"]
fn descarga_mp3() {
    let v = video(CORTO);
    let mut c = calidades_audio(&v.formatos, v.duracion, Sonido::Mp3, None).remove(1);
    c.pedido = c.pedido.con_caratula(true);
    let (datos, eventos) = descargar("mp3", &v, &c);
    assert!(contiene(&datos, b"APIC"), "debe llevar la carátula");
    assert_eq!(&datos[..3], b"ID3");
    assert!(eventos.contains(&Evento::Convirtiendo));
}

#[test]
#[ignore = "necesita internet"]
fn descarga_subtitulos() {
    let v = video(CORTO);
    assert!(v.subtitulos.iter().any(|s| s.nombre() == "Inglés"));
    for (contenedor, aparte, marca) in [
        (Contenedor::Mp4, false, &b"tx3g"[..]),
        (Contenedor::Mkv, false, b"S_TEXT/UTF8"),
        (Contenedor::Webm, false, b"D_WEBVTT/SUBTITLES"),
        (Contenedor::Mp4, true, b"ftyp"),
    ] {
        let c = calidades(&v.formatos, v.duracion, contenedor, None).remove(0);
        let eleccion = Eleccion {
            idioma: "en".into(),
            aparte,
        };
        let nombre = format!("subtitulos-{}-{aparte}", contenedor.extension());
        let (datos, _) = descargar_con(&nombre, &v, &c, Some(eleccion));
        assert!(contiene(&datos, marca), "{contenedor:?} {aparte}");
    }
}

#[test]
#[ignore = "necesita internet"]
fn descarga_solo_una_parte() {
    let v = video(LIBRE_4K);
    let recorte = Recorte::leer("1:02.5", "1:12.5", v.duracion).unwrap();
    let destino = std::env::temp_dir().join("microcer-real-recorte");
    let _ = fs::remove_dir_all(&destino);
    fs::create_dir_all(&destino).unwrap();
    let mut mp3 = calidades_audio(&v.formatos, v.duracion, Sonido::Mp3, None).remove(1);
    mp3.pedido = mp3.pedido.con_caratula(true);
    // Uno en 4K (VP9 o AV1), otro en H.264 y otro de música.
    let compatible = mp4(&v).into_iter().find(|c| c.altura == 720).unwrap();
    for c in [mp4(&v).remove(0), compatible, mp3] {
        let tarea = Tarea {
            id: "1".into(),
            url: v.url.clone(),
            titulo: c.nombre.clone(),
            autor: String::new(),
            duracion: v.duracion,
            calidad: String::new(),
            pedido: c.pedido,
            bytes: None,
            destino: destino.clone(),
            miniatura: None,
            subtitulos: None,
            recorte: Some(recorte),
            parte: None,
            modelo: Default::default(),
            numero: String::new(),
            sin_patrocinios: false,
        };
        let r = ejecutar(
            &tarea,
            Some(&v.json),
            herramientas(),
            &Cancelacion::nueva(),
            |_| {},
        );
        let Final::Completa { archivo, .. } = r.unwrap() else {
            panic!("debió completarse")
        };
        let segundos = duracion(&archivo);
        println!("{} · {segundos} s", archivo.display());
        assert!((segundos - 10.0).abs() < 0.3, "{segundos}");
    }
    fs::remove_dir_all(destino).unwrap();
}

#[test]
#[ignore = "necesita internet"]
fn descarga_los_demas_formatos() {
    let v = video(CORTO);
    // El MKV va primero en la lista de firmas porque comparte cabecera con WebM.
    for (contenedor, tipo) in [
        (Contenedor::Mkv, &b"matroska"[..]),
        (Contenedor::Webm, b"webm"),
    ] {
        assert!(contenedores(&v.formatos).contains(&contenedor));
        let c = calidades(&v.formatos, v.duracion, contenedor, None).remove(0);
        let (datos, _) = descargar(contenedor.extension(), &v, &c);
        assert!(contiene(&datos[..64], tipo), "{contenedor:?}");
    }
    for (sonido, firma) in [
        (Sonido::M4a, &b"ftyp"[..]),
        (Sonido::Opus, b"OpusHead"),
        (Sonido::Wav, b"WAVE"),
        (Sonido::Flac, b"fLaC"),
    ] {
        let mut c = calidades_audio(&v.formatos, v.duracion, sonido, None).remove(0);
        c.pedido = c.pedido.con_caratula(true);
        let (datos, _) = descargar(sonido.extension(), &v, &c);
        assert!(contiene(&datos[..64], firma), "{sonido:?}");
    }
}

#[test]
#[ignore = "necesita internet"]
fn ofrece_4k_y_miniatura() {
    let v = video(LIBRE_4K);
    let mp4 = mp4(&v);
    for c in &mp4 {
        println!("{:<18} {:?} {:?}", c.nombre, c.bytes, c.pedido);
    }
    assert_eq!(mp4[0].altura, 2160);
    assert!(mp4.iter().all(|c| c.bytes.is_some()));
    assert!(v.miniatura.is_some() && v.duracion.is_some());
}

#[test]
#[ignore = "necesita internet"]
fn explica_un_video_inexistente() {
    let e = consultar(
        "https://www.youtube.com/watch?v=00000000000",
        &herramientas().programas().unwrap(),
        &Cookies::Ninguna,
        &Cancelacion::nueva(),
    )
    .unwrap_err();
    println!("{e}");
    assert_eq!(e.causa, Causa::NoDisponible);
}

/// No sale a internet: comprueba que yt-dlp envía las cookies del archivo.
#[test]
#[ignore = "necesita los programas reales"]
fn ytdlp_envia_las_cookies() {
    use std::io::{BufRead, BufReader, Write};
    let escucha = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let direccion = escucha.local_addr().unwrap();
    let servidor = std::thread::spawn(move || {
        let (mut c, _) = escucha.accept().unwrap();
        let lineas = BufReader::new(&c).lines().map_while(Result::ok);
        let pedido: Vec<String> = lineas.take_while(|l| !l.is_empty()).collect();
        let _ = write!(
            c,
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        pedido
    });
    let archivo = std::env::temp_dir().join("microcer-real-cookies.txt");
    fs::write(&archivo, "127.0.0.1\tFALSE\t/\tFALSE\t0\tsesion\tabc\n").unwrap();
    let r = consultar(
        &format!("http://{direccion}/video"),
        &herramientas().programas().unwrap(),
        &Cookies::Archivo(archivo.clone()),
        &Cancelacion::nueva(),
    );
    fs::remove_file(archivo).unwrap();
    assert_eq!(r.unwrap_err().causa, Causa::NoDisponible);
    let pedido = servidor.join().unwrap();
    assert!(
        pedido.iter().any(|l| l.contains("sesion=abc")),
        "{pedido:?}"
    );
}

/// Simula un wifi inestable: el servidor corta a mitad y luego desaparece.
#[test]
#[ignore = "necesita los programas reales"]
fn sobrevive_a_un_wifi_inestable() {
    let (final_, original) = con_wifi_inestable("video", None);
    // El archivo final trae además el título y otros datos.
    assert_eq!(huella(&final_), huella(&original), "debe llegar entero");
}

/// Resumen de todo el video de un archivo, sin contar lo que lo envuelve.
fn huella(archivo: &Path) -> String {
    let ffmpeg = herramientas().programas().unwrap().ffmpeg;
    let salida = std::process::Command::new(ffmpeg.join("ffmpeg.exe"))
        .args(["-v", "error", "-i"])
        .arg(archivo)
        .args(["-map", "0:v", "-c", "copy", "-f", "md5", "-"])
        .output()
        .unwrap();
    assert!(salida.status.success());
    String::from_utf8(salida.stdout).unwrap()
}

#[test]
#[ignore = "necesita los programas reales"]
fn un_corte_no_deja_el_fragmento_incompleto() {
    let recorte = Recorte {
        desde: 2.0,
        hasta: 7.0,
    };
    let (final_, _) = con_wifi_inestable("fragmento", Some(recorte));
    let segundos = duracion(&final_);
    assert!((segundos - 5.0).abs() < 0.3, "{segundos}");
}

fn duracion(archivo: &Path) -> f64 {
    let ffprobe = herramientas()
        .programas()
        .unwrap()
        .ffmpeg
        .join("ffprobe.exe");
    let salida = std::process::Command::new(ffprobe)
        .args(["-v", "error", "-show_entries", "format=duration"])
        .args(["-of", "csv=p=0"])
        .arg(archivo)
        .output()
        .unwrap();
    assert!(salida.status.success(), "{salida:?}");
    String::from_utf8(salida.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap()
}

/// Descarga con cortes. Devuelve el archivo final y el original.
fn con_wifi_inestable(nombre: &str, recorte: Option<Recorte>) -> (PathBuf, PathBuf) {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::process::Command;
    use std::thread;
    use std::time::Duration;

    let destino = std::env::temp_dir().join(format!("microcer-real-wifi-{nombre}"));
    let _ = fs::remove_dir_all(&destino);
    fs::create_dir_all(&destino).unwrap();
    let original = destino.join("original.mp4");
    let ok = Command::new(
        herramientas()
            .programas()
            .unwrap()
            .ffmpeg
            .join("ffmpeg.exe"),
    )
    .args([
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=s=1280x720:d=8",
    ])
    .args([
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
    ])
    .arg(&original)
    .status()
    .unwrap()
    .success();
    assert!(ok);
    let copia = fs::read(&original).unwrap();

    let escucha = TcpListener::bind("127.0.0.1:0").unwrap();
    let direccion = escucha.local_addr().unwrap();
    thread::spawn(move || {
        let mut escucha = Some(escucha);
        let mut cortes = 0;
        loop {
            let (mut c, _) = escucha.as_ref().unwrap().accept().unwrap();
            let mut desde = 0;
            let mut hay_rango = false;
            for linea in BufReader::new(&c).lines() {
                let Ok(linea) = linea else { break };
                let linea = linea.to_lowercase();
                if linea.is_empty() {
                    break;
                }
                if let Some(r) = linea.strip_prefix("range: bytes=") {
                    hay_rango = true;
                    desde = r.split('-').next().unwrap().parse().unwrap_or(0);
                }
            }
            let resto = &copia[desde..];
            let _ = write!(
                c,
                "HTTP/1.1 {}\r\nContent-Type: video/mp4\r\nAccept-Ranges: bytes\r\n\
                 Content-Range: bytes {desde}-{}/{}\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n",
                if hay_rango {
                    "206 Partial Content"
                } else {
                    "200 OK"
                },
                copia.len() - 1,
                copia.len(),
                resto.len()
            );
            // Solo cuenta como descarga si el cliente se lleva una parte grande.
            let tercio = copia.len() / 3;
            if cortes < 2 && resto.len() > tercio {
                if c.write_all(&resto[..tercio]).is_ok() {
                    cortes += 1;
                    drop(c);
                    // «Se fue el wifi»: nadie responde durante unos segundos.
                    drop(escucha.take());
                    thread::sleep(Duration::from_secs(4));
                    escucha = Some(TcpListener::bind(direccion).unwrap());
                }
            } else {
                let _ = c.write_all(resto);
            }
        }
    });

    let tarea = Tarea {
        id: "1".into(),
        url: format!("http://{direccion}/video.mp4"),
        titulo: "Wifi inestable".into(),
        autor: String::new(),
        duracion: Some(8.0),
        calidad: String::new(),
        pedido: microcer::descarga::formatos::Pedido::Video {
            pistas: None,
            lado: None,
            contenedor: Default::default(),
            voz: None,
        },
        bytes: None,
        destino: destino.clone(),
        miniatura: None,
        subtitulos: None,
        recorte,
        parte: None,
        modelo: Default::default(),
        numero: String::new(),
        sin_patrocinios: false,
    };
    let mut esperas = 0;
    let r = ejecutar(&tarea, None, herramientas(), &Cancelacion::nueva(), |e| {
        if let Evento::Esperando { causa, .. } = e {
            assert_eq!(causa, Causa::SinConexion);
            esperas += 1;
        }
    });
    let Final::Completa { archivo, .. } = r.unwrap() else {
        panic!("debió completarse")
    };
    assert!(esperas > 0, "debió esperar y reintentar");
    (archivo, original)
}

#[test]
#[ignore = "necesita internet"]
fn lee_lo_que_publica_un_canal() {
    let de = |enlace| {
        let programas = herramientas().programas().unwrap();
        info::canal(enlace, &programas, &Cookies::Ninguna, &Cancelacion::nueva())
    };
    let (id, nombre) = de("https://www.youtube.com/@BlenderOfficial").unwrap();
    assert_eq!(nombre, "Blender");
    // También sirve el enlace de uno de sus videos.
    assert_eq!(de(LIBRE_4K).unwrap().0, id);

    let xml = red::leer_bytes(&canales::direccion(&id), 4 << 20).unwrap();
    let videos = canales::leer(&String::from_utf8(xml).unwrap()).unwrap();
    println!(
        "{nombre}: {} videos, el último {:?}",
        videos.len(),
        videos[0]
    );
    assert!(videos.len() > 5);
    assert!(videos.iter().any(|v| v.corto) || videos.iter().all(|v| v.url.contains("watch")));
}

#[test]
#[ignore = "necesita internet"]
fn quita_los_patrocinios() {
    // Dura 13 minutos, con dos de publicidad casi al final.
    let v = video("https://www.youtube.com/watch?v=n3Xv_g3g-mA");
    let h = herramientas();
    let mp3 = calidades_audio(&v.formatos, v.duracion, Sonido::Mp3, None).remove(2);
    let video = mp4(&v).pop().unwrap();
    std::thread::scope(|s| {
        for (n, (c, subtitulos)) in [(mp3, None), (video, Some("en"))].into_iter().enumerate() {
            let v = &v;
            s.spawn(move || {
                let destino = std::env::temp_dir().join(format!("microcer-real-patrocinio-{n}"));
                let _ = fs::remove_dir_all(&destino);
                fs::create_dir_all(&destino).unwrap();
                let tarea = Tarea {
                    id: "1".into(),
                    url: v.url.clone(),
                    titulo: "Sin anuncios".into(),
                    autor: v.autor.clone(),
                    duracion: v.duracion,
                    calidad: c.nombre,
                    pedido: c.pedido,
                    bytes: c.bytes,
                    destino: destino.clone(),
                    miniatura: None,
                    subtitulos: subtitulos.map(|i| Eleccion {
                        idioma: i.into(),
                        aparte: false,
                    }),
                    recorte: None,
                    parte: None,
                    modelo: Default::default(),
                    numero: String::new(),
                    sin_patrocinios: true,
                };
                let r = ejecutar(&tarea, Some(&v.json), h, &Cancelacion::nueva(), |_| {});
                let Final::Completa {
                    archivo,
                    con_patrocinios,
                    ..
                } = r.unwrap()
                else {
                    panic!("debió completarse")
                };
                assert!(!con_patrocinios);
                let quitado = v.duracion.unwrap() - duracion(&archivo);
                println!("{} · {quitado:.1} s menos", archivo.display());
                assert!((100.0..140.0).contains(&quitado), "{quitado}");
                fs::remove_dir_all(destino).unwrap();
            });
        }
    });
}
