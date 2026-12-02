//! Pequenas funções de apoio da interface.

use std::hash::{Hash, Hasher};
use std::time::Duration;

/// Hora local `HH:MM:SS`.
pub fn hora_agora() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

/// `0,05 s`, `1,2 s`, `2 min 03 s`.
pub fn duracao(d: Duration) -> String {
    let s = d.as_secs_f64();
    if s < 0.001 {
        "<1 ms".to_string()
    } else if s < 1.0 {
        format!("{:.0} ms", s * 1000.0)
    } else if s < 60.0 {
        format!("{s:.2} s").replace('.', ",")
    } else {
        format!("{} min {:02} s", (s / 60.0) as u64, (s % 60.0) as u64)
    }
}

pub fn hash_de<T: Hash + ?Sized>(t: &T) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    t.hash(&mut h);
    h.finish()
}

/// Índice em bytes do `n`-ésimo caractere (ou o fim do texto).
pub fn byte_do_char(s: &str, n: usize) -> usize {
    s.char_indices().nth(n).map(|(i, _)| i).unwrap_or(s.len())
}

/// Quantos caracteres existem antes do byte `b`.
pub fn char_do_byte(s: &str, b: usize) -> usize {
    s[..b.min(s.len())].chars().count()
}

/// Índice em caracteres da posição `linha`/`coluna` (a partir de 1). Sem coluna, o começo
/// da linha. Linha ou coluna além do fim ficam no fim da linha ou do texto.
pub fn char_de_linha_coluna(s: &str, linha: usize, coluna: Option<usize>) -> usize {
    let mut chars_antes = 0usize;
    for (atual, l) in (1usize..).zip(s.split('\n')) {
        let n = l.chars().count();
        if atual == linha.max(1) {
            let col = coluna.unwrap_or(1).max(1) - 1;
            return chars_antes + col.min(n);
        }
        chars_antes += n + 1;
    }
    s.chars().count()
}

/// Leva o cursor de `antigo` para o texto `novo` quando só mudaram espaços (e a caixa de
/// letras): conta os caracteres que não são espaço até o cursor.
pub fn mapear_cursor(antigo: &str, novo: &str, cursor: usize) -> usize {
    let alvo = antigo
        .chars()
        .take(cursor)
        .filter(|c| !c.is_whitespace())
        .count();
    if alvo == 0 {
        return 0;
    }
    let mut vistos = 0usize;
    for (i, c) in novo.chars().enumerate() {
        if !c.is_whitespace() {
            vistos += 1;
            if vistos == alvo {
                return i + 1;
            }
        }
    }
    novo.chars().count()
}

/// Nome curto de arquivo para título de aba.
pub fn nome_arquivo(p: &std::path::Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.to_string_lossy().into_owned())
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn duracoes() {
        assert_eq!(duracao(Duration::from_micros(10)), "<1 ms");
        assert_eq!(duracao(Duration::from_millis(250)), "250 ms");
        assert_eq!(duracao(Duration::from_millis(1500)), "1,50 s");
        assert_eq!(duracao(Duration::from_secs(125)), "2 min 05 s");
    }

    #[test]
    fn conversao_char_byte_com_acentos() {
        let s = "aç😀b";
        assert_eq!(byte_do_char(s, 0), 0);
        assert_eq!(byte_do_char(s, 2), 3);
        assert_eq!(byte_do_char(s, 3), 7);
        assert_eq!(byte_do_char(s, 99), s.len());
        assert_eq!(char_do_byte(s, 7), 3);
    }

    #[test]
    fn linha_e_coluna_viram_indice() {
        let s = "ab\ncde\n\nfg";
        assert_eq!(char_de_linha_coluna(s, 1, None), 0);
        assert_eq!(char_de_linha_coluna(s, 2, Some(2)), 4);
        assert_eq!(char_de_linha_coluna(s, 2, Some(99)), 6);
        assert_eq!(char_de_linha_coluna(s, 3, None), 7);
        assert_eq!(char_de_linha_coluna(s, 4, Some(2)), 9);
        assert_eq!(char_de_linha_coluna(s, 99, None), s.chars().count());
    }

    #[test]
    fn cursor_acompanha_a_formatacao() {
        let a = "select  a,b\nfrom t";
        let b = "SELECT\n    a,\n    b\nFROM\n    t";
        // Logo depois do "b".
        let c = mapear_cursor(a, b, 11);
        assert_eq!(&b[..c], "SELECT\n    a,\n    b");
        assert_eq!(mapear_cursor(a, b, 0), 0);
        assert_eq!(mapear_cursor(a, b, 999), b.chars().count());
    }
}
