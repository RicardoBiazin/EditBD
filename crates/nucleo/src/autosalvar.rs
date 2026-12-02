//! Auto save: texto das abas em disco a cada pausa na digitação, índice da
//! sessão para restaurar tudo ao reabrir, e gravação segura de arquivos `.sql`
//! (atômica, preservando codificação e quebras de linha, sem sobrescrever o
//! que mudou por fora).

use crate::disco::gravar_atomico;
use crate::erro::{Erro, Resultado};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Codificacao {
    #[default]
    Utf8,
    Utf8Bom,
    /// Windows-1252 (o "ANSI" de arquivos antigos do Windows).
    Ansi,
}

/// Retrato do arquivo no disco: serve para perceber que mudou por fora.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assinatura {
    pub mtime_ns: u128,
    pub tamanho: u64,
}

pub fn assinatura_de(caminho: &Path) -> Option<Assinatura> {
    let m = std::fs::metadata(caminho).ok()?;
    let mtime_ns = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    Some(Assinatura {
        mtime_ns,
        tamanho: m.len(),
    })
}

#[derive(Debug)]
pub struct ArquivoLido {
    /// Texto com quebras de linha `\n`.
    pub texto: String,
    pub crlf: bool,
    pub codificacao: Codificacao,
    pub assinatura: Assinatura,
}

const CP1252_ALTO: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž', '\u{8F}',
    '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}', 'ž', 'Ÿ',
];

fn decodificar_ansi(b: &[u8]) -> String {
    b.iter()
        .map(|&x| match x {
            0x80..=0x9F => CP1252_ALTO[(x - 0x80) as usize],
            _ => x as char,
        })
        .collect()
}

fn codificar_ansi(s: &str) -> Vec<u8> {
    s.chars()
        .map(|c| {
            let n = c as u32;
            if n < 0x80 || (0xA0..0x100).contains(&n) {
                n as u8
            } else if let Some(i) = CP1252_ALTO.iter().position(|&x| x == c) {
                0x80 + i as u8
            } else {
                b'?'
            }
        })
        .collect()
}

pub fn ler_arquivo(caminho: &Path) -> Resultado<ArquivoLido> {
    let bytes = std::fs::read(caminho)?;
    let assinatura =
        assinatura_de(caminho).ok_or_else(|| Erro::Io("arquivo sumiu durante a leitura".into()))?;
    let (bruto, codificacao) = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        match String::from_utf8(bytes[3..].to_vec()) {
            Ok(s) => (s, Codificacao::Utf8Bom),
            Err(_) => (decodificar_ansi(&bytes), Codificacao::Ansi),
        }
    } else {
        match String::from_utf8(bytes.clone()) {
            Ok(s) => (s, Codificacao::Utf8),
            Err(_) => (decodificar_ansi(&bytes), Codificacao::Ansi),
        }
    };
    let crlf = bruto.contains("\r\n");
    let texto = if crlf {
        bruto.replace("\r\n", "\n")
    } else {
        bruto
    };
    Ok(ArquivoLido {
        texto,
        crlf,
        codificacao,
        assinatura,
    })
}

#[derive(Debug)]
pub enum ErroGravacao {
    /// O arquivo foi alterado por outro programa desde a última leitura/gravação.
    MudouPorFora,
    Io(String),
}

impl std::fmt::Display for ErroGravacao {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ErroGravacao::MudouPorFora => {
                write!(
                    f,
                    "O arquivo foi alterado por outro programa. Nada foi sobrescrito."
                )
            }
            ErroGravacao::Io(m) => write!(f, "{m}"),
        }
    }
}

/// Grava `texto` em `caminho`. Se `esperada` existir e o arquivo no disco já
/// for outro, recusa (não sobrescreve o que mudou por fora).
pub fn gravar_arquivo(
    caminho: &Path,
    texto: &str,
    crlf: bool,
    cod: Codificacao,
    esperada: Option<&Assinatura>,
) -> Result<Assinatura, ErroGravacao> {
    if let (Some(esp), Some(atual)) = (esperada, assinatura_de(caminho))
        && *esp != atual
    {
        return Err(ErroGravacao::MudouPorFora);
    }
    let t = if crlf {
        texto.replace('\n', "\r\n")
    } else {
        texto.to_string()
    };
    let bytes = match cod {
        Codificacao::Utf8 => t.into_bytes(),
        Codificacao::Utf8Bom => {
            let mut v = vec![0xEF, 0xBB, 0xBF];
            v.extend_from_slice(t.as_bytes());
            v
        }
        Codificacao::Ansi => codificar_ansi(&t),
    };
    gravar_atomico(caminho, &bytes, false).map_err(|e| ErroGravacao::Io(e.to_string()))?;
    assinatura_de(caminho).ok_or_else(|| ErroGravacao::Io("arquivo sumiu após gravar".into()))
}

/// O que se guarda de cada aba para restaurá-la.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AbaSalva {
    pub id: String,
    pub titulo: String,
    pub caminho: Option<PathBuf>,
    pub conexao_id: Option<String>,
    /// Posição do cursor em caracteres.
    pub cursor: usize,
    pub crlf: bool,
    pub codificacao: Codificacao,
    pub assinatura: Option<Assinatura>,
    /// Há alterações ainda não gravadas no arquivo associado.
    pub sujo: bool,
}

impl Default for AbaSalva {
    fn default() -> Self {
        AbaSalva {
            id: String::new(),
            titulo: String::new(),
            caminho: None,
            conexao_id: None,
            cursor: 0,
            crlf: false,
            codificacao: Codificacao::Utf8,
            assinatura: None,
            sujo: false,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct IndiceSessao {
    pub versao: u32,
    pub abas: Vec<AbaSalva>,
    pub ativa: usize,
}

/// Pasta `sessao\` com `sessao.json` e um `<id>.sql` por aba.
pub struct Sessoes {
    dir: PathBuf,
}

impl Sessoes {
    pub fn nova(raiz: &Path) -> Sessoes {
        Sessoes {
            dir: raiz.join("sessao"),
        }
    }

    fn arq_texto(&self, id: &str) -> PathBuf {
        // O id vem do próprio app, mas não custa nada garantir que é só um nome de arquivo.
        let limpo: String = id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        self.dir.join(format!("{limpo}.sql"))
    }

    pub fn gravar_texto(&self, id: &str, texto: &str) -> Resultado<()> {
        gravar_atomico(&self.arq_texto(id), texto.as_bytes(), false)?;
        Ok(())
    }

    pub fn gravar_indice(&self, indice: &IndiceSessao) -> Resultado<()> {
        let j = serde_json::to_vec_pretty(indice)?;
        gravar_atomico(&self.dir.join("sessao.json"), &j, false)?;
        Ok(())
    }

    pub fn remover_texto(&self, id: &str) {
        let _ = std::fs::remove_file(self.arq_texto(id));
    }

    /// Lê o índice e o texto de cada aba. Aba sem texto em disco volta vazia.
    pub fn carregar(&self) -> (IndiceSessao, HashMap<String, String>) {
        let indice: IndiceSessao = std::fs::read(self.dir.join("sessao.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let mut textos = HashMap::new();
        for a in &indice.abas {
            let t = std::fs::read(self.arq_texto(&a.id))
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .unwrap_or_default();
            textos.insert(a.id.clone(), t);
        }
        (indice, textos)
    }

    /// Apaga `.sql` de abas que já não existem no índice.
    pub fn limpar_orfas(&self, ids_vivos: &[String]) {
        let Ok(rd) = std::fs::read_dir(&self.dir) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("sql") {
                continue;
            }
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            if !ids_vivos.iter().any(|i| i == stem) {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::util_teste::pasta_temp;

    #[test]
    fn sessao_ida_e_volta() {
        let d = pasta_temp("sessao");
        let s = Sessoes::nova(&d);
        let mut idx = IndiceSessao {
            versao: 1,
            ..Default::default()
        };
        idx.abas.push(AbaSalva {
            id: "aaa".into(),
            titulo: "Script 1".into(),
            cursor: 7,
            ..Default::default()
        });
        idx.abas.push(AbaSalva {
            id: "bbb".into(),
            titulo: "Script 2".into(),
            conexao_id: Some("c1".into()),
            ..Default::default()
        });
        idx.ativa = 1;
        s.gravar_texto("aaa", "select 'ação' from dual").unwrap();
        s.gravar_texto("bbb", "").unwrap();
        s.gravar_indice(&idx).unwrap();

        let (lido, textos) = Sessoes::nova(&d).carregar();
        assert_eq!(lido.abas.len(), 2);
        assert_eq!(lido.ativa, 1);
        assert_eq!(lido.abas[0].cursor, 7);
        assert_eq!(textos["aaa"], "select 'ação' from dual");
        assert_eq!(lido.abas[1].conexao_id.as_deref(), Some("c1"));

        s.gravar_texto("zzz", "orfa").unwrap();
        s.limpar_orfas(&["aaa".into(), "bbb".into()]);
        assert!(!d.join("sessao").join("zzz.sql").exists());
        assert!(d.join("sessao").join("aaa.sql").exists());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn sessao_inexistente_ou_corrompida_volta_vazia() {
        let d = pasta_temp("sessao-vazia");
        let (i, t) = Sessoes::nova(&d).carregar();
        assert!(i.abas.is_empty() && t.is_empty());
        std::fs::create_dir_all(d.join("sessao")).unwrap();
        std::fs::write(d.join("sessao").join("sessao.json"), b"{lixo").unwrap();
        let (i, _) = Sessoes::nova(&d).carregar();
        assert!(i.abas.is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn id_com_caminho_nao_escapa_da_pasta() {
        let d = pasta_temp("sessao-id");
        let s = Sessoes::nova(&d);
        s.gravar_texto("..\\..\\fora", "x").unwrap();
        assert!(!d.join("fora.sql").exists());
        assert!(d.join("sessao").join("fora.sql").exists());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn arquivo_preserva_crlf_e_bom() {
        let d = pasta_temp("arq-crlf");
        let f = d.join("a.sql");
        std::fs::write(&f, b"\xEF\xBB\xBFselect 1;\r\nselect 2;\r\n").unwrap();
        let l = ler_arquivo(&f).unwrap();
        assert_eq!(l.texto, "select 1;\nselect 2;\n");
        assert!(l.crlf);
        assert_eq!(l.codificacao, Codificacao::Utf8Bom);
        let a = gravar_arquivo(
            &f,
            "select 3;\n",
            l.crlf,
            l.codificacao,
            Some(&l.assinatura),
        )
        .unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"\xEF\xBB\xBFselect 3;\r\n");
        assert_eq!(a, assinatura_de(&f).unwrap());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn arquivo_ansi_ida_e_volta() {
        let d = pasta_temp("arq-ansi");
        let f = d.join("a.sql");
        // "ação – €" em Windows-1252
        std::fs::write(&f, b"a\xE7\xE3o \x96 \x80").unwrap();
        let l = ler_arquivo(&f).unwrap();
        assert_eq!(l.codificacao, Codificacao::Ansi);
        assert_eq!(l.texto, "ação – €");
        gravar_arquivo(&f, &l.texto, false, Codificacao::Ansi, Some(&l.assinatura)).unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"a\xE7\xE3o \x96 \x80");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn recusa_sobrescrever_o_que_mudou_por_fora() {
        let d = pasta_temp("arq-conflito");
        let f = d.join("a.sql");
        std::fs::write(&f, "um").unwrap();
        let l = ler_arquivo(&f).unwrap();
        // Outro programa altera o arquivo (tamanho diferente garante a diferença).
        std::fs::write(&f, "alterado por fora").unwrap();
        let r = gravar_arquivo(&f, "meu", false, Codificacao::Utf8, Some(&l.assinatura));
        assert!(matches!(r, Err(ErroGravacao::MudouPorFora)));
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "alterado por fora");
        // Sem assinatura esperada (arquivo novo) grava.
        let n = d.join("novo.sql");
        assert!(gravar_arquivo(&n, "x", false, Codificacao::Utf8, None).is_ok());
        let _ = std::fs::remove_dir_all(d);
    }
}
