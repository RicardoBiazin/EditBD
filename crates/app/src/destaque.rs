//! Destaque de sintaxe: converte os tokens do núcleo num `LayoutJob` do egui.

use crate::tema::Paleta;
use crate::util::hash_de;
use editbd_nucleo::Dialeto;
use editbd_nucleo::sintaxe::{Classe, classificar};
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{Color32, FontId};

/// Acima disso o destaque é desligado: o editor continua fluido.
pub const LIMITE_DESTAQUE: usize = 2 * 1024 * 1024;

#[derive(Default)]
pub struct CacheDestaque {
    chave: u64,
    job: Option<LayoutJob>,
}

impl CacheDestaque {
    /// Devolve o `LayoutJob` do texto, refazendo só se algo mudou.
    pub fn job(
        &mut self,
        texto: &str,
        d: Dialeto,
        p: &Paleta,
        fonte: &FontId,
        ativo: bool,
        cor_padrao: Color32,
    ) -> LayoutJob {
        let chave = hash_de(&(
            texto,
            d as u8,
            fonte.size.to_bits(),
            ativo,
            cor_padrao.to_array(),
        ));
        if self.chave != chave || self.job.is_none() {
            self.job = Some(construir(
                texto,
                d,
                p,
                fonte,
                ativo && texto.len() <= LIMITE_DESTAQUE,
                cor_padrao,
            ));
            self.chave = chave;
        }
        self.job.clone().expect("job recém-construído")
    }
}

fn construir(
    texto: &str,
    d: Dialeto,
    p: &Paleta,
    fonte: &FontId,
    ativo: bool,
    padrao: Color32,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.text.reserve(texto.len());
    let fmt = |cor: Color32| TextFormat {
        font_id: fonte.clone(),
        color: cor,
        ..Default::default()
    };
    if !ativo {
        job.append(texto, 0.0, fmt(padrao));
        return job;
    }
    for (t, classe) in classificar(texto, d) {
        let cor = match classe {
            Classe::Comando => p.comando,
            Classe::Clausula => p.clausula,
            Classe::Logico => p.logico,
            Classe::Constante => p.constante,
            Classe::Tipo => p.tipo,
            Classe::Funcao => p.funcao,
            Classe::Tabela => p.tabela,
            Classe::Coluna => p.coluna,
            Classe::Qualificador => p.qualificador,
            Classe::Parametro => p.parametro,
            Classe::Texto => p.texto,
            Classe::Numero => p.numero,
            Classe::Comentario => p.comentario,
            Classe::Operador | Classe::Pontuacao => p.operador,
            Classe::Espaco => padrao,
        };
        job.append(t.texto(texto), 0.0, fmt(cor));
    }
    job
}
