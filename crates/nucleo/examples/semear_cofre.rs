//! Ferramenta de desenvolvimento: cria um cofre (modo DPAPI) com uma conexão SQLite
//! numa pasta de dados de teste, para abrir o EditBD com algo já configurado.
//!
//! Uso: `cargo run -p editbd-nucleo --example semear_cofre -- <pasta_dados> <arquivo.db>`

use editbd_nucleo::cofre::Cofre;
use editbd_nucleo::{Conexao, Dialeto};

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(pasta), Some(db)) = (args.next(), args.next()) else {
        eprintln!("uso: semear_cofre <pasta_dados> <arquivo.db>");
        std::process::exit(2);
    };
    std::fs::create_dir_all(&pasta).expect("criar a pasta de dados");
    let caminho = std::path::Path::new(&pasta).join("conexoes.cofre");
    let mut cofre = Cofre::criar_dpapi(&caminho).expect("criar o cofre");
    let mut c = Conexao::nova(Dialeto::Sqlite);
    c.id = "sqlite-teste".into();
    c.nome = "SQLite de teste".into();
    c.servidor = db;
    cofre.conexoes.push(c);
    cofre.salvar().expect("gravar o cofre");
    println!("cofre criado em {}", caminho.display());
}
