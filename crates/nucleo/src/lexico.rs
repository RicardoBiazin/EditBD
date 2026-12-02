//! Tokenizador SQL único: serve ao destaque, ao divisor de scripts e ao
//! autocompletar. Não valida a sintaxe: só separa texto, comentário, número,
//! identificador, palavra-chave e símbolo, respeitando as particularidades
//! de cada banco (`$$` do PostgreSQL, `q'[...]'` do Oracle, `[x]` do SQL Server).

use crate::dialeto::Dialeto;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tipo {
    Espaco,
    Comentario,
    Texto,
    Numero,
    Identificador,
    Palavra,
    Operador,
    Pontuacao,
}

/// Faixa `[ini, fim)` em bytes dentro do texto original.
#[derive(Clone, Copy, Debug)]
pub struct Token {
    pub tipo: Tipo,
    pub ini: usize,
    pub fim: usize,
}

impl Token {
    pub fn texto<'a>(&self, sql: &'a str) -> &'a str {
        &sql[self.ini..self.fim]
    }
}

pub fn tokenizar(sql: &str, d: Dialeto) -> Vec<Token> {
    let mut v = Vec::with_capacity(sql.len() / 4 + 4);
    let mut pos = 0;
    while pos < sql.len() {
        let t = proximo(sql, pos, d);
        pos = t.fim;
        v.push(t);
    }
    v
}

fn eh_inicio_ident(c: char, d: Dialeto) -> bool {
    c.is_alphabetic()
        || c == '_'
        || (matches!(d, Dialeto::SqlServer | Dialeto::MySql) && c == '@')
        || (d == Dialeto::SqlServer && c == '#')
}

fn eh_corpo_ident(c: char, d: Dialeto) -> bool {
    c.is_alphanumeric()
        || c == '_'
        || c == '$'
        || (matches!(d, Dialeto::Oracle | Dialeto::SqlServer) && c == '#')
        || (d == Dialeto::SqlServer && c == '@')
}

/// Lê um token a partir de `pos` (que precisa estar numa fronteira de caractere).
pub fn proximo(sql: &str, pos: usize, d: Dialeto) -> Token {
    let resto = &sql[pos..];
    let mut it = resto.char_indices();
    let (_, c) = it.next().expect("proximo chamado no fim do texto");
    let tok = |tipo: Tipo, len: usize| Token {
        tipo,
        ini: pos,
        fim: pos + len,
    };
    let c2 = resto[c.len_utf8()..].chars().next();

    if c.is_whitespace() {
        let len = resto
            .char_indices()
            .find(|(_, ch)| !ch.is_whitespace())
            .map(|(i, _)| i)
            .unwrap_or(resto.len());
        return tok(Tipo::Espaco, len);
    }

    // Comentário de linha.
    if (c == '-' && c2 == Some('-')) || (c == '#' && d == Dialeto::MySql) {
        let len = resto.find('\n').unwrap_or(resto.len());
        return tok(Tipo::Comentario, len);
    }
    // Comentário de bloco (aninhado só no PostgreSQL).
    if c == '/' && c2 == Some('*') {
        let b = resto.as_bytes();
        let mut i = 2;
        let mut nivel = 1;
        while i < b.len() {
            if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                nivel -= 1;
                i += 2;
                if nivel == 0 || d != Dialeto::Postgres {
                    break;
                }
            } else if d == Dialeto::Postgres && b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                nivel += 1;
                i += 2;
            } else {
                i += 1;
            }
        }
        return tok(Tipo::Comentario, i.min(resto.len()));
    }

    if c == '\'' {
        let barra = d == Dialeto::MySql;
        return tok(Tipo::Texto, fim_texto(resto, 1, barra));
    }
    if c == '"' {
        let tipo = if d == Dialeto::MySql {
            Tipo::Texto
        } else {
            Tipo::Identificador
        };
        let len = if d == Dialeto::MySql {
            fim_texto_aspas(resto, '"', true)
        } else {
            fim_texto_aspas(resto, '"', false)
        };
        return tok(tipo, len);
    }
    if c == '`' && d == Dialeto::MySql {
        return tok(Tipo::Identificador, fim_texto_aspas(resto, '`', false));
    }
    if c == '[' && d == Dialeto::SqlServer {
        let b = resto.as_bytes();
        let mut i = 1;
        while i < b.len() {
            if b[i] == b']' {
                if b.get(i + 1) == Some(&b']') {
                    i += 2;
                    continue;
                }
                i += 1;
                break;
            }
            if b[i] == b'\n' {
                break;
            }
            i += 1;
        }
        return tok(Tipo::Identificador, i.min(resto.len()));
    }

    // PostgreSQL: $$ ... $$ e $tag$ ... $tag$ (e $1 como parâmetro).
    if c == '$' && d == Dialeto::Postgres {
        if let Some(len) = dolar_aberto(resto) {
            let marca = &resto[..len];
            let fim = resto[len..]
                .find(marca)
                .map(|i| len + i + len)
                .unwrap_or(resto.len());
            return tok(Tipo::Texto, fim);
        }
        let n = resto[1..]
            .find(|ch: char| !ch.is_ascii_digit())
            .map(|i| i + 1)
            .unwrap_or(resto.len());
        return tok(Tipo::Identificador, n.max(1));
    }

    if c.is_ascii_digit() || (c == '.' && c2.is_some_and(|x| x.is_ascii_digit())) {
        return tok(Tipo::Numero, fim_numero(resto));
    }

    if eh_inicio_ident(c, d) {
        // `@@var` no MySQL e no SQL Server.
        let mut fim = if c == '@' && c2 == Some('@') {
            c.len_utf8() + 1
        } else {
            c.len_utf8()
        };
        for ch in resto[fim..].chars() {
            if eh_corpo_ident(ch, d) {
                fim += ch.len_utf8();
            } else {
                break;
            }
        }
        let palavra = &resto[..fim];
        let seguinte = resto[fim..].chars().next();

        // Prefixos de literal: N'..', E'..', X'..', B'..'.
        if seguinte == Some('\'') && palavra.len() == 1 && "NnEeXxBb".contains(palavra) {
            let barra = d == Dialeto::MySql
                || (d == Dialeto::Postgres && (palavra == "E" || palavra == "e"));
            return tok(Tipo::Texto, fim + fim_texto(&resto[fim..], 1, barra));
        }
        // Oracle: q'[...]' e nq'[...]'.
        if d == Dialeto::Oracle
            && seguinte == Some('\'')
            && (palavra.eq_ignore_ascii_case("q") || palavra.eq_ignore_ascii_case("nq"))
            && let Some(extra) = fim_q_oracle(&resto[fim..])
        {
            return tok(Tipo::Texto, fim + extra);
        }
        let tipo = if d
            .palavras_chave()
            .contains(palavra.to_ascii_uppercase().as_str())
        {
            Tipo::Palavra
        } else {
            Tipo::Identificador
        };
        return tok(tipo, fim);
    }

    let len = c.len_utf8();
    match c {
        '+' | '-' | '*' | '/' | '%' | '<' | '>' | '=' | '!' | '|' | '&' | '^' | '~' => {
            tok(Tipo::Operador, len)
        }
        _ => tok(Tipo::Pontuacao, len),
    }
}

/// Fim de um texto entre aspas simples; `ini` é a posição logo após a abertura.
fn fim_texto(resto: &str, ini: usize, barra: bool) -> usize {
    let b = resto.as_bytes();
    let mut i = ini;
    while i < b.len() {
        match b[i] {
            b'\\' if barra => i += 2,
            b'\'' => {
                if b.get(i + 1) == Some(&b'\'') {
                    i += 2;
                } else {
                    return i + 1;
                }
            }
            _ => i += 1,
        }
    }
    resto.len()
}

fn fim_texto_aspas(resto: &str, aspa: char, barra: bool) -> usize {
    let b = resto.as_bytes();
    let a = aspa as u8;
    let mut i = 1;
    while i < b.len() {
        if b[i] == b'\\' && barra {
            i += 2;
        } else if b[i] == a {
            if b.get(i + 1) == Some(&a) {
                i += 2;
            } else {
                return i + 1;
            }
        } else {
            i += 1;
        }
    }
    resto.len()
}

fn fim_numero(resto: &str) -> usize {
    let b = resto.as_bytes();
    if b.len() > 1 && b[0] == b'0' && (b[1] == b'x' || b[1] == b'X') {
        let mut i = 2;
        while i < b.len() && b[i].is_ascii_hexdigit() {
            i += 1;
        }
        return i;
    }
    let mut i = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i < b.len() && b[i] == b'.' && b.get(i + 1) != Some(&b'.') {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        if j < b.len() && b[j].is_ascii_digit() {
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            i = j;
        }
    }
    i
}

/// `$$` ou `$tag$` no início: devolve o tamanho da marca de abertura.
fn dolar_aberto(resto: &str) -> Option<usize> {
    let b = resto.as_bytes();
    let mut i = 1;
    if i < b.len() && (b[i].is_ascii_alphabetic() || b[i] == b'_') {
        while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
            i += 1;
        }
    }
    (b.get(i) == Some(&b'$')).then_some(i + 1)
}

/// Depois de `q`: `'[ ... ]'`. Devolve o tamanho incluindo a aspa de abertura e fechamento.
fn fim_q_oracle(resto: &str) -> Option<usize> {
    let mut it = resto[1..].chars();
    let abre = it.next()?;
    if abre.is_whitespace() || abre == '\'' {
        return None;
    }
    let fecha = match abre {
        '[' => ']',
        '(' => ')',
        '{' => '}',
        '<' => '>',
        o => o,
    };
    let corpo = 1 + abre.len_utf8();
    let alvo = format!("{fecha}'");
    match resto[corpo..].find(&alvo) {
        Some(i) => Some(corpo + i + alvo.len()),
        None => Some(resto.len()),
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn tipos(sql: &str, d: Dialeto) -> Vec<(Tipo, String)> {
        tokenizar(sql, d)
            .into_iter()
            .filter(|t| t.tipo != Tipo::Espaco)
            .map(|t| (t.tipo, t.texto(sql).to_string()))
            .collect()
    }

    #[test]
    fn cobre_o_texto_inteiro_sem_buracos() {
        for d in Dialeto::TODOS {
            let sql = "select 'a;b', \"X\" /* c */ from t -- fim\nwhere a=1.5e3;";
            let toks = tokenizar(sql, d);
            let mut pos = 0;
            for t in &toks {
                assert_eq!(t.ini, pos);
                pos = t.fim;
            }
            assert_eq!(pos, sql.len());
        }
    }

    #[test]
    fn texto_com_aspas_duplas_e_ponto_e_virgula() {
        let t = tipos("select 'it''s;ok' from t", Dialeto::Postgres);
        assert_eq!(t[1], (Tipo::Texto, "'it''s;ok'".to_string()));
    }

    #[test]
    fn mysql_barra_invertida_escapa_aspa() {
        let t = tipos(r"select 'a\'b;' x", Dialeto::MySql);
        assert_eq!(t[1].0, Tipo::Texto);
        assert_eq!(t[1].1, r"'a\'b;'");
        assert_eq!(t[2].1, "x");
    }

    #[test]
    fn postgres_dolar() {
        let t = tipos("do $$ begin x; end $$; select 1", Dialeto::Postgres);
        assert_eq!(t[1], (Tipo::Texto, "$$ begin x; end $$".to_string()));
        let t = tipos("select $f$a $$ b$f$", Dialeto::Postgres);
        assert_eq!(t[1].1, "$f$a $$ b$f$");
        let t = tipos("select $1", Dialeto::Postgres);
        assert_eq!(t[1], (Tipo::Identificador, "$1".to_string()));
    }

    #[test]
    fn oracle_q_literal() {
        let t = tipos("select q'[it's ; ok]' from dual", Dialeto::Oracle);
        assert_eq!(t[1], (Tipo::Texto, "q'[it's ; ok]'".to_string()));
        assert_eq!(t[2].1, "from");
    }

    #[test]
    fn sqlserver_colchetes() {
        let t = tipos("select [a b], [c]]d] from t", Dialeto::SqlServer);
        assert_eq!(t[1], (Tipo::Identificador, "[a b]".to_string()));
        assert_eq!(t[3], (Tipo::Identificador, "[c]]d]".to_string()));
    }

    #[test]
    fn comentarios() {
        let t = tipos("a -- x\nb /* y */ c", Dialeto::Oracle);
        assert_eq!(t.len(), 5);
        assert_eq!(t[1].0, Tipo::Comentario);
        assert_eq!(t[3].0, Tipo::Comentario);
        let t = tipos("a /* x /* y */ z */ b", Dialeto::Postgres);
        assert_eq!(t.len(), 3);
        let t = tipos("a # x\nb", Dialeto::MySql);
        assert_eq!(t[1].0, Tipo::Comentario);
    }

    #[test]
    fn numeros_e_palavras() {
        let t = tipos("select 1.5, .5, 0xFF, 1e-3 from t", Dialeto::MySql);
        assert_eq!(t[0].0, Tipo::Palavra);
        assert_eq!(t[1], (Tipo::Numero, "1.5".to_string()));
        assert_eq!(t[3], (Tipo::Numero, ".5".to_string()));
        assert_eq!(t[5], (Tipo::Numero, "0xFF".to_string()));
        assert_eq!(t[7], (Tipo::Numero, "1e-3".to_string()));
    }

    #[test]
    fn texto_nao_terminado_vai_ate_o_fim() {
        let t = tipos("select 'abc", Dialeto::Sqlite);
        assert_eq!(t[1], (Tipo::Texto, "'abc".to_string()));
    }

    #[test]
    fn utf8_no_identificador() {
        let t = tipos("select ação from tabela", Dialeto::Postgres);
        assert_eq!(t[1], (Tipo::Identificador, "ação".to_string()));
    }
}
