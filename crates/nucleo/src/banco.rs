//! Tipos comuns a todos os bancos e a interface `Driver`.

use crate::config::Conexao;
use crate::dialeto::Dialeto;
use crate::erro::{Erro, Posicao, Resultado};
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

/// Posição (linha e coluna, de 1) do byte `byte` dentro de `sql`.
pub fn posicao_do_byte(sql: &str, byte: usize) -> Posicao {
    let mut b = byte.min(sql.len());
    while !sql.is_char_boundary(b) {
        b -= 1;
    }
    let antes = &sql[..b];
    let linha = antes.matches('\n').count() + 1;
    let ini = antes.rfind('\n').map(|i| i + 1).unwrap_or(0);
    Posicao {
        linha,
        coluna: Some(antes[ini..].chars().count() + 1),
    }
}

/// Posição do caractere de número `n` (a partir de 1) dentro de `sql`.
pub fn posicao_do_char(sql: &str, n: usize) -> Posicao {
    let byte = sql
        .char_indices()
        .nth(n.saturating_sub(1))
        .map(|(i, _)| i)
        .unwrap_or(sql.len());
    posicao_do_byte(sql, byte)
}

/// Erro do banco com posição quando ela existe.
pub fn erro_em(msg: String, pos: Option<Posicao>) -> Erro {
    match pos {
        Some(p) => Erro::BancoEm(msg, p),
        None => Erro::Banco(msg),
    }
}

/// Número depois de `marca` em `msg` (ex.: "at line 3"), a partir da última ocorrência.
pub fn numero_apos(msg: &str, marca: &str) -> Option<usize> {
    let i = msg.rfind(marca)? + marca.len();
    let dig: String = msg[i..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    dig.parse().ok().filter(|&n| n > 0)
}

#[cfg(test)]
mod testes_posicao {
    use super::*;

    #[test]
    fn posicao_por_byte_e_por_char() {
        let sql = "SELECT a,
  b
FROM çx";
        assert_eq!(
            posicao_do_byte(sql, 0),
            Posicao {
                linha: 1,
                coluna: Some(1)
            }
        );
        // "b" está na linha 2, coluna 3.
        let b = sql.find('b').unwrap();
        assert_eq!(
            posicao_do_byte(sql, b),
            Posicao {
                linha: 2,
                coluna: Some(3)
            }
        );
        // "x" depois de "ç" (2 bytes) conta como 1 coluna.
        let x = sql.find('x').unwrap();
        assert_eq!(posicao_do_byte(sql, x).coluna, Some(7));
        assert_eq!(posicao_do_char(sql, 11), posicao_do_byte(sql, 10));
        // Além do fim: fica no fim, sem pânico.
        assert_eq!(posicao_do_byte(sql, 9999).linha, 3);
    }

    #[test]
    fn numero_depois_da_marca() {
        assert_eq!(numero_apos("erro near 'x' at line 3", "at line "), Some(3));
        assert_eq!(numero_apos("sem marca", "at line "), None);
        assert_eq!(numero_apos("at line 0", "at line "), None);
    }
}
