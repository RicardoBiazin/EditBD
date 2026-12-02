//! Configuração de uma conexão e o tipo `Segredo` para senhas.

use crate::dialeto::Dialeto;
use serde::{Deserialize, Serialize};
use std::fmt;
use zeroize::Zeroize;

/// Texto sigiloso: nunca aparece em `Debug`/log e é zerado na memória ao sair de uso.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Segredo(String);

impl Segredo {
    pub fn new(s: impl Into<String>) -> Self {
        Segredo(s.into())
    }

    /// Entrega o texto. Use só na hora de abrir a conexão.
    pub fn expor(&self) -> &str {
        &self.0
    }

    pub fn esta_vazio(&self) -> bool {
        self.0.is_empty()
    }
}

impl Drop for Segredo {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl fmt::Debug for Segredo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Segredo(***)")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tls {
    /// Sem criptografia na rede.
    Desativado,
    /// Usa TLS quando o servidor oferece, sem conferir o certificado.
    #[default]
    Preferir,
    /// Exige TLS, sem conferir o certificado.
    Exigir,
    /// Exige TLS e confere o certificado do servidor.
    Verificar,
}

impl Tls {
    pub const TODOS: [Tls; 4] = [Tls::Desativado, Tls::Preferir, Tls::Exigir, Tls::Verificar];

    pub fn nome(self) -> &'static str {
        match self {
            Tls::Desativado => "Desativado",
            Tls::Preferir => "Preferir (sem conferir certificado)",
            Tls::Exigir => "Exigir (sem conferir certificado)",
            Tls::Verificar => "Verificar certificado",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Conexao {
    pub id: String,
    pub nome: String,
    pub dialeto: Dialeto,
    /// Servidor (host) ou, no SQLite, o caminho do arquivo `.db`.
    pub servidor: String,
    pub porta: Option<u16>,
    /// Banco (PostgreSQL/MySQL/SQL Server) ou serviço (Oracle).
    pub banco: String,
    pub usuario: String,
    pub senha: Option<Segredo>,
    pub salvar_senha: bool,
    pub tls: Tls,
    /// SQL Server: autenticação integrada do Windows.
    pub auth_windows: bool,
    pub somente_leitura: bool,
    /// Marca como produção: faixa vermelha e confirmação antes de escrever.
    pub producao: bool,
    pub autocommit: bool,
    /// Oracle: pasta do Instant Client (vazio = procurar no PATH).
    pub cliente_oracle: String,
    /// Arquivo `.pem` com a autoridade certificadora que o servidor usa
    /// (modo "Verificar certificado" com CA própria da empresa).
    pub ca_arquivo: String,
    pub notas: String,
}

impl Default for Conexao {
    fn default() -> Self {
        Conexao {
            id: String::new(),
            nome: String::new(),
            dialeto: Dialeto::Postgres,
            servidor: String::new(),
            porta: None,
            banco: String::new(),
            usuario: String::new(),
            senha: None,
            salvar_senha: true,
            tls: Tls::Preferir,
            auth_windows: false,
            somente_leitura: false,
            producao: false,
            autocommit: true,
            cliente_oracle: String::new(),
            ca_arquivo: String::new(),
            notas: String::new(),
        }
    }
}

/// Identificador aleatório de 16 caracteres hexadecimais.
pub fn id_aleatorio() -> String {
    let mut b = [0u8; 8];
    getrandom::fill(&mut b).expect("sem fonte de aleatoriedade do sistema");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

impl Conexao {
    pub fn nova(dialeto: Dialeto) -> Self {
        Conexao {
            id: id_aleatorio(),
            nome: format!("Nova conexão {}", dialeto.nome()),
            dialeto,
            servidor: if dialeto == Dialeto::Sqlite {
                String::new()
            } else {
                "localhost".to_string()
            },
            porta: dialeto.porta_padrao(),
            autocommit: true,
            tls: if dialeto == Dialeto::Sqlite {
                Tls::Desativado
            } else {
                Tls::Preferir
            },
            ..Default::default()
        }
    }

    /// Cópia pronta para ir ao disco: sem a senha quando o usuário não quer guardá-la.
    pub fn para_gravar(&self) -> Conexao {
        let mut c = self.clone();
        if !c.salvar_senha {
            c.senha = None;
        }
        c
    }

    /// Descrição curta para listas (nunca inclui a senha).
    pub fn resumo(&self) -> String {
        match self.dialeto {
            Dialeto::Sqlite => self.servidor.clone(),
            _ => {
                let porta = self.porta.map(|p| format!(":{p}")).unwrap_or_default();
                let banco = if self.banco.is_empty() {
                    String::new()
                } else {
                    format!("/{}", self.banco)
                };
                format!("{}{}{}", self.servidor, porta, banco)
            }
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn debug_nao_mostra_senha() {
        let mut c = Conexao::nova(Dialeto::Postgres);
        c.senha = Some(Segredo::new("super-secreta"));
        let d = format!("{c:?}");
        assert!(!d.contains("super-secreta"), "{d}");
        assert!(d.contains("***"));
    }

    #[test]
    fn para_gravar_respeita_salvar_senha() {
        let mut c = Conexao::nova(Dialeto::MySql);
        c.senha = Some(Segredo::new("x"));
        c.salvar_senha = false;
        assert!(c.para_gravar().senha.is_none());
        c.salvar_senha = true;
        assert!(c.para_gravar().senha.is_some());
    }

    #[test]
    fn ids_diferentes() {
        assert_ne!(id_aleatorio(), id_aleatorio());
        assert_eq!(id_aleatorio().len(), 16);
    }

    #[test]
    fn json_antigo_sem_campos_novos_ainda_le() {
        let c: Conexao =
            serde_json::from_str(r#"{"id":"a","nome":"n","dialeto":"Sqlite"}"#).unwrap();
        assert_eq!(c.dialeto, Dialeto::Sqlite);
        assert!(c.autocommit);
    }
}
