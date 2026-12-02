//! Tipos comuns a todos os bancos e a interface `Driver`.

use crate::config::Conexao;
use crate::dialeto::Dialeto;
use crate::erro::{Erro, Resultado};
use std::sync::Arc;

/// Categoria de uma coluna, para alinhar na grade e montar INSERTs corretos.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TipoCol {
    Numero,
    Texto,
    DataHora,
    Binario,
    Logico,
    Outro,
}

#[derive(Clone, Debug)]
pub struct Coluna {
    pub nome: String,
    pub tipo: TipoCol,
    /// Nome do tipo como o banco o chama (VARCHAR2, int4...), quando conhecido.
    pub tipo_nome: String,
}

/// Uma célula: `None` é NULL.
pub type Celula = Option<String>;

/// Resultado de um comando: linhas (consulta) ou contagem (INSERT/UPDATE/DDL).
#[derive(Clone, Debug, Default)]
pub struct Saida {
    pub colunas: Vec<Coluna>,
    pub linhas: Vec<Vec<Celula>>,
    /// Havia mais linhas além do limite pedido.
    pub mais: bool,
    /// Linhas afetadas (comandos que não devolvem linhas).
    pub afetadas: Option<u64>,
    /// Texto extra (avisos, saída do DBMS_OUTPUT...).
    pub mensagem: Option<String>,
}

impl Saida {
    pub fn so_mensagem(m: impl Into<String>) -> Saida {
        Saida {
            mensagem: Some(m.into()),
            ..Default::default()
        }
    }

    pub fn tem_colunas(&self) -> bool {
        !self.colunas.is_empty()
    }
}

/// Interrompe o comando em andamento. Pode ser chamado de qualquer thread.
pub type Cancelar = Arc<dyn Fn() + Send + Sync>;

/// Uma conexão aberta. Vive dentro da thread trabalhadora; não precisa ser `Send`.
pub trait Driver {
    fn dialeto(&self) -> Dialeto;

    /// Executa um comando e devolve um `Saida` por conjunto de resultados.
    /// Busca no máximo `limite` linhas de cada conjunto.
    fn executar(&mut self, sql: &str, limite: usize) -> Resultado<Vec<Saida>>;

    fn cancelador(&self) -> Cancelar;

    fn definir_autocommit(&mut self, ligado: bool) -> Resultado<()>;
    fn commit(&mut self) -> Resultado<()>;
    fn rollback(&mut self) -> Resultado<()>;

    /// Versão do servidor, para a barra de status.
    fn versao_servidor(&mut self) -> String;
}

/// Executa `sql` e devolve só as linhas do primeiro conjunto (uso interno:
/// metadados, geradores). Sem limite prático.
pub fn consultar(d: &mut dyn Driver, sql: &str) -> Resultado<Vec<Vec<Celula>>> {
    let mut v = d.executar(sql, 1_000_000)?;
    if v.is_empty() {
        Ok(Vec::new())
    } else {
        Ok(v.remove(0).linhas)
    }
}

/// Abre a conexão descrita em `cfg` (a senha vem em `cfg.senha`).
pub fn conectar(cfg: &Conexao) -> Resultado<Box<dyn Driver>> {
    crate::tls::iniciar_cripto();
    match cfg.dialeto {
        Dialeto::Sqlite => crate::drivers::sqlite::conectar(cfg),
        Dialeto::Postgres => crate::drivers::postgres::conectar(cfg),
        Dialeto::MySql => crate::drivers::mysql::conectar(cfg),
        Dialeto::SqlServer => crate::drivers::sqlserver::conectar(cfg),
        Dialeto::Oracle => crate::drivers::oracle::conectar(cfg),
    }
}

/// Texto de uma célula para a grade: NULL aparece como `(null)` só na interface.
pub fn hex(b: &[u8]) -> String {
    let mut s = String::with_capacity(2 + b.len() * 2);
    s.push_str("0x");
    for x in b.iter().take(4096) {
        s.push_str(&format!("{x:02X}"));
    }
    if b.len() > 4096 {
        s.push('…');
    }
    s
}

/// Erro de driver com prefixo vazio: só a mensagem do banco.
pub fn erro_banco(e: impl std::fmt::Display) -> Erro {
    Erro::Banco(e.to_string())
}
