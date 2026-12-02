//! Oracle, pelo Oracle Instant Client (a `oci.dll` precisa estar instalada).
//!
//! O driver é carregado em tempo de execução: o EditBD abre normalmente sem
//! o Instant Client e só reclama (com instruções) quando se tenta conectar.

use crate::banco::{
    Cancelar, Celula, Coluna, Driver, Saida, TipoCol, erro_em, hex, numero_apos, posicao_do_byte,
};
use crate::config::Conexao;
use crate::dialeto::Dialeto;
use crate::erro::{Erro, Posicao, Resultado};
use oracle::sql_type::OracleType;
use oracle::{Connection, Connector, InitParams, StatementType};
use std::sync::Arc;

pub struct Oracle {
    conn: Arc<Connection>,
    autocommit: bool,
    somente_leitura: bool,
}

const AJUDA_CLIENTE: &str = "Não encontrei o Oracle Instant Client (oci.dll). Baixe o pacote \"Basic Light\" \
em oracle.com/database/technologies/instant-client, descompacte numa pasta e informe essa pasta \
no campo \"Instant Client\" da conexão (ou coloque-a no PATH).";

fn traduz(e: oracle::Error) -> Erro {
    let m = e.to_string();
    if m.contains("DPI-1047") || m.contains("DPI-1072") || m.contains("DPI-1050") {
        Erro::Indisponivel(format!("{AJUDA_CLIENTE}\n\nDetalhe: {m}"))
    } else {
        Erro::Banco(m)
    }
}

/// Como `traduz`, mas aponta onde o erro está dentro do comando: o deslocamento de
/// análise do OCI (erros de sintaxe) ou o "at line N" do bloco anônimo (ORA-06512).
fn traduz_em(e: oracle::Error, sql: &str) -> Erro {
    let offset = e.db_error().map(|d| d.offset()).unwrap_or(0) as usize;
    let erro = traduz(e);
    let Erro::Banco(m) = erro else {
        return erro;
    };
    let pos = if offset > 0 {
        Some(posicao_do_byte(sql, offset))
    } else {
        numero_apos(&m, "ORA-06512: at line ").map(|linha| Posicao {
            linha,
            coluna: None,
        })
    };
    erro_em(m, pos)
}

fn string_conexao(cfg: &Conexao) -> String {
    let s = cfg.servidor.trim();
    if cfg.banco.trim().is_empty() {
        // Descritor TNS completo, apelido do tnsnames.ora ou "host:porta/servico" digitado inteiro.
        return s.to_string();
    }
    let porta = cfg.porta.unwrap_or(1521);
    format!("//{s}:{porta}/{}", cfg.banco.trim())
}

pub fn conectar(cfg: &Conexao) -> Resultado<Box<dyn Driver>> {
    if cfg.servidor.trim().is_empty() {
        return Err(Erro::Invalido("informe o servidor".into()));
    }
    let dir = cfg.cliente_oracle.trim();
    if !dir.is_empty() {
        let mut p = InitParams::new();
        p.oracle_client_lib_dir(dir).map_err(traduz)?;
        // `false` = já tinha sido iniciado antes neste processo (vale o primeiro).
        let _ = p.init().map_err(traduz)?;
    }
    let senha = cfg
        .senha
        .as_ref()
        .map(|s| s.expor().to_string())
        .unwrap_or_default();
    let conn = Connector::new(cfg.usuario.trim(), senha, string_conexao(cfg))
        .connect()
        .map_err(traduz)?;
    let conn = Arc::new(conn);
    let d = Oracle {
        conn,
        autocommit: cfg.autocommit,
        somente_leitura: cfg.somente_leitura,
    };
    // Habilita a saída do DBMS_OUTPUT.PUT_LINE.
    let _ = d
        .conn
        .execute("BEGIN DBMS_OUTPUT.ENABLE(1000000); END;", &[]);
    Ok(Box::new(d))
}

fn tipo_col(t: &OracleType) -> TipoCol {
    match t {
        OracleType::Number(_, _)
        | OracleType::Float(_)
        | OracleType::BinaryFloat
        | OracleType::BinaryDouble
        | OracleType::Int64
        | OracleType::UInt64 => TipoCol::Numero,
        OracleType::Date
        | OracleType::Timestamp(_)
        | OracleType::TimestampTZ(_)
        | OracleType::TimestampLTZ(_)
        | OracleType::IntervalDS(_, _)
        | OracleType::IntervalYM(_) => TipoCol::DataHora,
        OracleType::Raw(_) | OracleType::LongRaw | OracleType::BLOB | OracleType::BFILE => {
            TipoCol::Binario
        }
        OracleType::Boolean => TipoCol::Logico,
        _ => TipoCol::Texto,
    }
}

impl Oracle {
    /// Lê o que o DBMS_OUTPUT guardou durante o comando. Nunca falha o comando.
    fn saida_dbms(&self) -> Option<String> {
        let mut linhas: Vec<String> = Vec::new();
        for _ in 0..5000 {
            let mut st = self
                .conn
                .statement("BEGIN DBMS_OUTPUT.GET_LINE(:1, :2); END;")
                .build()
                .ok()?;
            st.execute(&[&OracleType::Varchar2(32767), &OracleType::Int64])
                .ok()?;
            let estado: i64 = st.bind_value(2).ok()?;
            if estado != 0 {
                break;
            }
            let l: Option<String> = st.bind_value(1).ok()?;
            linhas.push(l.unwrap_or_default());
        }
        (!linhas.is_empty()).then(|| linhas.join("\n"))
    }
}

impl Driver for Oracle {
    fn dialeto(&self) -> Dialeto {
        Dialeto::Oracle
    }

    fn executar(&mut self, sql: &str, limite: usize) -> Resultado<Vec<Saida>> {
        // O Oracle não tem sessão "somente leitura" (SET TRANSACTION READ ONLY acaba no
        // primeiro commit): a conferência é nossa. Para blindar de verdade, use um
        // usuário só com SELECT.
        if self.somente_leitura && crate::divisor::eh_escrita(sql, Dialeto::Oracle) {
            return Err(Erro::Banco(
                "Conexão somente leitura: este comando altera dados ou estrutura.".into(),
            ));
        }
        let mut stmt = self
            .conn
            .statement(sql)
            .build()
            .map_err(|e| traduz_em(e, sql))?;
        let r = if stmt.is_query() {
            let rs = stmt.query(&[]).map_err(|e| traduz_em(e, sql))?;
            let info: Vec<_> = rs.column_info().to_vec();
            let binarias: Vec<bool> = info
                .iter()
                .map(|c| tipo_col(c.oracle_type()) == TipoCol::Binario)
                .collect();
            let colunas: Vec<Coluna> = info
                .iter()
                .map(|c| Coluna {
                    nome: c.name().to_string(),
                    tipo: tipo_col(c.oracle_type()),
                    tipo_nome: c.oracle_type().to_string(),
                })
                .collect();
            let mut linhas: Vec<Vec<Celula>> = Vec::new();
            let mut mais = false;
            for r in rs {
                let r = r.map_err(|e| traduz_em(e, sql))?;
                if linhas.len() >= limite {
                    mais = true;
                    break;
                }
                let mut l = Vec::with_capacity(colunas.len());
                for (i, bin) in binarias.iter().enumerate() {
                    let c: Celula = if *bin {
                        r.get::<_, Option<Vec<u8>>>(i)
                            .map_err(|e| traduz_em(e, sql))?
                            .map(|b| hex(&b))
                    } else {
                        r.get::<_, Option<String>>(i)
                            .map_err(|e| traduz_em(e, sql))?
                    };
                    l.push(c);
                }
                linhas.push(l);
            }
            Saida {
                colunas,
                linhas,
                mais,
                ..Default::default()
            }
        } else {
            stmt.execute(&[]).map_err(|e| traduz_em(e, sql))?;
            let tipo = stmt.statement_type();
            match tipo {
                StatementType::Insert
                | StatementType::Update
                | StatementType::Delete
                | StatementType::Merge => Saida {
                    afetadas: Some(stmt.row_count().map_err(|e| traduz_em(e, sql))?),
                    ..Default::default()
                },
                StatementType::Begin | StatementType::Declare | StatementType::Call => {
                    Saida::so_mensagem("Procedimento PL/SQL concluído com sucesso.")
                }
                _ => Saida::so_mensagem("Comando executado."),
            }
        };
        let mut r = r;
        let eh_consulta = r.tem_colunas();
        drop(stmt);
        if !eh_consulta && let Some(out) = self.saida_dbms() {
            r.mensagem = Some(match r.mensagem.take() {
                Some(m) => format!("{m}\n{out}"),
                None => out,
            });
        }
        if self.autocommit {
            self.conn.commit().map_err(traduz)?;
        }
        Ok(vec![r])
    }

    fn cancelador(&self) -> Cancelar {
        let c = self.conn.clone();
        Arc::new(move || {
            let _ = c.break_execution();
        })
    }

    fn definir_autocommit(&mut self, ligado: bool) -> Resultado<()> {
        if ligado {
            self.conn.commit().map_err(traduz)?;
        }
        self.autocommit = ligado;
        Ok(())
    }

    fn commit(&mut self) -> Resultado<()> {
        self.conn.commit().map_err(traduz)
    }

    fn rollback(&mut self) -> Resultado<()> {
        self.conn.rollback().map_err(traduz)
    }

    fn versao_servidor(&mut self) -> String {
        match self.conn.server_version() {
            Ok((v, _)) => format!("Oracle {v}"),
            Err(_) => "Oracle".into(),
        }
    }
}
