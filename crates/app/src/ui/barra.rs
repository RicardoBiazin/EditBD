//! Menu, faixa de abas, barra de ferramentas e barra de status.

use crate::app::{Dialogo, EdArquivoCofre, EdSenhaMestra, EditBdApp};
use crate::estado::EstadoCon;
use crate::prefs::Tema;
use crate::ui::conexoes::Edicao;
use editbd_nucleo::cofre::Modo;
use editbd_nucleo::{Conexao, Dialeto};
use eframe::egui::{self, Color32, RichText, Sense, Stroke};

impl EditBdApp {
    pub fn menu(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let modo_senha = self.cofre_aberto().is_some_and(|c| c.modo() == Modo::Senha);
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("Arquivo", |ui| {
                if ui
                    .add(egui::Button::new("Novo script").shortcut_text("Ctrl+N"))
                    .clicked()
                {
                    self.nova_aba_vazia();
                    ui.close();
                }
                if ui
                    .add(egui::Button::new("Abrir...").shortcut_text("Ctrl+O"))
                    .clicked()
                {
                    ui.close();
                    self.abrir_arquivo_dialogo();
                }
                if ui
                    .add(egui::Button::new("Salvar").shortcut_text("Ctrl+S"))
                    .clicked()
                {
                    ui.close();
                    self.salvar();
                }
                if ui
                    .add(egui::Button::new("Salvar como...").shortcut_text("Ctrl+Shift+S"))
                    .clicked()
                {
                    ui.close();
                    self.salvar_como();
                }
                if ui
                    .add_enabled(
                        !self.fechadas.is_empty(),
                        egui::Button::new("Reabrir aba fechada").shortcut_text("Ctrl+Shift+T"),
                    )
                    .clicked()
                {
                    ui.close();
                    self.reabrir_aba();
                }
                ui.separator();
                if ui.button("Preferências...").clicked() {
                    ui.close();
                    self.dialogo = Dialogo::Preferencias;
                }
                ui.separator();
                if ui.button("Sair").clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button("Editar", |ui| {
                if ui
                    .add(egui::Button::new("Buscar").shortcut_text("Ctrl+F"))
                    .clicked()
                {
                    ui.close();
                    self.abrir_busca();
                }
                if ui
                    .add(egui::Button::new("Comentar/descomentar linhas").shortcut_text("Ctrl+/"))
                    .clicked()
                {
                    ui.close();
                    self.alternar_comentario();
                }
                if ui
                    .add(egui::Button::new("Autocompletar").shortcut_text("Ctrl+Espaço"))
                    .clicked()
                {
                    ui.close();
                    self.autocompletar_agora();
                }
                ui.separator();
                if ui
                    .add(egui::Button::new("Formatar SQL").shortcut_text("Ctrl+Shift+F"))
                    .on_hover_text("Formata a seleção ou, sem seleção, o script inteiro")
                    .clicked()
                {
                    ui.close();
                    self.formatar_sql();
                }
            });
            ui.menu_button("Executar", |ui| {
                if ui
                    .add(
                        egui::Button::new("Executar comando sob o cursor")
                            .shortcut_text("Ctrl+Enter"),
                    )
                    .clicked()
                {
                    ui.close();
                    self.executar(false);
                }
                if ui
                    .add(egui::Button::new("Executar script inteiro").shortcut_text("F5"))
                    .clicked()
                {
                    ui.close();
                    self.executar(true);
                }
                if ui
                    .add(egui::Button::new("Cancelar").shortcut_text("Shift+F5"))
                    .clicked()
                {
                    ui.close();
                    self.cancelar_execucao();
                }
                ui.separator();
                if ui.button("Commit").clicked() {
                    ui.close();
                    self.commit();
                }
                if ui.button("Rollback").clicked() {
                    ui.close();
                    self.rollback();
                }
            });
            ui.menu_button("Conexões", |ui| {
                if ui.button("Gerenciar conexões...").clicked() {
                    ui.close();
                    self.gerenciador.aberto = true;
                }
                ui.menu_button("Nova conexão", |ui| {
                    for d in Dialeto::TODOS {
                        if ui.button(d.nome()).clicked() {
                            ui.close();
                            self.nova_conexao(d);
                        }
                    }
                });
                ui.separator();
                if ui.button("Senha-mestra...").clicked() {
                    ui.close();
                    self.dialogo = Dialogo::SenhaMestra(EdSenhaMestra::default());
                }
                if ui
                    .add_enabled(modo_senha, egui::Button::new("Travar cofre agora"))
                    .clicked()
                {
                    ui.close();
                    self.travar_cofre();
                }
                ui.separator();
                if ui.button("Exportar conexões...").clicked() {
                    ui.close();
                    self.dialogo = Dialogo::Exportar(EdArquivoCofre::default());
                }
                if ui.button("Importar conexões...").clicked() {
                    ui.close();
                    if let Some(p) = rfd::FileDialog::new()
                        .add_filter("Cofre do EditBD", &["edbd", "cofre"])
                        .pick_file()
                    {
                        self.dialogo = Dialogo::Importar {
                            caminho: p,
                            estado: EdArquivoCofre::default(),
                        };
                    }
                }
            });
            ui.menu_button("Exibir", |ui| {
                if ui
                    .add(
                        egui::Button::new(if self.mostrar_lateral {
                            "Ocultar painel lateral"
                        } else {
                            "Mostrar painel lateral"
                        })
                        .shortcut_text("Ctrl+B"),
                    )
                    .clicked()
                {
                    ui.close();
                    self.mostrar_lateral = !self.mostrar_lateral;
                }
                ui.separator();
                let mut mudou = false;
                mudou |= ui
                    .radio_value(&mut self.prefs.tema, Tema::Escuro, "Tema escuro")
                    .changed();
                mudou |= ui
                    .radio_value(&mut self.prefs.tema, Tema::Claro, "Tema claro")
                    .changed();
                if ui.button("Fonte maior").clicked() {
                    self.prefs.tamanho_fonte = (self.prefs.tamanho_fonte + 1.0).min(32.0);
                    mudou = true;
                }
                if ui.button("Fonte menor").clicked() {
                    self.prefs.tamanho_fonte = (self.prefs.tamanho_fonte - 1.0).max(9.0);
                    mudou = true;
                }
                if mudou {
                    self.salvar_prefs();
                }
            });
            ui.menu_button("Ajuda", |ui| {
                if ui.button("Atalhos de teclado").clicked() {
                    ui.close();
                    self.dialogo = Dialogo::Atalhos;
                }
                if ui
                    .button(format!("Sobre o EditBD {}", editbd_nucleo::VERSAO))
                    .clicked()
                {
                    ui.close();
                    self.dialogo = Dialogo::Sobre;
                }
            });
        });
    }

    pub fn nova_conexao(&mut self, d: Dialeto) {
        self.gerenciador.aberto = true;
        self.gerenciador.edicao = Some(Edicao::nova(Conexao::nova(d), true));
    }

    pub fn faixa_abas(&mut self, ui: &mut egui::Ui) {
        let mut trocar = None;
        let mut fechar = None;
        let mut fechar_outras = None;
        let mut nova = false;
        egui::ScrollArea::horizontal()
            .id_salt("faixa_abas")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (i, a) in self.abas.iter().enumerate() {
                        let producao = a
                            .conexao_id
                            .as_deref()
                            .and_then(|id| self.vivas.iter().find(|v| v.cfg.id == id))
                            .is_some_and(|v| v.cfg.producao);
                        let mut titulo = a.titulo.clone();
                        if a.sujo_arquivo {
                            titulo.push_str(" •");
                        }
                        if a.exec.executando {
                            titulo.push_str(" ...");
                        }
                        let sel = i == self.ativa;
                        let r = ui.selectable_label(sel, titulo);
                        if producao {
                            let y = r.rect.bottom() - 1.0;
                            ui.painter().line_segment(
                                [egui::pos2(r.rect.left(), y), egui::pos2(r.rect.right(), y)],
                                Stroke::new(3.0, self.paleta.producao),
                            );
                        }
                        if r.clicked() {
                            trocar = Some(i);
                        }
                        if r.middle_clicked() {
                            fechar = Some(i);
                        }
                        let x = ui.add(
                            egui::Button::new(RichText::new("×").weak())
                                .frame(false)
                                .small(),
                        );
                        if x.on_hover_text("Fechar (Ctrl+W)").clicked() {
                            fechar = Some(i);
                        }
                        r.context_menu(|ui| {
                            if ui.button("Fechar").clicked() {
                                fechar = Some(i);
                                ui.close();
                            }
                            if ui.button("Fechar as outras").clicked() {
                                fechar_outras = Some(i);
                                ui.close();
                            }
                            if let Some(p) = &a.caminho
                                && ui.button("Copiar caminho").clicked()
                            {
                                ui.ctx().copy_text(p.to_string_lossy().into_owned());
                                ui.close();
                            }
                        });
                        ui.add_space(4.0);
                    }
                    if ui
                        .button("+")
                        .on_hover_text("Novo script (Ctrl+N)")
                        .clicked()
                    {
                        nova = true;
                    }
                });
            });
        if let Some(i) = trocar {
            self.trocar_aba(i);
        }
        if let Some(i) = fechar_outras {
            let manter = self.abas[i].id.clone();
            let ids: Vec<String> = self
                .abas
                .iter()
                .filter(|a| a.id != manter)
                .map(|a| a.id.clone())
                .collect();
            for id in ids {
                if let Some(k) = self.indice_aba(&id) {
                    self.fechar_aba(k);
                }
            }
        }
        if let Some(i) = fechar {
            self.fechar_aba(i);
        }
        if nova {
            self.nova_aba_vazia();
        }
    }

    pub fn barra_ferramentas(&mut self, ui: &mut egui::Ui) {
        let salvas = self.conexoes_salvas();
        let atual = self.aba().conexao_id.clone();
        let exec = self.aba().exec.executando;
        let mut escolher: Option<Option<String>> = None;
        let mut conectar = false;
        let mut desconectar = false;
        let mut autocommit: Option<bool> = None;
        let mut fazer_commit = false;
        let mut fazer_rollback = false;
        ui.horizontal_wrapped(|ui| {
            let nome_atual = atual
                .as_deref()
                .and_then(|id| salvas.iter().find(|c| c.id == id))
                .map(|c| c.nome.clone())
                .unwrap_or_else(|| "(sem conexão)".to_string());
            ui.label("Conexão:");
            egui::ComboBox::from_id_salt("combo_conexao")
                .width(220.0)
                .selected_text(nome_atual)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(atual.is_none(), "(sem conexão)")
                        .clicked()
                    {
                        escolher = Some(None);
                    }
                    for c in &salvas {
                        let t = format!("{}  ·  {}", c.nome, c.dialeto.nome());
                        if ui
                            .selectable_label(atual.as_deref() == Some(&c.id), t)
                            .clicked()
                        {
                            escolher = Some(Some(c.id.clone()));
                        }
                    }
                });
            if let Some(id) = atual.as_deref() {
                match self
                    .viva(id)
                    .map(|v| (&v.estado, v.autocommit, v.cfg.producao))
                {
                    Some((EstadoCon::Pronta { .. }, ac, producao)) => {
                        ui.colored_label(self.paleta.ok, "• conectado");
                        if producao {
                            ui.label(
                                RichText::new(" PRODUÇÃO ")
                                    .color(Color32::WHITE)
                                    .background_color(self.paleta.producao)
                                    .strong(),
                            );
                        }
                        let mut v = ac;
                        if ui.checkbox(&mut v, "Auto-commit").changed() {
                            autocommit = Some(v);
                        }
                        if !ac {
                            if ui.button("Commit").clicked() {
                                fazer_commit = true;
                            }
                            if ui.button("Rollback").clicked() {
                                fazer_rollback = true;
                            }
                        }
                        if ui.button("Desconectar").clicked() {
                            desconectar = true;
                        }
                    }
                    Some((EstadoCon::Conectando, _, _)) => {
                        ui.spinner();
                        ui.label("conectando...");
                    }
                    Some((EstadoCon::Falha(m), _, _)) => {
                        ui.colored_label(self.paleta.erro, "• falhou")
                            .on_hover_text(m.clone());
                        if ui.button("Tentar de novo").clicked() {
                            conectar = true;
                        }
                    }
                    None => {
                        ui.colored_label(self.paleta.aviso, "- desconectado");
                        if ui.button("Conectar").clicked() {
                            conectar = true;
                        }
                    }
                }
            }
            ui.separator();
            if exec {
                if ui.button("Cancelar").on_hover_text("Shift+F5").clicked() {
                    self.cancelar_execucao();
                }
                ui.spinner();
                if let Some((n, t)) = self.aba().exec.andamento {
                    ui.label(format!("comando {n} de {t}"));
                }
                if let Some(t) = self.aba().exec.inicio {
                    ui.label(crate::util::duracao(t.elapsed()));
                }
            } else {
                if ui
                    .button("Executar")
                    .on_hover_text("Comando sob o cursor ou seleção: Ctrl+Enter")
                    .clicked()
                {
                    self.executar(false);
                }
                if ui
                    .button("Script")
                    .on_hover_text("Script inteiro: F5")
                    .clicked()
                {
                    self.executar(true);
                }
            }
        });
        if fazer_commit {
            self.commit();
        }
        if fazer_rollback {
            self.rollback();
        }
        if let Some(e) = escolher {
            self.aba_mut().conexao_id = e.clone();
            self.indice_sujo = true;
            if let Some(id) = e
                && self.viva(&id).is_none()
            {
                self.conectar(&id, false);
            }
        }
        if conectar && let Some(id) = atual.clone() {
            self.conectar(&id, false);
        }
        if desconectar && let Some(id) = atual.clone() {
            self.desconectar(&id);
        }
        if let (Some(v), Some(id)) = (autocommit, atual) {
            self.definir_autocommit(&id, v);
        }
    }

    pub fn barra_status(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let a = self.aba();
            let byte = crate::util::byte_do_char(&a.texto, a.cursor);
            let linha = crate::eventos::linha_do_byte(&a.texto, byte);
            let ini = a.texto[..byte].rfind('\n').map(|p| p + 1).unwrap_or(0);
            let coluna = a.texto[ini..byte].chars().count() + 1;
            if let Some(m) = &self.mensagem {
                let cor = if m.erro {
                    self.paleta.erro
                } else {
                    ui.visuals().text_color()
                };
                ui.colored_label(cor, &m.texto);
            } else if let Some(v) = a.conexao_id.as_deref().and_then(|id| self.viva(id)) {
                match &v.estado {
                    EstadoCon::Pronta { versao } => {
                        ui.label(format!(
                            "{} · {}",
                            v.cfg.nome,
                            versao.lines().next().unwrap_or("")
                        ));
                    }
                    EstadoCon::Conectando => {
                        ui.label(format!("{} · conectando...", v.cfg.nome));
                    }
                    EstadoCon::Falha(_) => {
                        ui.label(format!("{} · sem conexão", v.cfg.nome));
                    }
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(format!("EditBD {}", editbd_nucleo::VERSAO));
                ui.separator();
                match (&self.salvo_as, self.tem_pendencia_de_gravacao()) {
                    (_, true) => ui.label("salvando..."),
                    (Some(h), false) => ui.label(format!("salvo às {h}")),
                    (None, false) => ui.label("auto save ligado"),
                };
                ui.separator();
                ui.label(format!("Ln {linha}, Col {coluna}"));
                let _ = ui.allocate_exact_size(egui::vec2(0.0, 0.0), Sense::hover());
            });
        });
    }
}
