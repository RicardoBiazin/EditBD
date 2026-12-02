//! Integração com SQLite de verdade (arquivo temporário): driver, divisor,
//! trabalhador, metadados e geradores funcionando juntos.

use editbd_nucleo::banco::{self, TipoCol};
use editbd_nucleo::config::{Conexao, id_aleatorio};
use editbd_nucleo::dialeto::Dialeto;
use editbd_nucleo::divisor;
use editbd_nucleo::gerador;
use editbd_nucleo::metadados::{self, TipoObjeto};
use editbd_nucleo::trabalhador::{ComandoExec, Evento, Pedido, Trabalhador};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn banco_temp() -> (std::path::PathBuf, Conexao) {
    let dir = std::env::temp_dir().join(format!("editbd-sqlite-{}", id_aleatorio()));
    std::fs::create_dir_all(&dir).unwrap();
    let arq = dir.join("t.db");
    let mut c = Conexao::nova(Dialeto::Sqlite);
    c.servidor = arq.to_string_lossy().into_owned();
    (dir, c)
}

#[test]
fn script_completo_com_divisor_e_metadados() {
    let (dir, cfg) = banco_temp();
    let mut d = banco::conectar(&cfg).unwrap();

    let script = "create table cliente (id integer primary key, nome text not null, saldo real, nasc date);\n\
        insert into cliente (nome, saldo) values ('Ana; d''Ávila', 10.5);\n\
        insert into cliente (nome, saldo) values ('Beto', null);\n\
        create view v_cliente as select id, nome from cliente;\n\
        create trigger tg after insert on cliente begin update cliente set saldo = 0 where id = new.id and saldo is null; end;\n\
        select * from cliente order by id;";
    let cmds = divisor::dividir(script, Dialeto::Sqlite);
    assert_eq!(cmds.len(), 6, "{cmds:?}");
    let mut ultimo = Vec::new();
    for c in &cmds {
        ultimo = d.executar(c.texto(script), 100).unwrap();
    }
    let s = &ultimo[0];
    assert_eq!(s.colunas.len(), 4);
    assert_eq!(s.linhas.len(), 2);
    assert_eq!(s.linhas[0][1].as_deref(), Some("Ana; d'Ávila"));
    assert_eq!(s.linhas[1][2], None);
    assert_eq!(s.colunas[0].tipo, TipoCol::Numero);
    assert_eq!(s.colunas[1].tipo, TipoCol::Texto);
    assert_eq!(s.colunas[3].tipo, TipoCol::DataHora);

    // Limite de linhas.
    let r = d.executar("select * from cliente", 1).unwrap();
    assert_eq!(r[0].linhas.len(), 1);
    assert!(r[0].mais);

    // Linhas afetadas.
    let r = d.executar("update cliente set saldo = 1", 100).unwrap();
    assert_eq!(r[0].afetadas, Some(2));

    // Erro vira mensagem do banco.
    let e = d
        .executar("select * from nao_existe", 100)
        .unwrap_err()
        .to_string();
    assert!(e.contains("no such table"), "{e}");

    // Metadados.
    let objs = metadados::listar_objetos(&mut *d).unwrap();
    assert!(
        objs.iter()
            .any(|o| o.nome == "cliente" && o.tipo == TipoObjeto::Tabela)
    );
    assert!(
        objs.iter()
            .any(|o| o.nome == "v_cliente" && o.tipo == TipoObjeto::Visao)
    );
    let cliente = objs.iter().find(|o| o.nome == "cliente").unwrap();
    let cols = metadados::listar_colunas(&mut *d, None, "cliente").unwrap();
    assert_eq!(cols.len(), 4);
    assert_eq!(cols[0].nome, "id");
    assert_eq!(cols[0].pk, Some(1));
    assert!(!cols[1].anulavel);
    assert!(cols[2].anulavel);

    // DDL nativo e geradores.
    let ddl = metadados::ddl(&mut *d, cliente).unwrap();
    assert!(ddl.to_lowercase().contains("create table cliente"), "{ddl}");
    assert!(
        gerador::update_modelo(Dialeto::Sqlite, cliente, &cols).contains("WHERE \"id\" = NULL")
    );

    // INSERTs a partir do resultado, executados de volta numa tabela copia.
    let sel = d
        .executar("select * from cliente order by id", 100)
        .unwrap();
    let inserts = gerador::inserts_do_resultado(Dialeto::Sqlite, "\"copia\"", &sel[0]);
    d.executar(
        "create table copia (id integer, nome text, saldo real, nasc date)",
        10,
    )
    .unwrap();
    for c in divisor::dividir(&inserts, Dialeto::Sqlite) {
        d.executar(c.texto(&inserts), 10).unwrap();
    }
    let a = d
        .executar("select count(*), sum(saldo) from copia", 10)
        .unwrap();
    assert_eq!(a[0].linhas[0][0].as_deref(), Some("2"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn autocommit_desligado_commit_e_rollback() {
    let (dir, mut cfg) = banco_temp();
    cfg.autocommit = false;
    let mut d = banco::conectar(&cfg).unwrap();
    d.executar("create table t (a integer)", 10).unwrap();
    d.commit().unwrap();
    d.executar("insert into t values (1)", 10).unwrap();
    d.rollback().unwrap();
    let r = d.executar("select count(*) from t", 10).unwrap();
    assert_eq!(r[0].linhas[0][0].as_deref(), Some("0"));
    d.executar("insert into t values (1)", 10).unwrap();
    d.commit().unwrap();
    let r = d.executar("select count(*) from t", 10).unwrap();
    assert_eq!(r[0].linhas[0][0].as_deref(), Some("1"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn somente_leitura_recusa_escrita() {
    let (dir, mut cfg) = banco_temp();
    {
        let mut d = banco::conectar(&cfg).unwrap();
        d.executar("create table t (a integer)", 10).unwrap();
    }
    cfg.somente_leitura = true;
    let mut d = banco::conectar(&cfg).unwrap();
    assert!(d.executar("insert into t values (1)", 10).is_err());
    assert!(d.executar("select * from t", 10).is_ok());
    let _ = std::fs::remove_dir_all(dir);
}

fn esperar_fim(t: &Trabalhador, tag: u64) -> (Vec<Evento>, bool) {
    let limite = Instant::now() + Duration::from_secs(20);
    let mut todos = Vec::new();
    while Instant::now() < limite {
        for e in t.sondar() {
            let fim = match &e {
                Evento::Terminou { tag: t2, cancelado } if *t2 == tag => Some(*cancelado),
                _ => None,
            };
            todos.push(e);
            if let Some(c) = fim {
                return (todos, c);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("o trabalhador não terminou em 20 s");
}

fn esperar_conexao(t: &Trabalhador) {
    let limite = Instant::now() + Duration::from_secs(10);
    while Instant::now() < limite {
        for e in t.sondar() {
            match e {
                Evento::Conectado { .. } => return,
                Evento::FalhaConexao(m) => panic!("falha ao conectar: {m}"),
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("não conectou em 10 s");
}

#[test]
fn trabalhador_executa_script_e_para_no_erro() {
    let (dir, cfg) = banco_temp();
    let t = Trabalhador::iniciar(cfg, Arc::new(|| {}));
    esperar_conexao(&t);
    let cmd = |s: &str, l: usize| ComandoExec {
        texto: s.into(),
        linha: l,
    };
    t.enviar(Pedido::Executar {
        tag: 7,
        comandos: vec![
            cmd("create table t (a integer)", 1),
            cmd("insert into t values (1)", 2),
            cmd("insert into nao_existe values (1)", 3),
            cmd("insert into t values (2)", 4),
        ],
        limite: 100,
        parar_no_erro: true,
    });
    let (ev, cancelado) = esperar_fim(&t, 7);
    assert!(!cancelado);
    let falhas: Vec<_> = ev
        .iter()
        .filter_map(|e| match e {
            Evento::Falhou {
                indice, mensagem, ..
            } => Some((*indice, mensagem.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(falhas.len(), 1);
    assert_eq!(falhas[0].0, 2);
    // O quarto comando não rodou.
    t.enviar(Pedido::Executar {
        tag: 8,
        comandos: vec![cmd("select count(*) from t", 1)],
        limite: 100,
        parar_no_erro: true,
    });
    let (ev, _) = esperar_fim(&t, 8);
    let n = ev
        .iter()
        .find_map(|e| match e {
            Evento::Saida { saidas, .. } => saidas[0].linhas[0][0].clone(),
            _ => None,
        })
        .unwrap();
    assert_eq!(n, "1");
    t.fechar();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn trabalhador_continua_apos_erro_quando_pedido() {
    let (dir, cfg) = banco_temp();
    let t = Trabalhador::iniciar(cfg, Arc::new(|| {}));
    esperar_conexao(&t);
    let cmd = |s: &str| ComandoExec {
        texto: s.into(),
        linha: 1,
    };
    t.enviar(Pedido::Executar {
        tag: 1,
        comandos: vec![
            cmd("create table t (a integer)"),
            cmd("bobagem"),
            cmd("insert into t values (1)"),
        ],
        limite: 10,
        parar_no_erro: false,
    });
    let (ev, _) = esperar_fim(&t, 1);
    let ok = ev
        .iter()
        .filter(|e| matches!(e, Evento::Saida { .. }))
        .count();
    assert_eq!(ok, 2);
    t.fechar();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn trabalhador_cancela_consulta_longa() {
    let (dir, cfg) = banco_temp();
    let t = Trabalhador::iniciar(cfg, Arc::new(|| {}));
    esperar_conexao(&t);
    // Consulta recursiva que só termina em ~minutos.
    let longa = "with recursive c(x) as (select 1 union all select x + 1 from c where x < 2000000000) \
                 select count(*) from c";
    t.enviar(Pedido::Executar {
        tag: 5,
        comandos: vec![
            ComandoExec {
                texto: longa.into(),
                linha: 1,
            },
            ComandoExec {
                texto: "select 1".into(),
                linha: 2,
            },
        ],
        limite: 10,
        parar_no_erro: false,
    });
    std::thread::sleep(Duration::from_millis(500));
    let t0 = Instant::now();
    t.cancelar();
    let (ev, cancelado) = esperar_fim(&t, 5);
    assert!(cancelado, "deveria ter sido marcado como cancelado");
    assert!(
        t0.elapsed() < Duration::from_secs(5),
        "o cancelamento demorou {:?}",
        t0.elapsed()
    );
    // O segundo comando não pode ter rodado.
    assert!(
        !ev.iter()
            .any(|e| matches!(e, Evento::Saida { indice: 1, .. }))
    );
    // E a conexão continua utilizável.
    t.enviar(Pedido::Executar {
        tag: 6,
        comandos: vec![ComandoExec {
            texto: "select 42".into(),
            linha: 1,
        }],
        limite: 10,
        parar_no_erro: true,
    });
    let (ev, _) = esperar_fim(&t, 6);
    assert!(ev.iter().any(|e| matches!(e, Evento::Saida { .. })));
    t.fechar();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn conexao_invalida_vira_falha_clara() {
    let mut cfg = Conexao::nova(Dialeto::Sqlite);
    cfg.servidor = String::new();
    assert!(banco::conectar(&cfg).is_err());
    let t = Trabalhador::iniciar(cfg, Arc::new(|| {}));
    let limite = Instant::now() + Duration::from_secs(5);
    let mut falhou = false;
    while Instant::now() < limite && !falhou {
        for e in t.sondar() {
            if let Evento::FalhaConexao(m) = e {
                assert!(m.contains("SQLite"), "{m}");
                falhou = true;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(falhou);
}

#[test]
fn erro_traz_a_linha_e_a_coluna_dentro_do_comando() {
    let (dir, cfg) = banco_temp();
    let mut d = banco::conectar(&cfg).unwrap();
    d.executar("create table t (a integer)", 10).unwrap();
    let e = d
        .executar(
            "select a,
       b
from t",
            10,
        )
        .expect_err("coluna inexistente");
    let p = e.posicao().expect("o SQLite informa a posição");
    assert_eq!((p.linha, p.coluna), (2, Some(8)), "{e}");
    // A mensagem não repete o SQL inteiro.
    assert!(!e.to_string().contains("from t"), "{e}");

    // O trabalhador entrega a posição no evento.
    let t = Trabalhador::iniciar(cfg, Arc::new(|| {}));
    esperar_conexao(&t);
    t.enviar(Pedido::Executar {
        tag: 3,
        comandos: vec![ComandoExec {
            texto: "select a,
       b
from t"
                .into(),
            linha: 10,
        }],
        limite: 10,
        parar_no_erro: true,
    });
    let (ev, _) = esperar_fim(&t, 3);
    let pos = ev
        .iter()
        .find_map(|e| match e {
            Evento::Falhou { posicao, .. } => *posicao,
            _ => None,
        })
        .expect("o evento de falha deveria ter a posição");
    assert_eq!(pos.linha, 2);
    t.fechar();
    let _ = std::fs::remove_dir_all(dir);
}
