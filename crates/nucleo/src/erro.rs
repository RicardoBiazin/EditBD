//! Tipo de erro do núcleo.

use std::fmt;

/// Onde, dentro do comando, o banco apontou o erro (linha e coluna a partir de 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Posicao {
    pub linha: usize,
    pub coluna: Option<usize>,
}

/// Erros do núcleo. As mensagens são para o usuário final, em português.
#[derive(Debug)]
pub enum Erro {
    /// Falha de leitura/gravação em disco.
    Io(String),
    /// Falha de criptografia ou formato de cofre inválido.
    Cofre(String),
    /// Senha-mestra incorreta (ou arquivo adulterado: não dá para distinguir).
    SenhaIncorreta,
    /// O cofre exige senha-mestra e nenhuma foi dada.
    PrecisaSenha,
    /// Erro devolvido pelo banco ou pelo driver.
    Banco(String),
    /// Erro do banco que aponta a posição dentro do comando.
    BancoEm(String, Posicao),
    /// Recurso indisponível nesta máquina (ex.: Instant Client do Oracle).
    Indisponivel(String),
    /// Entrada inválida.
    Invalido(String),
}

pub type Resultado<T> = Result<T, Erro>;

impl fmt::Display for Erro {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Erro::Io(m) => write!(f, "Erro de arquivo: {m}"),
            Erro::Cofre(m) => write!(f, "Erro no cofre: {m}"),
            Erro::SenhaIncorreta => {
                write!(f, "Senha incorreta ou arquivo do cofre adulterado.")
            }
            Erro::PrecisaSenha => write!(f, "O cofre está protegido por senha-mestra."),
            Erro::Banco(m) | Erro::BancoEm(m, _) => write!(f, "{m}"),
            Erro::Indisponivel(m) => write!(f, "{m}"),
            Erro::Invalido(m) => write!(f, "{m}"),
        }
    }
}

impl Erro {
    /// Posição do erro dentro do comando, quando o banco a informou.
    pub fn posicao(&self) -> Option<Posicao> {
        match self {
            Erro::BancoEm(_, p) => Some(*p),
            _ => None,
        }
    }
}

impl std::error::Error for Erro {}

impl From<std::io::Error> for Erro {
    fn from(e: std::io::Error) -> Self {
        Erro::Io(e.to_string())
    }
}

impl From<serde_json::Error> for Erro {
    fn from(e: serde_json::Error) -> Self {
        Erro::Cofre(format!("JSON inválido: {e}"))
    }
}
