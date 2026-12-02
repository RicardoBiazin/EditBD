//! Formatador de SQL: palavras reservadas em maiúsculas, uma cláusula por
//! linha, itens da lista um por linha, `AND`/`OR` e `JOIN` alinhados e
//! subconsultas recuadas.
//!
//! Só mexe em espaço em branco e na caixa das palavras reservadas. Depois de
//! formatar cada comando, confere que os tokens são os mesmos de antes; se não
//! forem, devolve o comando como estava. Blocos PL/SQL, procedures, funções e
//! gatilhos não são reformatados.

use crate::dialeto::Dialeto;
use crate::divisor::dividir;
use crate::lexico::{Tipo, tokenizar};
use crate::sintaxe::{Classe, classificar};

const RECUO: &str = "    ";

/// Comandos que o formatador sabe reformatar.
const COMANDOS_FORMATADOS: &[&str] = &[
    "SELECT", "WITH", "INSERT", "UPDATE", "DELETE", "MERGE", "CREATE", "REPLACE", "VALUES",
];

/// Operadores de dois ou três símbolos que não podem ser separados.
const COMPOSTOS: &[&str] = &[
    "<=", ">=", "<>", "!=", "||", "=>", "==", "->", "->>", "**", "<<", ">>", "::", ":=", "&&",
    "!<", "!>", "<=>",
];

/// Formata o script inteiro: cada comando é reformatado e o que fica entre
/// eles (`;`, `/`, `GO`, linhas em branco, comentários) é mantido.
pub fn formatar_script(sql: &str, d: Dialeto) -> String {
    let cmds = dividir(sql, d);
    let mut out = String::with_capacity(sql.len() + sql.len() / 4);
    let mut ate = 0;
    for (n, c) in cmds.iter().enumerate() {
        let vao = &sql[ate..c.ini];
        if n > 0 && !vao.contains('\n') {
            // "a; b" na mesma linha: cada comando começa na sua própria linha.
            out.push_str(vao.trim_end_matches([' ', '\t']));
            out.push('\n');
        } else {
            out.push_str(vao);
        }
        out.push_str(&formatar_comando(&sql[c.ini..c.fim], d));
        ate = c.fim;
    }
    out.push_str(&sql[ate..]);
    out
}

/// Formata um comando. Devolve o texto original se não souber formatar com segurança.
pub fn formatar_comando(sql: &str, d: Dialeto) -> String {
    match tentar_formatar(sql, d) {
        Some(f) if mesmos_tokens(sql, &f, d) => f,
        _ => sql.to_string(),
    }
}

/// Os dois textos têm os mesmos tokens (ignorando espaço e a caixa das palavras)?
fn mesmos_tokens(a: &str, b: &str, d: Dialeto) -> bool {
    let chave = |s: &str| -> Vec<String> {
        tokenizar(s, d)
            .into_iter()
            .filter(|t| t.tipo != Tipo::Espaco)
            .map(|t| {
                let x = t.texto(s);
                match t.tipo {
                    Tipo::Palavra | Tipo::Identificador if !x.starts_with(['"', '`', '[']) => {
                        x.to_ascii_uppercase()
                    }
                    _ => x.to_string(),
                }
            })
            .collect()
    };
    chave(a) == chave(b)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cl {
    Nenhuma,
    Select,
    From,
    Where,
    Group,
    Order,
    Having,
    Set,
    Values,
    On,
    With,
    Outra,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tp {
    /// Nível de comando: nível zero ou dentro de uma subconsulta.
    Sub,
    /// Parênteses comuns (chamada de função, lista do `IN`...).
    Normal,
    /// `CREATE TABLE t ( ... )`: uma definição por linha.
    Criacao,
}

struct Nivel {
    tp: Tp,
    base: usize,
    cl: Cl,
    caso: usize,
    between: bool,
}

struct It<'a> {
    tipo: Tipo,
    classe: Classe,
    texto: &'a str,
    ini: usize,
    fim: usize,
    nl_antes: bool,
    unario: bool,
    /// Maiúsculas, só para palavras e identificadores sem aspas.
    up: String,
}

impl It<'_> {
    fn nome_sem_aspas(&self) -> bool {
        matches!(self.tipo, Tipo::Palavra | Tipo::Identificador)
            && !self.texto.starts_with(['"', '`', '['])
    }

    fn eh_comentario(&self) -> bool {
        self.tipo == Tipo::Comentario
    }

    fn eh_comentario_de_linha(&self) -> bool {
        self.eh_comentario() && (self.texto.starts_with("--") || self.texto.starts_with('#'))
    }
}

fn itens<'a>(sql: &'a str, d: Dialeto) -> Vec<It<'a>> {
    let mut v: Vec<It<'a>> = Vec::new();
    let mut nl = false;
    for (t, c) in classificar(sql, d) {
        if t.tipo == Tipo::Espaco {
            if t.texto(sql).contains('\n') {
                nl = true;
            }
            continue;
        }
        let texto = t.texto(sql);
        let up = if matches!(t.tipo, Tipo::Palavra | Tipo::Identificador) {
            texto.to_ascii_uppercase()
        } else {
            String::new()
        };
        v.push(It {
            tipo: t.tipo,
            classe: c,
            texto,
            ini: t.ini,
            fim: t.fim,
            nl_antes: nl && !v.is_empty(),
            unario: false,
            up,
        });
        nl = false;
    }
    // Junta os símbolos colados que formam um operador (<=, ||, ::...).
    let mut j: Vec<It<'a>> = Vec::with_capacity(v.len());
    for t in v {
        if let Some(a) = j.last_mut()
            && a.fim == t.ini
            && matches!(a.tipo, Tipo::Operador | Tipo::Pontuacao)
            && matches!(t.tipo, Tipo::Operador | Tipo::Pontuacao)
            && matches!(a.texto.chars().next(), Some(c) if !"(),.;[]".contains(c))
            && COMPOSTOS.contains(&&sql[a.ini..t.fim])
        {
            a.fim = t.fim;
            a.texto = &sql[a.ini..t.fim];
            if a.texto == "::" {
                a.classe = Classe::Pontuacao;
            }
            continue;
        }
        j.push(t);
    }
    // Sinal unário: `-` ou `+` depois de abre-parênteses, vírgula, operador ou palavra.
    for k in 0..j.len() {
        if j[k].tipo == Tipo::Operador && matches!(j[k].texto, "-" | "+" | "~") {
            let unario = match k.checked_sub(1).map(|p| &j[p]) {
                None => true,
                Some(p) => {
                    matches!(p.texto, "(" | ",")
                        || p.tipo == Tipo::Operador
                        || matches!(
                            p.classe,
                            Classe::Comando | Classe::Clausula | Classe::Logico
                        )
                }
            };
            j[k].unario = unario;
        }
    }
    j
}

struct Saida {
    s: String,
    /// Só há o recuo na linha atual.
    inicio: bool,
    /// Recuo (em níveis) da linha atual.
    ind: usize,
}

impl Saida {
    fn quebrar(&mut self, ind: usize) {
        while self.s.ends_with(' ') {
            self.s.pop();
        }
        if !self.s.is_empty() && !self.s.ends_with('\n') {
            self.s.push('\n');
        }
        for _ in 0..ind {
            self.s.push_str(RECUO);
        }
        self.ind = ind;
        self.inicio = true;
    }

    fn escrever(&mut self, txt: &str, espaco: bool) {
        if !self.inicio && espaco {
            self.s.push(' ');
        }
        self.s.push_str(txt);
        self.inicio = false;
    }
}

/// Espaço entre dois tokens vizinhos na mesma linha.
fn espaco_entre(a: &It, t: &It) -> bool {
    if matches!(t.texto, "," | ")" | ";" | "." | "::" | "[" | "]") {
        return false;
    }
    if matches!(a.texto, "(" | "." | "::" | "[") {
        return false;
    }
    if a.classe == Classe::Parametro && a.texto == ":" {
        return false;
    }
    if t.texto == "(" {
        return !matches!(a.classe, Classe::Funcao | Classe::Tipo);
    }
    if a.unario {
        return false;
    }
    true
}

fn eh_comando_procedural(its: &[It]) -> bool {
    let ups: Vec<&str> = its
        .iter()
        .filter(|t| !t.eh_comentario())
        .take(8)
        .map(|t| t.up.as_str())
        .collect();
    let primeira = ups.first().copied().unwrap_or("");
    if !COMANDOS_FORMATADOS.contains(&primeira) {
        return true;
    }
    matches!(primeira, "CREATE")
        && ups.iter().skip(1).any(|w| {
            matches!(
                *w,
                "PROCEDURE"
                    | "FUNCTION"
                    | "PACKAGE"
                    | "TRIGGER"
                    | "TYPE"
                    | "EVENT"
                    | "ROUTINE"
                    | "LIBRARY"
                    | "JAVA"
                    | "OPERATOR"
                    | "DOMAIN"
                    | "RULE"
                    | "EXTENSION"
                    | "SEQUENCE"
                    | "SCHEMA"
                    | "DATABASE"
                    | "USER"
                    | "ROLE"
            )
        })
}

fn ind_conteudo(n: &Nivel) -> usize {
    match n.cl {
        Cl::Select
        | Cl::From
        | Cl::Where
        | Cl::Group
        | Cl::Order
        | Cl::Having
        | Cl::Set
        | Cl::Values => n.base + 1,
        Cl::On => n.base + 2,
        Cl::With | Cl::Nenhuma | Cl::Outra => n.base,
    }
}

fn tentar_formatar(sql: &str, d: Dialeto) -> Option<String> {
    let its = itens(sql, d);
    if its.is_empty() || sql.len() > 2 * 1024 * 1024 || eh_comando_procedural(&its) {
        return None;
    }
    let stmt1 = its
        .iter()
        .find(|t| !t.eh_comentario())
        .map(|t| t.up.clone())
        .unwrap_or_default();
    let tem_table = its.iter().any(|t| t.up == "TABLE" && t.nome_sem_aspas());

    let mut o = Saida {
        s: String::with_capacity(sql.len() * 2),
        inicio: true,
        ind: 0,
    };
    let mut pilha = vec![Nivel {
        tp: Tp::Sub,
        base: 0,
        cl: Cl::Nenhuma,
        caso: 0,
        between: false,
    }];
    // Quebra de linha que vale antes do próximo token (que não seja comentário na mesma linha).
    let mut pend: Option<usize> = None;
    // A cláusula recém-aberta quer o conteúdo na linha de baixo.
    let mut conteudo_na_linha_de_baixo = false;
    let mut anterior: Option<usize> = None;
    let mut primeiro_escrito = false;

    for (i, t) in its.iter().enumerate() {
        // ---- comentários ----
        if t.eh_comentario() {
            if t.nl_antes {
                if let Some(ind) = pend.take() {
                    o.quebrar(ind);
                } else if !o.inicio {
                    let n = pilha.last().expect("pilha nunca vazia");
                    o.quebrar(if conteudo_na_linha_de_baixo {
                        ind_conteudo(n)
                    } else {
                        o.ind
                    });
                }
                o.escrever(t.texto, true);
            } else {
                o.escrever(t.texto, true);
            }
            if t.eh_comentario_de_linha() {
                pend = pend.or(Some(o.ind));
            }
            primeiro_escrito = true;
            continue;
        }

        let prox_up = its
            .get(i + 1)
            .filter(|x| !x.eh_comentario())
            .map(|x| x.up.as_str())
            .unwrap_or("");
        let ant_up = anterior.map(|a| its[a].up.as_str()).unwrap_or("");
        let n_idx = pilha.len() - 1;
        let eh_kw = t.nome_sem_aspas()
            && matches!(
                t.classe,
                Classe::Comando | Classe::Clausula | Classe::Logico | Classe::Constante
            );
        let up = t.up.as_str();

        // ---- cláusulas ----
        let mut quebra_ind: Option<usize> = None;
        let mut nova_cl: Option<(Cl, bool)> = None;
        if eh_kw && pilha[n_idx].tp == Tp::Sub && pilha[n_idx].caso == 0 {
            let base = pilha[n_idx].base;
            let cl_atual = pilha[n_idx].cl;
            match up {
                "SELECT" => nova_cl = Some((Cl::Select, true)),
                "FROM" if ant_up == "DELETE" => {}
                "FROM" if ant_up == "DISTINCT" => {}
                "FROM" => nova_cl = Some((Cl::From, true)),
                "WHERE" => nova_cl = Some((Cl::Where, true)),
                "HAVING" => nova_cl = Some((Cl::Having, true)),
                "GROUP" if prox_up == "BY" => nova_cl = Some((Cl::Group, true)),
                "ORDER" if prox_up == "BY" => nova_cl = Some((Cl::Order, true)),
                "UNION" | "INTERSECT" | "EXCEPT" | "MINUS" | "LIMIT" | "OFFSET" | "FETCH"
                | "RETURNING" | "WINDOW" | "QUALIFY" => nova_cl = Some((Cl::Outra, false)),
                "FOR" if prox_up == "UPDATE" => nova_cl = Some((Cl::Outra, false)),
                "CONNECT" | "START" if matches!(prox_up, "BY" | "WITH") => {
                    nova_cl = Some((Cl::Outra, false))
                }
                "VALUES" => nova_cl = Some((Cl::Values, false)),
                "SET" if stmt1 == "UPDATE" => nova_cl = Some((Cl::Set, true)),
                "USING" if stmt1 == "MERGE" => nova_cl = Some((Cl::Outra, false)),
                "WHEN" if stmt1 == "MERGE" => nova_cl = Some((Cl::Outra, false)),
                "WITH" if !primeiro_escrito => nova_cl = Some((Cl::With, false)),
                "ON" if matches!(cl_atual, Cl::From | Cl::On) => {
                    nova_cl = Some((Cl::On, false));
                    quebra_ind = Some(base + 2);
                }
                "ON" if stmt1 == "MERGE" => nova_cl = Some((Cl::Where, false)),
                "JOIN" | "INNER" | "LEFT" | "RIGHT" | "FULL" | "CROSS" | "NATURAL" | "OUTER"
                    if matches!(cl_atual, Cl::From | Cl::On)
                        && !matches!(
                            ant_up,
                            "INNER" | "LEFT" | "RIGHT" | "FULL" | "CROSS" | "NATURAL" | "OUTER"
                        ) =>
                {
                    nova_cl = Some((Cl::From, false));
                    quebra_ind = Some(base + 1);
                }
                _ => {}
            }
            if let Some((cl, _)) = nova_cl {
                if quebra_ind.is_none() && primeiro_escrito {
                    quebra_ind = Some(base);
                }
                pilha[n_idx].cl = cl;
                pilha[n_idx].between = false;
            }
        }

        // AND/OR: uma condição por linha.
        if quebra_ind.is_none()
            && eh_kw
            && matches!(up, "AND" | "OR")
            && pilha[n_idx].tp == Tp::Sub
            && pilha[n_idx].caso == 0
            && matches!(pilha[n_idx].cl, Cl::Where | Cl::Having | Cl::On)
        {
            if up == "AND" && pilha[n_idx].between {
                pilha[n_idx].between = false;
            } else {
                quebra_ind = Some(ind_conteudo(&pilha[n_idx]));
            }
        }
        if eh_kw && up == "BETWEEN" {
            pilha[n_idx].between = true;
        }
        if eh_kw && up == "CASE" {
            pilha[n_idx].caso += 1;
        }
        if eh_kw && up == "END" && pilha[n_idx].caso > 0 {
            pilha[n_idx].caso -= 1;
        }

        // ---- conteúdo logo depois de SELECT/FROM/WHERE... ----
        if conteudo_na_linha_de_baixo && nova_cl.is_none() {
            let pula = matches!(
                up,
                "BY" | "ALL" | "DISTINCT" | "UNIQUE" | "TOP" | "SIBLINGS"
            ) && t.nome_sem_aspas()
                || (ant_up == "TOP" && t.tipo == Tipo::Numero);
            if !pula {
                conteudo_na_linha_de_baixo = false;
                pend = Some(ind_conteudo(&pilha[n_idx]));
            }
        }

        // ---- vírgula ----
        if t.tipo == Tipo::Pontuacao && t.texto == "," {
            if let Some(ind) = pend.take() {
                o.quebrar(ind);
            }
            o.escrever(",", false);
            let n = &pilha[n_idx];
            pend = match n.tp {
                Tp::Criacao => Some(n.base),
                Tp::Sub => match n.cl {
                    Cl::Select | Cl::Set | Cl::Group | Cl::Order | Cl::From | Cl::Values => {
                        Some(ind_conteudo(n))
                    }
                    Cl::With => Some(n.base),
                    _ => None,
                },
                Tp::Normal => None,
            };
            anterior = Some(i);
            primeiro_escrito = true;
            continue;
        }

        // Aplica quebras: a pedida por este token vale mais que a pendente.
        let ind_quebra = match quebra_ind {
            Some(x) => {
                pend = None;
                Some(x)
            }
            None => pend.take(),
        };
        let texto_saida: String = if t.nome_sem_aspas()
            && (eh_kw
                || t.classe == Classe::Tipo
                || (t.classe == Classe::Funcao && t.tipo == Tipo::Palavra))
        {
            t.up.clone()
        } else {
            t.texto.to_string()
        };

        if t.tipo == Tipo::Pontuacao && t.texto == ")" && pilha.len() > 1 {
            let n = pilha.pop().expect("pilha com mais de um nível");
            pend = None;
            if matches!(n.tp, Tp::Sub | Tp::Criacao) {
                o.quebrar(n.base.saturating_sub(1));
                o.escrever(")", false);
            } else {
                o.escrever(")", false);
            }
            anterior = Some(i);
            primeiro_escrito = true;
            continue;
        }

        if let Some(ind) = ind_quebra {
            o.quebrar(ind);
        }
        let espaco = anterior.map(|a| espaco_entre(&its[a], t)).unwrap_or(false);
        o.escrever(&texto_saida, espaco);

        if t.tipo == Tipo::Pontuacao && t.texto == "(" {
            let sub = matches!(prox_up, "SELECT" | "WITH");
            let criacao = !sub
                && stmt1 == "CREATE"
                && tem_table
                && pilha[n_idx].tp == Tp::Sub
                && pilha.len() == 1
                && anterior.is_some_and(|a| its[a].classe == Classe::Tabela);
            if sub || criacao {
                let base = o.ind + 1;
                pilha.push(Nivel {
                    tp: if sub { Tp::Sub } else { Tp::Criacao },
                    base,
                    cl: Cl::Nenhuma,
                    caso: 0,
                    between: false,
                });
                pend = Some(base);
            } else {
                pilha.push(Nivel {
                    tp: Tp::Normal,
                    base: o.ind,
                    cl: Cl::Nenhuma,
                    caso: 0,
                    between: false,
                });
            }
        }

        if let Some((_, conteudo_embaixo)) = nova_cl {
            conteudo_na_linha_de_baixo = conteudo_embaixo;
        }
        anterior = Some(i);
        primeiro_escrito = true;
    }

    let mut s = o.s;
    while s.ends_with([' ', '\n', '\r', '\t']) {
        s.pop();
    }
    Some(s)
}

#[cfg(test)]
mod testes {
    use super::*;

    fn f(sql: &str, d: Dialeto) -> String {
        formatar_comando(sql, d)
    }

    #[test]
    fn select_com_join_e_where() {
        let sql = "select ba.nome, ba.handle as ba_handle, bc.codigoantigo from BENNER_SAUDE.sam_beneficiario ba \
                   join BENNER_SAUDE.sam_beneficiario bc on bc.matricula = ba.matricula and bc.datacancelamento < sysdate - 75 \
                   where ba.datacancelamento is null and ba.dataprimeiraadesao between sysdate and sysdate+10 order by ba.nome desc";
        let esperado = "SELECT
    ba.nome,
    ba.handle AS ba_handle,
    bc.codigoantigo
FROM
    BENNER_SAUDE.sam_beneficiario ba
    JOIN BENNER_SAUDE.sam_beneficiario bc
        ON bc.matricula = ba.matricula
        AND bc.datacancelamento < SYSDATE - 75
WHERE
    ba.datacancelamento IS NULL
    AND ba.dataprimeiraadesao BETWEEN SYSDATE AND SYSDATE + 10
ORDER BY
    ba.nome DESC";
        assert_eq!(f(sql, Dialeto::Oracle), esperado);
    }

    #[test]
    fn between_nao_quebra_o_and() {
        let r = f(
            "select 1 from t where a between 1 and 2 and b = 3",
            Dialeto::Postgres,
        );
        assert!(r.contains("a BETWEEN 1 AND 2\n    AND b = 3"), "{r}");
    }

    #[test]
    fn subconsulta_recuada() {
        let r = f(
            "select a from t where id in (select id from u where x = 1) and y = 2",
            Dialeto::Postgres,
        );
        let esperado = "SELECT
    a
FROM
    t
WHERE
    id IN (
        SELECT
            id
        FROM
            u
        WHERE
            x = 1
    )
    AND y = 2";
        assert_eq!(r, esperado);
    }

    #[test]
    fn funcoes_e_listas_ficam_na_linha() {
        let r = f(
            "select count(*), coalesce(a, b), x::int from t where c in (1,2,3)",
            Dialeto::Postgres,
        );
        assert!(
            r.contains("COUNT(*),\n    coalesce(a, b),\n    x::INT"),
            "{r}"
        );
        assert!(r.contains("c IN (1, 2, 3)"), "{r}");
    }

    #[test]
    fn insert_update_delete() {
        let r = f(
            "insert into t(a,b) values (1,'x'),(2,'y')",
            Dialeto::Postgres,
        );
        assert_eq!(r, "INSERT INTO t (a, b)\nVALUES (1, 'x'),\n    (2, 'y')");
        let r = f("update t set a=1, b=2 where id=3", Dialeto::MySql);
        assert_eq!(r, "UPDATE t\nSET\n    a = 1,\n    b = 2\nWHERE\n    id = 3");
        let r = f("delete from t where id=3", Dialeto::Sqlite);
        assert_eq!(r, "DELETE FROM t\nWHERE\n    id = 3");
    }

    #[test]
    fn create_table_uma_coluna_por_linha() {
        let r = f(
            "create table t (id number(10) not null, nome varchar2(30) default 'x', primary key (id))",
            Dialeto::Oracle,
        );
        let esperado = "CREATE TABLE t (
    id NUMBER(10) NOT NULL,
    nome VARCHAR2(30) DEFAULT 'x',
    PRIMARY KEY (id)
)";
        assert_eq!(r, esperado);
    }

    #[test]
    fn cte_union_e_distinct() {
        let r = f(
            "with x as (select 1 a from dual), y as (select 2 a from dual) select distinct a from x union all select a from y",
            Dialeto::Oracle,
        );
        let esperado = "WITH x AS (
    SELECT
        1 a
    FROM
        dual
),
y AS (
    SELECT
        2 a
    FROM
        dual
)
SELECT DISTINCT
    a
FROM
    x
UNION ALL
SELECT
    a
FROM
    y";
        assert_eq!(r, esperado);
    }

    #[test]
    fn comentarios_ficam_onde_estavam() {
        let r = f(
            "select a, -- primeira\n b /* x */ from t\n -- sozinho\n where a = 1",
            Dialeto::Postgres,
        );
        assert!(r.contains("a, -- primeira\n    b /* x */"), "{r}");
        assert!(
            r.contains("t\n-- sozinho\nWHERE") || r.contains("t\n    -- sozinho"),
            "{r}"
        );
    }

    #[test]
    fn operadores_compostos_e_sinais() {
        let r = f(
            "select * from t where a<=1 and b<>2 and c=-5 and d||e = 'x'",
            Dialeto::Postgres,
        );
        assert!(r.contains("a <= 1"), "{r}");
        assert!(r.contains("b <> 2"), "{r}");
        assert!(r.contains("c = -5"), "{r}");
        assert!(r.contains("d || e = 'x'"), "{r}");
    }

    #[test]
    fn nao_mexe_em_plsql_nem_procedures() {
        let bloco = "begin\n  null;\nend";
        assert_eq!(f(bloco, Dialeto::Oracle), bloco);
        let proc = "create or replace procedure p is begin null; end";
        assert_eq!(f(proc, Dialeto::Oracle), proc);
        let drop = "drop   table   t";
        assert_eq!(f(drop, Dialeto::Oracle), drop);
    }

    #[test]
    fn script_mantem_separadores_e_blank_lines() {
        let sql = "select 1 from dual;\n\n-- depois\nselect 2 from dual;\n";
        let r = formatar_script(sql, Dialeto::Oracle);
        assert_eq!(
            r,
            "SELECT\n    1\nFROM\n    dual;\n\n-- depois\nSELECT\n    2\nFROM\n    dual;\n"
        );
    }

    #[test]
    fn idempotente_e_sem_perder_tokens() {
        let casos: &[(&str, Dialeto)] = &[
            (
                "select a.x, b.y from t a left outer join u b on a.i=b.i and (a.j = 1 or a.k=2) where not exists (select 1 from v where v.i = a.i) group by a.x, b.y having count(*) > 1 order by 1",
                Dialeto::Oracle,
            ),
            (
                "select top 10 [a b], @p from dbo.t with (nolock) where x = @p",
                Dialeto::SqlServer,
            ),
            (
                "select `a`, ifnull(b, 0) from t where c like 'x%' limit 5 offset 10",
                Dialeto::MySql,
            ),
            (
                "select a::text, b->>'k' from t where c = $1 and d is distinct from e",
                Dialeto::Postgres,
            ),
            (
                "select case when a > 1 and b < 2 then 'x' else 'y' end as z from t",
                Dialeto::Sqlite,
            ),
            (
                "merge into t using s on (t.i = s.i) when matched then update set t.a = s.a when not matched then insert (i) values (s.i)",
                Dialeto::Oracle,
            ),
            ("select * from a, b where a.i = b.i(+)", Dialeto::Oracle),
            (
                "select a from t where x = :nome and y = :1",
                Dialeto::Oracle,
            ),
            ("select extract(year from d) from t", Dialeto::Postgres),
            (
                "select sum(x) over (partition by a order by b) from t",
                Dialeto::Postgres,
            ),
        ];
        for (sql, d) in casos {
            let a = formatar_comando(sql, *d);
            assert_ne!(a, *sql, "não formatou: {sql}");
            assert!(mesmos_tokens(sql, &a, *d), "tokens diferentes: {sql}\n{a}");
            let b = formatar_comando(&a, *d);
            assert_eq!(a, b, "não é idempotente: {sql}");
        }
    }

    #[test]
    fn comandos_na_mesma_linha_ganham_linha_propria() {
        let f = formatar_script("select 1; select 2", Dialeto::Sqlite);
        assert!(
            f.contains(
                ";
SELECT"
            ),
            "{f}"
        );
    }
}
