#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;

use slint::ComponentHandle;

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    // Debe coincidir con el título de la ventana en ui/app.slint.
    if !microcer::sistema::es_unica("Microcer Downloader") {
        return Ok(());
    }
    let ventana = Ventana::new()?;
    app::iniciar(&ventana);
    ventana.run()
}
