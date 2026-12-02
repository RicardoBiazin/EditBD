//! MySQL e MariaDB.
//!
//! O limite de linhas é aplicado na leitura. Se a consulta tem mais linhas, o
//! comando é interrompido com `KILL QUERY` (numa conexão auxiliar) para não
//! puxar o resto da tabela pela rede.

use crate::banco::{
    Cancelar, Celula, Coluna, Driver, Saida, TipoCol, erro_banco, erro_em, hex, numero_apos,
};
use crate::config::{Conexao, Tls};
use crate::dialeto::Dialeto;
use crate::divisor::primeira_palavra;
use crate::erro::{Erro, Posicao, Resultado};
use mysql::consts::{ColumnFlags, ColumnType};
use mysql::prelude::Queryable;
use mysql::{Conn, Opts, OptsBuilder, SslOpts, Value};
use std::sync::Arc;
use std::time::Duration;

pub struct MySql {
    conn: Conn,
    cancelar: Cancelar,
    autocommit: bool,
}

fn opcoes(cfg: &Conexao, tls: Tls) -> OptsBuilder {
    let mut b = OptsBuilder::new()
        .ip_or_hostname(Some(cfg.servidor.trim().to_string()))
        .tcp_port(cfg.porta.unwrap_or(3306))
        .user(Some(cfg.usuario.trim().to_string()))
        .tcp_connect_timeout(Some(Duration::from_secs(15)))
        .init(vec!["SET NAMES utf8mb4"]);
    if let Some(s) = &cfg.senha {
        b = b.pass(Some(s.expor().to_string()));
    }
    if !cfg.banco.trim().is_empty() {
        b = b.db_name(Some(cfg.banco.trim().to_string()));
    }
    let ssl = match tls {
        Tls::Desativado => None,
        Tls::Preferir | Tls::Exigir => Some(
            SslOpts::default()
                .with_danger_accept_invalid_certs(true)
                .with_danger_skip_domain_validation(true),
        ),
        Tls::Verificar => {
            let mut s = SslOpts::default();
            let ca = cfg.ca_arquivo.trim();
            if !ca.is_empty() {
                s = s.with_root_cert_path(Some(std::path::PathBuf::from(ca)));
            }
            Some(s)
        }
    };
    b.ssl_opts(ssl)
}

/// O MySQL diz a linha no texto do erro ("... near 'x' at line 3").
fn erro_mysql(e: mysql::Error) -> Erro {
    let m = e.to_string();
    let pos = numero_apos(&m, " at line ").map(|linha| Posicao {
        linha,
        coluna: None,
    });
    erro_em(m, pos)
}

pub fn conectar(cfg: &Conexao) -> Resultado<Box<dyn Driver>> {
    if cfg.servidor.trim().is_empty() {
        return Err(Erro::Invalido("informe o servidor".into()));
    }
    let (conn, opts) = {
        let o: Opts = opcoes(cfg, cfg.tls).into();
        match Conn::new(o.clone()) {
            Ok(c) => (c, o),
            Err(e) if cfg.tls == Tls::Preferir => {
                // "Preferir": se o servidor não fala TLS, tenta sem.
                let o2: Opts = opcoes(cfg, Tls::Desativado).into();
                match Conn::new(o2.clone()) {
                    Ok(c) => (c, o2),
                    Err(_) => return Err(erro_banco(e)),
                }
            }
            Err(e) => return Err(erro_banco(e)),
        }
    };
    let id = conn.connection_id();
    let cancelar: Cancelar = Arc::new(move || {
        if let Ok(mut c2) = Conn::new(opts.clone()) {
            let _ = c2.query_drop(format!("KILL QUERY {id}"));
        }
    });
    let mut d = MySql {
        conn,
        cancelar,
        autocommit: true,
    };
    if !cfg.autocommit {
        d.definir_autocommit(false)?;
    }
    if cfg.somente_leitura {
        d.conn
            .query_drop("SET SESSION TRANSACTION READ ONLY")
            .map_err(erro_banco)?;
    }
    Ok(Box::new(d))
}

fn tipo_col(t: ColumnType, flags: ColumnFlags, charset: u16) -> TipoCol {
    use ColumnType::*;
    match t {
        MYSQL_TYPE_DECIMAL
        | MYSQL_TYPE_NEWDECIMAL
        | MYSQL_TYPE_TINY
        | MYSQL_TYPE_SHORT
        | MYSQL_TYPE_LONG
        | MYSQL_TYPE_INT24
        | MYSQL_TYPE_LONGLONG
        | MYSQL_TYPE_FLOAT
        | MYSQL_TYPE_DOUBLE
        | MYSQL_TYPE_YEAR => TipoCol::Numero,
        MYSQL_TYPE_DATE
        | MYSQL_TYPE_NEWDATE
        | MYSQL_TYPE_DATETIME
        | MYSQL_TYPE_DATETIME2
        | MYSQL_TYPE_TIMESTAMP
        | MYSQL_TYPE_TIMESTAMP2
        | MYSQL_TYPE_TIME
        | MYSQL_TYPE_TIME2 => TipoCol::DataHora,
        MYSQL_TYPE_BIT => TipoCol::Binario,
        MYSQL_TYPE_TINY_BLOB
        | MYSQL_TYPE_MEDIUM_BLOB
        | MYSQL_TYPE_LONG_BLOB
        | MYSQL_TYPE_BLOB
        | MYSQL_TYPE_VARCHAR
        | MYSQL_TYPE_VAR_STRING
        | MYSQL_TYPE_STRING => {
            if charset == 63 || flags.contains(ColumnFlags::BINARY_FLAG) && charset == 63 {
                TipoCol::Binario
            } else {
                TipoCol::Texto
            }
        }
        _ => TipoCol::Texto,
    }
}

fn celula(v: Value, binario: bool) -> Celula {
    match v {
        Value::NULL => None,
        Value::Bytes(b) => {
            if binario {
                Some(hex(&b))
            } else {
                Some(String::from_utf8_lossy(&b).into_owned())
            }
        }
        Value::Int(i) => Some(i.to_string()),
        Value::UInt(u) => Some(u.to_string()),
        Value::Float(f) => Some(f.to_string()),
        Value::Double(d) => Some(d.to_string()),
        Value::Date(y, mo, d, h, mi, s, us) => {
            if h == 0 && mi == 0 && s == 0 && us == 0 {
                Some(format!("{y:04}-{mo:02}-{d:02}"))
            } else if us == 0 {
                Some(format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}"))
            } else {
                Some(format!(
                    "{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}.{us:06}"
                ))
            }
        }
        Value::Time(neg, dias, h, mi, s, us) => {
            let horas = dias * 24 + u32::from(h);
            let sinal = if neg { "-" } else { "" };
            if us == 0 {
                Some(format!("{sinal}{horas:02}:{mi:02}:{s:02}"))
            } else {
                Some(format!("{sinal}{horas:02}:{mi:02}:{s:02}.{us:06}"))
            }
        }
    }
}

impl Driver for MySql {
    fn dialeto(&self) -> Dialeto {
        Dialeto::MySql
    }

    fn executar(&mut self, sql: &str, limite: usize) -> Resultado<Vec<Saida>> {
        let primeira = primeira_palavra(sql, Dialeto::MySql);
        let cancelar = self.cancelar.clone();
        let mut qr = self.conn.query_iter(sql).map_err(erro_mysql)?;
        let mut saidas: Vec<Saida> = Vec::new();
        let mut abortado = false;
        while let Some(rs) = qr.iter() {
            let cols: Vec<_> = rs.columns().as_ref().to_vec();
            if cols.is_empty() {
                let conta = matches!(
                    primeira.as_str(),
                    "INSERT" | "UPDATE" | "DELETE" | "REPLACE"
                );
                let n = rs.affected_rows();
                saidas.push(Saida {
                    afetadas: conta.then_some(n),
                    mensagem: (!conta).then(|| "Comando executado.".to_string()),
                    ..Default::default()
                });
                continue;
            }
            let binarias: Vec<bool> = cols
                .iter()
                .map(|c| {
                    tipo_col(c.column_type(), c.flags(), c.character_set()) == TipoCol::Binario
                })
                .collect();
            let colunas: Vec<Coluna> = cols
                .iter()
                .map(|c| Coluna {
                    nome: c.name_str().into_owned(),
                    tipo: tipo_col(c.column_type(), c.flags(), c.character_set()),
                    tipo_nome: format!("{:?}", c.column_type())
                        .trim_start_matches("MYSQL_TYPE_")
                        .to_ascii_lowercase(),
                })
                .collect();
            let mut s = Saida {
                colunas,
                ..Default::default()
            };
            for r in rs {
                match r {
                    Ok(row) => {
                        if s.linhas.len() >= limite {
                            if !s.mais {
                                s.mais = true;
                                if !abortado {
                                    abortado = true;
                                    cancelar();
                                }
                            }
                            continue;
                        }
                        let vals = row.unwrap();
                        let l = vals
                            .into_iter()
                            .enumerate()
                            .map(|(i, v)| celula(v, binarias.get(i).copied().unwrap_or(false)))
                            .collect();
                        s.linhas.push(l);
                    }
                    // Depois do KILL QUERY o servidor responde com erro: é esperado.
                    Err(_) if abortado => break,
                    Err(e) => return Err(erro_mysql(e)),
                }
            }
            saidas.push(s);
        }
        Ok(saidas)
    }

    fn cancelador(&self) -> Cancelar {
        self.cancelar.clone()
    }

    fn definir_autocommit(&mut self, ligado: bool) -> Resultado<()> {
        self.conn
            .query_drop(format!("SET autocommit={}", if ligado { 1 } else { 0 }))
            .map_err(erro_banco)?;
        self.autocommit = ligado;
        Ok(())
    }

    fn commit(&mut self) -> Resultado<()> {
        self.conn.query_drop("COMMIT").map_err(erro_banco)
    }

    fn rollback(&mut self) -> Resultado<()> {
        self.conn.query_drop("ROLLBACK").map_err(erro_banco)
    }

    fn versao_servidor(&mut self) -> String {
        let v: Option<String> = self.conn.query_first("SELECT VERSION()").ok().flatten();
        match v {
            Some(v) if v.to_ascii_lowercase().contains("mariadb") => {
                format!("MariaDB {}", v.split('-').next().unwrap_or(&v))
            }
            Some(v) => format!("MySQL {}", v.split('-').next().unwrap_or(&v)),
            None => "MySQL".into(),
        }
    }
}
