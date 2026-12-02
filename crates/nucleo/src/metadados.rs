//! Catálogo de cada banco: tabelas, views, colunas e DDL. As consultas são
//! SQL comum, rodadas pelo próprio `Driver`, então não há código por driver.

use crate::banco::{Celula, Driver, consultar};
use crate::dialeto::Dialeto;
use crate::erro::{Erro, Resultado};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TipoObjeto {
    Tabela,
    Visao,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Objeto {
    pub schema: Option<String>,
    pub nome: String,
    pub tipo: TipoObjeto,
}

impl Objeto {
    /// Nome pronto para usar em SQL, com aspas.
    pub fn qualificado(&self, d: Dialeto) -> String {
        d.citar_qualificado(self.schema.as_deref(), &self.nome)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColunaMeta {
    pub nome: String,
    pub tipo: String,
    pub anulavel: bool,
    /// Posição na chave primária (1, 2...), se a coluna faz parte dela.
    pub pk: Option<u32>,
}

pub fn sql_objetos(d: Dialeto) -> String {
    match d {
        Dialeto::Postgres => "SELECT n.nspname, c.relname, CASE WHEN c.relkind IN ('v','m') THEN 'V' ELSE 'T' END \
             FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE c.relkind IN ('r','p','v','m','f') \
             AND n.nspname NOT IN ('pg_catalog','information_schema') \
             AND n.nspname NOT LIKE 'pg_toast%' AND n.nspname NOT LIKE 'pg_temp%' \
             ORDER BY 1, 2"
            .into(),
        Dialeto::MySql => "SELECT table_schema, table_name, CASE WHEN table_type = 'VIEW' THEN 'V' ELSE 'T' END \
             FROM information_schema.tables \
             WHERE table_schema NOT IN ('mysql','sys','performance_schema','information_schema') \
             ORDER BY 1, 2"
            .into(),
        Dialeto::SqlServer => "SELECT TABLE_SCHEMA, TABLE_NAME, CASE WHEN TABLE_TYPE = 'VIEW' THEN 'V' ELSE 'T' END \
             FROM INFORMATION_SCHEMA.TABLES ORDER BY 1, 2"
            .into(),
        Dialeto::Oracle => "SELECT o.owner, o.object_name, CASE WHEN o.object_type = 'VIEW' THEN 'V' ELSE 'T' END \
             FROM all_objects o JOIN all_users u ON u.username = o.owner \
             WHERE o.object_type IN ('TABLE','VIEW') AND u.oracle_maintained = 'N' \
             AND o.object_name NOT LIKE 'BIN$%' ORDER BY 1, 2"
            .into(),
        Dialeto::Sqlite => "SELECT NULL, name, CASE WHEN type = 'view' THEN 'V' ELSE 'T' END \
             FROM sqlite_master WHERE type IN ('table','view') AND name NOT LIKE 'sqlite_%' ORDER BY name"
            .into(),
    }
}

/// Oracle antes da 12.2 não tem `oracle_maintained`: lista excluindo os donos de sistema conhecidos.
pub fn sql_objetos_oracle_antigo() -> String {
    "SELECT owner, object_name, CASE WHEN object_type = 'VIEW' THEN 'V' ELSE 'T' END FROM all_objects \
     WHERE object_type IN ('TABLE','VIEW') AND object_name NOT LIKE 'BIN$%' \
     AND owner NOT IN ('SYS','SYSTEM','OUTLN','DBSNMP','APPQOSSYS','CTXSYS','DVSYS','GSMADMIN_INTERNAL','LBACSYS',\
     'MDSYS','OLAPSYS','ORDDATA','ORDSYS','WMSYS','XDB','AUDSYS','OJVMSYS','REMOTE_SCHEDULER_AGENT') \
     ORDER BY 1, 2"
        .into()
}

pub fn sql_colunas(d: Dialeto, schema: Option<&str>, nome: &str) -> String {
    let n = d.literal_texto(nome);
    let s = d.literal_texto(schema.unwrap_or(""));
    match d {
        Dialeto::Postgres => format!(
            "SELECT a.attname, format_type(a.atttypid, a.atttypmod), \
             CASE WHEN a.attnotnull THEN 'N' ELSE 'S' END, \
             COALESCE((SELECT array_position(string_to_array(i.indkey::text, ' ')::int2[], a.attnum)::text FROM pg_index i \
             WHERE i.indrelid = a.attrelid AND i.indisprimary), '') \
             FROM pg_attribute a JOIN pg_class c ON c.oid = a.attrelid \
             JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE n.nspname = {s} AND c.relname = {n} AND a.attnum > 0 AND NOT a.attisdropped \
             ORDER BY a.attnum"
        ),
        Dialeto::MySql => format!(
            "SELECT column_name, column_type, CASE WHEN is_nullable = 'YES' THEN 'S' ELSE 'N' END, \
             CASE WHEN column_key = 'PRI' THEN CAST(ordinal_position AS CHAR) ELSE '' END \
             FROM information_schema.columns WHERE table_schema = {s} AND table_name = {n} \
             ORDER BY ordinal_position"
        ),
        Dialeto::SqlServer => format!(
            "SELECT c.COLUMN_NAME, c.DATA_TYPE + CASE \
               WHEN c.CHARACTER_MAXIMUM_LENGTH IS NOT NULL THEN '(' + CASE WHEN c.CHARACTER_MAXIMUM_LENGTH = -1 \
                 THEN 'max' ELSE CAST(c.CHARACTER_MAXIMUM_LENGTH AS varchar(10)) END + ')' \
               WHEN c.DATA_TYPE IN ('decimal','numeric') THEN '(' + CAST(c.NUMERIC_PRECISION AS varchar(10)) + ',' \
                 + CAST(c.NUMERIC_SCALE AS varchar(10)) + ')' ELSE '' END, \
             CASE WHEN c.IS_NULLABLE = 'YES' THEN 'S' ELSE 'N' END, \
             ISNULL((SELECT CAST(k.ORDINAL_POSITION AS varchar(10)) \
               FROM INFORMATION_SCHEMA.TABLE_CONSTRAINTS t \
               JOIN INFORMATION_SCHEMA.KEY_COLUMN_USAGE k ON k.CONSTRAINT_NAME = t.CONSTRAINT_NAME \
                 AND k.TABLE_SCHEMA = t.TABLE_SCHEMA AND k.TABLE_NAME = t.TABLE_NAME \
               WHERE t.CONSTRAINT_TYPE = 'PRIMARY KEY' AND t.TABLE_SCHEMA = c.TABLE_SCHEMA \
                 AND t.TABLE_NAME = c.TABLE_NAME AND k.COLUMN_NAME = c.COLUMN_NAME), '') \
             FROM INFORMATION_SCHEMA.COLUMNS c WHERE c.TABLE_SCHEMA = {s} AND c.TABLE_NAME = {n} \
             ORDER BY c.ORDINAL_POSITION"
        ),
        Dialeto::Oracle => format!(
            "SELECT c.column_name, c.data_type || CASE \
               WHEN c.data_type IN ('VARCHAR2','CHAR','NVARCHAR2','NCHAR') THEN '(' || c.char_length || ')' \
               WHEN c.data_type = 'NUMBER' AND c.data_precision IS NOT NULL THEN '(' || c.data_precision || \
                 CASE WHEN c.data_scale > 0 THEN ',' || c.data_scale ELSE '' END || ')' \
               WHEN c.data_type = 'RAW' THEN '(' || c.data_length || ')' ELSE '' END, \
             CASE WHEN c.nullable = 'Y' THEN 'S' ELSE 'N' END, \
             (SELECT TO_CHAR(cc.position) FROM all_constraints k JOIN all_cons_columns cc \
               ON cc.owner = k.owner AND cc.constraint_name = k.constraint_name \
               WHERE k.constraint_type = 'P' AND k.owner = c.owner AND k.table_name = c.table_name \
               AND cc.column_name = c.column_name) \
             FROM all_tab_columns c WHERE c.owner = {s} AND c.table_name = {n} ORDER BY c.column_id"
        ),
        Dialeto::Sqlite => format!(
            "SELECT name, type, CASE WHEN \"notnull\" = 1 THEN 'N' ELSE 'S' END, \
             CASE WHEN pk > 0 THEN CAST(pk AS TEXT) ELSE '' END FROM pragma_table_info({n})"
        ),
    }
}

fn texto(c: &Celula) -> String {
    c.clone().unwrap_or_default()
}

/// Interpreta as linhas devolvidas por `sql_objetos`.
pub fn objetos_de_linhas(linhas: &[Vec<Celula>]) -> Vec<Objeto> {
    linhas
        .iter()
        .filter(|l| l.len() >= 3)
        .map(|l| Objeto {
            schema: l[0].clone().filter(|s| !s.is_empty()),
            nome: texto(&l[1]),
            tipo: if texto(&l[2]) == "V" {
                TipoObjeto::Visao
            } else {
                TipoObjeto::Tabela
            },
        })
        .collect()
}

/// Interpreta as linhas devolvidas por `sql_colunas`.
pub fn colunas_de_linhas(linhas: &[Vec<Celula>]) -> Vec<ColunaMeta> {
    linhas
        .iter()
        .filter(|l| l.len() >= 4)
        .map(|l| ColunaMeta {
            nome: texto(&l[0]),
            tipo: texto(&l[1]),
            anulavel: texto(&l[2]) != "N",
            pk: texto(&l[3]).parse::<u32>().ok().filter(|p| *p > 0),
        })
        .collect()
}

pub fn listar_objetos(drv: &mut dyn Driver) -> Resultado<Vec<Objeto>> {
    let d = drv.dialeto();
    let linhas = match consultar(drv, &sql_objetos(d)) {
        Ok(l) => l,
        Err(e) if d == Dialeto::Oracle => {
            // Provável Oracle anterior a 12.2.
            consultar(drv, &sql_objetos_oracle_antigo()).map_err(|_| e)?
        }
        Err(e) => return Err(e),
    };
    Ok(objetos_de_linhas(&linhas))
}

pub fn listar_colunas(
    drv: &mut dyn Driver,
    schema: Option<&str>,
    nome: &str,
) -> Resultado<Vec<ColunaMeta>> {
    let d = drv.dialeto();
    let linhas = consultar(drv, &sql_colunas(d, schema, nome))?;
    Ok(colunas_de_linhas(&linhas))
}

/// Consulta que devolve o DDL pronto, quando o banco tem recurso nativo para isso.
/// O `usize` é o índice da coluna com o texto. `None`: montar do catálogo.
pub fn sql_ddl_nativo(d: Dialeto, o: &Objeto) -> Option<(String, usize)> {
    let q = o.qualificado(d);
    let visao = o.tipo == TipoObjeto::Visao;
    match d {
        Dialeto::MySql => Some((
            format!("SHOW CREATE {} {q}", if visao { "VIEW" } else { "TABLE" }),
            1,
        )),
        Dialeto::Oracle => Some((
            format!(
                "SELECT DBMS_METADATA.GET_DDL('{}', {}, {}) FROM dual",
                if visao { "VIEW" } else { "TABLE" },
                d.literal_texto(&o.nome),
                d.literal_texto(o.schema.as_deref().unwrap_or(""))
            ),
            0,
        )),
        Dialeto::Sqlite => Some((
            format!(
                "SELECT sql FROM sqlite_master WHERE name = {}",
                d.literal_texto(&o.nome)
            ),
            0,
        )),
        Dialeto::Postgres if visao => Some((
            format!(
                "SELECT 'CREATE OR REPLACE VIEW {} AS' || chr(10) || pg_get_viewdef({}::regclass, true)",
                q.replace('\'', "''"),
                d.literal_texto(&q)
            ),
            0,
        )),
        Dialeto::SqlServer if visao => Some((
            format!(
                "SELECT OBJECT_DEFINITION(OBJECT_ID({}))",
                d.literal_texto(&q)
            ),
            0,
        )),
        _ => None,
    }
}

/// Acaba o DDL: tira espaços e garante o `;` final.
pub fn finalizar_ddl(t: &str) -> String {
    let t = t.trim();
    if t.ends_with(';') {
        t.to_string()
    } else {
        format!("{t};")
    }
}
/// DDL da tabela ou view. Usa o recurso nativo quando o banco tem um
/// (`SHOW CREATE`, `DBMS_METADATA`, `sqlite_master`) e monta a partir do
/// catálogo no PostgreSQL e no SQL Server.
pub fn ddl(drv: &mut dyn Driver, o: &Objeto) -> Resultado<String> {
    let d = drv.dialeto();
    let q = o.qualificado(d);
    if let Some((sql, col)) = sql_ddl_nativo(d, o) {
        let linhas = consultar(drv, &sql)?;
        let t = linhas
            .first()
            .and_then(|l| l.get(col))
            .and_then(|c| c.clone())
            .ok_or_else(|| Erro::Banco(format!("o banco não devolveu o DDL de {q}")))?;
        return Ok(finalizar_ddl(&t));
    }
    let cols = listar_colunas(drv, o.schema.as_deref(), &o.nome)?;
    if cols.is_empty() {
        return Err(Erro::Banco(format!("não encontrei colunas para {q}")));
    }
    Ok(crate::gerador::ddl_montado(d, o, &cols))
}
#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn sql_gerado_para_todos_os_dialetos() {
        for d in Dialeto::TODOS {
            assert!(sql_objetos(d).to_uppercase().contains("SELECT"));
            let s = sql_colunas(d, Some("s'x"), "t'y");
            // Aspas simples do nome precisam estar escapadas.
            assert!(s.contains("t''y"), "{d:?}: {s}");
        }
    }
}
