//! Autocompletar: palavras-chave do dialeto, tabelas, colunas das tabelas
//! que o comando já cita e colunas por `alias.` ou `tabela.`.

use crate::dialeto::Dialeto;
use crate::divisor::{comando_em, dividir};
use crate::lexico::{Tipo, tokenizar};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TipoItem {
    Coluna,
    Tabela,
    Schema,
    Palavra,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// O que será inserido (já com aspas quando o nome exige).
    pub texto: String,
    pub tipo: TipoItem,
    /// De onde vem: a tabela de uma coluna, o schema de uma tabela.
    pub detalhe: String,
}

#[derive(Clone, Debug)]
pub struct Sugestoes {
    /// Posição (em bytes) onde começa a palavra que será substituída.
    pub inicio: usize,
    pub itens: Vec<Item>,
}

/// O que o autocompletar sabe do banco conectado.
pub trait Catalogo {
    /// Todas as tabelas e views: `(schema, nome)`.
    fn tabelas(&self) -> Vec<(Option<String>, String)>;
    /// Colunas de uma tabela, se já foram carregadas.
    fn colunas(&self, schema: Option<&str>, tabela: &str) -> Option<Vec<String>>;
}

const MAX_ITENS: usize = 14;

fn eh_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$' || c == '#'
}

fn eh_aspa(c: char) -> bool {
    matches!(c, '"' | '`' | '[' | ']')
}

/// O nome precisa de aspas para ser usado em SQL do dialeto?
pub fn precisa_aspas(d: Dialeto, nome: &str) -> bool {
    if nome.is_empty() {
        return true;
    }
    let simples = nome.chars().enumerate().all(|(i, c)| {
        c == '_'
            || c.is_ascii_alphabetic()
            || (i > 0 && (c.is_ascii_digit() || c == '$' || c == '#'))
    });
    if !simples {
        return true;
    }
    if d.palavras_chave()
        .contains(nome.to_ascii_uppercase().as_str())
    {
        return true;
    }
    match d {
        // PostgreSQL guarda em minúsculas: maiúsculas só existem se foram criadas com aspas.
        Dialeto::Postgres => nome.chars().any(|c| c.is_ascii_uppercase()),
        // Oracle guarda em maiúsculas.
        Dialeto::Oracle => nome.chars().any(|c| c.is_ascii_lowercase()),
        _ => false,
    }
}

fn citar_se_preciso(d: Dialeto, nome: &str) -> String {
    if precisa_aspas(d, nome) {
        d.citar(nome)
    } else {
        nome.to_string()
    }
}

fn sem_aspas(s: &str) -> String {
    s.trim_matches(eh_aspa).to_string()
}

#[derive(Default)]
struct Referencias {
    /// alias (minúsculo) -> (schema, tabela)
    por_alias: HashMap<String, (Option<String>, String)>,
    /// tabelas citadas no comando, na ordem, com o alias quando há.
    tabelas: Vec<(Option<String>, String, Option<String>)>,
}

/// Lê `FROM/JOIN/UPDATE/INTO tabela [AS] alias [, outra alias]` do comando.
fn referencias(cmd: &str, d: Dialeto) -> Referencias {
    let toks: Vec<_> = tokenizar(cmd, d)
        .into_iter()
        .filter(|t| !matches!(t.tipo, Tipo::Espaco | Tipo::Comentario))
        .collect();
    let mut r = Referencias::default();
    let txt = |i: usize| toks[i].texto(cmd);
    let mut i = 0;
    let mut ultimo_kw = String::new();
    while i < toks.len() {
        let t = &toks[i];
        let up = txt(i).to_ascii_uppercase();
        let abre_ref = matches!(t.tipo, Tipo::Palavra | Tipo::Identificador)
            && matches!(up.as_str(), "FROM" | "JOIN" | "UPDATE" | "INTO");
        let virgula_de_from = t.tipo == Tipo::Pontuacao && txt(i) == "," && ultimo_kw == "FROM";
        if abre_ref || virgula_de_from {
            if abre_ref {
                ultimo_kw = up;
            }
            i += 1;
            // nome [. nome]
            let Some(t1) = toks.get(i) else { break };
            if !matches!(t1.tipo, Tipo::Identificador | Tipo::Palavra) {
                continue;
            }
            let mut schema: Option<String> = None;
            let mut nome = sem_aspas(txt(i));
            i += 1;
            if i + 1 < toks.len()
                && txt(i) == "."
                && matches!(toks[i + 1].tipo, Tipo::Identificador | Tipo::Palavra)
            {
                schema = Some(nome);
                nome = sem_aspas(txt(i + 1));
                i += 2;
            }
            // [AS] alias
            if i < toks.len() && txt(i).eq_ignore_ascii_case("as") {
                i += 1;
            }
            let mut alias = None;
            if let Some(ta) = toks.get(i)
                && ta.tipo == Tipo::Identificador
            {
                alias = Some(sem_aspas(txt(i)));
                r.por_alias.insert(
                    sem_aspas(txt(i)).to_lowercase(),
                    (schema.clone(), nome.clone()),
                );
                i += 1;
            }
            r.tabelas.push((schema, nome, alias));
            continue;
        }
        i += 1;
    }
    r
}

fn combina(candidato: &str, prefixo: &str) -> bool {
    candidato
        .to_lowercase()
        .starts_with(&prefixo.to_lowercase())
}

/// Gera sugestões para o texto `sql` com o cursor em `cursor` (byte).
/// `forcar` (Ctrl+Espaço) sugere mesmo sem nada digitado.
pub fn sugerir(
    sql: &str,
    cursor: usize,
    d: Dialeto,
    cat: &dyn Catalogo,
    forcar: bool,
) -> Option<Sugestoes> {
    if cursor > sql.len() || !sql.is_char_boundary(cursor) {
        return None;
    }
    // Dentro de texto ou comentário não se completa.
    for t in tokenizar(sql, d) {
        if matches!(t.tipo, Tipo::Texto | Tipo::Comentario) && t.ini < cursor && cursor <= t.fim {
            return None;
        }
        if t.ini >= cursor {
            break;
        }
    }

    let antes = &sql[..cursor];
    let inicio = antes
        .char_indices()
        .rev()
        .take_while(|(_, c)| eh_ident(*c))
        .last()
        .map(|(i, _)| i)
        .unwrap_or(cursor);
    let prefixo = &sql[inicio..cursor];

    // Qualificador: `algo.` logo antes da palavra.
    let qual = if sql[..inicio].ends_with('.') {
        let ate = inicio - 1;
        let ini_q = sql[..ate]
            .char_indices()
            .rev()
            .take_while(|(_, c)| eh_ident(*c) || eh_aspa(*c))
            .last()
            .map(|(i, _)| i)
            .unwrap_or(ate);
        let q = sem_aspas(&sql[ini_q..ate]);
        // `schema.tabela.` : qualificador de dois níveis.
        let schema = if sql[..ini_q].ends_with('.') {
            let a2 = ini_q - 1;
            let i2 = sql[..a2]
                .char_indices()
                .rev()
                .take_while(|(_, c)| eh_ident(*c) || eh_aspa(*c))
                .last()
                .map(|(i, _)| i)
                .unwrap_or(a2);
            Some(sem_aspas(&sql[i2..a2]))
        } else {
            None
        };
        (!q.is_empty()).then_some((schema, q))
    } else {
        None
    };

    if qual.is_none() && prefixo.chars().count() < 2 && !forcar {
        return None;
    }

    // Comando em que o cursor está.
    let cmds = dividir(sql, d);
    let cmd = comando_em(&cmds, cursor)
        .map(|i| &sql[cmds[i].ini..cmds[i].fim.max(cursor.min(sql.len()))])
        .unwrap_or("");
    let refs = referencias(cmd, d);

    let mut itens: Vec<Item> = Vec::new();
    let mut ja = std::collections::HashSet::new();
    let mut add = |itens: &mut Vec<Item>, texto: String, tipo: TipoItem, detalhe: String| {
        if ja.insert((texto.to_lowercase(), tipo as u8, detalhe.clone())) {
            itens.push(Item {
                texto,
                tipo,
                detalhe,
            });
        }
    };
    let rotulo = |s: &Option<String>, n: &str| match s {
        Some(s) => format!("{s}.{n}"),
        None => n.to_string(),
    };

    if let Some((sch, q)) = qual {
        let q_lower = q.to_lowercase();
        let alvo = refs.por_alias.get(&q_lower).cloned().or_else(|| {
            // Nome de tabela citado ou conhecido do catálogo.
            let todas = cat.tabelas();
            todas.into_iter().find(|(s, n)| {
                n.eq_ignore_ascii_case(&q)
                    && sch
                        .as_deref()
                        .is_none_or(|x| s.as_deref().is_some_and(|y| y.eq_ignore_ascii_case(x)))
            })
        });
        if let Some((s, n)) = alvo {
            if let Some(cols) = cat.colunas(s.as_deref(), &n) {
                let de = rotulo(&s, &n);
                for c in cols.iter().filter(|c| combina(c, prefixo)) {
                    add(
                        &mut itens,
                        citar_se_preciso(d, c),
                        TipoItem::Coluna,
                        de.clone(),
                    );
                }
            }
        } else {
            // Qualificador é um schema: sugere as tabelas dele.
            for (s, n) in cat.tabelas() {
                if s.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(&q)) && combina(&n, prefixo)
                {
                    add(
                        &mut itens,
                        citar_se_preciso(d, &n),
                        TipoItem::Tabela,
                        s.unwrap_or_default(),
                    );
                }
            }
        }
    } else {
        for (s, n, alias) in &refs.tabelas {
            if let Some(cols) = cat.colunas(s.as_deref(), n) {
                // Com alias: `ba · BENNER.sam_beneficiario`; sem: só a tabela.
                let de = match alias {
                    Some(a) => format!("{a} · {}", rotulo(s, n)),
                    None => rotulo(s, n),
                };
                for c in cols.iter().filter(|c| combina(c, prefixo)) {
                    add(
                        &mut itens,
                        citar_se_preciso(d, c),
                        TipoItem::Coluna,
                        de.clone(),
                    );
                }
            }
        }
        let mut schemas: Vec<String> = Vec::new();
        for (s, n) in cat.tabelas() {
            if combina(&n, prefixo) {
                add(
                    &mut itens,
                    citar_se_preciso(d, &n),
                    TipoItem::Tabela,
                    s.clone().unwrap_or_default(),
                );
            }
            if let Some(s) = s
                && !schemas.iter().any(|x| x == &s)
            {
                schemas.push(s);
            }
        }
        for s in schemas {
            if combina(&s, prefixo) {
                add(
                    &mut itens,
                    citar_se_preciso(d, &s),
                    TipoItem::Schema,
                    String::new(),
                );
            }
        }
        let minuscula = !prefixo.is_empty() && prefixo.chars().all(|c| !c.is_uppercase());
        let mut kws: Vec<&&str> = d
            .palavras_chave()
            .iter()
            .filter(|k| combina(k, prefixo))
            .collect();
        kws.sort();
        for k in kws {
            let t = if minuscula {
                k.to_lowercase()
            } else {
                k.to_string()
            };
            add(&mut itens, t, TipoItem::Palavra, String::new());
        }
    }

    // Uma única sugestão igual ao que já foi digitado não ajuda.
    if itens.len() == 1 && itens[0].texto.eq_ignore_ascii_case(prefixo) {
        return None;
    }
    // Ordem: o que começa igual (diferenciando maiúsculas) primeiro; depois por tipo e tamanho.
    itens.sort_by_key(|i| {
        (
            !i.texto.starts_with(prefixo),
            match i.tipo {
                TipoItem::Coluna => 0,
                TipoItem::Tabela => 1,
                TipoItem::Schema => 2,
                TipoItem::Palavra => 3,
            },
            i.texto.len(),
        )
    });
    itens.truncate(MAX_ITENS);
    if itens.is_empty() {
        None
    } else {
        Some(Sugestoes { inicio, itens })
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    struct Cat;

    impl Catalogo for Cat {
        fn tabelas(&self) -> Vec<(Option<String>, String)> {
            vec![
                (Some("public".into()), "cliente".into()),
                (Some("public".into()), "pedido".into()),
                (Some("vendas".into()), "Produto".into()),
            ]
        }
        fn colunas(&self, _s: Option<&str>, t: &str) -> Option<Vec<String>> {
            match t.to_lowercase().as_str() {
                "cliente" => Some(vec!["id".into(), "nome".into(), "Data Nasc".into()]),
                "pedido" => Some(vec!["id".into(), "cliente_id".into(), "total".into()]),
                _ => None,
            }
        }
    }

    fn textos(s: &Option<Sugestoes>) -> Vec<String> {
        s.as_ref()
            .map(|s| s.itens.iter().map(|i| i.texto.clone()).collect())
            .unwrap_or_default()
    }

    /// Cursor marcado com `|`.
    fn sug(sql: &str, d: Dialeto) -> Option<Sugestoes> {
        let pos = sql.find('|').unwrap();
        let limpo = sql.replace('|', "");
        sugerir(&limpo, pos, d, &Cat, false)
    }

    #[test]
    fn palavra_chave_minuscula_e_maiuscula() {
        let r = sug("sel|", Dialeto::Postgres);
        assert!(textos(&r).contains(&"select".to_string()));
        let r = sug("SEL|", Dialeto::Postgres);
        assert!(textos(&r).contains(&"SELECT".to_string()));
        assert_eq!(r.unwrap().inicio, 0);
    }

    #[test]
    fn nao_sugere_com_uma_letra_so() {
        assert!(sug("s|", Dialeto::Postgres).is_none());
    }

    #[test]
    fn tabelas_do_catalogo() {
        let r = sug("select * from cli|", Dialeto::Postgres);
        assert_eq!(textos(&r)[0], "cliente");
    }

    #[test]
    fn nome_com_maiuscula_no_postgres_leva_aspas() {
        let r = sug("select * from prod|", Dialeto::Postgres);
        assert_eq!(textos(&r)[0], "\"Produto\"");
        let r = sug("select * from prod|", Dialeto::MySql);
        assert_eq!(textos(&r)[0], "Produto");
    }

    #[test]
    fn colunas_por_alias() {
        let r = sug("select c.| from cliente c", Dialeto::Postgres);
        let t = textos(&r);
        assert!(t.contains(&"nome".to_string()), "{t:?}");
        assert!(t.contains(&"\"Data Nasc\"".to_string()), "{t:?}");
        let r = sug(
            "select c.no| from cliente as c where c.id = 1",
            Dialeto::Postgres,
        );
        assert_eq!(textos(&r), vec!["nome"]);
    }

    #[test]
    fn colunas_por_nome_de_tabela_e_join() {
        let r = sug("select cliente.| from cliente", Dialeto::Postgres);
        assert!(textos(&r).contains(&"id".to_string()));
        let r = sug(
            "select p.cli| from cliente c join pedido p on p.cliente_id = c.id",
            Dialeto::Postgres,
        );
        assert_eq!(textos(&r), vec!["cliente_id"]);
    }

    #[test]
    fn colunas_das_tabelas_do_comando_sem_qualificador() {
        let r = sug("select tot| from pedido", Dialeto::Postgres);
        assert_eq!(textos(&r)[0], "total");
        assert_eq!(r.unwrap().itens[0].tipo, TipoItem::Coluna);
    }

    #[test]
    fn schema_ponto_lista_tabelas() {
        // Logo depois do ponto já sugere, sem precisar digitar nada.
        let r = sug("select * from vendas.|", Dialeto::Postgres);
        assert_eq!(textos(&r), vec!["\"Produto\""]);
        let r = sug("select * from public.|", Dialeto::Postgres);
        let mut t = textos(&r);
        t.sort();
        assert_eq!(t, vec!["cliente", "pedido"]);
    }

    #[test]
    fn nao_completa_dentro_de_texto_nem_comentario() {
        assert!(sug("select 'sel|' from t", Dialeto::Postgres).is_none());
        assert!(sug("-- sel|", Dialeto::Postgres).is_none());
        assert!(sug("select 1 /* sel| */", Dialeto::Postgres).is_none());
    }

    #[test]
    fn oracle_maiusculas_sem_aspas() {
        assert!(!precisa_aspas(Dialeto::Oracle, "CLIENTE"));
        assert!(precisa_aspas(Dialeto::Oracle, "Cliente"));
        assert!(!precisa_aspas(Dialeto::Postgres, "cliente"));
        assert!(precisa_aspas(Dialeto::Postgres, "order"));
        assert!(precisa_aspas(Dialeto::MySql, "a b"));
    }

    #[test]
    fn igual_ao_digitado_nao_sugere() {
        assert!(sug("select * from cliente|", Dialeto::Postgres).is_none());
    }

    #[test]
    fn sugestao_diz_de_qual_tabela_vem() {
        // Sem qualificador: o mesmo nome em duas tabelas aparece duas vezes, cada uma com a sua.
        let r = sug(
            "select id| from cliente c join pedido p on p.cliente_id = c.id",
            Dialeto::Postgres,
        )
        .unwrap();
        let ids: Vec<_> = r
            .itens
            .iter()
            .filter(|i| i.texto == "id")
            .map(|i| i.detalhe.as_str())
            .collect();
        assert_eq!(ids, vec!["c · cliente", "p · pedido"]);
        // Com qualificador: a tabela do alias.
        let r = sug("select c.| from public.cliente c", Dialeto::Postgres).unwrap();
        assert!(r.itens.iter().all(|i| i.detalhe == "public.cliente"));
        // Tabela do catálogo: o schema.
        let r = sug("select * from cli|", Dialeto::Postgres).unwrap();
        assert_eq!(r.itens[0].detalhe, "public");
    }
}
