//! Aparência: cores da interface e do destaque de sintaxe.

use crate::prefs::Tema;
use eframe::egui::{self, Color32, FontFamily, FontId, TextStyle};

#[derive(Clone, Copy)]
pub struct Paleta {
    pub comando: Color32,
    pub clausula: Color32,
    pub logico: Color32,
    pub constante: Color32,
    pub tipo: Color32,
    pub funcao: Color32,
    pub tabela: Color32,
    pub coluna: Color32,
    pub qualificador: Color32,
    pub parametro: Color32,
    pub texto: Color32,
    pub numero: Color32,
    pub comentario: Color32,
    pub operador: Color32,
    pub numero_linha: Color32,
    pub erro: Color32,
    pub ok: Color32,
    pub aviso: Color32,
    pub producao: Color32,
}

pub fn paleta(t: Tema) -> Paleta {
    match t {
        Tema::Escuro => Paleta {
            comando: Color32::from_rgb(86, 156, 214),
            clausula: Color32::from_rgb(197, 134, 192),
            logico: Color32::from_rgb(240, 120, 120),
            constante: Color32::from_rgb(79, 193, 255),
            tipo: Color32::from_rgb(224, 175, 104),
            funcao: Color32::from_rgb(220, 220, 130),
            tabela: Color32::from_rgb(78, 201, 176),
            coluna: Color32::from_rgb(156, 220, 254),
            qualificador: Color32::from_rgb(255, 150, 90),
            parametro: Color32::from_rgb(255, 121, 198),
            texto: Color32::from_rgb(206, 145, 120),
            numero: Color32::from_rgb(181, 206, 168),
            comentario: Color32::from_rgb(106, 153, 85),
            operador: Color32::from_rgb(180, 180, 180),
            numero_linha: Color32::from_rgb(110, 118, 129),
            erro: Color32::from_rgb(240, 100, 100),
            ok: Color32::from_rgb(110, 200, 130),
            aviso: Color32::from_rgb(230, 190, 90),
            producao: Color32::from_rgb(200, 60, 60),
        },
        Tema::Claro => Paleta {
            comando: Color32::from_rgb(0, 0, 200),
            clausula: Color32::from_rgb(150, 40, 170),
            logico: Color32::from_rgb(200, 50, 50),
            constante: Color32::from_rgb(0, 110, 160),
            tipo: Color32::from_rgb(160, 95, 0),
            funcao: Color32::from_rgb(120, 100, 0),
            tabela: Color32::from_rgb(0, 128, 110),
            coluna: Color32::from_rgb(0, 90, 170),
            qualificador: Color32::from_rgb(200, 90, 0),
            parametro: Color32::from_rgb(200, 30, 130),
            texto: Color32::from_rgb(163, 21, 21),
            numero: Color32::from_rgb(9, 134, 88),
            comentario: Color32::from_rgb(0, 128, 0),
            operador: Color32::from_rgb(80, 80, 80),
            numero_linha: Color32::from_rgb(140, 140, 140),
            erro: Color32::from_rgb(190, 30, 30),
            ok: Color32::from_rgb(20, 130, 50),
            aviso: Color32::from_rgb(170, 110, 0),
            producao: Color32::from_rgb(190, 40, 40),
        },
    }
}

/// Aplica tema e tamanho da fonte à interface inteira.
pub fn aplicar(ctx: &egui::Context, tema: Tema, tamanho: f32) {
    ctx.set_visuals(match tema {
        Tema::Escuro => egui::Visuals::dark(),
        Tema::Claro => egui::Visuals::light(),
    });
    ctx.all_styles_mut(|st| {
        st.text_styles = [
            (
                TextStyle::Heading,
                FontId::new(tamanho + 4.0, FontFamily::Proportional),
            ),
            (
                TextStyle::Body,
                FontId::new(tamanho, FontFamily::Proportional),
            ),
            (
                TextStyle::Monospace,
                FontId::new(tamanho, FontFamily::Monospace),
            ),
            (
                TextStyle::Button,
                FontId::new(tamanho, FontFamily::Proportional),
            ),
            (
                TextStyle::Small,
                FontId::new((tamanho - 3.0).max(8.0), FontFamily::Proportional),
            ),
        ]
        .into();
        st.spacing.item_spacing = egui::vec2(8.0, 5.0);
        st.spacing.button_padding = egui::vec2(8.0, 3.0);
    });
}
