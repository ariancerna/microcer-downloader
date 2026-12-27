//! Mantener el equipo despierto mientras hay trabajo, y suspenderlo o apagarlo después.

use std::io;
use std::path::PathBuf;
use std::process::Command;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{ERROR_SUCCESS, GetLastError, HANDLE};
use windows_sys::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
    SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
};
use windows_sys::Win32::System::Power::{
    ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetSuspendState, SetThreadExecutionState,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::errores::{Causa, ErrorApp, Resultado};
use crate::proceso;

/// Qué hacer con el equipo cuando no quede nada por descargar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accion {
    Suspender,
    Apagar,
}

/// Evita que el equipo se suspenda solo; la pantalla sí puede apagarse.
///
/// Windows lo recuerda por hilo, así que hay que llamarla siempre desde el mismo
/// y que siga vivo. Al cerrarse la app deja de tener efecto.
pub fn mantener_despierto(si: bool) {
    let pedido = if si {
        ES_CONTINUOUS | ES_SYSTEM_REQUIRED
    } else {
        ES_CONTINUOUS
    };
    // SAFETY: solo recibe un valor. Si falla, el equipo se comporta como siempre.
    unsafe { SetThreadExecutionState(pedido) };
}

impl Accion {
    pub fn hacer(self) -> Resultado<()> {
        // Permite probar la app sin apagar el equipo de verdad.
        #[cfg(debug_assertions)]
        if let Some(ruta) = std::env::var_os("MICROCER_ENERGIA") {
            return Ok(std::fs::write(ruta, format!("{self:?}"))?);
        }
        match self {
            Self::Suspender => suspender(),
            Self::Apagar => apagar(),
        }
        .map_err(|e| ErrorApp::nuevo(Causa::Energia, format!("{self:?}: {e}")))
    }
}

fn suspender() -> io::Result<()> {
    pedir_permiso()?;
    // SAFETY: solo recibe opciones: suspender, no hibernar, y dejar que otros
    // programas puedan despertar el equipo. Vuelve cuando el equipo despierta.
    if unsafe { SetSuspendState(0, 0, 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Sin forzar: si otro programa tiene algo sin guardar, Windows pregunta antes.
fn apagar() -> io::Result<()> {
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let programa = PathBuf::from(windows).join(r"System32\shutdown.exe");
    proceso::abrir_aparte(Command::new(programa).args(["/s", "/t", "0"]))
}

/// Windows exige activar este permiso, que cualquier usuario tiene, antes de usarlo.
fn pedir_permiso() -> io::Result<()> {
    // SAFETY: `ficha` se comprueba antes de usarse y se cierra al salir;
    // `permisos` vive durante la llamada y declara una sola entrada.
    unsafe {
        let mut ficha: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &mut ficha) == 0 {
            return Err(io::Error::last_os_error());
        }
        let _ficha = <std::os::windows::io::OwnedHandle as std::os::windows::io::FromRawHandle>::from_raw_handle(ficha);
        let mut permisos = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Attributes: SE_PRIVILEGE_ENABLED,
                ..Default::default()
            }],
        };
        if LookupPrivilegeValueW(null(), SE_SHUTDOWN_NAME, &mut permisos.Privileges[0].Luid) == 0
            || AdjustTokenPrivileges(ficha, 0, &permisos, 0, null_mut(), null_mut()) == 0
            // Devuelve éxito aunque no lo conceda: el código dice la verdad.
            || GetLastError() != ERROR_SUCCESS
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn el_equipo_se_queda_despierto_solo_mientras_se_pide() {
        // Windows devuelve lo que este hilo tenía pedido antes.
        let pedido = || unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
        mantener_despierto(true);
        assert_eq!(pedido(), ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
        mantener_despierto(true);
        mantener_despierto(false);
        assert_eq!(pedido(), ES_CONTINUOUS);
    }

    #[test]
    fn puede_pedir_permiso_para_suspender() {
        pedir_permiso().unwrap();
    }
}
