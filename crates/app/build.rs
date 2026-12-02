//! Grava ícone e informações de versão no .exe (versão vem do Cargo.toml da raiz).

fn main() {
    println!("cargo:rerun-if-changed=assets/editbd.ico");
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/editbd.ico");
        res.set("ProductName", "EditBD");
        res.set(
            "FileDescription",
            "EditBD - editor de scripts SQL para vários bancos",
        );
        res.set("OriginalFilename", "EditBD.exe");
        res.set("LegalCopyright", "Licença MIT");
        if let Err(e) = res.compile() {
            // Sem o recurso o programa funciona igual; só perde o ícone do arquivo.
            println!("cargo:warning=não consegui gravar o ícone no executável: {e}");
        }
    }
}
