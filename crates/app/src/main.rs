//! EditBD: editor de scripts SQL para vários bancos.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod destaque;
mod estado;
mod eventos;
mod prefs;
mod tema;
mod ui;
mod util;

fn icone() -> Option<eframe::egui::IconData> {
    // O PNG vem embutido no executável.
    let bytes = include_bytes!("../assets/icone.png");
    eframe::icon_data::from_png_bytes(bytes).ok()
}

fn main() -> eframe::Result {
    // Uma vez por processo: escolhe o provedor de criptografia do TLS.
    editbd_nucleo::tls::iniciar_cripto();

    let titulo = format!("EditBD {}", editbd_nucleo::VERSAO);
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title(titulo.clone())
        .with_inner_size([1280.0, 800.0])
        .with_min_inner_size([760.0, 480.0]);
    if let Some(i) = icone() {
        viewport = viewport.with_icon(i);
    }
    let opcoes = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        &titulo,
        opcoes,
        Box::new(|cc| Ok(Box::new(app::EditBdApp::new(cc)))),
    )
}

#[cfg(test)]
mod testes {
    use std::path::Path;

    /// A versão vem de um lugar só (`[workspace.package]`) e o CHANGELOG precisa tê-la.
    #[test]
    fn versao_unica_em_todo_lugar() {
        assert_eq!(env!("CARGO_PKG_VERSION"), editbd_nucleo::VERSAO);
        let raiz = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let cargo = std::fs::read_to_string(raiz.join("Cargo.toml")).expect("Cargo.toml da raiz");
        assert!(
            cargo.contains(&format!("version = \"{}\"", editbd_nucleo::VERSAO)),
            "o Cargo.toml da raiz não traz a versão {}",
            editbd_nucleo::VERSAO
        );
        let log = std::fs::read_to_string(raiz.join("CHANGELOG.md")).expect("CHANGELOG.md");
        assert!(
            log.contains(&format!("## [{}]", editbd_nucleo::VERSAO)),
            "o CHANGELOG não tem a seção da versão {}",
            editbd_nucleo::VERSAO
        );
    }
}
