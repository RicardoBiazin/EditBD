//! Gravação em disco que não deixa arquivo pela metade.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Pasta de dados do EditBD: `EDITBD_DADOS` (usada nos testes) ou `%APPDATA%\EditBD`.
pub fn pasta_dados() -> PathBuf {
    if let Some(p) = std::env::var_os("EDITBD_DADOS")
        && !p.is_empty()
    {
        return PathBuf::from(p);
    }
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("XDG_DATA_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("share")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("EditBD")
}

/// Grava `bytes` em `destino` de forma atômica: escreve um temporário ao lado,
/// força o disco e troca por `rename`. Se `manter_bak`, a versão anterior vira `.bak`.
pub fn gravar_atomico(destino: &Path, bytes: &[u8], manter_bak: bool) -> std::io::Result<()> {
    if let Some(pai) = destino.parent() {
        fs::create_dir_all(pai)?;
    }
    let nome = destino
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "arquivo".into());
    let tmp = destino.with_file_name(format!("{nome}.tmp"));
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    if manter_bak && destino.exists() {
        let bak = destino.with_file_name(format!("{nome}.bak"));
        // Falha ao copiar o .bak não pode impedir a gravação nova.
        let _ = fs::copy(destino, bak);
    }
    match fs::rename(&tmp, destino) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::util_teste::pasta_temp;

    #[test]
    fn grava_substitui_e_guarda_bak() {
        let d = pasta_temp("disco");
        let f = d.join("a.txt");
        gravar_atomico(&f, b"um", true).unwrap();
        assert_eq!(fs::read(&f).unwrap(), b"um");
        assert!(!d.join("a.txt.bak").exists());
        gravar_atomico(&f, b"dois", true).unwrap();
        assert_eq!(fs::read(&f).unwrap(), b"dois");
        assert_eq!(fs::read(d.join("a.txt.bak")).unwrap(), b"um");
        assert!(!d.join("a.txt.tmp").exists());
        let _ = fs::remove_dir_all(d);
    }
}
