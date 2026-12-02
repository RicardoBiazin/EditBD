//! Diálogos: preferências, sobre, atalhos, confirmações e operações do cofre.

use crate::app::{Dialogo, EdArquivoCofre, EditBdApp, EstadoCofre};
use crate::prefs::Tema;
use editbd_nucleo::cofre::{Cofre, Modo, ParamsArgon};
use eframe::egui::{self, Align2, RichText};
use zeroize::Zeroize;

const MIN_SENHA: usize = 8;

fn janela<'a>(titulo: &'a str) -> egui::Window<'a> {
    egui::Window::new(titulo)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
}

impl EditBdApp {
    pub fn dialogos(&mut self, ctx: &egui::Context) {
        if let Some(t) = self.copiar_pendente.take() {
            ctx.copy_text(t);
        }
        let dlg = std::mem::replace(&mut self.dialogo, Dialogo::Nenhum);
        let mantido = match dlg {
            Dialogo::Nenhum => Dialogo::Nenhum,
            Dialogo::Preferencias => self.dlg_preferencias(ctx),
            Dialogo::Sobre => self.dlg_sobre(ctx),
            Dialogo::Atalhos => self.dlg_atalhos(ctx),
            Dialogo::SenhaConexao(s) => self.dlg_senha_conexao(ctx, s),
            Dialogo::Confirmar(c) => self.dlg_confirmar(ctx, c),
            Dialogo::SenhaMestra(e) => self.dlg_senha_mestra(ctx, e),
            Dialogo::Exportar(e) => self.dlg_exportar(ctx, e),
            Dialogo::Importar { caminho, estado } => self.dlg_importar(ctx, caminho, estado),
            Dialogo::ExcluirConexao(id) => self.dlg_excluir(ctx, id),
        };
        // Se o diálogo abriu outro durante o desenho, o novo vence.
        if matches!(self.dialogo, Dialogo::Nenhum) {
            self.dialogo = mantido;
        }
    }

    fn dlg_preferencias(&mut self, ctx: &egui::Context) -> Dialogo {
        let mut aberto = true;
        let mut mudou = false;
        janela("Preferências").open(&mut aberto).show(ctx, |ui| {
            let p = &mut self.prefs;
            egui::Grid::new("prefs").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                ui.label("Tema");
                ui.horizontal(|ui| {
                    mudou |= ui.radio_value(&mut p.tema, Tema::Escuro, "Escuro").changed();
                    mudou |= ui.radio_value(&mut p.tema, Tema::Claro, "Claro").changed();
                });
                ui.end_row();
                ui.label("Tamanho da fonte");
                mudou |= ui.add(egui::Slider::new(&mut p.tamanho_fonte, 9.0..=32.0).step_by(1.0)).changed();
                ui.end_row();
                ui.label("Editor");
                ui.vertical(|ui| {
                    mudou |= ui.checkbox(&mut p.numeros_de_linha, "Números de linha").changed();
                    mudou |= ui.checkbox(&mut p.destaque, "Destaque de sintaxe").changed();
                });
                ui.end_row();
                ui.label("Auto save");
                mudou |= ui
                    .checkbox(&mut p.salvar_no_arquivo, "Gravar também no arquivo .sql aberto")
                    .on_hover_text("A sessão (todas as abas) é sempre gravada 1 s depois de parar de digitar.")
                    .changed();
                ui.end_row();
                ui.label("Execução");
                ui.vertical(|ui| {
                    mudou |= ui.checkbox(&mut p.parar_no_erro, "Parar o script no primeiro erro").changed();
                    mudou |= ui.checkbox(&mut p.confirmar_sem_where, "Confirmar UPDATE/DELETE sem WHERE").changed();
                });
                ui.end_row();
                ui.label("Linhas por consulta");
                mudou |= ui
                    .add(egui::DragValue::new(&mut p.limite_linhas).range(10..=1_000_000).speed(50.0))
                    .on_hover_text("Quantas linhas buscar de cada vez. \"Buscar mais\" traz o próximo lote.")
                    .changed();
                ui.end_row();
                ui.label("Travar cofre após");
                ui.horizontal(|ui| {
                    mudou |= ui.add(egui::DragValue::new(&mut p.minutos_travar_cofre).range(0..=240).suffix(" min")).changed();
                    ui.weak("(0 = nunca; só vale com senha-mestra)");
                });
                ui.end_row();
            });
        });
        if mudou {
            self.salvar_prefs();
        }
        if aberto {
            Dialogo::Preferencias
        } else {
            Dialogo::Nenhum
        }
    }

    fn dlg_sobre(&mut self, ctx: &egui::Context) -> Dialogo {
        let mut aberto = true;
        janela("Sobre o EditBD").open(&mut aberto).show(ctx, |ui| {
            ui.heading(format!("EditBD {}", editbd_nucleo::VERSAO));
            ui.label("Editor de scripts SQL para vários bancos: Oracle, PostgreSQL, MySQL/MariaDB, SQL Server e SQLite.");
            ui.add_space(6.0);
            ui.label("Licença MIT. github.com/RicardoBiazin/EditBD");
            ui.add_space(6.0);
            ui.label(format!("Dados: {}", self.dados.display()));
            if ui.button("Abrir pasta de dados").clicked() {
                let _ = std::process::Command::new("explorer").arg(&self.dados).spawn();
            }
        });
        if aberto {
            Dialogo::Sobre
        } else {
            Dialogo::Nenhum
        }
    }

    fn dlg_atalhos(&mut self, ctx: &egui::Context) -> Dialogo {
        let mut aberto = true;
        janela("Atalhos de teclado")
            .open(&mut aberto)
            .show(ctx, |ui| {
                egui::Grid::new("atalhos")
                    .num_columns(2)
                    .spacing([20.0, 4.0])
                    .show(ui, |ui| {
                        for (a, d) in [
                            (
                                "Ctrl+Enter",
                                "Executar o comando sob o cursor (ou a seleção)",
                            ),
                            ("F5", "Executar o script inteiro"),
                            ("Shift+F5", "Cancelar a execução"),
                            ("Ctrl+Espaço", "Autocompletar"),
                            ("Ctrl+/", "Comentar ou descomentar linhas"),
                            ("Ctrl+F / F3", "Buscar / próximo (Shift+F3 anterior)"),
                            ("Ctrl+N", "Novo script"),
                            ("Ctrl+O", "Abrir arquivo"),
                            ("Ctrl+S", "Salvar no arquivo"),
                            ("Ctrl+Shift+S", "Salvar como"),
                            ("Ctrl+W", "Fechar a aba"),
                            ("Ctrl+Shift+T", "Reabrir a última aba fechada"),
                            ("Ctrl+Tab", "Próxima aba (Ctrl+Shift+Tab anterior)"),
                            ("Ctrl+B", "Mostrar ou ocultar o painel lateral"),
                            ("Ctrl+Shift+C", "Gerenciar conexões"),
                            ("Ctrl+Shift+F", "Formatar SQL (seleção ou script)"),
                            ("F6", "Ir para os resultados (setas andam, Esc volta)"),
                            ("Ctrl+,", "Preferências"),
                            ("F1", "Esta lista"),
                        ] {
                            ui.label(RichText::new(a).monospace().strong());
                            ui.label(d);
                            ui.end_row();
                        }
                    });
            });
        if aberto {
            Dialogo::Atalhos
        } else {
            Dialogo::Nenhum
        }
    }

    fn dlg_senha_conexao(
        &mut self,
        ctx: &egui::Context,
        mut s: crate::app::SenhaConexao,
    ) -> Dialogo {
        let nome = self
            .conexao_salva(&s.con_id)
            .map(|c| c.nome)
            .unwrap_or_default();
        let mut conectar = false;
        let mut cancelar = false;
        janela("Senha da conexão").show(ctx, |ui| {
            ui.label(format!(
                "A senha de \"{nome}\" não foi guardada. Digite para conectar."
            ));
            let r = ui.add(
                egui::TextEdit::singleline(&mut s.senha)
                    .password(true)
                    .desired_width(280.0),
            );
            if !r.has_focus() && !r.lost_focus() {
                r.request_focus();
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                conectar = true;
            }
            ui.horizontal(|ui| {
                if ui.button("Conectar").clicked() {
                    conectar = true;
                }
                if ui.button("Cancelar").clicked() {
                    cancelar = true;
                }
            });
        });
        if conectar {
            let senha = std::mem::take(&mut s.senha);
            self.conectar_com_senha(&s.con_id, senha, s.abrir_aba);
            return Dialogo::Nenhum;
        }
        if cancelar {
            s.senha.zeroize();
            return Dialogo::Nenhum;
        }
        Dialogo::SenhaConexao(s)
    }

    fn dlg_confirmar(&mut self, ctx: &egui::Context, c: crate::app::Confirmacao) -> Dialogo {
        let mut executar = false;
        let mut cancelar = false;
        janela("Confirmar execução").show(ctx, |ui| {
            ui.colored_label(self.paleta.aviso, "Atenção:");
            for m in &c.motivos {
                ui.label(format!("• {m}"));
            }
            ui.add_space(6.0);
            ui.label("Executar mesmo assim?");
            ui.horizontal(|ui| {
                if ui.button(RichText::new("Executar").strong()).clicked() {
                    executar = true;
                }
                if ui.button("Cancelar").clicked() {
                    cancelar = true;
                }
            });
        });
        if executar {
            self.disparar(&c.aba_id, c.cmds);
            return Dialogo::Nenhum;
        }
        if cancelar {
            return Dialogo::Nenhum;
        }
        Dialogo::Confirmar(c)
    }

    fn dlg_excluir(&mut self, ctx: &egui::Context, id: String) -> Dialogo {
        let nome = self.conexao_salva(&id).map(|c| c.nome).unwrap_or_default();
        let mut sim = false;
        let mut nao = false;
        janela("Excluir conexão").show(ctx, |ui| {
            ui.label(format!(
                "Excluir a conexão \"{nome}\" do cofre? Isso não tem volta."
            ));
            ui.horizontal(|ui| {
                if ui
                    .button(RichText::new("Excluir").color(self.paleta.erro))
                    .clicked()
                {
                    sim = true;
                }
                if ui.button("Cancelar").clicked() {
                    nao = true;
                }
            });
        });
        if sim {
            self.excluir_conexao(&id);
            return Dialogo::Nenhum;
        }
        if nao {
            return Dialogo::Nenhum;
        }
        Dialogo::ExcluirConexao(id)
    }

    fn dlg_senha_mestra(
        &mut self,
        ctx: &egui::Context,
        mut e: crate::app::EdSenhaMestra,
    ) -> Dialogo {
        let modo = self.cofre_aberto().map(|c| c.modo()).unwrap_or(Modo::Dpapi);
        let pal = self.paleta;
        let mut aplicar = false;
        let mut remover = false;
        let mut fechar = false;
        janela("Senha-mestra do cofre").show(ctx, |ui| {
            ui.set_width(380.0);
            match modo {
                Modo::Dpapi => {
                    ui.label("Hoje o cofre abre sozinho, protegido pela sua conta do Windows (DPAPI).");
                    ui.label("Com senha-mestra, o EditBD pede a senha ao abrir e depois de ficar parado.");
                }
                Modo::Senha => {
                    ui.label("O cofre está protegido por senha-mestra (Argon2id).");
                }
            }
            ui.add_space(6.0);
            egui::Grid::new("sm").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                if modo == Modo::Senha {
                    ui.label("Senha atual");
                    ui.add(egui::TextEdit::singleline(&mut e.atual).password(true));
                    ui.end_row();
                }
                ui.label("Nova senha");
                ui.add(egui::TextEdit::singleline(&mut e.nova).password(true));
                ui.end_row();
                ui.label("Repita");
                ui.add(egui::TextEdit::singleline(&mut e.repete).password(true));
                ui.end_row();
            });
            ui.weak(format!("Mínimo de {MIN_SENHA} caracteres. Não há como recuperar uma senha perdida."));
            if let Some(m) = &e.erro {
                ui.colored_label(pal.erro, m);
            }
            ui.horizontal(|ui| {
                let rotulo = if modo == Modo::Senha { "Trocar senha" } else { "Definir senha" };
                if ui.button(RichText::new(rotulo).strong()).clicked() {
                    aplicar = true;
                }
                if modo == Modo::Senha && ui.button("Remover senha-mestra").clicked() {
                    remover = true;
                }
                if ui.button("Fechar").clicked() {
                    fechar = true;
                }
            });
        });
        if fechar {
            e.atual.zeroize();
            e.nova.zeroize();
            e.repete.zeroize();
            return Dialogo::Nenhum;
        }
        if aplicar || remover {
            e.erro = None;
            // Confere a senha atual antes de mexer em qualquer coisa.
            if modo == Modo::Senha
                && let Err(x) = Cofre::abrir(&self.caminho_cofre, Some(&e.atual))
            {
                e.erro = Some(format!("Senha atual: {x}"));
                return Dialogo::SenhaMestra(e);
            }
            if remover {
                let r = match &mut self.cofre {
                    EstadoCofre::Aberto(c) => c.remover_senha_mestra().map_err(|x| x.to_string()),
                    _ => Err("O cofre está fechado.".into()),
                };
                match r {
                    Ok(()) => {
                        self.avisar("Senha-mestra removida. O cofre volta a abrir sozinho nesta conta do Windows.");
                        return Dialogo::Nenhum;
                    }
                    Err(x) => e.erro = Some(x),
                }
            } else if e.nova.chars().count() < MIN_SENHA {
                e.erro = Some(format!("Use pelo menos {MIN_SENHA} caracteres."));
            } else if e.nova != e.repete {
                e.erro = Some("As senhas não são iguais.".into());
            } else {
                let r = match &mut self.cofre {
                    EstadoCofre::Aberto(c) => c
                        .definir_senha_mestra(&e.nova, ParamsArgon::default())
                        .map_err(|x| x.to_string()),
                    _ => Err("O cofre está fechado.".into()),
                };
                match r {
                    Ok(()) => {
                        e.atual.zeroize();
                        e.nova.zeroize();
                        e.repete.zeroize();
                        self.avisar("Senha-mestra definida.");
                        return Dialogo::Nenhum;
                    }
                    Err(x) => e.erro = Some(x),
                }
            }
        }
        Dialogo::SenhaMestra(e)
    }

    fn dlg_exportar(&mut self, ctx: &egui::Context, mut e: EdArquivoCofre) -> Dialogo {
        let pal = self.paleta;
        let mut ir = false;
        let mut fechar = false;
        janela("Exportar conexões").show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label("As conexões vão para um arquivo cifrado por esta senha (inclusive as senhas guardadas).");
            ui.label("Use a mesma senha para importar em outro computador.");
            egui::Grid::new("exp").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                ui.label("Senha do arquivo");
                ui.add(egui::TextEdit::singleline(&mut e.senha).password(true));
                ui.end_row();
                ui.label("Repita");
                ui.add(egui::TextEdit::singleline(&mut e.repete).password(true));
                ui.end_row();
            });
            if let Some(m) = &e.erro {
                ui.colored_label(pal.erro, m);
            }
            if let Some(m) = &e.ok {
                ui.colored_label(pal.ok, m);
            }
            ui.horizontal(|ui| {
                if ui.button(RichText::new("Escolher arquivo e exportar").strong()).clicked() {
                    ir = true;
                }
                if ui.button("Fechar").clicked() {
                    fechar = true;
                }
            });
        });
        if fechar {
            e.senha.zeroize();
            e.repete.zeroize();
            return Dialogo::Nenhum;
        }
        if ir {
            e.erro = None;
            e.ok = None;
            if e.senha.chars().count() < MIN_SENHA {
                e.erro = Some(format!("Use pelo menos {MIN_SENHA} caracteres."));
            } else if e.senha != e.repete {
                e.erro = Some("As senhas não são iguais.".into());
            } else if let Some(p) = rfd::FileDialog::new()
                .set_file_name("conexoes.edbd")
                .add_filter("Cofre do EditBD", &["edbd"])
                .save_file()
            {
                let r = match &self.cofre {
                    EstadoCofre::Aberto(c) => c
                        .exportar(&p, &e.senha, ParamsArgon::default())
                        .map_err(|x| x.to_string()),
                    _ => Err("O cofre está fechado.".into()),
                };
                match r {
                    Ok(()) => e.ok = Some(format!("Exportado em {}", p.display())),
                    Err(x) => e.erro = Some(x),
                }
            }
        }
        Dialogo::Exportar(e)
    }

    fn dlg_importar(
        &mut self,
        ctx: &egui::Context,
        caminho: std::path::PathBuf,
        mut e: EdArquivoCofre,
    ) -> Dialogo {
        let pal = self.paleta;
        let mut ir = false;
        let mut fechar = false;
        janela("Importar conexões").show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(format!("Arquivo: {}", caminho.display()));
            ui.horizontal(|ui| {
                ui.label("Senha do arquivo");
                ui.add(egui::TextEdit::singleline(&mut e.senha).password(true));
            });
            if let Some(m) = &e.erro {
                ui.colored_label(pal.erro, m);
            }
            ui.horizontal(|ui| {
                if ui.button(RichText::new("Importar").strong()).clicked() {
                    ir = true;
                }
                if ui.button("Cancelar").clicked() {
                    fechar = true;
                }
            });
        });
        if fechar {
            e.senha.zeroize();
            return Dialogo::Nenhum;
        }
        if ir {
            match Cofre::importar(&caminho, &e.senha) {
                Ok(lista) => {
                    let n = lista.len();
                    if let EstadoCofre::Aberto(c) = &mut self.cofre {
                        for mut x in lista {
                            if c.conexoes.iter().any(|y| y.id == x.id) {
                                x.id = editbd_nucleo::config::id_aleatorio();
                                x.nome = format!("{} (importada)", x.nome);
                            }
                            c.conexoes.push(x);
                        }
                    }
                    e.senha.zeroize();
                    match self.salvar_cofre() {
                        Ok(()) => self.avisar(format!("{n} conexão(ões) importada(s).")),
                        Err(x) => self
                            .avisar_erro(format!("Importei, mas não consegui gravar o cofre: {x}")),
                    }
                    return Dialogo::Nenhum;
                }
                Err(x) => e.erro = Some(x.to_string()),
            }
        }
        Dialogo::Importar { caminho, estado: e }
    }
}
