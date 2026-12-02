//! Interface: composição dos painéis e atalhos globais.

pub mod arvore;
pub mod barra;
pub mod conexoes;
pub mod dialogos;
pub mod editor;
pub mod resultados;

use crate::app::{Dialogo, EditBdApp, EstadoCofre};
use eframe::egui::{self, Key, Modifiers};
use std::time::Duration;

impl eframe::App for EditBdApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.atualizar_tema(ctx);
        self.processar_eventos();
        self.processar_pendentes();
        self.gerenciador.sondar_teste();

        if ctx.input(|i| !i.events.is_empty()) {
            self.ultima_atividade = std::time::Instant::now();
        }
        // Cofre com senha-mestra trava sozinho depois de um tempo parado.
        let minutos = self.prefs.minutos_travar_cofre;
        if minutos > 0
            && self.ultima_atividade.elapsed() >= Duration::from_secs(u64::from(minutos) * 60)
        {
            self.travar_cofre();
        }

        self.autosalvar(false);

        if self
            .mensagem
            .as_ref()
            .is_some_and(|m| m.quando.elapsed() > Duration::from_secs(12))
        {
            self.mensagem = None;
        }
        if self.tem_pendencia_de_gravacao() {
            ctx.request_repaint_after(Duration::from_millis(300));
        }
        if self.abas.iter().any(|a| a.exec.executando) || self.mensagem.is_some() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        if minutos > 0 {
            ctx.request_repaint_after(Duration::from_secs(30));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.desenhar(ui);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.salvar_prefs();
        self.encerrar();
    }
}

impl EditBdApp {
    fn desenhar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        match &self.cofre {
            EstadoCofre::Aberto(_) => {}
            EstadoCofre::Travado { .. } => {
                egui::CentralPanel::default().show(ui, |ui| self.tela_destravar(ui));
                return;
            }
            EstadoCofre::Falhou(_) => {
                egui::CentralPanel::default().show(ui, |ui| self.tela_cofre_falhou(ui));
                return;
            }
        }

        self.atalhos(&ctx);

        egui::Panel::top("menu").show(ui, |ui| self.menu(ui));
        egui::Panel::top("abas").show(ui, |ui| self.faixa_abas(ui));
        egui::Panel::top("ferramentas").show(ui, |ui| self.barra_ferramentas(ui));
        egui::Panel::bottom("status").show(ui, |ui| self.barra_status(ui));
        if self.mostrar_lateral {
            let r = egui::Panel::left("lateral")
                .resizable(true)
                .default_size(self.prefs.largura_lateral)
                .size_range(160.0..=700.0)
                .show(ui, |ui| self.arvore(ui));
            let w = r.response.rect.width();
            if (w - self.prefs.largura_lateral).abs() > 1.0 {
                self.prefs.largura_lateral = w;
            }
        }
        egui::Panel::bottom("resultados")
            .resizable(true)
            .default_size(260.0)
            .min_size(90.0)
            .show(ui, |ui| self.painel_resultados(ui));
        egui::CentralPanel::default().show(ui, |ui| self.editor(ui));

        self.dialogos(&ctx);
        self.janela_conexoes(&ctx);
    }

    fn tela_destravar(&mut self, ui: &mut egui::Ui) {
        let mut tentar = false;
        let mut erro_msg = None;
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.28);
            ui.heading(format!("EditBD {}", editbd_nucleo::VERSAO));
            ui.add_space(8.0);
            ui.label("Suas conexões estão protegidas por senha-mestra.");
            ui.add_space(8.0);
            if let EstadoCofre::Travado { senha, erro } = &mut self.cofre {
                let r = ui.add(
                    egui::TextEdit::singleline(senha)
                        .password(true)
                        .hint_text("Senha-mestra")
                        .desired_width(260.0),
                );
                if !r.has_focus() && !r.lost_focus() {
                    r.request_focus();
                }
                if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    tentar = true;
                }
                if let Some(e) = erro {
                    ui.colored_label(self.paleta.erro, e.as_str());
                    erro_msg = Some(());
                }
            }
            ui.add_space(6.0);
            if ui.button("Destravar").clicked() {
                tentar = true;
            }
        });
        let _ = erro_msg;
        if tentar {
            let senha = match &self.cofre {
                EstadoCofre::Travado { senha, .. } => senha.clone(),
                _ => return,
            };
            if let Err(e) = self.destravar_cofre(&senha)
                && let EstadoCofre::Travado { senha, erro } = &mut self.cofre
            {
                senha.clear();
                *erro = Some(e);
            }
        }
    }

    fn tela_cofre_falhou(&mut self, ui: &mut egui::Ui) {
        let msg = match &self.cofre {
            EstadoCofre::Falhou(m) => m.clone(),
            _ => return,
        };
        let mut recriar = false;
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.25);
            ui.heading("Não consegui abrir o cofre de conexões");
            ui.add_space(8.0);
            ui.colored_label(self.paleta.erro, &msg);
            ui.add_space(8.0);
            ui.label("O arquivo pode ser de outra conta do Windows, de outro computador ou estar corrompido.");
            ui.label("Você pode criar um cofre novo. O antigo é guardado ao lado, com a data no nome.");
            ui.add_space(10.0);
            if ui.button("Criar cofre novo").clicked() {
                recriar = true;
            }
        });
        if recriar {
            self.recriar_cofre();
        }
    }

    /// Atalhos globais. Roda antes dos painéis para que o editor não "coma" as teclas.
    fn atalhos(&mut self, ctx: &egui::Context) {
        if !matches!(self.dialogo, Dialogo::Nenhum) || self.gerenciador.aberto {
            // Com um diálogo aberto só o Esc vale.
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                if matches!(self.dialogo, Dialogo::Nenhum) {
                    if self.gerenciador.edicao.is_none() {
                        self.gerenciador.aberto = false;
                    }
                } else {
                    self.dialogo = Dialogo::Nenhum;
                }
            }
            return;
        }
        let k = |m: Modifiers, t: Key| ctx.input_mut(|i| i.consume_key(m, t));
        let cs = Modifiers::CTRL | Modifiers::SHIFT;

        // Lista de sugestões aberta: setas, Enter, Tab e Esc são dela.
        if self.aba().sugestoes.is_some() {
            if k(Modifiers::NONE, Key::ArrowDown)
                && let Some(s) = &mut self.aba_mut().sugestoes
            {
                s.escolhido = (s.escolhido + 1) % s.itens.len().max(1);
            }
            if k(Modifiers::NONE, Key::ArrowUp)
                && let Some(s) = &mut self.aba_mut().sugestoes
            {
                let n = s.itens.len().max(1);
                s.escolhido = (s.escolhido + n - 1) % n;
            }
            if k(Modifiers::NONE, Key::Enter) || k(Modifiers::NONE, Key::Tab) {
                let e = self
                    .aba()
                    .sugestoes
                    .as_ref()
                    .map(|s| s.escolhido)
                    .unwrap_or(0);
                self.aplicar_sugestao(e);
            }
            if k(Modifiers::NONE, Key::Escape) {
                self.aba_mut().sugestoes = None;
            }
        }

        if k(Modifiers::SHIFT, Key::F5) {
            self.cancelar_execucao();
        } else if k(Modifiers::NONE, Key::F5) {
            self.executar(true);
        }
        if k(Modifiers::CTRL, Key::Enter) {
            self.executar(false);
        }
        if k(cs, Key::S) {
            self.salvar_como();
        } else if k(Modifiers::CTRL, Key::S) {
            self.salvar();
        }
        if k(Modifiers::CTRL, Key::O) {
            self.abrir_arquivo_dialogo();
        }
        if k(cs, Key::T) {
            self.reabrir_aba();
        }
        if k(Modifiers::CTRL, Key::N) {
            self.nova_aba_vazia();
        }
        if k(Modifiers::CTRL, Key::W) {
            let i = self.ativa;
            self.fechar_aba(i);
        }
        if k(cs, Key::F) {
            self.formatar_sql();
        } else if k(Modifiers::CTRL, Key::F) {
            self.abrir_busca();
        }
        if k(Modifiers::NONE, Key::F6) {
            let a = self.aba_mut();
            if !a.exec.resultados.is_empty() {
                if a.exec.painel == 0 {
                    a.exec.painel = 1;
                }
                self.foco_grade = true;
            }
        }
        if k(Modifiers::SHIFT, Key::F3) {
            self.buscar_proximo(false);
        } else if k(Modifiers::NONE, Key::F3) {
            self.buscar_proximo(true);
        }
        if k(cs, Key::C) {
            self.gerenciador.aberto = true;
        }
        if k(Modifiers::CTRL, Key::Comma) {
            self.dialogo = Dialogo::Preferencias;
        }
        if k(Modifiers::NONE, Key::F1) {
            self.dialogo = Dialogo::Atalhos;
        }
        if k(Modifiers::CTRL, Key::B) {
            self.mostrar_lateral = !self.mostrar_lateral;
        }
        if k(Modifiers::CTRL, Key::Slash) {
            self.alternar_comentario();
        }
        if k(Modifiers::CTRL, Key::Space) {
            self.autocompletar_agora();
        }
        if k(cs, Key::Tab) {
            let n = self.abas.len();
            self.trocar_aba((self.ativa + n - 1) % n);
        } else if k(Modifiers::CTRL, Key::Tab) {
            let n = self.abas.len();
            self.trocar_aba((self.ativa + 1) % n);
        }
        // Primeiro a pergunta: `k` consome a tecla, e o Esc também serve à grade de resultados.
        if self.aba().busca.is_some() && k(Modifiers::NONE, Key::Escape) {
            self.aba_mut().busca = None;
        }
    }
}
