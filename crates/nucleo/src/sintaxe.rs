//! Classifica cada token do SQL pelo papel que ele tem (comando, cláusula,
//! função, tabela, coluna...). Serve ao destaque colorido e ao formatador.
//!
//! Não é um analisador completo: olha o token anterior, o seguinte e se a
//! posição é a de uma tabela (depois de `FROM`, `JOIN`, `INTO`...). Erra pouco
//! e nunca falha: no pior caso um nome ganha a cor de outro papel.

use crate::dialeto::Dialeto;
use crate::lexico::{Tipo, Token, tokenizar};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Classe {
    Espaco,
    Comentario,
    Texto,
    Numero,
    Operador,
    Pontuacao,
    /// SELECT, INSERT, UPDATE, CREATE, BEGIN...
    Comando,
    /// FROM, WHERE, JOIN, GROUP BY, AS... e as demais palavras reservadas.
    Clausula,
    /// AND, OR, NOT, IN, LIKE, BETWEEN, CASE, WHEN...
    Logico,
    /// NULL, TRUE, FALSE, DEFAULT.
    Constante,
    /// VARCHAR2, NUMBER, INT, DATE...
    Tipo,
    /// COUNT(...), NVL(...), SYSDATE...
    Funcao,
    Tabela,
    Coluna,
    /// Alias ou schema antes do ponto (`ba.` em `ba.nome`) e o alias declarado.
    Qualificador,
    /// `:nome`, `:1`, `@var`, `$1`, `?`.
    Parametro,
}

const COMANDO: &[&str] = &[
    "SELECT",
    "INSERT",
    "UPDATE",
    "DELETE",
    "MERGE",
    "CREATE",
    "ALTER",
    "DROP",
    "TRUNCATE",
    "GRANT",
    "REVOKE",
    "BEGIN",
    "DECLARE",
    "EXEC",
    "EXECUTE",
    "CALL",
    "COMMIT",
    "ROLLBACK",
    "SAVEPOINT",
    "EXPLAIN",
    "WITH",
    "USE",
    "RENAME",
    "COMMENT",
    "ANALYZE",
    "VACUUM",
    "DESCRIBE",
    "SHOW",
    "PRAGMA",
    "LOCK",
    "REPLACE",
];

const LOGICO: &[&str] = &[
    "AND", "OR", "NOT", "IN", "BETWEEN", "LIKE", "ILIKE", "RLIKE", "REGEXP", "IS", "EXISTS", "ANY",
    "ALL", "SOME", "CASE", "WHEN", "THEN", "ELSE", "END", "ESCAPE", "ISNULL", "NOTNULL",
];

const CONSTANTE: &[&str] = &["NULL", "TRUE", "FALSE", "DEFAULT", "UNKNOWN"];

const TIPOS: &[&str] = &[
    "INT",
    "INTEGER",
    "BIGINT",
    "SMALLINT",
    "TINYINT",
    "MEDIUMINT",
    "SERIAL",
    "BIGSERIAL",
    "SMALLSERIAL",
    "DECIMAL",
    "NUMERIC",
    "NUMBER",
    "FLOAT",
    "REAL",
    "DOUBLE",
    "MONEY",
    "SMALLMONEY",
    "BIT",
    "BOOLEAN",
    "BOOL",
    "CHAR",
    "VARCHAR",
    "VARCHAR2",
    "NCHAR",
    "NVARCHAR",
    "NVARCHAR2",
    "TEXT",
    "NTEXT",
    "CLOB",
    "NCLOB",
    "BLOB",
    "BYTEA",
    "BINARY",
    "VARBINARY",
    "RAW",
    "LONG",
    "DATE",
    "TIME",
    "TIMESTAMP",
    "DATETIME",
    "DATETIME2",
    "SMALLDATETIME",
    "DATETIMEOFFSET",
    "INTERVAL",
    "UUID",
    "UNIQUEIDENTIFIER",
    "JSON",
    "JSONB",
    "XML",
    "IMAGE",
    "ROWID",
    "UROWID",
    "BINARY_FLOAT",
    "BINARY_DOUBLE",
    "PLS_INTEGER",
    "SIGNED",
    "UNSIGNED",
];

/// Tipos que aceitam `(tamanho)` logo depois.
const TIPOS_PAREN: &[&str] = &[
    "CHAR",
    "VARCHAR",
    "VARCHAR2",
    "NCHAR",
    "NVARCHAR",
    "NVARCHAR2",
    "NUMBER",
    "NUMERIC",
    "DECIMAL",
    "FLOAT",
    "BINARY",
    "VARBINARY",
    "RAW",
    "TIMESTAMP",
    "TIME",
    "DATETIME2",
    "DATETIMEOFFSET",
    "INTERVAL",
    "BIT",
    "INT",
    "INTEGER",
    "BIGINT",
    "SMALLINT",
    "TINYINT",
];

/// Palavras de comando/cláusula que viram função quando vêm com `(`.
const AMBIGUAS: &[&str] = &[
    "LEFT", "RIGHT", "REPLACE", "TRUNCATE", "INSERT", "IF", "MOD", "DATE",
];

/// Palavras que continuam sendo palavras mesmo antes de um `(`.
const ESTRUTURAL: &[&str] = &[
    "FROM",
    "WHERE",
    "HAVING",
    "ON",
    "USING",
    "VALUES",
    "AS",
    "IN",
    "SET",
    "JOIN",
    "UNION",
    "INTERSECT",
    "EXCEPT",
    "MINUS",
    "OVER",
    "PARTITION",
    "BY",
    "TABLE",
    "INTO",
    "DISTINCT",
    "RETURNING",
    "THEN",
    "ELSE",
    "CHECK",
    "PRIMARY",
    "KEY",
    "UNIQUE",
    "REFERENCES",
    "CONSTRAINT",
    "FOREIGN",
    "INDEX",
    "VIEW",
    "GROUP",
    "ORDER",
    "LIMIT",
    "OFFSET",
    "FETCH",
    "WINDOW",
    "WITHIN",
    "CONNECT",
    "START",
    "PRIOR",
    "ADD",
    "MODIFY",
    "COLUMN",
    "INNER",
    "LEFT",
    "RIGHT",
    "FULL",
    "CROSS",
    "NATURAL",
    "OUTER",
    "TOP",
    "FOR",
    "OF",
    "ESCAPE",
    "ROW",
    "ROWS",
    "ONLY",
    "FIRST",
    "NEXT",
    "SIBLINGS",
    "TO",
    "REPLACE",
];

const FUNCAO_SEM_PAREN: &[&str] = &[
    "SYSDATE",
    "SYSTIMESTAMP",
    "CURRENT_DATE",
    "CURRENT_TIMESTAMP",
    "CURRENT_TIME",
    "LOCALTIME",
    "LOCALTIMESTAMP",
    "USER",
    "CURRENT_USER",
    "SESSION_USER",
    "SYSTEM_USER",
    "SYSDATETIME",
    "SYSDATETIMEOFFSET",
    "SYSUTCDATETIME",
    "GETDATE",
    "NOW",
    "ROWNUM",
    "LEVEL",
    "UID",
];

/// Palavras depois das quais vem o nome de uma tabela.
fn abre_tabela(up: &str, anterior: &str) -> bool {
    match up {
        "FROM" => anterior != "DISTINCT",
        "JOIN" | "INTO" | "TABLE" | "REFERENCES" | "VIEW" => true,
        "UPDATE" => anterior != "FOR",
        _ => false,
    }
}

/// Palavras que encerram a lista de tabelas de um `FROM`.
fn fecha_from(up: &str) -> bool {
    matches!(
        up,
        "WHERE"
            | "GROUP"
            | "ORDER"
            | "HAVING"
            | "UNION"
            | "INTERSECT"
            | "EXCEPT"
            | "MINUS"
            | "LIMIT"
            | "ON"
            | "USING"
            | "SET"
            | "SELECT"
            | "FETCH"
            | "CONNECT"
            | "START"
            | "WINDOW"
            | "QUALIFY"
            | "VALUES"
            | "RETURNING"
            | "OFFSET"
    )
}

/// Palavras que podem aparecer entre o gatilho e o nome da tabela.
fn pula_antes_de_tabela(up: &str) -> bool {
    matches!(
        up,
        "ONLY"
            | "IF"
            | "NOT"
            | "EXISTS"
            | "LATERAL"
            | "TABLE"
            | "TEMP"
            | "TEMPORARY"
            | "UNLOGGED"
            | "GLOBAL"
            | "LOCAL"
            | "OR"
            | "REPLACE"
    )
}

fn em(lista: &[&str], up: &str) -> bool {
    lista.contains(&up)
}

fn eh_nome(t: &Token) -> bool {
    matches!(t.tipo, Tipo::Palavra | Tipo::Identificador)
}

fn entre_aspas(txt: &str) -> bool {
    txt.starts_with(['"', '`', '['])
}

#[derive(Default)]
struct Estado {
    esperando_tabela: bool,
    apos_tabela: bool,
    apos_as: bool,
    em_from: bool,
    from_nivel: usize,
    /// Cada `(` aberto: foi precedido por função ou tipo?
    parenteses: Vec<bool>,
}

/// Classifica todos os tokens de `sql` (inclusive espaços e comentários).
pub fn classificar(sql: &str, d: Dialeto) -> Vec<(Token, Classe)> {
    let toks = tokenizar(sql, d);
    let mut saida: Vec<(Token, Classe)> = Vec::with_capacity(toks.len());
    // Índices dos tokens que não são espaço nem comentário.
    let sig: Vec<usize> = toks
        .iter()
        .enumerate()
        .filter(|(_, t)| !matches!(t.tipo, Tipo::Espaco | Tipo::Comentario))
        .map(|(i, _)| i)
        .collect();
    let mut pos_sig = vec![usize::MAX; toks.len()];
    for (k, &i) in sig.iter().enumerate() {
        pos_sig[i] = k;
    }
    let txt = |k: usize| toks[sig[k]].texto(sql);

    let mut st = Estado::default();
    let mut proximo_param = false;
    let mut anterior_up = String::new();

    for (i, t) in toks.iter().enumerate() {
        let simples = match t.tipo {
            Tipo::Espaco => Some(Classe::Espaco),
            Tipo::Comentario => Some(Classe::Comentario),
            Tipo::Texto => Some(Classe::Texto),
            Tipo::Numero => Some(Classe::Numero),
            Tipo::Operador => Some(Classe::Operador),
            _ => None,
        };
        let k = pos_sig[i];
        if k == usize::MAX {
            saida.push((*t, simples.unwrap_or(Classe::Espaco)));
            continue;
        }
        let texto = t.texto(sql);
        let anterior = (k > 0).then(|| txt(k - 1));
        let seguinte = (k + 1 < sig.len()).then(|| txt(k + 1));
        let ant_ponto = anterior == Some(".");
        let seg_ponto = seguinte == Some(".");
        let seg_paren = seguinte == Some("(");

        // Parâmetros: `:nome`, `:1`, `?`.
        if t.tipo == Tipo::Pontuacao {
            let classe = match texto {
                ":" => {
                    let colado = k + 1 < sig.len() && toks[sig[k + 1]].ini == t.fim;
                    let prox_dois_pontos = seguinte == Some(":") && colado;
                    let ant_dois_pontos =
                        anterior == Some(":") && k > 0 && toks[sig[k - 1]].fim == t.ini;
                    if !prox_dois_pontos
                        && !ant_dois_pontos
                        && colado
                        && matches!(
                            toks[sig[k + 1]].tipo,
                            Tipo::Identificador | Tipo::Numero | Tipo::Palavra
                        )
                    {
                        proximo_param = true;
                        Classe::Parametro
                    } else {
                        Classe::Pontuacao
                    }
                }
                "?" => Classe::Parametro,
                _ => Classe::Pontuacao,
            };
            match texto {
                "(" => {
                    let func = k > 0
                        && matches!(
                            saida
                                .iter()
                                .rev()
                                .find(|(x, _)| !matches!(x.tipo, Tipo::Espaco | Tipo::Comentario)),
                            Some((_, Classe::Funcao | Classe::Tipo))
                        );
                    st.parenteses.push(func);
                    st.esperando_tabela = false;
                    st.apos_tabela = false;
                    st.apos_as = false;
                }
                ")" => {
                    st.parenteses.pop();
                    st.apos_tabela = false;
                    st.apos_as = false;
                }
                "," => {
                    st.apos_tabela = false;
                    st.apos_as = false;
                    if st.em_from && st.parenteses.len() == st.from_nivel {
                        st.esperando_tabela = true;
                    }
                }
                "." => {}
                _ => {
                    st.apos_tabela = false;
                }
            }
            saida.push((*t, classe));
            continue;
        }
        if let Some(mut c) = simples {
            if proximo_param && t.tipo == Tipo::Numero {
                proximo_param = false;
                c = Classe::Parametro;
            }
            if t.tipo == Tipo::Operador {
                st.apos_tabela = false;
            }
            saida.push((*t, c));
            continue;
        }

        // Daqui em diante: palavra reservada ou identificador.
        let up = texto.to_ascii_uppercase();
        let sem_aspas = !entre_aspas(texto);
        let eh_palavra = t.tipo == Tipo::Palavra;

        if proximo_param {
            proximo_param = false;
            saida.push((*t, Classe::Parametro));
            continue;
        }
        if texto.starts_with('@') || (texto.starts_with('$') && texto.len() > 1) {
            saida.push((*t, Classe::Parametro));
            continue;
        }

        // `x::tipo`
        let depois_de_cast = k >= 2
            && txt(k - 1) == ":"
            && txt(k - 2) == ":"
            && toks[sig[k - 1]].ini == toks[sig[k - 2]].fim;
        if depois_de_cast && sem_aspas && !ant_ponto {
            saida.push((*t, Classe::Tipo));
            anterior_up = up;
            continue;
        }

        let classe = if ant_ponto {
            // Continuação de `a.b` / `a.b.c`.
            if seg_ponto {
                Classe::Qualificador
            } else if st.esperando_tabela {
                st.esperando_tabela = false;
                st.apos_tabela = true;
                Classe::Tabela
            } else if seg_paren {
                Classe::Funcao
            } else {
                Classe::Coluna
            }
        } else if seg_ponto && eh_nome(t) {
            Classe::Qualificador
        } else if st.esperando_tabela && !(eh_palavra && pula_antes_de_tabela(&up)) {
            st.esperando_tabela = false;
            st.apos_tabela = true;
            Classe::Tabela
        } else if st.apos_as && eh_nome(t) && !seg_paren {
            st.apos_as = false;
            st.apos_tabela = false;
            Classe::Qualificador
        } else if st.apos_tabela && t.tipo == Tipo::Identificador && !seg_paren {
            st.apos_tabela = false;
            Classe::Qualificador
        } else if eh_palavra || (sem_aspas && em(TIPOS, &up)) {
            let c = classe_de_palavra(
                &up,
                eh_palavra,
                seg_paren,
                anterior.is_some_and(|a| {
                    a == ")"
                        || a.chars()
                            .next()
                            .is_some_and(|c| c.is_alphanumeric() || c == '_')
                }),
            );
            // Efeitos nos estados.
            let em_funcao = st.parenteses.last().copied().unwrap_or(false);
            st.apos_tabela = false;
            st.apos_as = eh_palavra && up == "AS" && !em_funcao;
            if eh_palavra && abre_tabela(&up, &anterior_up) && !em_funcao {
                st.esperando_tabela = true;
                if up == "FROM" {
                    st.em_from = true;
                    st.from_nivel = st.parenteses.len();
                } else if up != "JOIN" {
                    st.em_from = false;
                }
            } else if eh_palavra && fecha_from(&up) {
                st.em_from = false;
            }
            c
        } else if seg_paren {
            st.apos_tabela = false;
            Classe::Funcao
        } else if seguinte.is_some_and(|s| s.eq_ignore_ascii_case("as"))
            && k + 2 < sig.len()
            && txt(k + 2) == "("
        {
            // `nome AS (` : CTE.
            Classe::Tabela
        } else {
            st.apos_tabela = false;
            Classe::Coluna
        };
        anterior_up = up;
        saida.push((*t, classe));
    }
    saida
}

fn classe_de_palavra(up: &str, eh_palavra: bool, seg_paren: bool, depois_de_nome: bool) -> Classe {
    if eh_palavra {
        if em(LOGICO, up) {
            return Classe::Logico;
        }
        if em(CONSTANTE, up) {
            return Classe::Constante;
        }
        if seg_paren && em(AMBIGUAS, up) && !em(TIPOS_PAREN, up) {
            return Classe::Funcao;
        }
        if em(COMANDO, up) {
            return Classe::Comando;
        }
        if em(TIPOS, up) && (!seg_paren || em(TIPOS_PAREN, up)) {
            return Classe::Tipo;
        }
        if em(FUNCAO_SEM_PAREN, up) || (seg_paren && !em(ESTRUTURAL, up)) {
            return Classe::Funcao;
        }
        return Classe::Clausula;
    }
    // Identificador comum cujo nome é de um tipo: só é tipo depois de outro nome (DDL, CAST).
    if em(TIPOS, up) && depois_de_nome && (!seg_paren || em(TIPOS_PAREN, up)) {
        Classe::Tipo
    } else if seg_paren {
        Classe::Funcao
    } else {
        Classe::Coluna
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    /// Classes dos tokens que não são espaço, junto do texto.
    fn classes(sql: &str, d: Dialeto) -> Vec<(String, Classe)> {
        classificar(sql, d)
            .into_iter()
            .filter(|(t, _)| t.tipo != Tipo::Espaco)
            .map(|(t, c)| (t.texto(sql).to_string(), c))
            .collect()
    }

    fn de(sql: &str, d: Dialeto, palavra: &str) -> Classe {
        classes(sql, d)
            .into_iter()
            .find(|(t, _)| t.eq_ignore_ascii_case(palavra))
            .unwrap_or_else(|| panic!("sem '{palavra}' em {sql}"))
            .1
    }

    #[test]
    fn select_basico_oracle() {
        let sql = "SELECT ba.nome, COUNT(*) FROM BENNER.sam_ben ba JOIN outra bc ON bc.id = ba.id \
                   WHERE ba.x IS NULL AND ba.d = SYSDATE - 75";
        let o = Dialeto::Oracle;
        assert_eq!(de(sql, o, "SELECT"), Classe::Comando);
        assert_eq!(de(sql, o, "ba"), Classe::Qualificador);
        assert_eq!(de(sql, o, "nome"), Classe::Coluna);
        assert_eq!(de(sql, o, "COUNT"), Classe::Funcao);
        assert_eq!(de(sql, o, "FROM"), Classe::Clausula);
        assert_eq!(de(sql, o, "BENNER"), Classe::Qualificador);
        assert_eq!(de(sql, o, "sam_ben"), Classe::Tabela);
        assert_eq!(de(sql, o, "outra"), Classe::Tabela);
        assert_eq!(de(sql, o, "bc"), Classe::Qualificador);
        assert_eq!(de(sql, o, "AND"), Classe::Logico);
        assert_eq!(de(sql, o, "IS"), Classe::Logico);
        assert_eq!(de(sql, o, "NULL"), Classe::Constante);
        assert_eq!(de(sql, o, "SYSDATE"), Classe::Funcao);
        assert_eq!(de(sql, o, "75"), Classe::Numero);
    }

    #[test]
    fn alias_de_coluna_e_de_tabela_com_as() {
        let sql = "select a.x as total from t as a";
        assert_eq!(de(sql, Dialeto::Postgres, "total"), Classe::Qualificador);
        // O `a` depois de `AS` na tabela também é alias.
        let v = classes(sql, Dialeto::Postgres);
        assert_eq!(v.last().unwrap().1, Classe::Qualificador);
        assert_eq!(v[v.len() - 3].1, Classe::Tabela);
    }

    #[test]
    fn lista_de_tabelas_com_virgula() {
        let sql = "select * from a x, b y where x.i = y.i";
        let v = classes(sql, Dialeto::MySql);
        let c = |n: &str| v.iter().find(|(t, _)| t == n).unwrap().1;
        assert_eq!(c("a"), Classe::Tabela);
        assert_eq!(c("b"), Classe::Tabela);
        assert_eq!(c("x"), Classe::Qualificador);
    }

    #[test]
    fn tipos_e_ddl() {
        let sql = "create table t (id number(10), nome varchar2(30) default 'x', d date)";
        let o = Dialeto::Oracle;
        assert_eq!(de(sql, o, "table"), Classe::Clausula);
        assert_eq!(de(sql, o, "t"), Classe::Tabela);
        assert_eq!(de(sql, o, "id"), Classe::Coluna);
        assert_eq!(de(sql, o, "number"), Classe::Tipo);
        assert_eq!(de(sql, o, "varchar2"), Classe::Tipo);
        assert_eq!(de(sql, o, "date"), Classe::Tipo);
        assert_eq!(de(sql, o, "default"), Classe::Constante);
    }

    #[test]
    fn parametros_e_cast() {
        let o = Dialeto::Oracle;
        let v = classes("select * from t where a = :nome and b = :1", o);
        assert!(v.iter().filter(|(_, c)| *c == Classe::Parametro).count() >= 4);
        let v = classes("select x::int, y from t", Dialeto::Postgres);
        assert_eq!(v.iter().find(|(t, _)| t == "int").unwrap().1, Classe::Tipo);
        // `::` não é parâmetro.
        assert!(v.iter().all(|(t, c)| t != ":" || *c == Classe::Pontuacao));
        let v = classes("select @x, ?", Dialeto::SqlServer);
        assert_eq!(v[1].1, Classe::Parametro);
    }

    #[test]
    fn extract_from_nao_abre_tabela() {
        let sql = "select extract(year from d.criado) from t";
        let v = classes(sql, Dialeto::Postgres);
        assert_eq!(
            v.iter().find(|(t, _)| t == "criado").unwrap().1,
            Classe::Coluna
        );
        assert_eq!(v.iter().find(|(t, _)| t == "t").unwrap().1, Classe::Tabela);
    }

    #[test]
    fn cte_e_funcao_ambigua() {
        let sql = "with x as (select left(a, 2) from t) select * from x";
        let v = classes(sql, Dialeto::SqlServer);
        assert_eq!(
            v.iter().find(|(t, _)| t == "left").unwrap().1,
            Classe::Funcao
        );
        assert_eq!(v.iter().find(|(t, _)| t == "x").unwrap().1, Classe::Tabela);
        assert_eq!(v[0].1, Classe::Comando);
    }

    #[test]
    fn cobre_o_texto_inteiro() {
        let sql = "select 'a' /* c */, \"X\" -- fim\nfrom t";
        let v = classificar(sql, Dialeto::Postgres);
        let junto: String = v.iter().map(|(t, _)| t.texto(sql)).collect();
        assert_eq!(junto, sql);
    }
}
