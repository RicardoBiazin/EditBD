//! Geradores de SQL: modelos de SELECT/INSERT/UPDATE/DELETE por tabela,
//! DDL montado do catálogo e INSERTs a partir das linhas de um resultado.

use crate::banco::{Saida, TipoCol};
use crate::dialeto::Dialeto;
use crate::metadados::{ColunaMeta, Objeto};

fn lista_colunas(d: Dialeto, cols: &[ColunaMeta]) -> Vec<String> {
    cols.iter().map(|c| d.citar(&c.nome)).collect()
}

pub fn select_basico(d: Dialeto, o: &Objeto, cols: &[ColunaMeta]) -> String {
    if cols.is_empty() {
        return format!("SELECT *\nFROM {};", o.qualificado(d));
    }
    format!(
        "SELECT\n    {}\nFROM {};",
        lista_colunas(d, cols).join(",\n    "),
        o.qualificado(d)
    )
}

pub fn insert_modelo(d: Dialeto, o: &Objeto, cols: &[ColunaMeta]) -> String {
    let nomes = lista_colunas(d, cols);
    let valores = vec!["NULL"; cols.len()];
    format!(
        "INSERT INTO {} (\n    {}\n) VALUES (\n    {}\n);",
        o.qualificado(d),
        nomes.join(",\n    "),
        valores.join(",\n    ")
    )
}

/// `WHERE` pela chave primária; sem chave, deixa um marcador para o usuário preencher.
fn where_pk(d: Dialeto, cols: &[ColunaMeta]) -> String {
    let mut pk: Vec<&ColunaMeta> = cols.iter().filter(|c| c.pk.is_some()).collect();
    pk.sort_by_key(|c| c.pk);
    if pk.is_empty() {
        return "WHERE /* informe a condição */ 1 = 0".to_string();
    }
    let partes: Vec<String> = pk
        .iter()
        .map(|c| format!("{} = NULL", d.citar(&c.nome)))
        .collect();
    format!("WHERE {}", partes.join("\n  AND "))
}

pub fn update_modelo(d: Dialeto, o: &Objeto, cols: &[ColunaMeta]) -> String {
    let sets: Vec<String> = cols
        .iter()
        .filter(|c| c.pk.is_none())
        .map(|c| format!("{} = NULL", d.citar(&c.nome)))
        .collect();
    let sets = if sets.is_empty() {
        lista_colunas(d, cols)
            .into_iter()
            .map(|c| format!("{c} = NULL"))
            .collect()
    } else {
        sets
    };
    format!(
        "UPDATE {}\nSET {}\n{};",
        o.qualificado(d),
        sets.join(",\n    "),
        where_pk(d, cols)
    )
}

pub fn delete_modelo(d: Dialeto, o: &Objeto, cols: &[ColunaMeta]) -> String {
    format!("DELETE FROM {}\n{};", o.qualificado(d), where_pk(d, cols))
}

/// `CREATE TABLE` montado do catálogo (PostgreSQL, SQL Server e quando não há DDL nativo).
pub fn ddl_montado(d: Dialeto, o: &Objeto, cols: &[ColunaMeta]) -> String {
    let mut linhas: Vec<String> = cols
        .iter()
        .map(|c| {
            format!(
                "    {} {}{}",
                d.citar(&c.nome),
                c.tipo,
                if c.anulavel { "" } else { " NOT NULL" }
            )
        })
        .collect();
    let mut pk: Vec<&ColunaMeta> = cols.iter().filter(|c| c.pk.is_some()).collect();
    pk.sort_by_key(|c| c.pk);
    if !pk.is_empty() {
        let nomes: Vec<String> = pk.iter().map(|c| d.citar(&c.nome)).collect();
        linhas.push(format!("    PRIMARY KEY ({})", nomes.join(", ")));
    }
    format!(
        "CREATE TABLE {} (\n{}\n);",
        o.qualificado(d),
        linhas.join(",\n")
    )
}

fn parece_numero(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty()
        && t.parse::<f64>().is_ok()
        && t.chars().all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '.' | 'e' | 'E'))
        // "007" é código, não número.
        && !(t.len() > 1 && t.starts_with('0') && !t.starts_with("0."))
}

fn data_hora_oracle(v: &str) -> Option<String> {
    let b = v.as_bytes();
    let so_data = b.len() == 10 && b[4] == b'-' && b[7] == b'-';
    let com_hora = b.len() >= 19 && b[4] == b'-' && b[7] == b'-' && b[10] == b' ' && b[13] == b':';
    if so_data {
        Some(format!("DATE '{v}'"))
    } else if com_hora {
        Some(format!("TIMESTAMP '{v}'"))
    } else {
        None
    }
}

fn literal_binario(d: Dialeto, v: &str) -> String {
    let h = v.trim_start_matches("0x").trim_end_matches('…');
    match d {
        Dialeto::Postgres => format!("'\\x{h}'"),
        Dialeto::Oracle => format!("HEXTORAW('{h}')"),
        Dialeto::Sqlite => format!("X'{h}'"),
        _ => format!("0x{h}"),
    }
}

/// Valor de uma célula como literal SQL do dialeto.
pub fn literal(d: Dialeto, tipo: TipoCol, v: &Option<String>) -> String {
    let Some(v) = v else {
        return "NULL".into();
    };
    match tipo {
        TipoCol::Numero if parece_numero(v) => v.trim().to_string(),
        TipoCol::Logico => match v.as_str() {
            "t" | "true" | "TRUE" => "TRUE".into(),
            "f" | "false" | "FALSE" => "FALSE".into(),
            o if parece_numero(o) => o.to_string(),
            o => d.literal_texto(o),
        },
        TipoCol::Binario => literal_binario(d, v),
        TipoCol::DataHora if d == Dialeto::Oracle => {
            data_hora_oracle(v).unwrap_or_else(|| d.literal_texto(v))
        }
        _ => d.literal_texto(v),
    }
}

/// Um `INSERT` por linha do resultado, na tabela `tabela` (já com aspas).
pub fn inserts_do_resultado(d: Dialeto, tabela: &str, s: &Saida) -> String {
    let nomes: Vec<String> = s.colunas.iter().map(|c| d.citar(&c.nome)).collect();
    let mut out = String::new();
    for l in &s.linhas {
        let vals: Vec<String> = s
            .colunas
            .iter()
            .enumerate()
            .map(|(i, c)| literal(d, c.tipo, l.get(i).unwrap_or(&None)))
            .collect();
        out.push_str(&format!(
            "INSERT INTO {tabela} ({}) VALUES ({});\n",
            nomes.join(", "),
            vals.join(", ")
        ));
    }
    out
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::banco::Coluna;
    use crate::metadados::TipoObjeto;

    fn tabela() -> (Objeto, Vec<ColunaMeta>) {
        (
            Objeto {
                schema: Some("public".into()),
                nome: "cliente".into(),
                tipo: TipoObjeto::Tabela,
            },
            vec![
                ColunaMeta {
                    nome: "id".into(),
                    tipo: "integer".into(),
                    anulavel: false,
                    pk: Some(1),
                },
                ColunaMeta {
                    nome: "nome".into(),
                    tipo: "varchar(50)".into(),
                    anulavel: true,
                    pk: None,
                },
            ],
        )
    }

    #[test]
    fn select_insert_update_delete() {
        let (o, c) = tabela();
        let d = Dialeto::Postgres;
        assert_eq!(
            select_basico(d, &o, &c),
            "SELECT\n    \"id\",\n    \"nome\"\nFROM \"public\".\"cliente\";"
        );
        assert!(insert_modelo(d, &o, &c).starts_with("INSERT INTO \"public\".\"cliente\" ("));
        assert_eq!(
            update_modelo(d, &o, &c),
            "UPDATE \"public\".\"cliente\"\nSET \"nome\" = NULL\nWHERE \"id\" = NULL;"
        );
        assert_eq!(
            delete_modelo(d, &o, &c),
            "DELETE FROM \"public\".\"cliente\"\nWHERE \"id\" = NULL;"
        );
    }

    #[test]
    fn aspas_conforme_o_dialeto() {
        let (o, c) = tabela();
        assert!(select_basico(Dialeto::MySql, &o, &c).contains("`public`.`cliente`"));
        assert!(select_basico(Dialeto::SqlServer, &o, &c).contains("[public].[cliente]"));
    }

    #[test]
    fn sem_pk_deixa_marcador_que_nao_apaga_tudo() {
        let (o, mut c) = tabela();
        c[0].pk = None;
        let d = delete_modelo(Dialeto::Oracle, &o, &c);
        assert!(d.contains("WHERE /* informe a condição */ 1 = 0"), "{d}");
    }

    #[test]
    fn ddl_com_pk() {
        let (o, c) = tabela();
        let t = ddl_montado(Dialeto::Postgres, &o, &c);
        assert!(t.contains("\"id\" integer NOT NULL"));
        assert!(t.contains("\"nome\" varchar(50),"));
        assert!(t.contains("PRIMARY KEY (\"id\")"));
    }

    #[test]
    fn literais() {
        let d = Dialeto::Postgres;
        assert_eq!(literal(d, TipoCol::Numero, &None), "NULL");
        assert_eq!(literal(d, TipoCol::Numero, &Some("12.5".into())), "12.5");
        assert_eq!(literal(d, TipoCol::Numero, &Some("007".into())), "'007'");
        assert_eq!(literal(d, TipoCol::Numero, &Some("abc".into())), "'abc'");
        assert_eq!(literal(d, TipoCol::Texto, &Some("it's".into())), "'it''s'");
        assert_eq!(literal(d, TipoCol::Logico, &Some("t".into())), "TRUE");
        assert_eq!(
            literal(
                Dialeto::Oracle,
                TipoCol::DataHora,
                &Some("2026-12-02".into())
            ),
            "DATE '2026-12-02'"
        );
        assert_eq!(
            literal(
                Dialeto::Oracle,
                TipoCol::DataHora,
                &Some("2026-12-02 10:30:00".into())
            ),
            "TIMESTAMP '2026-12-02 10:30:00'"
        );
        assert_eq!(
            literal(Dialeto::MySql, TipoCol::Binario, &Some("0xAB12".into())),
            "0xAB12"
        );
        assert_eq!(
            literal(Dialeto::Sqlite, TipoCol::Binario, &Some("0xAB12".into())),
            "X'AB12'"
        );
        assert_eq!(
            literal(Dialeto::MySql, TipoCol::Texto, &Some("a\\b".into())),
            "'a\\\\b'"
        );
    }

    #[test]
    fn inserts_de_resultado() {
        let s = Saida {
            colunas: vec![
                Coluna {
                    nome: "id".into(),
                    tipo: TipoCol::Numero,
                    tipo_nome: String::new(),
                },
                Coluna {
                    nome: "nome".into(),
                    tipo: TipoCol::Texto,
                    tipo_nome: String::new(),
                },
            ],
            linhas: vec![
                vec![Some("1".into()), Some("Ana d'Ávila".into())],
                vec![Some("2".into()), None],
            ],
            ..Default::default()
        };
        let t = inserts_do_resultado(Dialeto::Postgres, "\"t\"", &s);
        assert_eq!(
            t,
            "INSERT INTO \"t\" (\"id\", \"nome\") VALUES (1, 'Ana d''Ávila');\n\
             INSERT INTO \"t\" (\"id\", \"nome\") VALUES (2, NULL);\n"
        );
    }
}
