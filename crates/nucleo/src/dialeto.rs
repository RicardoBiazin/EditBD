//! Dialetos SQL suportados e o que muda entre eles (aspas, literais, limites).

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Dialeto {
    Oracle,
    Postgres,
    MySql,
    SqlServer,
    Sqlite,
}

impl Dialeto {
    pub const TODOS: [Dialeto; 5] = [
        Dialeto::Oracle,
        Dialeto::Postgres,
        Dialeto::MySql,
        Dialeto::SqlServer,
        Dialeto::Sqlite,
    ];

    pub fn nome(self) -> &'static str {
        match self {
            Dialeto::Oracle => "Oracle",
            Dialeto::Postgres => "PostgreSQL",
            Dialeto::MySql => "MySQL / MariaDB",
            Dialeto::SqlServer => "SQL Server",
            Dialeto::Sqlite => "SQLite",
        }
    }

    pub fn porta_padrao(self) -> Option<u16> {
        match self {
            Dialeto::Oracle => Some(1521),
            Dialeto::Postgres => Some(5432),
            Dialeto::MySql => Some(3306),
            Dialeto::SqlServer => Some(1433),
            Dialeto::Sqlite => None,
        }
    }

    /// Coloca aspas num identificador (tabela, coluna, schema).
    pub fn citar(self, ident: &str) -> String {
        match self {
            Dialeto::MySql => format!("`{}`", ident.replace('`', "``")),
            Dialeto::SqlServer => format!("[{}]", ident.replace(']', "]]")),
            _ => format!("\"{}\"", ident.replace('"', "\"\"")),
        }
    }

    /// `schema.nome` com aspas; sem schema devolve só o nome.
    pub fn citar_qualificado(self, schema: Option<&str>, nome: &str) -> String {
        match schema {
            Some(s) if !s.is_empty() => format!("{}.{}", self.citar(s), self.citar(nome)),
            _ => self.citar(nome),
        }
    }

    /// Literal de texto. No MySQL a barra invertida também é escapada.
    pub fn literal_texto(self, s: &str) -> String {
        let mut o = String::with_capacity(s.len() + 2);
        o.push('\'');
        for c in s.chars() {
            match c {
                '\'' => o.push_str("''"),
                '\\' if self == Dialeto::MySql => o.push_str("\\\\"),
                _ => o.push(c),
            }
        }
        o.push('\'');
        if self == Dialeto::SqlServer && !s.is_ascii() {
            o.insert(0, 'N');
        }
        o
    }

    /// `SELECT *` com limite de linhas, na sintaxe de cada banco.
    pub fn previa_select(self, tabela_qualificada: &str, n: u32) -> String {
        match self {
            Dialeto::SqlServer => format!("SELECT TOP {n} * FROM {tabela_qualificada}"),
            Dialeto::Oracle => {
                format!("SELECT * FROM {tabela_qualificada} FETCH FIRST {n} ROWS ONLY")
            }
            _ => format!("SELECT * FROM {tabela_qualificada} LIMIT {n}"),
        }
    }

    /// Palavras-chave (em maiúsculas) usadas no destaque e no autocompletar.
    pub fn palavras_chave(self) -> &'static HashSet<&'static str> {
        static CONJ: [OnceLock<HashSet<&'static str>>; 5] = [
            OnceLock::new(),
            OnceLock::new(),
            OnceLock::new(),
            OnceLock::new(),
            OnceLock::new(),
        ];
        let i = self.indice();
        CONJ[i].get_or_init(|| {
            let mut s: HashSet<&'static str> = COMUNS.iter().copied().collect();
            s.extend(self.extras().iter().copied());
            s
        })
    }

    fn indice(self) -> usize {
        match self {
            Dialeto::Oracle => 0,
            Dialeto::Postgres => 1,
            Dialeto::MySql => 2,
            Dialeto::SqlServer => 3,
            Dialeto::Sqlite => 4,
        }
    }

    fn extras(self) -> &'static [&'static str] {
        match self {
            Dialeto::Oracle => &[
                "ROWNUM",
                "ROWID",
                "DUAL",
                "SYSDATE",
                "SYSTIMESTAMP",
                "NVL",
                "NVL2",
                "DECODE",
                "MINUS",
                "CONNECT",
                "PRIOR",
                "START",
                "SEQUENCE",
                "NEXTVAL",
                "CURRVAL",
                "VARCHAR2",
                "NUMBER",
                "NVARCHAR2",
                "CLOB",
                "BLOB",
                "PROCEDURE",
                "FUNCTION",
                "PACKAGE",
                "BODY",
                "TRIGGER",
                "DECLARE",
                "BEGIN",
                "EXCEPTION",
                "LOOP",
                "CURSOR",
                "FETCH",
                "ROWTYPE",
                "TYPE",
                "PRAGMA",
                "COMMIT",
                "ROLLBACK",
                "SAVEPOINT",
                "MERGE",
                "USING",
                "MATCHED",
                "OFFSET",
                "ROWS",
                "ONLY",
                "FIRST",
                "NEXT",
                "WHILE",
                "IF",
                "ELSIF",
                "THEN",
                "ELSE",
                "END",
                "RETURN",
                "RETURNING",
            ],
            Dialeto::Postgres => &[
                "RETURNING",
                "ILIKE",
                "SERIAL",
                "BIGSERIAL",
                "BOOLEAN",
                "TEXT",
                "JSONB",
                "JSON",
                "UUID",
                "ARRAY",
                "LIMIT",
                "OFFSET",
                "FUNCTION",
                "PROCEDURE",
                "TRIGGER",
                "LANGUAGE",
                "PLPGSQL",
                "DECLARE",
                "BEGIN",
                "LOOP",
                "RAISE",
                "NOTICE",
                "EXTENSION",
                "SCHEMA",
                "TEMP",
                "TEMPORARY",
                "VACUUM",
                "ANALYZE",
                "COPY",
                "CONFLICT",
                "DO",
                "NOTHING",
                "MATERIALIZED",
                "VIEW",
                "SEQUENCE",
                "OWNER",
                "EXPLAIN",
                "VERBOSE",
                "BUFFERS",
                "LATERAL",
                "ONLY",
                "TABLESAMPLE",
                "COMMIT",
                "ROLLBACK",
                "SAVEPOINT",
                "BEGIN",
                "IF",
                "THEN",
                "ELSIF",
                "ELSE",
                "END",
            ],
            Dialeto::MySql => &[
                "LIMIT",
                "OFFSET",
                "AUTO_INCREMENT",
                "ENGINE",
                "INNODB",
                "SHOW",
                "DESCRIBE",
                "DATABASES",
                "TABLES",
                "USE",
                "DELIMITER",
                "PROCEDURE",
                "FUNCTION",
                "TRIGGER",
                "DECLARE",
                "BEGIN",
                "LOOP",
                "WHILE",
                "REPEAT",
                "UNTIL",
                "LEAVE",
                "ITERATE",
                "IF",
                "THEN",
                "ELSEIF",
                "ELSE",
                "END",
                "CALL",
                "REPLACE",
                "IGNORE",
                "DUPLICATE",
                "UNSIGNED",
                "TINYINT",
                "MEDIUMINT",
                "TEXT",
                "LONGTEXT",
                "DATETIME",
                "ENUM",
                "TRUNCATE",
                "EXPLAIN",
                "COMMIT",
                "ROLLBACK",
                "SAVEPOINT",
                "STRAIGHT_JOIN",
            ],
            Dialeto::SqlServer => &[
                "TOP",
                "GO",
                "NOLOCK",
                "IDENTITY",
                "NVARCHAR",
                "VARCHAR",
                "DATETIME2",
                "UNIQUEIDENTIFIER",
                "BIT",
                "PRINT",
                "EXEC",
                "EXECUTE",
                "PROCEDURE",
                "FUNCTION",
                "TRIGGER",
                "DECLARE",
                "SET",
                "BEGIN",
                "TRY",
                "CATCH",
                "THROW",
                "RAISERROR",
                "WHILE",
                "IF",
                "ELSE",
                "END",
                "RETURN",
                "OUTPUT",
                "INSERTED",
                "DELETED",
                "MERGE",
                "USING",
                "MATCHED",
                "OFFSET",
                "FETCH",
                "NEXT",
                "ROWS",
                "ONLY",
                "COMMIT",
                "ROLLBACK",
                "TRANSACTION",
                "TRAN",
                "WAITFOR",
                "DELAY",
                "CROSS",
                "APPLY",
                "TRUNCATE",
                "SCHEMA",
                "USE",
                "GETDATE",
                "ISNULL",
                "COALESCE",
            ],
            Dialeto::Sqlite => &[
                "PRAGMA",
                "AUTOINCREMENT",
                "WITHOUT",
                "ROWID",
                "VACUUM",
                "ATTACH",
                "DETACH",
                "GLOB",
                "REPLACE",
                "IGNORE",
                "VIRTUAL",
                "TRIGGER",
                "BEGIN",
                "END",
                "EXPLAIN",
                "QUERY",
                "PLAN",
                "LIMIT",
                "OFFSET",
                "COMMIT",
                "ROLLBACK",
                "SAVEPOINT",
                "TRANSACTION",
                "STRICT",
                "RETURNING",
                "CONFLICT",
                "DO",
                "NOTHING",
                "UPSERT",
            ],
        }
    }
}

const COMUNS: &[&str] = &[
    "SELECT",
    "FROM",
    "WHERE",
    "AND",
    "OR",
    "NOT",
    "NULL",
    "IS",
    "IN",
    "EXISTS",
    "BETWEEN",
    "LIKE",
    "AS",
    "ON",
    "JOIN",
    "INNER",
    "LEFT",
    "RIGHT",
    "FULL",
    "OUTER",
    "CROSS",
    "NATURAL",
    "GROUP",
    "BY",
    "HAVING",
    "ORDER",
    "ASC",
    "DESC",
    "UNION",
    "ALL",
    "INTERSECT",
    "EXCEPT",
    "DISTINCT",
    "INSERT",
    "INTO",
    "VALUES",
    "UPDATE",
    "SET",
    "DELETE",
    "CREATE",
    "ALTER",
    "DROP",
    "TABLE",
    "VIEW",
    "INDEX",
    "UNIQUE",
    "PRIMARY",
    "KEY",
    "FOREIGN",
    "REFERENCES",
    "CONSTRAINT",
    "DEFAULT",
    "CHECK",
    "CASE",
    "WHEN",
    "THEN",
    "ELSE",
    "END",
    "WITH",
    "RECURSIVE",
    "OVER",
    "PARTITION",
    "COUNT",
    "SUM",
    "AVG",
    "MIN",
    "MAX",
    "CAST",
    "COLUMN",
    "ADD",
    "RENAME",
    "TO",
    "GRANT",
    "REVOKE",
    "TRUE",
    "FALSE",
    "INT",
    "INTEGER",
    "BIGINT",
    "SMALLINT",
    "DECIMAL",
    "NUMERIC",
    "FLOAT",
    "REAL",
    "DOUBLE",
    "CHAR",
    "VARCHAR",
    "DATE",
    "TIME",
    "TIMESTAMP",
    "TRANSACTION",
    "LIMIT",
];

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn aspas_por_dialeto() {
        assert_eq!(Dialeto::Postgres.citar("a\"b"), "\"a\"\"b\"");
        assert_eq!(Dialeto::MySql.citar("a`b"), "`a``b`");
        assert_eq!(Dialeto::SqlServer.citar("a]b"), "[a]]b]");
        assert_eq!(
            Dialeto::Oracle.citar_qualificado(Some("HR"), "EMP"),
            "\"HR\".\"EMP\""
        );
        assert_eq!(Dialeto::Sqlite.citar_qualificado(None, "t"), "\"t\"");
    }

    #[test]
    fn literais() {
        assert_eq!(Dialeto::Postgres.literal_texto("it's"), "'it''s'");
        assert_eq!(Dialeto::MySql.literal_texto("a\\b"), "'a\\\\b'");
        assert_eq!(Dialeto::SqlServer.literal_texto("ação"), "N'ação'");
        assert_eq!(Dialeto::SqlServer.literal_texto("abc"), "'abc'");
    }

    #[test]
    fn previa() {
        assert_eq!(
            Dialeto::SqlServer.previa_select("t", 10),
            "SELECT TOP 10 * FROM t"
        );
        assert_eq!(
            Dialeto::Oracle.previa_select("t", 10),
            "SELECT * FROM t FETCH FIRST 10 ROWS ONLY"
        );
        assert_eq!(
            Dialeto::Postgres.previa_select("t", 10),
            "SELECT * FROM t LIMIT 10"
        );
    }

    #[test]
    fn palavras() {
        assert!(Dialeto::Oracle.palavras_chave().contains("ROWNUM"));
        assert!(!Dialeto::Postgres.palavras_chave().contains("ROWNUM"));
        assert!(Dialeto::SqlServer.palavras_chave().contains("SELECT"));
    }
}
