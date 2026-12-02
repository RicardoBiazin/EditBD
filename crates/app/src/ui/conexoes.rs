//! Janela de gerenciamento de conexões (criar, editar, duplicar, testar, excluir).

use crate::app::{Dialogo, EditBdApp};
use editbd_nucleo::config::id_aleatorio;
use editbd_nucleo::{Conexao, Dialeto, Segredo, Tls, banco};
use eframe::egui::{self, RichText};
use std::sync::mpsc::{Receiver, channel};

pub struct Edicao {
    pub cfg: Conexao,
    pub senha_txt: String,
    pub porta_txt: String,
    pub nova: bool,
    pub erro: Option<String>,
    pub teste: Option<Receiver<Result<String, String>>>,
    pub resultado_teste: Option<Result<String, String>>,
}

impl Edicao {
    pub fn nova(cfg: Conexao, nova: bool) -> Edicao {
        let senha_txt = cfg
            .senha
            .as_ref()
            .map(|s| s.expor().to_string())
            .unwrap_or_default();
        let porta_txt = cfg.porta.map(|p| p.to_string()).unwrap_or_default();
        Edicao {
            cfg,
            senha_txt,
            porta_txt,
            nova,
            erro: None,
            teste: None,
            resultado_teste: None,
        }
    }

    /// Configuração pronta para usar/gravar, ou o motivo de não estar válida.
    fn montar(&self) -> Result<Conexao, String> {
        let mut c = self.cfg.clone();
        c.nome = c.nome.trim().to_string();
        c.servidor = c.servidor.trim().to_string();
        c.usuario = c.usuario.trim().to_string();
        c.banco = c.banco.trim().to_string();
        if c.nome.is_empty() {
            return Err("Dê um nome à conexão.".into());
        }
        if c.servidor.is_empty() {
            return Err(if c.dialeto == Dialeto::Sqlite {
                "Escolha o arquivo do banco."
            } else {
                "Informe o servidor."
            }
            .into());
        }
        c.porta = match self.porta_txt.trim() {
            "" => None,
            t => Some(
                t.parse::<u16>()
                    .map_err(|_| "A porta precisa ser um número de 1 a 65535.".to_string())?,
            ),
        };
        if c.dialeto != Dialeto::Sqlite && !c.auth_windows {
            c.senha = (!self.senha_txt.is_empty()).then(|| Segredo::new(self.senha_txt.clone()));
        } else {
            c.senha = None;
        }
        Ok(c)
    }
}

#[derive(Default)]
pub struct Gerenciador {
    pub aberto: bool,
    pub selecionada: Option<String>,
    pub edicao: Option<Edicao>,
}

impl Gerenciador {
    /// Recolhe o resultado do teste de conexão, se já terminou.
    pub fn sondar_teste(&mut self) {
        if let Some(e) = &mut self.edicao
            && let Some(rx) = &e.teste
            && let Ok(r) = rx.try_recv()
        {
            e.resultado_teste = Some(r);
            e.teste = None;
        }
    }
}

impl EditBdApp {
    pub fn duplicar_conexao(&mut self, id: &str) {
        let Some(mut c) = self.conexao_salva(id) else {
            return;
        };
        c.id = id_aleatorio();
        c.nome = format!("{} (cópia)", c.nome);
        let novo = c.id.clone();
        if let EstadoCofreRef::Aberto(cofre) = estado_mut(self) {
            cofre.conexoes.push(c);
        }
        if let Err(e) = self.salvar_cofre() {
            self.avisar_erro(format!("Não consegui gravar o cofre: {e}"));
        } else {
            self.gerenciador.selecionada = Some(novo);
        }
    }

    pub fn excluir_conexao(&mut self, id: &str) {
        self.desconectar(id);
        if let EstadoCofreRef::Aberto(cofre) = estado_mut(self) {
            cofre.conexoes.retain(|c| c.id != id);
        }
        for a in &mut self.abas {
            if a.conexao_id.as_deref() == Some(id) {
                a.conexao_id = None;
            }
        }
        self.indice_sujo = true;
        if let Err(e) = self.salvar_cofre() {
            self.avisar_erro(format!("Não consegui gravar o cofre: {e}"));
        }
        if self.gerenciador.selecionada.as_deref() == Some(id) {
            self.gerenciador.selecionada = None;
        }
    }

    fn gravar_edicao(&mut self) -> Result<(), String> {
        let cfg = self
            .gerenciador
            .edicao
            .as_ref()
            .ok_or("sem edição")?
            .montar()?;
        let id = cfg.id.clone();
        let nome = cfg.nome.clone();
        match estado_mut(self) {
            EstadoCofreRef::Aberto(cofre) => match cofre.conexoes.iter_mut().find(|c| c.id == id) {
                Some(existente) => *existente = cfg,
                None => cofre.conexoes.push(cfg),
            },
            EstadoCofreRef::Outro => return Err("O cofre está fechado.".into()),
        }
        self.salvar_cofre()?;
        // Mudou a configuração: a conexão aberta (se houver) é refeita sob demanda.
        self.desconectar(&id);
        self.gerenciador.selecionada = Some(id);
        self.avisar(format!("Conexão \"{nome}\" salva."));
        Ok(())
    }

    pub fn janela_conexoes(&mut self, ctx: &egui::Context) {
        if !self.gerenciador.aberto {
            return;
        }
        let mut aberto = true;
        let salvas = self.conexoes_salvas();
        let mut acao_nova: Option<Dialeto> = None;
        let mut acao_editar: Option<String> = None;
        let mut acao_conectar: Option<String> = None;
        let mut acao_duplicar: Option<String> = None;
        let mut acao_excluir: Option<String> = None;
        let mut selecionar: Option<String> = None;
        let sel = self.gerenciador.selecionada.clone();

        egui::Window::new("Conexões")
            .open(&mut aberto)
            .default_size([760.0, 520.0])
            .collapsible(false)
            .show(ctx, |ui| {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(210.0);
                        ui.horizontal(|ui| {
                            ui.menu_button("Nova...", |ui| {
                                for d in Dialeto::TODOS {
                                    if ui.button(d.nome()).clicked() {
                                        acao_nova = Some(d);
                                        ui.close();
                                    }
                                }
                            });
                            let tem = sel.is_some();
                            if ui.add_enabled(tem, egui::Button::new("Duplicar")).clicked() {
                                acao_duplicar = sel.clone();
                            }
                            if ui.add_enabled(tem, egui::Button::new("Excluir")).clicked() {
                                acao_excluir = sel.clone();
                            }
                        });
                        ui.separator();
                        egui::ScrollArea::vertical()
                            .id_salt("lista_conexoes")
                            .max_height(430.0)
                            .show(ui, |ui| {
                                for c in &salvas {
                                    let t = format!("{}  ·  {}", c.nome, c.dialeto.nome());
                                    let r = ui.selectable_label(sel.as_deref() == Some(&c.id), t);
                                    if r.clicked() {
                                        selecionar = Some(c.id.clone());
                                        acao_editar = Some(c.id.clone());
                                    }
                                    if r.double_clicked() {
                                        acao_conectar = Some(c.id.clone());
                                    }
                                }
                                if salvas.is_empty() {
                                    ui.weak("Nenhuma conexão.");
                                }
                            });
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        self.formulario(ui);
                    });
                });
            });
        if !aberto {
            self.gerenciador.aberto = false;
            self.gerenciador.edicao = None;
        }
        if let Some(id) = selecionar {
            self.gerenciador.selecionada = Some(id);
        }
        if let Some(d) = acao_nova {
            self.gerenciador.edicao = Some(Edicao::nova(Conexao::nova(d), true));
        }
        if let Some(id) = acao_editar
            && let Some(cfg) = self.conexao_salva(&id)
        {
            self.gerenciador.edicao = Some(Edicao::nova(cfg, false));
        }
        if let Some(id) = acao_duplicar {
            self.duplicar_conexao(&id);
        }
        if let Some(id) = acao_excluir {
            self.dialogo = Dialogo::ExcluirConexao(id);
        }
        if let Some(id) = acao_conectar {
            self.conectar(&id, true);
        }
    }

    fn formulario(&mut self, ui: &mut egui::Ui) {
        let pal = self.paleta;
        let mut salvar = false;
        let mut cancelar = false;
        let mut testar = false;
        let Some(e) = &mut self.gerenciador.edicao else {
            ui.add_space(30.0);
            ui.weak("Escolha uma conexão da lista ou crie uma nova.");
            return;
        };
        ui.set_min_width(440.0);
        ui.heading(if e.nova {
            "Nova conexão"
        } else {
            "Editar conexão"
        });
        ui.add_space(4.0);
        let d = e.cfg.dialeto;
        egui::Grid::new("form_conexao").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            ui.label("Nome");
            ui.add(egui::TextEdit::singleline(&mut e.cfg.nome).desired_width(300.0));
            ui.end_row();

            ui.label("Banco de dados");
            let mut novo_d = d;
            egui::ComboBox::from_id_salt("form_dialeto").selected_text(d.nome()).show_ui(ui, |ui| {
                for x in Dialeto::TODOS {
                    ui.selectable_value(&mut novo_d, x, x.nome());
                }
            });
            ui.end_row();
            if novo_d != d {
                // Troca de banco: ajusta porta e TLS se ainda estavam nos valores padrão.
                let porta_antiga = d.porta_padrao().map(|p| p.to_string()).unwrap_or_default();
                if e.porta_txt.is_empty() || e.porta_txt == porta_antiga {
                    e.porta_txt = novo_d.porta_padrao().map(|p| p.to_string()).unwrap_or_default();
                }
                if novo_d == Dialeto::Sqlite {
                    e.cfg.tls = Tls::Desativado;
                } else if d == Dialeto::Sqlite {
                    e.cfg.tls = Tls::Preferir;
                    if e.cfg.servidor.is_empty() || e.cfg.servidor.contains(['\\', '/']) {
                        e.cfg.servidor = "localhost".into();
                    }
                }
                e.cfg.dialeto = novo_d;
            }
            let d = e.cfg.dialeto;

            if d == Dialeto::Sqlite {
                ui.label("Arquivo");
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut e.cfg.servidor).desired_width(250.0));
                    if ui.button("Procurar...").clicked()
                        && let Some(p) = rfd::FileDialog::new()
                            .add_filter("SQLite", &["db", "sqlite", "sqlite3", "db3"])
                            .add_filter("Todos", &["*"])
                            .pick_file()
                        {
                            e.cfg.servidor = p.to_string_lossy().into_owned();
                        }
                });
                ui.end_row();
            } else {
                ui.label("Servidor");
                ui.add(egui::TextEdit::singleline(&mut e.cfg.servidor).desired_width(300.0));
                ui.end_row();

                ui.label("Porta");
                ui.add(egui::TextEdit::singleline(&mut e.porta_txt).desired_width(80.0));
                ui.end_row();

                ui.label(if d == Dialeto::Oracle { "Serviço" } else { "Banco" });
                ui.add(egui::TextEdit::singleline(&mut e.cfg.banco).desired_width(300.0));
                ui.end_row();

                if d == Dialeto::SqlServer {
                    ui.label("Autenticação");
                    ui.checkbox(&mut e.cfg.auth_windows, "Integrada do Windows");
                    ui.end_row();
                }
                if !e.cfg.auth_windows {
                    ui.label("Usuário");
                    ui.add(egui::TextEdit::singleline(&mut e.cfg.usuario).desired_width(300.0));
                    ui.end_row();

                    ui.label("Senha");
                    ui.add(egui::TextEdit::singleline(&mut e.senha_txt).password(true).desired_width(300.0));
                    ui.end_row();

                    ui.label("");
                    ui.checkbox(&mut e.cfg.salvar_senha, "Guardar a senha no cofre")
                        .on_hover_text("Desmarcado: a senha é pedida a cada conexão e nunca vai para o disco.");
                    ui.end_row();
                }

                ui.label("Criptografia (TLS)");
                egui::ComboBox::from_id_salt("form_tls").selected_text(e.cfg.tls.nome()).show_ui(ui, |ui| {
                    for t in Tls::TODOS {
                        ui.selectable_value(&mut e.cfg.tls, t, t.nome());
                    }
                });
                ui.end_row();

                if e.cfg.tls == Tls::Verificar {
                    ui.label("Certificado da CA");
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut e.cfg.ca_arquivo).hint_text("(opcional) arquivo .pem").desired_width(220.0));
                        if ui.button("Procurar...").clicked()
                            && let Some(p) = rfd::FileDialog::new().add_filter("Certificado", &["pem", "crt", "cer"]).pick_file() {
                                e.cfg.ca_arquivo = p.to_string_lossy().into_owned();
                            }
                    });
                    ui.end_row();
                }
            }

            if d == Dialeto::Oracle {
                ui.label("Instant Client");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut e.cfg.cliente_oracle)
                            .hint_text("pasta com oci.dll (vazio = PATH)")
                            .desired_width(220.0),
                    );
                    if ui.button("Procurar...").clicked()
                        && let Some(p) = rfd::FileDialog::new().pick_folder() {
                            e.cfg.cliente_oracle = p.to_string_lossy().into_owned();
                        }
                });
                ui.end_row();
            }

            ui.label("Proteções");
            ui.vertical(|ui| {
                ui.checkbox(&mut e.cfg.somente_leitura, "Somente leitura (bloqueia escritas)");
                ui.checkbox(&mut e.cfg.producao, "Produção (faixa vermelha e confirmação antes de escrever)");
                ui.checkbox(&mut e.cfg.autocommit, "Auto-commit ligado ao conectar");
            });
            ui.end_row();

            ui.label("Notas");
            ui.add(egui::TextEdit::multiline(&mut e.cfg.notas).desired_rows(2).desired_width(300.0));
            ui.end_row();
        });

        ui.add_space(8.0);
        if let Some(m) = &e.erro {
            ui.colored_label(pal.erro, m);
        }
        if e.teste.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("testando...");
            });
        }
        match &e.resultado_teste {
            Some(Ok(v)) => {
                ui.colored_label(pal.ok, format!("Conexão ok — {v}"));
            }
            Some(Err(m)) => {
                ui.colored_label(pal.erro, format!("Falhou: {m}"));
            }
            None => {}
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(e.teste.is_none(), egui::Button::new("Testar"))
                .clicked()
            {
                testar = true;
            }
            if ui.button(RichText::new("Salvar").strong()).clicked() {
                salvar = true;
            }
            if ui.button("Cancelar").clicked() {
                cancelar = true;
            }
        });

        if testar {
            e.resultado_teste = None;
            match e.montar() {
                Ok(cfg) => {
                    // Se a senha não está no formulário mas a conexão já existe no cofre, usa a de lá.
                    let (tx, rx) = channel();
                    e.teste = Some(rx);
                    e.erro = None;
                    let repintar = self.repintar.clone();
                    std::thread::spawn(move || {
                        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            let mut drv = banco::conectar(&cfg).map_err(|x| x.to_string())?;
                            Ok::<String, String>(drv.versao_servidor())
                        }))
                        .unwrap_or_else(|_| Err("O driver falhou de forma inesperada.".into()));
                        let _ = tx.send(r);
                        repintar();
                    });
                }
                Err(m) => e.erro = Some(m),
            }
        }
        if cancelar {
            self.gerenciador.edicao = None;
        }
        if salvar {
            let r = self.gravar_edicao();
            match r {
                Ok(()) => self.gerenciador.edicao = None,
                Err(m) => {
                    if let Some(e) = &mut self.gerenciador.edicao {
                        e.erro = Some(m);
                    }
                }
            }
        }
    }
}

/// Acesso mutável ao cofre sem emprestar o `self` inteiro.
pub enum EstadoCofreRef<'a> {
    Aberto(&'a mut editbd_nucleo::cofre::Cofre),
    Outro,
}

fn estado_mut(app: &mut EditBdApp) -> EstadoCofreRef<'_> {
    match &mut app.cofre {
        crate::app::EstadoCofre::Aberto(c) => EstadoCofreRef::Aberto(c),
        _ => EstadoCofreRef::Outro,
    }
}
