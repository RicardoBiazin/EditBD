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
}
