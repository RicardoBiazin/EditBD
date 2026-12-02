//! Aparência: cores da interface e do destaque de sintaxe.

use crate::prefs::Tema;
use eframe::egui::{self, Color32, FontFamily, FontId, TextStyle};

#[derive(Clone, Copy)]
pub struct Paleta {
    pub palavra: Color32,
    pub texto: Color32,
    pub numero: Color32,
    pub comentario: Color32,
    pub ident: Color32,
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
            palavra: Color32::from_rgb(86, 156, 214),
            texto: Color32::from_rgb(206, 145, 120),
            numero: Color32::from_rgb(181, 206, 168),
            comentario: Color32::from_rgb(106, 153, 85),
            ident: Color32::from_rgb(220, 220, 220),
            operador: Color32::from_rgb(180, 180, 180),
            numero_linha: Color32::from_rgb(110, 118, 129),
            erro: Color32::from_rgb(240, 100, 100),
            ok: Color32::from_rgb(110, 200, 130),
            aviso: Color32::from_rgb(230, 190, 90),
            producao: Color32::from_rgb(200, 60, 60),
        },
        Tema::Claro => Paleta {
            palavra: Color32::from_rgb(0, 0, 200),
            texto: Color32::from_rgb(163, 21, 21),
            numero: Color32::from_rgb(9, 134, 88),
            comentario: Color32::from_rgb(0, 128, 0),
            ident: Color32::from_rgb(30, 30, 30),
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
