//! yt-dlp falso para las pruebas. El final de la dirección decide qué ocurre.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, exit};
use std::time::Duration;
use std::{env, fs, thread};

fn avance(hecho: u32) {
    println!(r#"[mc-avance]1 {{"downloaded_bytes": {hecho}, "total_bytes": 1000, "speed": 100}}"#);
}

fn fallar(mensaje: &str) -> ! {
    eprintln!("ERROR: {mensaje}");
    exit(1)
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args == ["hijo"] {
        thread::sleep(Duration::from_secs(60));
        return;
    }
    if args.iter().any(|a| a == "--dump-single-json") {
        println!(r#"{{"title": "x", "subtitles": {{"es": [{{"ext": "srt"}}]}}}}"#);
        return;
    }
    if args.iter().any(|a| a == "--write-subs") {
        fallar("Unable to download video subtitles for 'es': HTTP Error 429: Too Many Requests");
    }
    let carpeta = PathBuf::from(&args[args.iter().position(|a| a == "--paths").unwrap() + 1]);
    let caso = args.last().unwrap().rsplit('/').next().unwrap();
    let parcial = carpeta.join("archivo.mp4.part");
    let hecho = fs::metadata(&parcial).map_or(0, |m| m.len());

    if args.iter().any(|a| a.starts_with("before_dl:[mc-datos]")) {
        let bytes = if caso == "enorme" { "1e18" } else { "1000" };
        println!(
            r#"[mc-datos]{{"title": "Hallado: ñ", "channel": "Canal", "upload_date": "20091025", "duration": 9, "playlist_count": 3, "filesize": null, "filesize_approx": {bytes}}}"#
        );
    }
    if caso == "enorme" {
        // Quien lo pidió debe cerrarlo antes de que baje nada.
        std::thread::sleep(std::time::Duration::from_secs(20));
    }

    // Los directos se filtran antes de empezar, sin ningún error.
    if caso == "directo" && args.iter().any(|a| a == "!is_live") {
        println!("[mc-estado]is_live");
        return;
    }
    let partes = args.iter().rposition(|a| a == "--playlist-items");
    if caso == "tercero" && partes.is_none_or(|i| args[i + 1] != "3") {
        fallar("pidió otro video");
    }

    let limpiar = args.iter().any(|a| a == "--sponsorblock-remove");
    let volvio = carpeta.join("../../volvio");
    match caso {
        "patrocinios" if limpiar => {
            fallar("Preprocessing: Unable to communicate with SponsorBlock API: timed out")
        }
        // Sin internet falla todo; al volver, SponsorBlock también responde.
        "todo-caido" | "vuelve" if !volvio.exists() => {
            if limpiar {
                fallar("Preprocessing: Unable to communicate with SponsorBlock API: timed out");
            }
            fs::write(volvio, "").unwrap();
            fallar("[generic] Unable to download webpage: getaddrinfo failed")
        }
        "corte" if hecho == 0 => {
            fs::write(&parcial, [b'a'; 600]).unwrap();
            avance(600);
            fallar("unable to download video data: [WinError 10054] Connection reset");
        }
        "cookies" => match args.iter().position(|a| a == "--cookies") {
            // yt-dlp reescribe el archivo de cookies al terminar.
            Some(i) => fs::write(&args[i + 1], "cambiado").unwrap(),
            None => fallar("[youtube] x: Sign in to confirm you're not a bot"),
        },
        "sin-red" | "apagado" => fallar("[generic] Unable to download webpage: getaddrinfo failed"),
        "privado" => fallar("[youtube] x: Private video. Sign in if you've been granted access"),
        "certificado" if !args.iter().any(|a| a == "no-certifi") => {
            fallar("[generic] x: [SSL: CERTIFICATE_VERIFY_FAILED] certificate verify failed")
        }
        "danado" if !carpeta.join("../../reparado").exists() => {
            eprintln!("[PYI-1:ERROR] Failed to load Python DLL 'python314.dll'.");
            exit(1);
        }
        "mudo" => exit(1),
        "incomprensible" => fallar("[x] x: Unable to extract data; please report this issue"),
        "antiguo" if !carpeta.join("../../renovado").exists() => {
            fallar("[youtube] x: Unable to extract data; please report this issue")
        }
        "lento" => {
            fs::write(&parcial, [b'a'; 100]).unwrap();
            // El hijo hereda la salida, igual que ffmpeg con yt-dlp.
            let mut hijo = Command::new(env::current_exe().unwrap())
                .arg("hijo")
                .spawn()
                .unwrap();
            avance(100);
            hijo.wait().unwrap();
        }
        _ => {}
    }

    let mut archivo = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&parcial)
        .unwrap();
    archivo
        .write_all(&vec![b'b'; 1000 - hecho as usize])
        .unwrap();
    drop(archivo);
    avance(1000);
    let final_ = carpeta.join("archivo.mp4");
    fs::rename(parcial, &final_).unwrap();
    eprintln!("[mc-proceso]Merger");
    println!("[mc-archivo]{:?}", final_.to_str().unwrap());
}
