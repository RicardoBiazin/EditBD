//! Preferências do usuário, em `preferencias.json` na pasta de dados.

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tema {
    Escuro,
    Claro,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferencias {
    pub tema: Tema,
    pub tamanho_fonte: f32,
    /// Grava também no arquivo `.sql` aberto (além da sessão), 1 s depois de parar de digitar.
    pub salvar_no_arquivo: bool,
    pub parar_no_erro: bool,
    pub limite_linhas: usize,
    pub confirmar_sem_where: bool,
    /// Minutos parado até travar um cofre protegido por senha-mestra (0 = nunca).
    pub minutos_travar_cofre: u32,
    pub numeros_de_linha: bool,
    pub destaque: bool,
    pub largura_lateral: f32,
}

impl Default for Preferencias {
    fn default() -> Self {
        Preferencias {
            tema: Tema::Escuro,
            tamanho_fonte: 14.0,
            salvar_no_arquivo: true,
            parar_no_erro: true,
            limite_linhas: 1000,
            confirmar_sem_where: true,
            minutos_travar_cofre: 10,
            numeros_de_linha: true,
            destaque: true,
            largura_lateral: 260.0,
        }
    }
}

impl Preferencias {
    pub fn carregar(dir: &Path) -> Self {
        let mut p: Preferencias = std::fs::read(dir.join("preferencias.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        p.tamanho_fonte = p.tamanho_fonte.clamp(9.0, 32.0);
        p.limite_linhas = p.limite_linhas.clamp(10, 1_000_000);
        p.largura_lateral = p.largura_lateral.clamp(160.0, 700.0);
        p
    }

    pub fn salvar(&self, dir: &Path) {
        if let Ok(j) = serde_json::to_vec_pretty(self) {
            let _ = editbd_nucleo::disco::gravar_atomico(&dir.join("preferencias.json"), &j, false);
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn ida_e_volta_e_limites() {
        let d = std::env::temp_dir().join(format!(
            "editbd-prefs-{}",
            editbd_nucleo::config::id_aleatorio()
        ));
        std::fs::create_dir_all(&d).unwrap();
        let p = Preferencias {
            tema: Tema::Claro,
            tamanho_fonte: 18.0,
            ..Default::default()
        };
        p.salvar(&d);
        let l = Preferencias::carregar(&d);
        assert_eq!(l.tema, Tema::Claro);
        assert_eq!(l.tamanho_fonte, 18.0);
        std::fs::write(
            d.join("preferencias.json"),
            br#"{"tamanho_fonte": 500, "limite_linhas": 1}"#,
        )
        .unwrap();
        let l = Preferencias::carregar(&d);
        assert_eq!(l.tamanho_fonte, 32.0);
        assert_eq!(l.limite_linhas, 10);
        std::fs::write(d.join("preferencias.json"), b"lixo").unwrap();
        assert_eq!(Preferencias::carregar(&d).tema, Tema::Escuro);
        let _ = std::fs::remove_dir_all(d);
    }
}
