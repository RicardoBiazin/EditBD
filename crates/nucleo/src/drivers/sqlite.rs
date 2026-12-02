//! SQLite (arquivo local), com o SQLite embutido no executável.

use crate::banco::{
    Cancelar, Celula, Coluna, Driver, Saida, TipoCol, erro_banco, erro_em, hex, posicao_do_byte,
};
use crate::config::Conexao;
use crate::dialeto::Dialeto;
use crate::divisor::primeira_palavra;
use crate::erro::{Erro, Resultado};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use std::sync::Arc;
use std::time::Duration;

/// Erro do SQLite com a posição do token inválido, sem repetir o SQL na mensagem.
fn erro_sqlite(e: rusqlite::Error, sql: &str) -> Erro {
    match e {
        rusqlite::Error::SqlInputError { msg, offset, .. } => {
            let pos = usize::try_from(offset)
                .ok()
                .map(|b| posicao_do_byte(sql, b));
            erro_em(msg, pos)
        }
        outro => erro_banco(outro),
    }
}

pub struct Sqlite {
    conn: Connection,
    autocommit: bool,
}

pub fn conectar(cfg: &Conexao) -> Resultado<Box<dyn Driver>> {
    let caminho = cfg.servidor.trim();
    if caminho.is_empty() {
        return Err(Erro::Invalido("informe o arquivo do banco SQLite".into()));
    }
    let mut flags = OpenFlags::SQLITE_OPEN_URI;
    if cfg.somente_leitura {
        flags |= OpenFlags::SQLITE_OPEN_READ_ONLY;
    } else {
        flags |= OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE;
    }
    let conn = Connection::open_with_flags(caminho, flags).map_err(erro_banco)?;
    conn.busy_timeout(Duration::from_secs(5))
        .map_err(erro_banco)?;
    conn.execute_batch("PRAGMA foreign_keys = ON")
        .map_err(erro_banco)?;
    Ok(Box::new(Sqlite {
        conn,
        autocommit: cfg.autocommit,
    }))
}

fn tipo_declarado(decl: Option<&str>) -> TipoCol {
    let Some(d) = decl else {
        return TipoCol::Outro;
    };
    let d = d.to_ascii_uppercase();
    if d.contains("BOOL") {
        TipoCol::Logico
    } else if d.contains("INT")
        || d.contains("REAL")
        || d.contains("FLOA")
        || d.contains("DOUB")
        || d.contains("NUM")
        || d.contains("DEC")
    {
        TipoCol::Numero
    } else if d.contains("CHAR") || d.contains("CLOB") || d.contains("TEXT") {
        TipoCol::Texto
    } else if d.contains("DATE") || d.contains("TIME") {
        TipoCol::DataHora
    } else if d.contains("BLOB") {
        TipoCol::Binario
    } else {
        TipoCol::Outro
    }
}

fn celula(v: ValueRef<'_>) -> Celula {
    match v {
        ValueRef::Null => None,
        ValueRef::Integer(i) => Some(i.to_string()),
        ValueRef::Real(f) => Some(f.to_string()),
        ValueRef::Text(t) => Some(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(b) => Some(hex(b)),
    }
}

impl Driver for Sqlite {
    fn dialeto(&self) -> Dialeto {
        Dialeto::Sqlite
    }

    fn executar(&mut self, sql: &str, limite: usize) -> Resultado<Vec<Saida>> {
        if !self.autocommit && self.conn.is_autocommit() {
            self.conn.execute_batch("BEGIN").map_err(erro_banco)?;
        }
        let mut stmt = self.conn.prepare(sql).map_err(|e| erro_sqlite(e, sql))?;
        let ncol = stmt.column_count();
        if ncol == 0 {
            let n = stmt.execute([]).map_err(erro_banco)?;
            let p = primeira_palavra(sql, Dialeto::Sqlite);
            let conta = matches!(p.as_str(), "INSERT" | "UPDATE" | "DELETE" | "REPLACE");
            return Ok(vec![Saida {
                afetadas: conta.then_some(n as u64),
                mensagem: (!conta).then(|| "Comando executado.".to_string()),
                ..Default::default()
            }]);
        }
        let mut colunas: Vec<Coluna> = stmt
            .columns()
            .map(|c| Coluna {
                nome: c.name().to_string(),
                tipo: tipo_declarado(c.decl_type()),
                tipo_nome: c.decl_type().unwrap_or("").to_string(),
            })
            .collect();
        let mut linhas: Vec<Vec<Celula>> = Vec::new();
        let mut mais = false;
        let mut rows = stmt.query([]).map_err(erro_banco)?;
        while let Some(row) = rows.next().map_err(erro_banco)? {
            if linhas.len() >= limite {
                mais = true;
                break;
            }
            let mut l = Vec::with_capacity(ncol);
            for (i, col) in colunas.iter_mut().enumerate() {
                let v = row.get_ref(i).map_err(erro_banco)?;
                if col.tipo == TipoCol::Outro {
                    col.tipo = match v {
                        ValueRef::Integer(_) | ValueRef::Real(_) => TipoCol::Numero,
                        ValueRef::Text(_) => TipoCol::Texto,
                        ValueRef::Blob(_) => TipoCol::Binario,
                        ValueRef::Null => TipoCol::Outro,
                    };
                }
                l.push(celula(v));
            }
            linhas.push(l);
        }
        Ok(vec![Saida {
            colunas,
            linhas,
            mais,
            ..Default::default()
        }])
    }

    fn cancelador(&self) -> Cancelar {
        let h = Arc::new(self.conn.get_interrupt_handle());
        Arc::new(move || h.interrupt())
    }

    fn definir_autocommit(&mut self, ligado: bool) -> Resultado<()> {
        if ligado && !self.conn.is_autocommit() {
            self.conn.execute_batch("COMMIT").map_err(erro_banco)?;
        }
        self.autocommit = ligado;
        Ok(())
    }

    fn commit(&mut self) -> Resultado<()> {
        if !self.conn.is_autocommit() {
            self.conn.execute_batch("COMMIT").map_err(erro_banco)?;
        }
        Ok(())
    }

    fn rollback(&mut self) -> Resultado<()> {
        if !self.conn.is_autocommit() {
            self.conn.execute_batch("ROLLBACK").map_err(erro_banco)?;
        }
        Ok(())
    }

    fn versao_servidor(&mut self) -> String {
        format!("SQLite {}", rusqlite::version())
    }
}
