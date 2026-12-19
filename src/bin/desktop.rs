//! Lanzador nativo. Acepta una malla al soltarla sobre el icono del ejecutable.
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

fn main() {
    let path = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    if let Err(error) = molde::desktop::launch(path, None) {
        rfd::MessageDialog::new()
            .set_title("Molde")
            .set_level(rfd::MessageLevel::Error)
            .set_description(format!("No se pudo iniciar el visor. {error:#}"))
            .show();
        std::process::exit(1);
    }
}
