//! SQL Server (e Azure SQL), com login do Windows ou usuário e senha.
//!
//! O `tiberius` é assíncrono; cada conexão tem um runtime `current_thread`
//! próprio e as chamadas bloqueiam a thread trabalhadora. Cancelar um comando
//! derruba a conexão (o protocolo do `tiberius` não tem atenção) e ela é
//! reaberta sozinha no próximo comando.

use crate::banco::{Cancelar, Celula, Coluna, Driver, Saida, TipoCol, erro_banco, erro_em, hex};
use crate::config::{Conexao, Tls};
use crate::dialeto::Dialeto;
use crate::divisor::primeira_palavra;
use crate::erro::{Erro, Posicao, Resultado};
use chrono::{NaiveDate, NaiveDateTime, NaiveTime};
use futures_util::TryStreamExt;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tiberius::{
    AuthMethod, Client, ColumnData, ColumnType, Config, EncryptionLevel, FromSql, QueryItem,
    SqlBrowser,
};
use tokio::net::TcpStream;
use tokio::runtime::Runtime;
use tokio::sync::Notify;
use tokio_util::compat::{Compat, TokioAsyncWriteCompatExt};

type Cli = Client<Compat<TcpStream>>;

pub struct SqlServer {
    rt: Runtime,
    cfg: Conexao,
    client: Option<Cli>,
    cancel: Arc<Mutex<Option<Arc<Notify>>>>,
    autocommit: bool,
    em_txn_manual: bool,
}

fn config(cfg: &Conexao) -> Resultado<Config> {
    let mut c = Config::new();
    let servidor = cfg.servidor.trim();
    if servidor.is_empty() {
        return Err(Erro::Invalido("informe o servidor".into()));
    }
    // "host\INSTANCIA" usa o SQL Browser para achar a porta.
    match servidor.split_once('\\') {
        Some((host, inst)) if !inst.is_empty() => {
            c.host(host);
            c.instance_name(inst);
        }
        _ => {
            c.host(servidor);
            c.port(cfg.porta.unwrap_or(1433));
        }
    }
    if !cfg.banco.trim().is_empty() {
        c.database(cfg.banco.trim());
    }
    c.application_name("EditBD");
    c.handshake_timeout(Some(Duration::from_secs(15)));
    if cfg.auth_windows {
        #[cfg(windows)]
        c.authentication(AuthMethod::Integrated);
        #[cfg(not(windows))]
        return Err(Erro::Invalido(
            "A autenticação integrada do Windows só existe no Windows.".into(),
        ));
    } else {
        let senha = cfg
            .senha
            .as_ref()
            .map(|s| s.expor().to_string())
            .unwrap_or_default();
        c.authentication(AuthMethod::sql_server(cfg.usuario.trim(), senha));
    }
    match cfg.tls {
        Tls::Desativado => c.encryption(EncryptionLevel::Off),
        Tls::Preferir => {
            c.encryption(EncryptionLevel::On);
            c.trust_cert();
        }
        Tls::Exigir => {
            c.encryption(EncryptionLevel::Required);
            c.trust_cert();
        }
        Tls::Verificar => {
            c.encryption(EncryptionLevel::Required);
            let ca = cfg.ca_arquivo.trim();
            if !ca.is_empty() {
                c.trust_cert_ca(ca);
            }
        }
    }
    if cfg.somente_leitura {
        c.readonly(true);
    }
    Ok(c)
}

async fn abrir(cfg: &Conexao) -> Resultado<Cli> {
    let c = config(cfg)?;
    let tcp = TcpStream::connect_named(&c).await.map_err(erro_banco)?;
    tcp.set_nodelay(true).ok();
    Client::connect(c, tcp.compat_write())
        .await
        .map_err(erro_banco)
}

/// O SQL Server devolve a linha do erro dentro do lote.
fn erro_mssql(e: tiberius::error::Error) -> Erro {
    let pos = match &e {
        tiberius::error::Error::Server(t) if t.line() > 0 => Some(Posicao {
            linha: t.line() as usize,
            coluna: None,
        }),
        _ => None,
    };
    erro_em(e.to_string(), pos)
}

pub fn conectar(cfg: &Conexao) -> Resultado<Box<dyn Driver>> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| Erro::Indisponivel(format!("não consegui iniciar o runtime: {e}")))?;
    let client = rt.block_on(abrir(cfg))?;
    let mut d = SqlServer {
        rt,
        cfg: cfg.clone(),
        client: Some(client),
        cancel: Arc::default(),
        autocommit: true,
        em_txn_manual: false,
    };
    if !cfg.autocommit {
        d.definir_autocommit(false)?;
    }
    Ok(Box::new(d))
}

fn tipo_col(t: ColumnType) -> TipoCol {
    use ColumnType::*;
    match t {
        Int1 | Int2 | Int4 | Int8 | Intn | Float4 | Float8 | Floatn | Money | Money4 | Decimaln
        | Numericn => TipoCol::Numero,
        Bit | Bitn => TipoCol::Logico,
        Datetime | Datetime4 | Datetimen | Daten | Timen | Datetime2 | DatetimeOffsetn => {
            TipoCol::DataHora
        }
        BigVarBin | BigBinary | Image | Udt => TipoCol::Binario,
        BigVarChar | BigChar | NVarchar | NChar | Text | NText | Xml | Guid => TipoCol::Texto,
        _ => TipoCol::Outro,
    }
}

fn celula(d: &ColumnData<'static>) -> Celula {
    match d {
        ColumnData::U8(v) => v.map(|x| x.to_string()),
        ColumnData::I16(v) => v.map(|x| x.to_string()),
        ColumnData::I32(v) => v.map(|x| x.to_string()),
        ColumnData::I64(v) => v.map(|x| x.to_string()),
        ColumnData::F32(v) => v.map(|x| x.to_string()),
        ColumnData::F64(v) => v.map(|x| x.to_string()),
        ColumnData::Bit(v) => v.map(|x| if x { "1".to_string() } else { "0".to_string() }),
        ColumnData::String(v) => v.as_ref().map(|s| s.to_string()),
        ColumnData::Guid(v) => v.as_ref().map(|g| g.to_string().to_uppercase()),
        ColumnData::Binary(v) => v.as_ref().map(|b| hex(b)),
        ColumnData::Numeric(v) => v.as_ref().map(|n| n.to_string()),
        ColumnData::Xml(v) => v.as_ref().map(|x| x.to_string()),
        ColumnData::DateTime(_) | ColumnData::SmallDateTime(_) | ColumnData::DateTime2(_) => {
            NaiveDateTime::from_sql(d)
                .ok()
                .flatten()
                .map(|t| t.format("%Y-%m-%d %H:%M:%S%.f").to_string())
        }
        ColumnData::Date(_) => NaiveDate::from_sql(d).ok().flatten().map(|t| t.to_string()),
        ColumnData::Time(_) => NaiveTime::from_sql(d)
            .ok()
            .flatten()
            .map(|t| t.format("%H:%M:%S%.f").to_string()),
        ColumnData::DateTimeOffset(_) => chrono::DateTime::<chrono::FixedOffset>::from_sql(d)
            .ok()
            .flatten()
            .map(|t| t.format("%Y-%m-%d %H:%M:%S%.f %:z").to_string()),
    }
}

/// Lê todos os conjuntos de resultados de um lote. Devolve também `true` se
/// parou no limite com linhas sobrando e `abortar_no_limite` estava ligado
/// (a conexão fica com dados pendentes e precisa ser descartada).
async fn ler(
    cli: &mut Cli,
    sql: &str,
    limite: usize,
    abortar_no_limite: bool,
) -> Resultado<(Vec<Saida>, bool)> {
    let mut stream = cli.simple_query(sql).await.map_err(erro_mssql)?;
    let mut saidas: Vec<Saida> = Vec::new();
    let mut atual: Option<Saida> = None;
    let mut pendente = false;
    while let Some(item) = stream.try_next().await.map_err(erro_mssql)? {
        match item {
            QueryItem::Metadata(m) => {
                if let Some(s) = atual.take() {
                    saidas.push(s);
                }
                let colunas = m
                    .columns()
                    .iter()
                    .map(|c| Coluna {
                        nome: c.name().to_string(),
                        tipo: tipo_col(c.column_type()),
                        tipo_nome: format!("{:?}", c.column_type()).to_ascii_lowercase(),
                    })
                    .collect();
                atual = Some(Saida {
                    colunas,
                    ..Default::default()
                });
            }
            QueryItem::Row(r) => {
                let s = atual.get_or_insert_with(Saida::default);
                if s.linhas.len() >= limite {
                    s.mais = true;
                    if abortar_no_limite {
                        pendente = true;
                        break;
                    }
                    continue;
                }
                s.linhas.push(r.into_iter().map(|c| celula(&c)).collect());
            }
        }
    }
    if let Some(s) = atual.take() {
        saidas.push(s);
    }
    Ok((saidas, pendente))
}

impl SqlServer {
    fn garantir_cliente(&mut self) -> Resultado<()> {
        if self.client.is_none() {
            let c = self.rt.block_on(abrir(&self.cfg))?;
            self.client = Some(c);
            self.em_txn_manual = false;
            if !self.autocommit {
                self.lote("SET IMPLICIT_TRANSACTIONS ON")?;
            }
        }
        Ok(())
    }

    /// Executa um lote sem interesse no resultado.
    fn lote(&mut self, sql: &str) -> Resultado<()> {
        self.garantir_cliente()?;
        let cli = self.client.as_mut().expect("cliente garantido");
        self.rt
            .block_on(async { cli.simple_query(sql).await?.into_results().await })
            .map(|_| ())
            .map_err(erro_banco)
    }
}

impl Driver for SqlServer {
    fn dialeto(&self) -> Dialeto {
        Dialeto::SqlServer
    }

    fn executar(&mut self, sql: &str, limite: usize) -> Resultado<Vec<Saida>> {
        // O SQL Server não tem sessão "somente leitura": a conferência é nossa.
        // Para blindar de verdade, use um login com permissão só de leitura.
        if self.cfg.somente_leitura && crate::divisor::eh_escrita(sql, Dialeto::SqlServer) {
            return Err(Erro::Banco(
                "Conexão somente leitura: este comando altera dados ou estrutura.".into(),
            ));
        }
        self.garantir_cliente()?;
        let primeira = primeira_palavra(sql, Dialeto::SqlServer);
        let notify = Arc::new(Notify::new());
        if let Ok(mut g) = self.cancel.lock() {
            *g = Some(notify.clone());
        }
        // Parar no limite derrubando a conexão só é seguro sem transação aberta.
        let pode_abortar = self.autocommit && !self.em_txn_manual;
        let cli = self.client.as_mut().expect("cliente garantido");
        let r = self.rt.block_on(async {
            tokio::select! {
                r = ler(cli, sql, limite, pode_abortar) => Some(r),
                _ = notify.notified() => None,
            }
        });
        if let Ok(mut g) = self.cancel.lock() {
            *g = None;
        }
        let (mut saidas, pendente) = match r {
            None => {
                self.client = None;
                return Err(Erro::Banco("Comando cancelado.".into()));
            }
            Some(Ok(x)) => x,
            Some(Err(e)) => return Err(e),
        };
        if pendente {
            self.client = None;
        }

        // Controle manual de transação.
        match primeira.as_str() {
            "COMMIT" | "ROLLBACK" => self.em_txn_manual = false,
            "BEGIN" => {
                let up = sql.to_ascii_uppercase();
                if up.contains("TRAN") {
                    self.em_txn_manual = true;
                }
            }
            _ => {}
        }

        // Linhas afetadas: o lote já rodou; `@@ROWCOUNT` ainda guarda o número.
        let dml = matches!(primeira.as_str(), "INSERT" | "UPDATE" | "DELETE" | "MERGE");
        if saidas.is_empty() {
            let mut s = Saida::default();
            if let (true, Some(cli)) = (dml, self.client.as_mut()) {
                let n = self
                    .rt
                    .block_on(async {
                        let mut v = cli
                            .simple_query("SELECT CAST(@@ROWCOUNT AS bigint)")
                            .await?
                            .into_first_result()
                            .await?;
                        Ok::<_, tiberius::error::Error>(
                            v.pop().and_then(|r| r.get::<i64, _>(0)).unwrap_or(0),
                        )
                    })
                    .unwrap_or(0);
                s.afetadas = Some(n.max(0) as u64);
            } else {
                s.mensagem = Some("Comando executado.".into());
            }
            saidas.push(s);
        }
        Ok(saidas)
    }

    fn cancelador(&self) -> Cancelar {
        let c = self.cancel.clone();
        Arc::new(move || {
            if let Ok(g) = c.lock()
                && let Some(n) = g.as_ref()
            {
                n.notify_one();
            }
        })
    }

    fn definir_autocommit(&mut self, ligado: bool) -> Resultado<()> {
        if ligado {
            self.lote("IF @@TRANCOUNT > 0 COMMIT; SET IMPLICIT_TRANSACTIONS OFF")?;
        } else {
            self.lote("SET IMPLICIT_TRANSACTIONS ON")?;
        }
        self.autocommit = ligado;
        Ok(())
    }

    fn commit(&mut self) -> Resultado<()> {
        self.em_txn_manual = false;
        self.lote("IF @@TRANCOUNT > 0 COMMIT")
    }

    fn rollback(&mut self) -> Resultado<()> {
        self.em_txn_manual = false;
        self.lote("IF @@TRANCOUNT > 0 ROLLBACK")
    }

    fn versao_servidor(&mut self) -> String {
        let r = (|| -> Resultado<String> {
            self.garantir_cliente()?;
            let cli = self.client.as_mut().expect("cliente garantido");
            self.rt
                .block_on(async {
                    let mut v = cli
                        .simple_query(
                            "SELECT CAST(SERVERPROPERTY('ProductVersion') AS varchar(64))",
                        )
                        .await?
                        .into_first_result()
                        .await?;
                    Ok::<_, tiberius::error::Error>(
                        v.pop()
                            .and_then(|r| r.get::<&str, _>(0).map(str::to_string))
                            .unwrap_or_default(),
                    )
                })
                .map_err(erro_banco)
        })();
        match r {
            Ok(v) if !v.is_empty() => format!("SQL Server {v}"),
            _ => "SQL Server".into(),
        }
    }
}
