//! PostgreSQL (e compatíveis: CockroachDB, Greenplum...).
//!
//! Usa o protocolo simples: o servidor devolve tudo em texto, então qualquer
//! tipo aparece na grade sem precisar de decodificação por tipo. Consultas são
//! lidas por cursor (`DECLARE`/`FETCH`), o que permite parar no limite de
//! linhas sem puxar a tabela inteira.

use crate::banco::{
    Cancelar, Celula, Coluna, Driver, Saida, TipoCol, erro_banco, erro_em, posicao_do_char,
};
use crate::config::{Conexao, Tls};
use crate::dialeto::Dialeto;
use crate::divisor::primeira_palavra;
use crate::erro::{Erro, Resultado};
use postgres::config::SslMode;
use postgres::error::{ErrorPosition, SqlState};
use postgres::{Client, Config, NoTls, SimpleQueryMessage};
use postgres_rustls::MakeTlsConnector;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_rustls::TlsConnector;

pub struct Postgres {
    client: Client,
    autocommit: bool,
    em_txn: bool,
    avisos: Arc<Mutex<Vec<String>>>,
    cancelar: Cancelar,
}

/// O PostgreSQL informa a posição (em caracteres) do erro dentro do comando.
fn erro_pg(e: postgres::Error, sql: &str) -> Erro {
    let pos = e
        .as_db_error()
        .and_then(|d| d.position())
        .and_then(|p| match p {
            ErrorPosition::Original(n) => Some(posicao_do_char(sql, *n as usize)),
            _ => None,
        });
    erro_em(e.to_string(), pos)
}

pub fn conectar(cfg: &Conexao) -> Resultado<Box<dyn Driver>> {
    if cfg.servidor.trim().is_empty() {
        return Err(Erro::Invalido("informe o servidor".into()));
    }
    let avisos: Arc<Mutex<Vec<String>>> = Arc::default();
    let avisos_cb = avisos.clone();
    let mut c = Config::new();
    c.host(cfg.servidor.trim())
        .port(cfg.porta.unwrap_or(5432))
        .user(cfg.usuario.trim())
        .connect_timeout(Duration::from_secs(15))
        .application_name("EditBD")
        .notice_callback(move |n| {
            if let Ok(mut v) = avisos_cb.lock() {
                v.push(format!("{}: {}", n.severity(), n.message()));
            }
        });
    if let Some(s) = &cfg.senha {
        c.password(s.expor());
    }
    if !cfg.banco.trim().is_empty() {
        c.dbname(cfg.banco.trim());
    }
    c.ssl_mode(match cfg.tls {
        Tls::Desativado => SslMode::Disable,
        Tls::Preferir => SslMode::Prefer,
        Tls::Exigir | Tls::Verificar => SslMode::Require,
    });

    let (client, config_tls) = if cfg.tls == Tls::Desativado {
        (c.connect(NoTls).map_err(erro_banco)?, None)
    } else {
        let tls_cfg = crate::tls::config_cliente(cfg)?;
        let mk = MakeTlsConnector::new(TlsConnector::from(tls_cfg.clone()));
        (c.connect(mk).map_err(erro_banco)?, Some(tls_cfg))
    };

    let token = client.cancel_token();
    let cancelar: Cancelar = Arc::new(move || {
        let _ = match &config_tls {
            Some(t) => token.cancel_query(MakeTlsConnector::new(TlsConnector::from(t.clone()))),
            None => token.cancel_query(NoTls),
        };
    });

    let mut d = Postgres {
        client,
        autocommit: cfg.autocommit,
        em_txn: false,
        avisos,
        cancelar,
    };
    if cfg.somente_leitura {
        d.client
            .batch_execute("SET default_transaction_read_only = on")
            .map_err(erro_banco)?;
    }
    Ok(Box::new(d))
}

fn tipo_col(nome: &str) -> TipoCol {
    match nome {
        "int2" | "int4" | "int8" | "float4" | "float8" | "numeric" | "money" | "oid" | "serial" => {
            TipoCol::Numero
        }
        "bool" => TipoCol::Logico,
        "bytea" => TipoCol::Binario,
        "date" | "time" | "timetz" | "timestamp" | "timestamptz" | "interval" => TipoCol::DataHora,
        "text" | "varchar" | "bpchar" | "char" | "name" | "json" | "jsonb" | "uuid" | "xml" => {
            TipoCol::Texto
        }
        _ => TipoCol::Outro,
    }
}

fn controla_transacao(p: &str) -> Option<bool> {
    match p {
        "BEGIN" | "START" => Some(true),
        "COMMIT" | "END" | "ROLLBACK" | "ABORT" => Some(false),
        _ => None,
    }
}

impl Postgres {
    fn avisos_pendentes(&self) -> Option<String> {
        let mut v = self.avisos.lock().ok()?;
        if v.is_empty() {
            return None;
        }
        let t = v.join("\n");
        v.clear();
        Some(t)
    }

    /// Tipos das colunas via `prepare` (não executa nada). Vazio se falhar.
    fn tipos(&mut self, sql: &str) -> Vec<(String, TipoCol, String)> {
        match self.client.prepare(sql) {
            Ok(st) => st
                .columns()
                .iter()
                .map(|c| {
                    (
                        c.name().to_string(),
                        tipo_col(c.type_().name()),
                        c.type_().name().to_string(),
                    )
                })
                .collect(),
            Err(_) => Vec::new(),
        }
    }

    /// Lê as mensagens do protocolo simples em um `Saida` por conjunto de resultados.
    fn montar(
        &mut self,
        msgs: Vec<SimpleQueryMessage>,
        limite: usize,
        tipos: &[(String, TipoCol, String)],
        primeira: &str,
        ultimo_so_dados: bool,
    ) -> Vec<Saida> {
        let mut saidas: Vec<Saida> = Vec::new();
        let mut atual: Option<Saida> = None;
        for m in msgs {
            match m {
                SimpleQueryMessage::RowDescription(cols) => {
                    if let Some(s) = atual.take() {
                        saidas.push(s);
                    }
                    let colunas = cols
                        .iter()
                        .enumerate()
                        .map(|(i, c)| {
                            let t = tipos.get(i).filter(|t| t.0 == c.name());
                            Coluna {
                                nome: c.name().to_string(),
                                tipo: t.map(|t| t.1).unwrap_or(TipoCol::Outro),
                                tipo_nome: t.map(|t| t.2.clone()).unwrap_or_default(),
                            }
                        })
                        .collect();
                    atual = Some(Saida {
                        colunas,
                        ..Default::default()
                    });
                }
                SimpleQueryMessage::Row(r) => {
                    let s = atual.get_or_insert_with(Saida::default);
                    if s.colunas.is_empty() {
                        s.colunas = r
                            .columns()
                            .iter()
                            .map(|c| Coluna {
                                nome: c.name().to_string(),
                                tipo: TipoCol::Outro,
                                tipo_nome: String::new(),
                            })
                            .collect();
                    }
                    if s.linhas.len() >= limite {
                        s.mais = true;
                    } else {
                        let l: Vec<Celula> =
                            (0..r.len()).map(|i| r.get(i).map(str::to_string)).collect();
                        s.linhas.push(l);
                    }
                }
                SimpleQueryMessage::CommandComplete(n) => match atual.take() {
                    Some(s) => saidas.push(s),
                    None => {
                        let conta = matches!(
                            primeira,
                            "INSERT"
                                | "UPDATE"
                                | "DELETE"
                                | "MERGE"
                                | "COPY"
                                | "MOVE"
                                | "SELECT"
                                | "FETCH"
                        );
                        saidas.push(Saida {
                            afetadas: conta.then_some(n),
                            mensagem: (!conta).then(|| "Comando executado.".to_string()),
                            ..Default::default()
                        });
                    }
                },
                _ => {}
            }
        }
        if let Some(s) = atual.take() {
            saidas.push(s);
        }
        let _ = ultimo_so_dados;
        saidas
    }

    /// Consulta por cursor, parando no limite. `None` se o comando não aceita cursor.
    fn por_cursor(&mut self, sql: &str, limite: usize) -> Option<Resultado<Vec<Saida>>> {
        let tipos = self.tipos(sql);
        let abre_txn = !self.em_txn;
        let corpo = format!(
            "{}DECLARE editbd_cur NO SCROLL CURSOR FOR\n{}\n;\nFETCH FORWARD {} FROM editbd_cur",
            if abre_txn { "BEGIN;\n" } else { "" },
            sql,
            limite + 1
        );
        let msgs = match self.client.simple_query(&corpo) {
            Ok(m) => m,
            Err(e) => {
                if abre_txn {
                    let _ = self.client.batch_execute("ROLLBACK");
                } else {
                    let _ = self.client.batch_execute("ROLLBACK TO SAVEPOINT editbd_sp");
                }
                // Cancelado pelo usuário: não reexecutar (o comando pode levar minutos).
                if e.code() == Some(&SqlState::QUERY_CANCELED) {
                    return Some(Err(erro_banco(e)));
                }
                // O comando não aceita cursor (ou tem erro de verdade): quem chamou
                // reexecuta pelo caminho comum, que mostra o erro autêntico.
                return None;
            }
        };
        let r = if abre_txn {
            self.client.batch_execute("CLOSE editbd_cur;\nCOMMIT")
        } else {
            self.client.batch_execute("CLOSE editbd_cur")
        };
        if let Err(e) = r {
            return Some(Err(erro_banco(e)));
        }
        let mut saidas = self.montar(msgs, limite, &tipos, "SELECT", true);
        // Só interessa o conjunto do FETCH (os de BEGIN/DECLARE não têm linhas).
        saidas.retain(|s| s.tem_colunas());
        if saidas.is_empty() {
            saidas.push(Saida::default());
        }
        Some(Ok(saidas))
    }
}

impl Driver for Postgres {
    fn dialeto(&self) -> Dialeto {
        Dialeto::Postgres
    }

    fn executar(&mut self, sql: &str, limite: usize) -> Resultado<Vec<Saida>> {
        let primeira = primeira_palavra(sql, Dialeto::Postgres);
        let ctl = controla_transacao(&primeira);
        if !self.autocommit && !self.em_txn && ctl.is_none() {
            self.client.batch_execute("BEGIN").map_err(erro_banco)?;
            self.em_txn = true;
        }

        let cursoravel = matches!(primeira.as_str(), "SELECT" | "WITH" | "VALUES" | "TABLE")
            && crate::divisor::devolve_linhas(sql, Dialeto::Postgres);
        if cursoravel {
            // Dentro de transação do usuário, um savepoint protege contra o
            // erro do DECLARE abortar a transação inteira.
            if self.em_txn {
                let _ = self.client.batch_execute("SAVEPOINT editbd_sp");
            }
            if let Some(r) = self.por_cursor(sql, limite) {
                if self.em_txn {
                    let _ = self.client.batch_execute("RELEASE SAVEPOINT editbd_sp");
                }
                let mut v = r?;
                if let (Some(msg), Some(s)) = (self.avisos_pendentes(), v.last_mut()) {
                    s.mensagem = Some(msg);
                }
                return Ok(v);
            }
            if self.em_txn {
                let _ = self.client.batch_execute("RELEASE SAVEPOINT editbd_sp");
            }
        }

        let tipos = if primeira == "SELECT" || primeira == "WITH" || primeira == "SHOW" {
            self.tipos(sql)
        } else {
            Vec::new()
        };
        let resultado = self.client.simple_query(sql);
        if let Some(novo) = ctl {
            self.em_txn = novo;
        }
        let msgs = match resultado {
            Ok(m) => m,
            Err(e) => {
                // Erro dentro de transação deixa a transação abortada; o usuário decide.
                return Err(erro_pg(e, sql));
            }
        };
        let mut v = self.montar(msgs, limite, &tipos, &primeira, false);
        if v.is_empty() {
            v.push(Saida::so_mensagem("Comando executado."));
        }
        if let (Some(msg), Some(s)) = (self.avisos_pendentes(), v.last_mut()) {
            s.mensagem = Some(match s.mensagem.take() {
                Some(m) => format!("{m}\n{msg}"),
                None => msg,
            });
        }
        Ok(v)
    }

    fn cancelador(&self) -> Cancelar {
        self.cancelar.clone()
    }

    fn definir_autocommit(&mut self, ligado: bool) -> Resultado<()> {
        if ligado && self.em_txn {
            self.client.batch_execute("COMMIT").map_err(erro_banco)?;
            self.em_txn = false;
        }
        self.autocommit = ligado;
        Ok(())
    }

    fn commit(&mut self) -> Resultado<()> {
        if self.em_txn {
            self.client.batch_execute("COMMIT").map_err(erro_banco)?;
            self.em_txn = false;
        }
        Ok(())
    }

    fn rollback(&mut self) -> Resultado<()> {
        if self.em_txn {
            self.client.batch_execute("ROLLBACK").map_err(erro_banco)?;
            self.em_txn = false;
        }
        Ok(())
    }

    fn versao_servidor(&mut self) -> String {
        let r = self.client.simple_query("SELECT version()");
        if let Ok(msgs) = r {
            for m in msgs {
                if let SimpleQueryMessage::Row(r) = m
                    && let Some(v) = r.get(0)
                {
                    // "PostgreSQL 16.2 (Debian ...) on x86_64..." -> "PostgreSQL 16.2"
                    return v
                        .split(" on ")
                        .next()
                        .unwrap_or(v)
                        .split(" (")
                        .next()
                        .unwrap_or(v)
                        .to_string();
                }
            }
        }
        "PostgreSQL".into()
    }
}
