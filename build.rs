fn main() -> Result<(), Box<dyn std::error::Error>> {
    let opciones = slint_build::CompilerConfiguration::new()
        .with_style("fluent".into())
        // Sin contexto: el mismo texto se traduce igual en todas las pantallas.
        .with_default_translation_context(slint_build::DefaultTranslationContext::None)
        .with_bundled_translations("idiomas")
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles);
    slint_build::compile_with_config("ui/app.slint", opciones)?;

    println!("cargo:rerun-if-changed=assets/microcer_icono.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/microcer_icono.ico")
            .set("ProductName", "Microcer Downloader")
            .set("FileDescription", "Microcer Downloader")
            .set("CompanyName", "Microcer")
            .set("LegalCopyright", "© 2026 Arian Cerna")
            .compile()?;
    }
    Ok(())
}
