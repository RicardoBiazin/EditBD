//! Exportação do resultado para CSV (abre direto no Excel em português).

use crate::banco::Saida;

fn campo(v: &str, sep: char, fora: &mut String) {
    let precisa = v.contains(sep) || v.contains('"') || v.contains('\n') || v.contains('\r');
    if precisa {
        fora.push('"');
        for c in v.chars() {
            if c == '"' {
                fora.push('"');
            }
            fora.push(c);
        }
        fora.push('"');
    } else {
        fora.push_str(v);
    }
}

/// CSV com separador `sep` e quebra de linha CRLF. NULL vira campo vazio.
pub fn csv(s: &Saida, sep: char) -> String {
    let mut o = String::new();
    for (i, c) in s.colunas.iter().enumerate() {
        if i > 0 {
            o.push(sep);
        }
        campo(&c.nome, sep, &mut o);
    }
    o.push_str("\r\n");
    for l in &s.linhas {
        for (i, c) in l.iter().enumerate() {
            if i > 0 {
                o.push(sep);
            }
            if let Some(v) = c {
                campo(v, sep, &mut o);
            }
        }
        o.push_str("\r\n");
    }
    o
}

/// Bytes prontos para gravar: UTF-8 com BOM (o Excel só reconhece acentos assim).
pub fn csv_bytes(s: &Saida, sep: char) -> Vec<u8> {
    let mut b = vec![0xEF, 0xBB, 0xBF];
    b.extend_from_slice(csv(s, sep).as_bytes());
    b
}

/// Texto separado por TAB, para colar numa planilha.
pub fn tsv(s: &Saida) -> String {
    let mut o = String::new();
    let limpa = |t: &str| t.replace(['\t', '\r', '\n'], " ");
    o.push_str(
        &s.colunas
            .iter()
            .map(|c| limpa(&c.nome))
            .collect::<Vec<_>>()
            .join("\t"),
    );
    o.push('\n');
    for l in &s.linhas {
        o.push_str(
            &l.iter()
                .map(|c| c.as_deref().map(limpa).unwrap_or_default())
                .collect::<Vec<_>>()
                .join("\t"),
        );
        o.push('\n');
    }
    o
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::banco::{Coluna, TipoCol};

    fn saida() -> Saida {
        Saida {
            colunas: vec![
                Coluna {
                    nome: "a".into(),
                    tipo: TipoCol::Texto,
                    tipo_nome: String::new(),
                },
                Coluna {
                    nome: "b;c".into(),
                    tipo: TipoCol::Texto,
                    tipo_nome: String::new(),
                },
            ],
            linhas: vec![
                vec![Some("x\"y".into()), Some("1;2".into())],
                vec![None, Some("linha1\nlinha2".into())],
            ],
            ..Default::default()
        }
    }

    #[test]
    fn csv_com_aspas_e_nulos() {
        let t = csv(&saida(), ';');
        assert_eq!(
            t,
            "a;\"b;c\"\r\n\"x\"\"y\";\"1;2\"\r\n;\"linha1\nlinha2\"\r\n"
        );
    }

    #[test]
    fn bytes_com_bom() {
        let b = csv_bytes(&saida(), ';');
        assert_eq!(&b[..3], &[0xEF, 0xBB, 0xBF]);
    }

    #[test]
    fn tsv_sem_tabs_internos() {
        let t = tsv(&saida());
        // Cabeçalho + 2 linhas: a quebra de linha dentro da célula virou espaço.
        assert_eq!(t.lines().count(), 3);
        assert!(t.contains("linha1 linha2"));
    }
}
