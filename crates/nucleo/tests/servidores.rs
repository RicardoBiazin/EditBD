//! Integração com servidores de verdade (PostgreSQL, MariaDB/MySQL, SQL Server, Oracle).
//!
//! Todos os testes são `#[ignore]`: precisam de servidores no ar. Suba-os com
//! `docker compose -f docker-compose.testes.yml up -d` e rode
//! `cargo test -p editbd-nucleo --test servidores -- --ignored --test-threads=1`.
//! Cada servidor é achado por uma variável de ambiente com a URL; sem ela o teste
//! daquele banco é pulado (aviso no stderr):
//!
//! - `EDITBD_TESTE_PG_URL`      `postgres://editbd:editbd_teste@127.0.0.1:55432/editbd`
//! - `EDITBD_TESTE_MYSQL_URL`   `mysql://editbd:editbd_teste@127.0.0.1:53306/editbd`
//! - `EDITBD_TESTE_MSSQL_URL`   `mssql://sa:EditBD_teste1@127.0.0.1:51433/master`
//! - `EDITBD_TESTE_ORACLE_URL`  `oracle://editbd:editbd_teste@127.0.0.1:51521/FREEPDB1`
//! - `EDITBD_TESTE_ORACLE_CLIENTE` pasta do Instant Client (opcional)

use editbd_nucleo::banco::{self, Driver, TipoCol};
use editbd_nucleo::config::{Conexao, Segredo, Tls, id_aleatorio};
use editbd_nucleo::dialeto::Dialeto;
use editbd_nucleo::divisor;
use editbd_nucleo::metadados::{self, TipoObjeto};
use editbd_nucleo::trabalhador::{ComandoExec, Evento, Pedido, Trabalhador};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Alvo {
    nome: &'static str,
    dialeto: Dialeto,
    var: &'static str,
    /// CREATE TABLE da tabela `{t}`: id (PK), nome (NOT NULL), saldo (anulável), nasc.
    criar: &'static str,
    /// Comando que dorme 30 s, para testar o cancelamento.
    dormir: &'static str,
    /// Script com a sintaxe especial do banco; a última consulta deve devolver 42.
    script_especial: &'static str,
    limpeza_especial: &'static [&'static str],
}

const PG: Alvo = Alvo {
    nome: "PostgreSQL",
    dialeto: Dialeto::Postgres,
    var: "EDITBD_TESTE_PG_URL",
    criar: "create table {t} (id integer primary key, nome varchar(50) not null, saldo numeric(10,2), nasc date)",
    dormir: "select pg_sleep(30)",
    script_especial: "create function ebd_f() returns int language plpgsql as $$ begin return 41 + 1; end $$;\nselect ebd_f()",
    limpeza_especial: &["drop function if exists ebd_f()"],
};
const MYSQL: Alvo = Alvo {
    nome: "MySQL/MariaDB",
    dialeto: Dialeto::MySql,
    var: "EDITBD_TESTE_MYSQL_URL",
    criar: "create table {t} (id int primary key, nome varchar(50) not null, saldo decimal(10,2), nasc date)",
    dormir: "select sleep(30)",
    script_especial: "DELIMITER //\ncreate procedure ebd_p() begin select 41 + 1; end//\nDELIMITER ;\ncall ebd_p()",
    limpeza_especial: &["drop procedure if exists ebd_p"],
};
const MSSQL: Alvo = Alvo {
    nome: "SQL Server",
    dialeto: Dialeto::SqlServer,
    var: "EDITBD_TESTE_MSSQL_URL",
    criar: "create table {t} (id int primary key, nome varchar(50) not null, saldo decimal(10,2), nasc date)",
    dormir: "waitfor delay '00:00:30'",
    script_especial: "create procedure ebd_p as select 41 + 1\nGO\nexec ebd_p",
    limpeza_especial: &["drop procedure ebd_p"],
};
const ORACLE: Alvo = Alvo {
    nome: "Oracle",
    dialeto: Dialeto::Oracle,
    var: "EDITBD_TESTE_ORACLE_URL",
    criar: "create table {t} (id number(9) primary key, nome varchar2(50) not null, saldo number(10,2), nasc date)",
    // Cancelar interrompe SQL; DBMS_SESSION.SLEEP dentro de PL/SQL só acaba no fim da espera.
    dormir: "select count(*) from all_objects a, all_objects b, all_objects c",
    script_especial: "create or replace procedure ebd_p as begin null; end;\n/\nselect 41 + 1 from dual",
    limpeza_especial: &["drop procedure ebd_p"],
};

/// `esquema://usuario:senha@host:porta/banco`
fn cfg_de_url(a: &Alvo) -> Option<Conexao> {
    let url = match std::env::var(a.var) {
        Ok(u) if !u.trim().is_empty() => u,
        _ => {
            eprintln!("PULADO ({}): defina {}", a.nome, a.var);
            return None;
        }
    };
    let resto = url.split_once("://")?.1;
    let (cred, onde) = resto.rsplit_once('@')?;
    let (usuario, senha) = cred.split_once(':')?;
    let (hostport, banco) = onde.split_once('/').unwrap_or((onde, ""));
    let (host, porta) = hostport.split_once(':').unwrap_or((hostport, ""));
    let mut c = Conexao::nova(a.dialeto);
    c.servidor = host.into();
    c.porta = porta.parse().ok();
    c.banco = banco.into();
    c.usuario = usuario.into();
    c.senha = Some(Segredo::new(senha));
    c.tls = Tls::Preferir;
    if a.dialeto == Dialeto::Oracle {
        c.cliente_oracle = std::env::var("EDITBD_TESTE_ORACLE_CLIENTE").unwrap_or_default();
    }
    Some(c)
}

fn nome_tabela() -> String {
    format!("ebd_t_{}", &id_aleatorio()[..8])
}

fn linhas(d: &mut dyn Driver, sql: &str) -> Vec<Vec<Option<String>>> {
    let r = d
        .executar(sql, 1000)
        .unwrap_or_else(|e| panic!("falhou `{sql}`: {e}"));
    r.into_iter().next().map(|s| s.linhas).unwrap_or_default()
}

fn exec(d: &mut dyn Driver, sql: &str) {
    d.executar(sql, 1000)
        .unwrap_or_else(|e| panic!("falhou `{sql}`: {e}"));
}

fn contar(d: &mut dyn Driver, t: &str) -> String {
    linhas(d, &format!("select count(*) from {t}"))[0][0]
        .clone()
        .unwrap_or_default()
}

fn bateria(a: &Alvo) {
    let Some(cfg) = cfg_de_url(a) else { return };
    let mut d = banco::conectar(&cfg).unwrap_or_else(|e| panic!("{}: não conectou: {e}", a.nome));
    let t = nome_tabela();
    let _ = d.executar(&format!("drop table {t}"), 10);

    // Versão do servidor aparece.
    assert!(!d.versao_servidor().trim().is_empty());

    // Erro de sintaxe na segunda linha: o erro traz a linha dentro do comando.
    let sintaxe = d
        .executar(
            "select 1 as a,
       from dual_nao_existe",
            10,
        )
        .expect_err("sintaxe inválida deveria falhar");
    assert_eq!(
        sintaxe.posicao().map(|p| p.linha),
        Some(2),
        "{}: o erro não trouxe a linha: {sintaxe}",
        a.nome
    );

    // Criar e inserir (aspas, ponto e vírgula e acento dentro do texto).
    exec(&mut *d, &a.criar.replace("{t}", &t));
    let data = |s: &str| match a.dialeto {
        Dialeto::Oracle => format!("date '{s}'"),
        _ => format!("'{s}'"),
    };
    exec(
        &mut *d,
        &format!(
            "insert into {t} (id, nome, saldo, nasc) values (1, 'Ana; d''Ávila', 10.5, {})",
            data("2020-01-02")
        ),
    );
    exec(
        &mut *d,
        &format!("insert into {t} (id, nome, saldo, nasc) values (2, 'Beto', null, null)"),
    );

    // Consulta: valores, NULL e tipos.
    let r = d
        .executar(
            &format!("select id, nome, saldo, nasc from {t} order by id"),
            100,
        )
        .unwrap();
    let s = &r[0];
    assert_eq!(s.colunas.len(), 4);
    assert_eq!(s.linhas.len(), 2);
    assert_eq!(s.linhas[0][0].as_deref(), Some("1"));
    assert_eq!(s.linhas[0][1].as_deref(), Some("Ana; d'Ávila"));
    let saldo: f64 = s.linhas[0][2]
        .as_deref()
        .unwrap()
        .replace(',', ".")
        .parse()
        .unwrap();
    assert!((saldo - 10.5).abs() < 1e-9, "{:?}", s.linhas[0][2]);
    assert_eq!(s.linhas[1][2], None);
    assert_eq!(s.linhas[1][3], None);
    assert!(
        s.linhas[0][3].as_deref().unwrap().contains("2020-01-02"),
        "{:?}",
        s.linhas[0][3]
    );
    assert_eq!(s.colunas[0].tipo, TipoCol::Numero);
    assert_eq!(s.colunas[1].tipo, TipoCol::Texto);
    assert_eq!(s.colunas[3].tipo, TipoCol::DataHora);

    // Limite de linhas.
    let r = d
        .executar(&format!("select id from {t} order by id"), 1)
        .unwrap();
    assert_eq!(r[0].linhas.len(), 1);
    assert!(r[0].mais, "deveria avisar que há mais linhas");

    // Linhas afetadas.
    let r = d
        .executar(&format!("update {t} set saldo = 1"), 100)
        .unwrap();
    assert_eq!(r[0].afetadas, Some(2), "{:?}", r[0]);

    // Erro vira mensagem, sem derrubar a conexão.
    let e = d.executar("select * from tabela_que_nao_existe_xyz", 100);
    assert!(e.is_err());
    assert_eq!(contar(&mut *d, &t), "2");

    // Catálogo.
    let objs = metadados::listar_objetos(&mut *d).unwrap();
    let o = objs
        .iter()
        .find(|o| o.nome.eq_ignore_ascii_case(&t))
        .unwrap_or_else(|| {
            panic!(
                "tabela {t} não apareceu no catálogo ({} objetos)",
                objs.len()
            )
        })
        .clone();
    assert_eq!(o.tipo, TipoObjeto::Tabela);
    let cols = metadados::listar_colunas(&mut *d, o.schema.as_deref(), &o.nome).unwrap();
    assert_eq!(cols.len(), 4, "{cols:?}");
    assert!(cols[0].nome.eq_ignore_ascii_case("id"));
    assert_eq!(cols[0].pk, Some(1), "{cols:?}");
    assert!(!cols[1].anulavel);
    assert!(cols[2].anulavel);

    // DDL.
    let ddl = metadados::ddl(&mut *d, &o).unwrap();
    assert!(ddl.to_lowercase().contains(&t), "{ddl}");
    assert!(ddl.to_lowercase().contains("nome"), "{ddl}");

    // Sintaxe especial do banco (corpo de procedimento, DELIMITER, GO, `/`...).
    let script = a.script_especial;
    let mut ult = Vec::new();
    for c in divisor::dividir(script, a.dialeto) {
        ult = d
            .executar(c.texto(script), 100)
            .unwrap_or_else(|e| panic!("script especial, `{}`: {e}", c.texto(script)));
    }
    let ultimo = ult
        .iter()
        .find(|s| s.tem_colunas())
        .expect("o script deveria devolver linhas");
    assert_eq!(ultimo.linhas[0][0].as_deref(), Some("42"));
    for l in a.limpeza_especial {
        let _ = d.executar(l, 10);
    }

    // Cancelamento: um comando de 30 s precisa parar em poucos segundos.
    let cancelar = d.cancelador();
    let h = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1500));
        cancelar();
    });
    let ini = Instant::now();
    let r = d.executar(a.dormir, 10);
    let gasto = ini.elapsed();
    h.join().unwrap();
    assert!(
        gasto < Duration::from_secs(15),
        "o cancelamento demorou {gasto:?}"
    );
    assert!(r.is_err(), "um comando cancelado deveria devolver erro");
    // A conexão continua útil depois do cancelamento.
    assert_eq!(contar(&mut *d, &t), "2");

    // Transação manual: rollback desfaz, commit grava.
    let mut cfg_tx = cfg.clone();
    cfg_tx.autocommit = false;
    let mut x = banco::conectar(&cfg_tx).unwrap();
    exec(
        &mut *x,
        &format!("insert into {t} (id, nome) values (3, 'Carla')"),
    );
    x.rollback().unwrap();
    assert_eq!(contar(&mut *d, &t), "2");
    exec(
        &mut *x,
        &format!("insert into {t} (id, nome) values (3, 'Carla')"),
    );
    x.commit().unwrap();
    assert_eq!(contar(&mut *d, &t), "3");
    drop(x);

    // Somente leitura recusa escrita.
    let mut cfg_ro = cfg.clone();
    cfg_ro.somente_leitura = true;
    let mut ro = banco::conectar(&cfg_ro).unwrap();
    // Depois de uma consulta (que no auto-commit pode encerrar a transação) a recusa continua.
    assert_eq!(contar(&mut *ro, &t), "3");
    assert!(ro.executar(&format!("delete from {t}"), 10).is_err());
    assert!(
        ro.executar(&format!("update {t} set saldo = 0"), 10)
            .is_err()
    );
    assert!(ro.executar(&format!("drop table {t}"), 10).is_err());
    assert_eq!(contar(&mut *ro, &t), "3");
    drop(ro);

    exec(&mut *d, &format!("drop table {t}"));

    // Senha errada: erro claro e a senha não aparece na mensagem.
    let mut ruim = cfg.clone();
    ruim.senha = Some(Segredo::new("senha-errada-xyz-123"));
    let e = match banco::conectar(&ruim) {
        Ok(_) => panic!("{}: conectou com senha errada", a.nome),
        Err(e) => e.to_string(),
    };
    assert!(
        !e.contains("senha-errada-xyz-123"),
        "a mensagem de erro vazou a senha: {e}"
    );
}

fn esperar(t: &Trabalhador, tag: u64) -> (Vec<Evento>, bool) {
    let limite = Instant::now() + Duration::from_secs(30);
    let mut todos = Vec::new();
    while Instant::now() < limite {
        for e in t.sondar() {
            let fim = match &e {
                Evento::Terminou { tag: t2, cancelado } if *t2 == tag => Some(*cancelado),
                Evento::FalhaConexao(m) => panic!("falha ao conectar: {m}"),
                _ => None,
            };
            todos.push(e);
            if let Some(c) = fim {
                return (todos, c);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("o trabalhador não terminou em 30 s");
}

/// O trabalhador (o que a interface usa): script com erro no meio e cancelamento.
fn trabalhador(a: &Alvo) {
    let Some(cfg) = cfg_de_url(a) else { return };
    let t = Trabalhador::iniciar(cfg, Arc::new(|| {}));
    let cmd = |s: &str, l: usize| ComandoExec {
        texto: s.into(),
        linha: l,
    };
    t.enviar(Pedido::Executar {
        tag: 1,
        comandos: vec![
            cmd("select * from tabela_que_nao_existe_xyz", 1),
            cmd(a.dormir, 2),
        ],
        limite: 10,
        parar_no_erro: true,
    });
    let (ev, cancelado) = esperar(&t, 1);
    assert!(!cancelado);
    assert_eq!(
        ev.iter()
            .filter(|e| matches!(e, Evento::Falhou { .. }))
            .count(),
        1,
        "deveria parar no primeiro erro"
    );

    t.enviar(Pedido::Executar {
        tag: 2,
        comandos: vec![cmd(a.dormir, 1)],
        limite: 10,
        parar_no_erro: true,
    });
    std::thread::sleep(Duration::from_millis(1500));
    let ini = Instant::now();
    t.cancelar();
    let (_, cancelado) = esperar(&t, 2);
    assert!(cancelado);
    assert!(ini.elapsed() < Duration::from_secs(15));
    t.fechar();
}

#[test]
#[ignore = "precisa de servidor PostgreSQL (docker-compose.testes.yml)"]
fn postgres_bateria() {
    bateria(&PG);
}
#[test]
#[ignore = "precisa de servidor PostgreSQL (docker-compose.testes.yml)"]
fn postgres_trabalhador() {
    trabalhador(&PG);
}

#[test]
#[ignore = "precisa de servidor MariaDB/MySQL (docker-compose.testes.yml)"]
fn mysql_bateria() {
    bateria(&MYSQL);
}
#[test]
#[ignore = "precisa de servidor MariaDB/MySQL (docker-compose.testes.yml)"]
fn mysql_trabalhador() {
    trabalhador(&MYSQL);
}

#[test]
#[ignore = "precisa de servidor SQL Server (docker-compose.testes.yml)"]
fn sqlserver_bateria() {
    bateria(&MSSQL);
}
#[test]
#[ignore = "precisa de servidor SQL Server (docker-compose.testes.yml)"]
fn sqlserver_trabalhador() {
    trabalhador(&MSSQL);
}

#[test]
#[ignore = "precisa de servidor Oracle e do Instant Client (docker-compose.testes.yml)"]
fn oracle_bateria() {
    bateria(&ORACLE);
}
#[test]
#[ignore = "precisa de servidor Oracle e do Instant Client (docker-compose.testes.yml)"]
fn oracle_trabalhador() {
    trabalhador(&ORACLE);
}
