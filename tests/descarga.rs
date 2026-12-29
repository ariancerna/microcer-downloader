//! Descargas completas contra un yt-dlp simulado: cortes, cancelación y errores.

use std::cell::Cell;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use microcer::cookies::Cookies;
use microcer::descarga::formatos::Pedido;
use microcer::descarga::nombres::Modelo;
use microcer::descarga::reservas::Reservas;
use microcer::descarga::subtitulos::Eleccion;
use microcer::descarga::tarea::{Entorno, Evento, Falta, Final, RENOVACIONES, Tarea, ejecutar};
use microcer::errores::{Causa, Resultado};
use microcer::herramientas::Programas;
use microcer::proceso::Cancelacion;
use microcer::sistema;

struct Simulado {
    destino: PathBuf,
    renovaciones: Cell<u32>,
    reparaciones: Cell<u32>,
    cookies: Cookies,
    /// Cuántas veces dirá que no hay internet.
    sin_internet: Cell<u32>,
    reservas: Reservas,
}

impl Entorno for Simulado {
    fn programas(&self) -> Option<Programas> {
        // Cargo compila los ejemplos junto a las pruebas.
        let exe = std::env::current_exe().unwrap();
        let ytdlp = exe
            .ancestors()
            .map(|a| a.join("examples/ytdlp_simulado.exe"))
            .find(|r| r.is_file())
            .expect("falta el ejemplo ytdlp_simulado");
        Some(Programas {
            ytdlp,
            ffmpeg: "ffmpeg".into(),
            deno: "deno".into(),
        })
    }

    fn renovar(&self, _: &Path, _: &Cancelacion) -> Resultado<bool> {
        self.renovaciones.set(self.renovaciones.get() + 1);
        fs::write(self.destino.join("renovado"), "").unwrap();
        Ok(true)
    }

    fn reparar(&self, _: Instant, _: &Cancelacion) -> Resultado<bool> {
        self.reparaciones.set(self.reparaciones.get() + 1);
        fs::write(self.destino.join("reparado"), "").unwrap();
        Ok(true)
    }

    fn hay_internet(&self, _: &str, _: &Cancelacion) -> bool {
        let faltan = self.sin_internet.get();
        self.sin_internet.set(faltan.saturating_sub(1));
        faltan == 0
    }

    fn apartar(&self, tarea: &Tarea) -> Option<Falta> {
        self.reservas.apartar(tarea)
    }

    fn cookies(&self) -> Cookies {
        self.cookies.clone()
    }
}

struct Prueba {
    entorno: Simulado,
    tarea: Tarea,
}

impl Prueba {
    fn nueva(caso: &str) -> Self {
        let destino =
            std::env::temp_dir().join(format!("microcer-{}-ñ {caso}", std::process::id()));
        fs::create_dir_all(&destino).unwrap();
        Self {
            entorno: Simulado {
                destino: destino.clone(),
                renovaciones: Cell::new(0),
                reparaciones: Cell::new(0),
                cookies: Cookies::Ninguna,
                sin_internet: Cell::new(0),
                reservas: Reservas::default(),
            },
            tarea: Tarea {
                id: "1".into(),
                url: format!("https://prueba.test/{caso}"),
                titulo: "Título: de prueba".into(),
                autor: String::new(),
                duracion: None,
                calidad: String::new(),
                pedido: Pedido::Video {
                    pistas: None,
                    lado: None,
                    contenedor: Default::default(),
                    voz: None,
                },
                bytes: None,
                destino,
                miniatura: None,
                subtitulos: None,
                recorte: None,
                parte: None,
                modelo: Default::default(),
                numero: String::new(),
                sin_patrocinios: false,
            },
        }
    }

    fn correr(&self, cancelacion: &Cancelacion) -> (Resultado<Final>, Vec<Evento>) {
        let mut eventos = Vec::new();
        let r = ejecutar(&self.tarea, None, &self.entorno, cancelacion, |e| {
            eventos.push(e)
        });
        (r, eventos)
    }

    fn parciales(&self) -> PathBuf {
        self.tarea.destino.join(".microcer")
    }
}

impl Drop for Prueba {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.tarea.destino);
    }
}

#[test]
fn continua_solo_tras_un_corte() {
    let p = Prueba::nueva("corte");
    let (r, eventos) = p.correr(&Cancelacion::nueva());
    let Final::Completa { archivo, bytes, .. } = r.unwrap() else {
        panic!("debió completarse")
    };
    assert_eq!(bytes, 1000);
    assert_eq!(archivo.file_name().unwrap(), "Título de prueba.mp4");
    let contenido = fs::read(&archivo).unwrap();
    assert_eq!(&contenido[..600], [b'a'; 600], "debe conservar lo bajado");
    assert!(eventos.iter().any(|e| matches!(
        e,
        Evento::Esperando {
            causa: Causa::SinConexion,
            intento: 1,
            ..
        }
    )));
    assert!(eventos.contains(&Evento::Uniendo));
    assert!(!p.parciales().exists(), "no debe dejar restos");
}

#[test]
fn averigua_el_titulo_si_solo_tenia_el_enlace() {
    let mut p = Prueba::nueva("suelto");
    p.tarea.titulo = p.tarea.url.clone();
    let (r, eventos) = p.correr(&Cancelacion::nueva());
    let Final::Completa {
        archivo, restantes, ..
    } = r.unwrap()
    else {
        panic!("debió completarse")
    };
    assert_eq!(archivo.file_name().unwrap(), "Hallado ñ.mp4");
    assert_eq!(restantes, 2, "debe avisar de los otros videos");
    let datos = eventos.into_iter().find_map(|e| match e {
        Evento::Datos(d) => Some(d),
        _ => None,
    });
    p.tarea.completar(datos.expect("debe avisar del título"));
    assert_eq!((&*p.tarea.titulo, &*p.tarea.autor), ("Hallado: ñ", "Canal"));
    assert!(!p.tarea.sin_titulo());
}

#[test]
fn nombra_el_archivo_como_se_pidio() {
    let mut p = Prueba::nueva("nombres");
    p.tarea.numero = "07".into();
    for (modelo, esperado) in [
        (Modelo::Autor, "Canal - Título de prueba.mp4"),
        (Modelo::TituloAutor, "Título de prueba - Canal.mp4"),
        (Modelo::Fecha, "2009-10-25 - Título de prueba.mp4"),
        (Modelo::Numero, "07 - Título de prueba.mp4"),
    ] {
        p.tarea.modelo = modelo;
        let (r, eventos) = p.correr(&Cancelacion::nueva());
        let Final::Completa {
            archivo, restantes, ..
        } = r.unwrap()
        else {
            panic!("debió completarse")
        };
        assert_eq!(archivo.file_name().unwrap(), esperado);
        assert_eq!(restantes, 0, "ya se sabía qué video era");
        assert!(!eventos.iter().any(|e| matches!(e, Evento::Datos(_))));
    }
}

#[test]
fn baja_el_video_elegido_de_una_publicacion() {
    let mut p = Prueba::nueva("tercero");
    p.tarea.parte = Some(3);
    let (r, _) = p.correr(&Cancelacion::nueva());
    assert!(matches!(r.unwrap(), Final::Completa { restantes: 0, .. }));
}

#[test]
fn no_pisa_archivos_existentes() {
    let p = Prueba::nueva("normal");
    for esperado in ["Título de prueba.mp4", "Título de prueba (2).mp4"] {
        let Final::Completa { archivo, .. } = p.correr(&Cancelacion::nueva()).0.unwrap() else {
            panic!("debió completarse")
        };
        assert_eq!(archivo.file_name().unwrap(), esperado);
    }
}

#[test]
fn sin_subtitulos_igual_entrega_el_video() {
    let mut p = Prueba::nueva("subtitulos");
    for (idioma, motivo) in [("es", "el sitio los niega"), ("fr", "no existen")] {
        p.tarea.subtitulos = Some(Eleccion {
            idioma: idioma.into(),
            aparte: true,
        });
        let (r, eventos) = p.correr(&Cancelacion::nueva());
        let Final::Completa { sin_subtitulos, .. } = r.unwrap() else {
            panic!("debió completarse")
        };
        assert!(sin_subtitulos, "{motivo}");
        assert!(
            !eventos
                .iter()
                .any(|e| matches!(e, Evento::Esperando { .. })),
            "no debe esperar: {motivo}"
        );
    }
}

#[test]
fn sponsorblock_no_impide_descargar() {
    for (caso, quedan) in [("patrocinios", true), ("todo-caido", false)] {
        let mut p = Prueba::nueva(caso);
        p.tarea.sin_patrocinios = true;
        let (r, _) = p.correr(&Cancelacion::nueva());
        let Final::Completa {
            con_patrocinios, ..
        } = r.unwrap()
        else {
            panic!("debió completarse")
        };
        assert_eq!(con_patrocinios, quedan, "{caso}");
    }
}

#[test]
fn entrega_las_cookies_sin_tocar_el_archivo() {
    let mut p = Prueba::nueva("cookies");
    let (r, _) = p.correr(&Cancelacion::nueva());
    assert_eq!(r.unwrap_err().causa, Causa::PareceRobot);

    let archivo = p.tarea.destino.join("cookies.txt");
    let contenido = ".prueba.test\tTRUE\t/\tTRUE\t0\tsesion\tabc\n";
    fs::write(&archivo, contenido).unwrap();
    p.entorno.cookies = Cookies::Archivo(archivo.clone());
    let (r, _) = p.correr(&Cancelacion::nueva());
    assert!(matches!(r.unwrap(), Final::Completa { .. }));
    assert_eq!(fs::read_to_string(archivo).unwrap(), contenido);
}

#[test]
fn cancelar_es_inmediato_y_conserva_lo_bajado() {
    let p = Prueba::nueva("lento");
    let cancelacion = Cancelacion::nueva();
    let otra = cancelacion.clone();
    let inicio = Instant::now();
    let r = ejecutar(&p.tarea, None, &p.entorno, &cancelacion, |e| {
        if matches!(e, Evento::Avance(_)) {
            otra.cancelar();
        }
    });
    assert_eq!(r.unwrap(), Final::Cancelada);
    assert!(inicio.elapsed() < Duration::from_secs(5));
    assert!(p.parciales().join("1/archivo.mp4.part").exists());
    p.tarea.descartar().unwrap();
    assert!(!p.parciales().exists());
}

#[test]
fn cancelar_durante_la_espera_no_se_demora() {
    let p = Prueba::nueva("sin-red");
    let cancelacion = Cancelacion::nueva();
    let otra = cancelacion.clone();
    let r = ejecutar(&p.tarea, None, &p.entorno, &cancelacion, |e| {
        if matches!(e, Evento::Esperando { .. }) {
            otra.cancelar();
        }
    });
    assert_eq!(r.unwrap(), Final::Cancelada);
}

#[test]
fn no_empieza_lo_que_no_cabe() {
    let mut p = Prueba::nueva("grande");
    p.tarea.bytes = Some(1 << 60);
    let (r, eventos) = p.correr(&Cancelacion::nueva());
    let error = r.unwrap_err();
    assert_eq!(error.causa, Causa::DiscoLleno);
    assert!(error.detalles.contains("GB"), "{}", error.detalles);
    assert!(eventos.is_empty());
    // Una lista crea su carpeta después: se mira el disco donde estará.
    p.tarea.destino.push("aún no/existe");
    assert!(p.tarea.falta_espacio(&[]).is_some());
    p.tarea.bytes = Some(1000);
    assert!(p.tarea.falta_espacio(&[]).is_none());
    p.tarea.destino = p.entorno.destino.clone();
}

#[test]
fn para_al_saber_que_no_cabe() {
    let p = Prueba::nueva("enorme");
    let inicio = Instant::now();
    let (r, eventos) = p.correr(&Cancelacion::nueva());
    assert_eq!(r.unwrap_err().causa, Causa::DiscoLleno);
    assert!(eventos.contains(&Evento::Tamano(1_000_000_000_000_000_000)));
    assert!(inicio.elapsed() < Duration::from_secs(10), "debe cerrarlo");
}

#[test]
fn cuenta_con_lo_que_ocuparan_las_otras() {
    let mut p = Prueba::nueva("acompañada");
    let libre = sistema::espacio_libre(&p.tarea.destino).unwrap();
    let otra = |id: &str, bytes, destino: &Path| Tarea {
        id: id.into(),
        bytes: Some(bytes),
        destino: destino.into(),
        ..p.tarea.clone()
    };
    let aqui = p.tarea.destino.clone();
    let (lejos, cerca) = (
        otra("2", 1 << 60, Path::new("Q:/x")),
        otra("3", libre / 5 * 2, &aqui),
    );
    p.tarea.bytes = Some(libre / 5 * 2);
    // Las de otro disco no le quitan sitio.
    assert_eq!(p.entorno.apartar(&lejos), None);
    let (r, _) = p.correr(&Cancelacion::nueva());
    assert!(matches!(r.unwrap(), Final::Completa { .. }));

    p.entorno.reservas.soltar("1");
    assert_eq!(p.entorno.apartar(&cerca), None);
    let error = p.correr(&Cancelacion::nueva()).0.unwrap_err();
    assert_eq!(error.causa, Causa::DiscoLleno);
    assert!(error.detalles.contains("otras"), "{}", error.detalles);
}

#[test]
fn si_dos_empiezan_a_la_vez_una_se_queda_con_el_sitio() {
    let p = Prueba::nueva("a la vez");
    let libre = sistema::espacio_libre(&p.tarea.destino).unwrap();
    let de = |id: usize, bytes| Tarea {
        id: id.to_string(),
        bytes,
        ..p.tarea.clone()
    };
    // Como dos videos de 5 GB con 12 GB libres: cabe cualquiera, pero solo uno.
    let grande = Some(libre / 12 * 5);
    let reservas = Reservas::default();
    let salida = std::sync::Barrier::new(8);
    let caben: Vec<usize> = std::thread::scope(|s| {
        let hilos: Vec<_> = (0..8)
            .map(|i| {
                let (tarea, reservas, salida) = (de(i, grande), &reservas, &salida);
                s.spawn(move || {
                    salida.wait();
                    reservas.apartar(&tarea).is_none().then_some(i)
                })
            })
            .collect();
        hilos
            .into_iter()
            .filter_map(|h| h.join().unwrap())
            .collect()
    });
    assert_eq!(caben.len(), 1, "{caben:?}");

    // Una pequeña cabe a su lado, y no le quita el sitio si vuelve a mirarlo
    // después de un corte.
    let primera = de(caben[0], grande);
    assert_eq!(reservas.apartar(&de(10, Some(libre / 12 * 3))), None);
    assert_eq!(reservas.apartar(&primera), None);
    // Hasta saber cuánto ocupa no guarda turno.
    assert_eq!(reservas.apartar(&de(11, None)), None);
    assert!(reservas.apartar(&de(11, grande)).is_some());
    assert_eq!(reservas.todas().len(), 2);

    reservas.soltar(&primera.id);
    reservas.soltar("10");
    assert_eq!(reservas.apartar(&de(11, grande)), None);
}

#[test]
fn si_una_no_cabe_se_calculan_las_demas() {
    let p = Prueba::nueva("parecidas");
    let con = |segundos, bytes| Tarea {
        duracion: segundos,
        bytes,
        ..p.tarea.clone()
    };
    let enorme = con(Some(10_000.0), Some(1 << 60));
    let corta = con(Some(1.0), None);
    assert!(con(Some(9000.0), None).tampoco_cabe(&enorme, &[]));
    assert!(con(None, None).tampoco_cabe(&enorme, &[]), "no se sabe");
    assert!(!con(None, Some(1000)).tampoco_cabe(&enorme, &[]));
    let larga = con(Some(10_000.0), Some(1_000_000));
    assert!(!corta.tampoco_cabe(&larga, &[]));
    let mut otro_disco = con(None, None);
    otro_disco.destino = "Q:/x".into();
    assert!(!otro_disco.tampoco_cabe(&enorme, &[]));
}

#[test]
fn sin_internet_espera_a_que_vuelva() {
    let p = Prueba::nueva("vuelve");
    p.entorno.sin_internet.set(1);
    let (r, eventos) = p.correr(&Cancelacion::nueva());
    assert!(matches!(r.unwrap(), Final::Completa { .. }));
    assert!(eventos.contains(&Evento::SinInternet));
    let reintentos = eventos.iter();
    let reintentos = reintentos.filter(|e| matches!(e, Evento::Esperando { .. }));
    assert_eq!(reintentos.count(), 0, "no gasta los reintentos");

    // Y se puede pausar mientras tanto.
    let p = Prueba::nueva("apagado");
    p.entorno.sin_internet.set(u32::MAX);
    let cancelacion = Cancelacion::nueva();
    let otra = cancelacion.clone();
    let r = ejecutar(&p.tarea, None, &p.entorno, &cancelacion, |e| {
        if e == Evento::SinInternet {
            otra.cancelar();
        }
    });
    assert_eq!(r.unwrap(), Final::Cancelada);
}

#[test]
fn no_insiste_si_no_tiene_arreglo() {
    let p = Prueba::nueva("privado");
    let (r, eventos) = p.correr(&Cancelacion::nueva());
    assert_eq!(r.unwrap_err().causa, Causa::Privado);
    assert_eq!(eventos, [Evento::Preparando, Evento::Tamano(1000)]);
}

#[test]
fn renueva_ytdlp_si_quedo_antiguo() {
    let p = Prueba::nueva("antiguo");
    let (r, eventos) = p.correr(&Cancelacion::nueva());
    assert!(matches!(r.unwrap(), Final::Completa { .. }));
    assert!(eventos.contains(&Evento::RenovandoYtdlp));
    assert_eq!(p.entorno.renovaciones.get(), 1);

    // Con la estable y la diaria ya no queda nada más que probar.
    let p = Prueba::nueva("incomprensible");
    let (r, _) = p.correr(&Cancelacion::nueva());
    assert_eq!(r.unwrap_err().causa, Causa::ExtractorAntiguo);
    assert_eq!(p.entorno.renovaciones.get(), RENOVACIONES);
}

#[test]
fn no_graba_un_directo() {
    let p = Prueba::nueva("directo");
    let (r, _) = p.correr(&Cancelacion::nueva());
    assert_eq!(r.unwrap_err().causa, Causa::EnVivo);
}

#[test]
fn prueba_con_los_certificados_de_windows() {
    let p = Prueba::nueva("certificado");
    let (r, eventos) = p.correr(&Cancelacion::nueva());
    assert!(matches!(r.unwrap(), Final::Completa { .. }));
    assert!(!eventos.contains(&Evento::RenovandoYtdlp));
}

#[test]
fn repara_una_sola_vez_lo_que_no_arranca() {
    let p = Prueba::nueva("danado");
    let (r, eventos) = p.correr(&Cancelacion::nueva());
    assert!(matches!(r.unwrap(), Final::Completa { .. }));
    assert!(eventos.contains(&Evento::Reparando));
    assert_eq!(p.entorno.reparaciones.get(), 1);

    let p = Prueba::nueva("mudo");
    let (r, _) = p.correr(&Cancelacion::nueva());
    assert_eq!(r.unwrap_err().causa, Causa::HerramientaFalla);
    assert_eq!(p.entorno.reparaciones.get(), 1, "no debe insistir");
}

#[test]
fn descarga_en_carpetas_muy_hondas() {
    let mut p = Prueba::nueva("honda");
    let base = p.tarea.destino.clone();
    for (largo, cabe) in [(215, true), (235, false)] {
        let mut carpeta = base.clone();
        while carpeta.as_os_str().encode_wide().count() < largo {
            let faltan = largo - carpeta.as_os_str().encode_wide().count();
            carpeta.push("c".repeat(faltan.saturating_sub(1).clamp(1, 60)));
        }
        fs::create_dir_all(&carpeta).unwrap();
        p.tarea.destino = carpeta;
        p.tarea.titulo = "Un título bastante largo ".repeat(9);
        let (r, _) = p.correr(&Cancelacion::nueva());
        match r {
            Ok(Final::Completa { archivo, .. }) => {
                assert!(cabe && archivo.is_file());
                assert!(archivo.as_os_str().encode_wide().count() < 260);
            }
            otro => {
                assert!(!cabe, "{otro:?}");
                assert_eq!(otro.unwrap_err().causa, Causa::RutaLarga);
            }
        }
    }
    p.tarea.destino = base;
}

#[test]
fn avisa_si_falta_la_carpeta() {
    let mut p = Prueba::nueva("carpeta");
    let real = p.tarea.destino.clone();
    p.tarea.destino = real.join("no existe");
    let (r, _) = p.correr(&Cancelacion::nueva());
    assert_eq!(r.unwrap_err().causa, Causa::CarpetaNoExiste);
    p.tarea.destino = real;
}
