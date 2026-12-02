//! EditBD: núcleo sem interface gráfica.
//!
//! Aqui ficam o cofre de conexões, o auto save, o divisor de scripts, os
//! drivers de cada banco e os geradores de SQL. A interface (`editbd`) só
//! chama este crate.

pub mod autocompletar;
pub mod autosalvar;
pub mod banco;
pub mod cofre;
pub mod config;
pub mod dialeto;
pub mod disco;
pub mod divisor;
pub mod dpapi;
pub mod drivers;
pub mod erro;
pub mod exportar;
pub mod formatador;
pub mod gerador;
pub mod lexico;
pub mod metadados;
pub mod sintaxe;
pub mod tls;
pub mod trabalhador;

pub use config::{Conexao, Segredo, Tls};
pub use dialeto::Dialeto;
pub use erro::{Erro, Resultado};

/// Versão do EditBD: fonte única em `[workspace.package]` do `Cargo.toml` da raiz.
pub const VERSAO: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
pub(crate) mod util_teste {
    use std::path::PathBuf;

    /// Pasta temporária única para um teste.
    pub fn pasta_temp(nome: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "editbd-teste-{nome}-{}",
            crate::config::id_aleatorio()
        ));
        std::fs::create_dir_all(&p).unwrap();
        p
    }
}
