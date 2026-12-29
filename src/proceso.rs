//! Lanza programas externos y garantiza que se cierren junto con sus hijos.
//!
//! Cada programa vive en un Job Object de Windows. Al cancelar se cierra el
//! árbol completo y, si la app termina de golpe, Windows lo cierra por ella.

use std::io::{self, BufRead, BufReader, Read};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME,
};

/// Grupo de procesos que se cierran a la vez.
struct Trabajo(OwnedHandle);

impl Trabajo {
    fn nuevo() -> io::Result<Self> {
        // SAFETY: los punteros nulos son válidos (sin atributos ni nombre) y el
        // identificador se comprueba antes de tomar su propiedad.
        let trabajo = unsafe {
            let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if h.is_null() {
                return Err(io::Error::last_os_error());
            }
            Self(OwnedHandle::from_raw_handle(h))
        };
        let mut limites = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limites.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: `limites` vive durante la llamada y el tamaño es el suyo.
        let ok = unsafe {
            SetInformationJobObject(
                trabajo.0.as_raw_handle() as HANDLE,
                JobObjectExtendedLimitInformation,
                (&raw const limites).cast(),
                size_of_val(&limites) as u32,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(trabajo)
    }

    fn agregar(&self, hijo: &Child) -> io::Result<()> {
        // SAFETY: ambos identificadores siguen abiertos.
        let ok = unsafe {
            AssignProcessToJobObject(
                self.0.as_raw_handle() as HANDLE,
                hijo.as_raw_handle() as HANDLE,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn terminar(&self) {
        // SAFETY: el identificador pertenece a `self`.
        unsafe { TerminateJobObject(self.0.as_raw_handle() as HANDLE, 1) };
    }
}

/// Reanuda un proceso creado en pausa.
fn reanudar(pid: u32) -> io::Result<()> {
    // SAFETY: la instantánea y cada hilo se cierran al soltar su `OwnedHandle`,
    // y `entrada` declara su tamaño como exige la API.
    unsafe {
        let h = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if h == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let instantanea = OwnedHandle::from_raw_handle(h);
        let mut entrada = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        let mut hay = Thread32First(instantanea.as_raw_handle() as HANDLE, &mut entrada);
        let mut reanudados = 0;
        while hay != 0 {
            if entrada.th32OwnerProcessID == pid {
                let hilo = OpenThread(THREAD_SUSPEND_RESUME, 0, entrada.th32ThreadID);
                if hilo.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let hilo = OwnedHandle::from_raw_handle(hilo);
                if ResumeThread(hilo.as_raw_handle() as HANDLE) == u32::MAX {
                    return Err(io::Error::last_os_error());
                }
                reanudados += 1;
            }
            hay = Thread32Next(instantanea.as_raw_handle() as HANDLE, &mut entrada);
        }
        if reanudados == 0 {
            return Err(io::Error::other("no se pudo iniciar el proceso"));
        }
    }
    Ok(())
}

#[derive(Default)]
struct EstadoCancelacion {
    cancelada: bool,
    trabajo: Option<Arc<Trabajo>>,
}

/// Señal compartida para detener una operación desde otro hilo.
#[derive(Clone, Default)]
pub struct Cancelacion(Arc<(Mutex<EstadoCancelacion>, Condvar)>);

impl Cancelacion {
    pub fn nueva() -> Self {
        Self::default()
    }

    /// Detiene la operación y cierra el programa en curso con todos sus hijos.
    pub fn cancelar(&self) {
        let mut estado = self.0.0.lock().unwrap();
        estado.cancelada = true;
        if let Some(trabajo) = estado.trabajo.take() {
            trabajo.terminar();
        }
        self.0.1.notify_all();
    }

    /// Cierra el programa en curso sin dar la operación por cancelada.
    pub fn cerrar_programa(&self) {
        if let Some(trabajo) = self.0.0.lock().unwrap().trabajo.take() {
            trabajo.terminar();
        }
    }

    pub fn cancelada(&self) -> bool {
        self.0.0.lock().unwrap().cancelada
    }

    /// Espera el tiempo indicado. Devuelve `false` si se canceló antes.
    pub fn dormir(&self, tiempo: Duration) -> bool {
        let estado = self.0.0.lock().unwrap();
        let (estado, _) = self
            .0
            .1
            .wait_timeout_while(estado, tiempo, |e| !e.cancelada)
            .unwrap();
        !estado.cancelada
    }

    fn vincular(&self, trabajo: &Arc<Trabajo>) {
        let mut estado = self.0.0.lock().unwrap();
        if estado.cancelada {
            trabajo.terminar();
        } else {
            estado.trabajo = Some(trabajo.clone());
        }
    }

    fn desvincular(&self) {
        self.0.0.lock().unwrap().trabajo = None;
    }
}

/// Abre un programa que debe seguir vivo cuando la app se cierre.
///
/// Es la única excepción al grupo de procesos: el instalador de una versión
/// nueva necesita que la app termine para poder reemplazarla.
pub fn abrir_aparte(comando: &mut Command) -> io::Result<()> {
    comando
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
}

/// Línea emitida por un programa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Linea {
    Salida(String),
    Error(String),
}

#[derive(Debug)]
pub enum Fin {
    Terminado(ExitStatus),
    Cancelado,
    /// El programa dejó de responder y se cerró.
    SinRespuesta,
}

/// Ejecuta un programa sin ventana y entrega su salida línea a línea.
///
/// Si pasa `silencio_max` sin que escriba nada, se da por colgado.
pub fn ejecutar(
    comando: &mut Command,
    cancelacion: &Cancelacion,
    silencio_max: Option<Duration>,
    mut al_leer: impl FnMut(Linea),
) -> io::Result<Fin> {
    if cancelacion.cancelada() {
        return Ok(Fin::Cancelado);
    }
    let trabajo = Arc::new(Trabajo::nuevo()?);
    // Nace en pausa para que no pueda crear hijos antes de entrar en el grupo.
    let mut hijo = comando
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED)
        .spawn()?;
    if let Err(e) = trabajo.agregar(&hijo).and_then(|()| reanudar(hijo.id())) {
        let _ = hijo.kill();
        let _ = hijo.wait();
        return Err(e);
    }
    cancelacion.vincular(&trabajo);

    let (tx, rx) = mpsc::channel();
    let salida = hijo.stdout.take().expect("salida redirigida");
    let error = hijo.stderr.take().expect("salida de error redirigida");
    let lectores = [
        leer(salida, tx.clone(), Linea::Salida),
        leer(error, tx, Linea::Error),
    ];

    let mut ultima = Instant::now();
    let mut colgado = false;
    loop {
        match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(linea) => {
                ultima = Instant::now();
                al_leer(linea);
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if !colgado && silencio_max.is_some_and(|max| ultima.elapsed() > max) {
                    colgado = true;
                    trabajo.terminar();
                }
            }
        }
    }
    for lector in lectores {
        let _ = lector.join();
    }
    let estado = hijo.wait()?;
    cancelacion.desvincular();

    Ok(if cancelacion.cancelada() {
        Fin::Cancelado
    } else if colgado {
        Fin::SinRespuesta
    } else {
        Fin::Terminado(estado)
    })
}

fn leer(
    origen: impl Read + Send + 'static,
    tx: mpsc::Sender<Linea>,
    tipo: fn(String) -> Linea,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut origen = BufReader::new(origen);
        let mut bytes = Vec::new();
        while matches!(origen.read_until(b'\n', &mut bytes), Ok(n) if n > 0) {
            let texto = String::from_utf8_lossy(&bytes).trim_end().to_owned();
            bytes.clear();
            if !texto.is_empty() && tx.send(tipo(texto)).is_err() {
                break;
            }
        }
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn cmd(orden: &str) -> Command {
        let mut c = Command::new("cmd");
        c.args(["/d", "/c"]).raw_arg(orden);
        c
    }

    #[test]
    fn separa_salida_y_error() {
        let mut lineas = Vec::new();
        let fin = ejecutar(
            &mut cmd("echo uno& echo dos 1>&2& exit 3"),
            &Cancelacion::nueva(),
            None,
            |l| lineas.push(l),
        )
        .unwrap();
        assert!(matches!(fin, Fin::Terminado(e) if e.code() == Some(3)));
        assert!(lineas.contains(&Linea::Salida("uno".into())));
        assert!(lineas.contains(&Linea::Error("dos".into())));
    }

    #[test]
    fn cancelar_cierra_tambien_a_los_hijos() {
        let cancelacion = Cancelacion::nueva();
        let otra = cancelacion.clone();
        let inicio = Instant::now();
        // `cmd` crea un hijo `ping` que hereda la salida: si el hijo siguiera
        // vivo, la lectura no terminaría hasta 30 segundos después.
        let fin = ejecutar(
            &mut cmd("ping -n 30 127.0.0.1"),
            &cancelacion,
            None,
            move |_| otra.cancelar(),
        )
        .unwrap();
        assert!(matches!(fin, Fin::Cancelado));
        assert!(inicio.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn detecta_un_programa_colgado() {
        let fin = ejecutar(
            &mut cmd("ping -n 30 127.0.0.1 >nul"),
            &Cancelacion::nueva(),
            Some(Duration::from_millis(300)),
            |_| {},
        )
        .unwrap();
        assert!(matches!(fin, Fin::SinRespuesta));
    }

    #[test]
    fn no_arranca_si_ya_se_cancelo() {
        let cancelacion = Cancelacion::nueva();
        cancelacion.cancelar();
        let fin = ejecutar(&mut cmd("echo x"), &cancelacion, None, |_| {
            panic!("no debió ejecutarse")
        })
        .unwrap();
        assert!(matches!(fin, Fin::Cancelado));
        assert!(!cancelacion.dormir(Duration::from_secs(10)));
    }
}
