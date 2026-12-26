#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;

use slint::ComponentHandle;

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    let Some(llamadas) = microcer::sistema::ser_unica() else {
        return Ok(());
    };
    let ventana = Ventana::new()?;
    app::iniciar(&ventana, llamadas);
    ventana.run()
}
