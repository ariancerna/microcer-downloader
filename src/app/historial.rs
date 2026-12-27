//! Lo que ya se descargó.

use super::*;

#[derive(Clone)]
pub(super) struct Fila {
    entrada: Entrada,
    miniatura: PathBuf,
    existe: bool,
}

impl App {
    pub(super) fn historial(&self) -> MutexGuard<'_, Historial> {
        self.historial.lock().unwrap()
    }

    pub(super) fn cargar_historial(self: &Arc<Self>) {
        let app = self.clone();
        thread::spawn(move || {
            let filas: Vec<Fila> = {
                let historial = app.historial();
                let entradas = historial.entradas().iter();
                entradas
                    .map(|e| Fila {
                        miniatura: historial.miniatura(&e.id),
                        existe: false,
                        entrada: e.clone(),
                    })
                    .collect()
            };
            // Fuera del candado: un disco de red puede tardar en responder.
            let filas: Vec<Fila> = filas
                .into_iter()
                .map(|f| Fila {
                    existe: f.entrada.archivo.is_file(),
                    ..f
                })
                .collect();
            *app.filas.lock().unwrap() = filas;
            app.pintar(|app, _| app.filtrar_historial());
        });
    }

    /// Muestra lo que coincide con lo escrito y el tipo elegido.
    pub(super) fn filtrar_historial(&self) {
        let Some(ventana) = self.ventana.upgrade() else {
            return;
        };
        let e = ventana.global::<Estado>();
        let (busqueda, tipo) = (e.get_buscado(), e.get_tipo_buscado());
        let filas = self.filas.lock().unwrap();
        let hallados: Vec<Fila> = filas
            .iter()
            .filter(|f| match tipo {
                1 => !f.entrada.es_musica(),
                2 => f.entrada.es_musica(),
                _ => true,
            })
            .filter(|f| f.entrada.contiene(&busqueda))
            .cloned()
            .collect();
        e.set_hay_historial(!filas.is_empty());
        // Cada miniatura se lee solo cuando su fila aparece en pantalla.
        let modelo = VecModel::from(hallados).map(Fila::registro);
        e.set_historial(Rc::new(modelo).into());
    }

    pub(super) fn abrir_del_historial(
        self: &Arc<Self>,
        id: &str,
        abrir: fn(&std::path::Path) -> Resultado<()>,
    ) {
        let archivo = self
            .historial()
            .entradas()
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.archivo.clone());
        if let Some(archivo) = archivo {
            self.abrir(archivo, abrir);
        }
    }

    pub(super) fn cambiar_historial(
        self: &Arc<Self>,
        cambio: impl FnOnce(&mut Historial) -> std::io::Result<()>,
    ) {
        let r = cambio(&mut self.historial());
        self.cargar_historial();
        self.revisar_repetidos();
        if let Err(e) = r {
            self.mostrar_fallo(e.into());
        }
    }

    /// Los fallos al abrir se explican en la ventana de detalles.
    pub(super) fn abrir(
        self: &Arc<Self>,
        archivo: PathBuf,
        abrir: fn(&std::path::Path) -> Resultado<()>,
    ) {
        let app = self.clone();
        thread::spawn(move || {
            if let Err(e) = abrir(&archivo) {
                app.explicar(&e);
            }
        });
    }
}

impl Fila {
    fn registro(self) -> Registro {
        Registro {
            id: self.entrada.id.into(),
            titulo: self.entrada.titulo.into(),
            detalle: format!(
                "{} · {} · {}",
                self.entrada.calidad,
                texto::tamano(self.entrada.bytes),
                texto::fecha(self.entrada.fecha)
            )
            .into(),
            existe: self.existe,
            miniatura: Image::load_from_path(&self.miniatura).unwrap_or_default(),
        }
    }
}
