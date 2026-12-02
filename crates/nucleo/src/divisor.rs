//! Divide um script em comandos, entendendo as regras de cada banco:
//! `;` comum, `/` sozinho na linha (blocos PL/SQL do Oracle), `GO` (SQL Server),
//! `DELIMITER` (MySQL) e `CREATE TRIGGER ... END;` (SQLite).

use crate::dialeto::Dialeto;
use crate::lexico::{Tipo, proximo};

/// Faixa de um comando dentro do script, em bytes, sem o delimitador.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comando {
    pub ini: usize,
    pub fim: usize,
    /// Linha (a partir de 1) em que o comando começa.
    pub linha: usize,
}

impl Comando {
    pub fn texto<'a>(&self, sql: &'a str) -> &'a str {
        &sql[self.ini..self.fim]
    }
}

/// Estado do comando em construção.
#[derive(Default)]
struct Corrente {
    ini: Option<usize>,
    palavras: Vec<String>,
    bloco: bool,
    ultima_palavra: String,
}

impl Corrente {
    fn nova_palavra(&mut self, p: &str, d: Dialeto) {
        let maiuscula = p.to_ascii_uppercase();
        self.ultima_palavra = maiuscula.clone();
        if self.palavras.len() < 8 {
            self.palavras.push(maiuscula);
            self.bloco = eh_bloco(&self.palavras, d);
        }
    }
}

/// O comando é um bloco que só termina em `/` (Oracle) ou `GO` (SQL Server)?
fn eh_bloco(p: &[String], d: Dialeto) -> bool {
    let primeira = p.first().map(String::as_str).unwrap_or("");
    match d {
        Dialeto::Oracle => {
            if primeira == "BEGIN" || primeira == "DECLARE" {
                return true;
            }
            criacao_de(
                p,
                &["PROCEDURE", "FUNCTION", "PACKAGE", "TRIGGER", "TYPE"],
                true,
            )
        }
        Dialeto::SqlServer => criacao_de(
            p,
            &["PROCEDURE", "PROC", "FUNCTION", "TRIGGER", "VIEW"],
            false,
        ),
        _ => false,
    }
}

/// `CREATE [OR REPLACE|OR ALTER] [EDITIONABLE] <alvo>`.
fn criacao_de(p: &[String], alvos: &[&str], oracle: bool) -> bool {
    if p.first().map(String::as_str) != Some("CREATE")
        && p.first().map(String::as_str) != Some("ALTER")
    {
        return false;
    }
    let mut i = 1;
    while let Some(w) = p.get(i) {
        match w.as_str() {
            "OR" | "REPLACE" | "ALTER" | "EDITIONABLE" | "NONEDITIONABLE" => i += 1,
            "TEMP" | "TEMPORARY" if !oracle => i += 1,
            _ => break,
        }
    }
    p.get(i).is_some_and(|w| alvos.contains(&w.as_str()))
}

fn eh_trigger_sqlite(p: &[String]) -> bool {
    let mut i = 1;
    if p.first().map(String::as_str) != Some("CREATE") {
        return false;
    }
    while matches!(p.get(i).map(String::as_str), Some("TEMP" | "TEMPORARY")) {
        i += 1;
    }
    p.get(i).map(String::as_str) == Some("TRIGGER")
}

/// Divide `sql` em comandos executáveis.
pub fn dividir(sql: &str, d: Dialeto) -> Vec<Comando> {
    let mut cmds: Vec<Comando> = Vec::new();
    let mut delim = String::from(";");
    let mut pos = 0usize;
    let mut cur = Corrente::default();
    // Só espaço desde o início da linha até `pos`?
    let mut inicio_linha = true;

    let fechar = |cur: &mut Corrente, fim: usize, cmds: &mut Vec<Comando>| {
        if let Some(ini) = cur.ini.take() {
            let corpo = sql[ini..fim].trim_end();
            if !corpo.is_empty() {
                cmds.push(Comando {
                    ini,
                    fim: ini + corpo.len(),
                    linha: 0,
                });
            }
        }
        *cur = Corrente::default();
    };

    while pos < sql.len() {
        let tok = proximo(sql, pos, d);
        let texto = &sql[tok.ini..tok.fim];

        // Diretivas de linha inteira.
        if inicio_linha
            && matches!(
                tok.tipo,
                Tipo::Identificador | Tipo::Palavra | Tipo::Operador
            )
        {
            let fim_linha = sql[tok.fim..]
                .find('\n')
                .map(|i| tok.fim + i + 1)
                .unwrap_or(sql.len());
            let resto_linha = sql[tok.fim..fim_linha].trim();
            match d {
                Dialeto::MySql
                    if texto.eq_ignore_ascii_case("delimiter") && !resto_linha.is_empty() =>
                {
                    fechar(&mut cur, tok.ini, &mut cmds);
                    delim = resto_linha.to_string();
                    pos = fim_linha;
                    inicio_linha = true;
                    continue;
                }
                Dialeto::SqlServer
                    if texto.eq_ignore_ascii_case("go")
                        && (resto_linha.is_empty()
                            || resto_linha.chars().all(|c| c.is_ascii_digit())
                            || resto_linha.starts_with("--")) =>
                {
                    fechar(&mut cur, tok.ini, &mut cmds);
                    pos = fim_linha;
                    inicio_linha = true;
                    continue;
                }
                Dialeto::Oracle if texto == "/" && resto_linha.is_empty() => {
                    fechar(&mut cur, tok.ini, &mut cmds);
                    pos = fim_linha;
                    inicio_linha = true;
                    continue;
                }
                _ => {}
            }
        }

        match tok.tipo {
            Tipo::Espaco => {
                if texto.contains('\n') {
                    inicio_linha = true;
                }
                pos = tok.fim;
                continue;
            }
            Tipo::Comentario => {
                // Comentário de linha come o '\n'? Não: o '\n' vem como Espaco.
                pos = tok.fim;
                continue;
            }
            _ => {}
        }
        inicio_linha = false;

        if cur.ini.is_none() {
            cur.ini = Some(tok.ini);
        }
        if matches!(tok.tipo, Tipo::Palavra | Tipo::Identificador) {
            cur.nova_palavra(texto, d);
        }

        // Delimitador personalizado (MySQL).
        if delim != ";" {
            if matches!(tok.tipo, Tipo::Operador | Tipo::Pontuacao)
                && sql[tok.ini..].starts_with(&delim)
            {
                fechar(&mut cur, tok.ini, &mut cmds);
                pos = tok.ini + delim.len();
                continue;
            }
            if matches!(tok.tipo, Tipo::Identificador | Tipo::Palavra | Tipo::Numero)
                && let Some(k) = texto.find(&delim)
            {
                fechar(&mut cur, tok.ini + k, &mut cmds);
                pos = tok.ini + k + delim.len();
                continue;
            }
            pos = tok.fim;
            continue;
        }

        if tok.tipo == Tipo::Pontuacao && texto == ";" {
            let sqlite_trigger = d == Dialeto::Sqlite && eh_trigger_sqlite(&cur.palavras);
            let encerra = if cur.bloco {
                false
            } else if sqlite_trigger {
                cur.ultima_palavra == "END"
            } else {
                true
            };
            if encerra {
                fechar(&mut cur, tok.ini, &mut cmds);
            }
        }
        pos = tok.fim;
    }
    fechar(&mut cur, sql.len(), &mut cmds);

    // Números de linha, em uma passada só.
    let mut linha = 1usize;
    let mut ate = 0usize;
    for c in &mut cmds {
        linha += sql[ate..c.ini].bytes().filter(|&b| b == b'\n').count();
        ate = c.ini;
        c.linha = linha;
    }
    cmds
}

/// Índice do comando sob o cursor (posição em bytes): o último que começa
/// antes dela; se o cursor está antes de todos, o primeiro.
pub fn comando_em(cmds: &[Comando], pos: usize) -> Option<usize> {
    if cmds.is_empty() {
        return None;
    }
    let n = cmds.iter().take_while(|c| c.ini <= pos).count();
    Some(n.saturating_sub(1))
}

/// Primeira palavra do comando, em maiúsculas (vazio se só houver espaço e comentário).
pub fn primeira_palavra(sql: &str, d: Dialeto) -> String {
    let mut pos = 0;
    while pos < sql.len() {
        let t = proximo(sql, pos, d);
        pos = t.fim;
        if matches!(t.tipo, Tipo::Espaco | Tipo::Comentario) {
            continue;
        }
        if t.tipo == Tipo::Pontuacao && t.texto(sql) == "(" {
            continue;
        }
        return t.texto(sql).to_ascii_uppercase();
    }
    String::new()
}

/// A primeira palavra do comando devolve linhas (SELECT, WITH, SHOW...)?
/// Usado para decidir se "buscar mais" pode reexecutar sem efeito colateral.
pub fn devolve_linhas(sql: &str, d: Dialeto) -> bool {
    let mut pos = 0;
    while pos < sql.len() {
        let t = proximo(sql, pos, d);
        pos = t.fim;
        if matches!(t.tipo, Tipo::Espaco | Tipo::Comentario) {
            continue;
        }
        if t.tipo == Tipo::Pontuacao && t.texto(sql) == "(" {
            continue;
        }
        let w = t.texto(sql).to_ascii_uppercase();
        return matches!(
            w.as_str(),
            "SELECT"
                | "WITH"
                | "SHOW"
                | "DESCRIBE"
                | "DESC"
                | "EXPLAIN"
                | "VALUES"
                | "TABLE"
                | "PRAGMA"
        );
    }
    false
}

/// Comando de escrita sem `WHERE` (UPDATE/DELETE): pede confirmação na interface.
pub fn escrita_sem_where(sql: &str, d: Dialeto) -> Option<&'static str> {
    let mut pos = 0;
    let mut primeira: Option<String> = None;
    let mut tem_where = false;
    let mut nivel = 0i32;
    while pos < sql.len() {
        let t = proximo(sql, pos, d);
        pos = t.fim;
        match t.tipo {
            Tipo::Espaco | Tipo::Comentario => continue,
            Tipo::Pontuacao => match t.texto(sql) {
                "(" => nivel += 1,
                ")" => nivel -= 1,
                _ => {}
            },
            Tipo::Palavra | Tipo::Identificador => {
                let w = t.texto(sql).to_ascii_uppercase();
                if primeira.is_none() {
                    primeira = Some(w);
                } else if w == "WHERE" && nivel == 0 {
                    tem_where = true;
                }
            }
            _ => {}
        }
    }
    match primeira.as_deref() {
        Some("UPDATE") if !tem_where => Some("UPDATE"),
        Some("DELETE") if !tem_where => Some("DELETE"),
        _ => None,
    }
}

/// O comando altera dados ou estrutura? (para o modo "somente leitura" e o aviso de produção)
pub fn eh_escrita(sql: &str, d: Dialeto) -> bool {
    let mut pos = 0;
    while pos < sql.len() {
        let t = proximo(sql, pos, d);
        pos = t.fim;
        if matches!(t.tipo, Tipo::Espaco | Tipo::Comentario) {
            continue;
        }
        if t.tipo == Tipo::Pontuacao && t.texto(sql) == "(" {
            continue;
        }
        let w = t.texto(sql).to_ascii_uppercase();
        if w == "WITH" {
            // CTE: confere se há comando de escrita depois.
            return sql.to_ascii_uppercase().contains("INSERT")
                || sql.to_ascii_uppercase().contains("UPDATE")
                || sql.to_ascii_uppercase().contains("DELETE");
        }
        return !matches!(
            w.as_str(),
            "SELECT"
                | "SHOW"
                | "DESCRIBE"
                | "DESC"
                | "EXPLAIN"
                | "VALUES"
                | "TABLE"
                | "USE"
                | "SET"
        ) && !(w == "PRAGMA" && !sql.contains('='));
    }
    false
}

#[cfg(test)]
mod testes {
    use super::*;

    fn textos(sql: &str, d: Dialeto) -> Vec<String> {
        dividir(sql, d)
            .iter()
            .map(|c| c.texto(sql).to_string())
            .collect()
    }

    #[test]
    fn ponto_e_virgula_simples() {
        let t = textos("select 1; select 2;\nselect 3", Dialeto::Postgres);
        assert_eq!(t, vec!["select 1", "select 2", "select 3"]);
    }

    #[test]
    fn ponto_e_virgula_em_texto_e_comentario_nao_divide() {
        let sql = "select 'a;b' -- x;y\n, 2 /* ; */ from t; select 9";
        let t = textos(sql, Dialeto::Oracle);
        assert_eq!(t.len(), 2);
        assert!(t[0].starts_with("select 'a;b'"));
        assert_eq!(t[1], "select 9");
    }

    #[test]
    fn comandos_vazios_sao_ignorados() {
        let t = textos(";;  ; -- so comentario\n; select 1;;", Dialeto::Sqlite);
        assert_eq!(t, vec!["select 1"]);
    }

    #[test]
    fn postgres_dolar() {
        let sql = "create function f() returns int as $$ begin return 1; end; $$ language plpgsql; select f();";
        let t = textos(sql, Dialeto::Postgres);
        assert_eq!(t.len(), 2);
        assert!(t[0].ends_with("language plpgsql"));
    }

    #[test]
    fn oracle_plsql_so_termina_na_barra() {
        let sql = "create table t(a int);\nbegin\n  insert into t values (1);\n  commit;\nend;\n/\nselect * from t;\n";
        let t = textos(sql, Dialeto::Oracle);
        assert_eq!(t.len(), 3);
        assert!(t[1].starts_with("begin"));
        assert!(t[1].ends_with("end;"));
        assert_eq!(t[2], "select * from t");
    }

    #[test]
    fn oracle_create_procedure() {
        let sql = "create or replace procedure p is\nbegin\n  null;\nend;\n/\nselect 1 from dual;";
        let t = textos(sql, Dialeto::Oracle);
        assert_eq!(t.len(), 2);
        assert!(t[0].ends_with("end;"));
    }

    #[test]
    fn oracle_barra_de_divisao_nao_e_terminador() {
        let t = textos("select 4\n/ 2 from dual;", Dialeto::Oracle);
        assert_eq!(t.len(), 1);
    }

    #[test]
    fn sqlserver_go() {
        let sql = "create table t(a int)\nGO\ninsert into t values (1)\ngo 2\nselect * from t";
        let t = textos(sql, Dialeto::SqlServer);
        assert_eq!(
            t,
            vec![
                "create table t(a int)",
                "insert into t values (1)",
                "select * from t"
            ]
        );
    }

    #[test]
    fn sqlserver_procedure_ignora_ponto_e_virgula() {
        let sql = "create procedure p as\nbegin\n select 1; select 2;\nend\nGO\nexec p;";
        let t = textos(sql, Dialeto::SqlServer);
        assert_eq!(t.len(), 2);
        assert!(t[0].contains("select 2;"));
    }

    #[test]
    fn mysql_delimiter() {
        let sql = "select 1;\nDELIMITER //\ncreate procedure p()\nbegin\n select 2; select 3;\nend//\nDELIMITER ;\nselect 4;";
        let t = textos(sql, Dialeto::MySql);
        assert_eq!(t.len(), 3, "{t:?}");
        assert!(t[1].starts_with("create procedure"));
        assert!(t[1].ends_with("end"));
        assert_eq!(t[2], "select 4");
    }

    #[test]
    fn mysql_delimiter_dolar() {
        let sql = "DELIMITER $$\ncreate trigger x before insert on t for each row begin set new.a = 1; end$$\nDELIMITER ;\nselect 1;";
        let t = textos(sql, Dialeto::MySql);
        assert_eq!(t.len(), 2, "{t:?}");
        assert!(t[0].ends_with("end"));
    }

    #[test]
    fn sqlite_trigger() {
        let sql = "create trigger tg after insert on t begin update t set a=1; insert into l values (1); end; select 1;";
        let t = textos(sql, Dialeto::Sqlite);
        assert_eq!(t.len(), 2, "{t:?}");
        assert!(t[0].ends_with("end"));
    }

    #[test]
    fn linhas_e_cursor() {
        let sql = "select 1;\n\nselect 2;\nselect 3;";
        let c = dividir(sql, Dialeto::Postgres);
        assert_eq!(c.iter().map(|x| x.linha).collect::<Vec<_>>(), vec![1, 3, 4]);
        assert_eq!(comando_em(&c, 0), Some(0));
        assert_eq!(comando_em(&c, 9), Some(0)); // logo depois do ';'
        assert_eq!(comando_em(&c, 12), Some(1));
        assert_eq!(comando_em(&c, sql.len()), Some(2));
        assert_eq!(comando_em(&[], 3), None);
    }

    #[test]
    fn classificacao() {
        assert!(devolve_linhas("  -- c\n select 1", Dialeto::Oracle));
        assert!(devolve_linhas(
            "(select 1) union (select 2)",
            Dialeto::Postgres
        ));
        assert!(!devolve_linhas("insert into t values (1)", Dialeto::Oracle));
        assert_eq!(
            escrita_sem_where("delete from t", Dialeto::Oracle),
            Some("DELETE")
        );
        assert_eq!(
            escrita_sem_where("update t set a=1 where b=2", Dialeto::Oracle),
            None
        );
        assert_eq!(
            escrita_sem_where(
                "update t set a=(select max(x) from y where z=1)",
                Dialeto::Oracle
            ),
            Some("UPDATE")
        );
        assert!(eh_escrita("drop table t", Dialeto::Oracle));
        assert!(!eh_escrita("select 1", Dialeto::Oracle));
        assert!(!eh_escrita("explain select 1", Dialeto::Postgres));
    }
}
