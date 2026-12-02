//! Painel lateral: conexões, schemas, tabelas e colunas.

use crate::app::{Dialogo, EditBdApp};
use crate::estado::{AcaoObjeto, Carga, ChaveObj, EstadoCon};
use crate::ui::conexoes::Edicao;
use editbd_nucleo::Dialeto;
use editbd_nucleo::metadados::{Objeto, TipoObjeto};
use eframe::egui::{self, CollapsingHeader, RichText, Sense};

/// Quantos itens por schema são desenhados de uma vez (o filtro reduz a lista).
const MAX_ITENS: usize = 1500;

enum Cmd {
    Conectar(String),
    Desconectar(String),
    Editar(String),
    Duplicar(String),
    Excluir(String),
    Atualizar(String),
    NovaAba(String),
    Colunas(String, Objeto),
    Gerar(String, Objeto, AcaoObjeto),
    Copiar(String),
    Inserir(String),
}

impl EditBdApp {
    pub fn arvore(&mut self, ui: &mut egui::Ui) {
        let mut cmds: Vec<Cmd> = Vec::new();
        let mut nova: Option<Dialeto> = None;
        let mut alternar: Option<String> = None;
        ui.horizontal(|ui| {
            ui.strong("Conexões");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.menu_button("+", |ui| {
                    for d in Dialeto::TODOS {
                        if ui.button(d.nome()).clicked() {
                            nova = Some(d);
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text("Nova conexão");
                if ui
                    .button("Gerenciar")
                    .on_hover_text("Gerenciar conexões")
                    .clicked()
                {
                    self.gerenciador.aberto = true;
                }
            });
        });
        ui.add(
            egui::TextEdit::singleline(&mut self.filtro_arvore)
                .hint_text("Filtrar tabelas...")
                .desired_width(f32::INFINITY),
        );
        ui.separator();

        let salvas = self.conexoes_salvas();
        if salvas.is_empty() {
            ui.add_space(8.0);
            ui.weak("Nenhuma conexão ainda.");
            ui.weak("Use + para criar a primeira.");
        }
        let filtro = self.filtro_arvore.trim().to_lowercase();
        let pal = self.paleta;
        egui::ScrollArea::both()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for c in &salvas {
                    let viva = self.vivas.iter().find(|v| v.cfg.id == c.id);
                    let (cor, dica) = match viva.map(|v| &v.estado) {
                        Some(EstadoCon::Pronta { versao }) => (
                            pal.ok,
                            format!("Conectado — {}", versao.lines().next().unwrap_or("")),
                        ),
                        Some(EstadoCon::Conectando) => (pal.aviso, "Conectando...".to_string()),
                        Some(EstadoCon::Falha(m)) => (pal.erro, format!("Falhou: {m}")),
                        None => (
                            ui.visuals().weak_text_color(),
                            "Desconectado (duplo clique conecta)".to_string(),
                        ),
                    };
                    let titulo = RichText::new(format!("• {}", c.nome)).color(cor);
                    let pronta = viva.is_some_and(|v| v.pronta());
                    let id_c = c.id.clone();
                    // Aberta ou fechada é decisão nossa: a conexão se abre sozinha ao conectar.
                    let aberta = viva.is_some() && self.arvore_abertas.contains(&c.id);
                    let cab = CollapsingHeader::new(titulo)
                        .id_salt(("con", &c.id))
                        .open(Some(aberta));
                    let r = cab.show(ui, |ui| {
                        let Some(v) = viva else { return };
                        match &v.objetos {
                            Carga::Nada => {
                                ui.weak("...");
                            }
                            Carga::Carregando => {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.weak("lendo catálogo...");
                                });
                            }
                            Carga::Erro(e) => {
                                ui.colored_label(pal.erro, format!("Erro: {e}"));
                                if ui.small_button("Tentar de novo").clicked() {
                                    cmds.push(Cmd::Atualizar(id_c.clone()));
                                }
                            }
                            Carga::Pronta(objs) => {
                                self.desenhar_objetos(
                                    ui,
                                    &id_c,
                                    v.cfg.dialeto,
                                    objs,
                                    &filtro,
                                    &mut cmds,
                                );
                            }
                        }
                    });
                    let cab_resp = r.header_response.interact(Sense::click());
                    if cab_resp.clicked() && viva.is_some() {
                        alternar = Some(c.id.clone());
                    }
                    cab_resp.clone().on_hover_text(dica);
                    if cab_resp.double_clicked() && !pronta && viva.is_none() {
                        cmds.push(Cmd::Conectar(c.id.clone()));
                    }
                    cab_resp.context_menu(|ui| {
                        if viva.is_none()
                            || matches!(viva.map(|v| &v.estado), Some(EstadoCon::Falha(_)))
                        {
                            if ui.button("Conectar").clicked() {
                                cmds.push(Cmd::Conectar(c.id.clone()));
                                ui.close();
                            }
                        } else if ui.button("Desconectar").clicked() {
                            cmds.push(Cmd::Desconectar(c.id.clone()));
                            ui.close();
                        }
                        if ui.button("Novo script nesta conexão").clicked() {
                            cmds.push(Cmd::NovaAba(c.id.clone()));
                            ui.close();
                        }
                        if pronta && ui.button("Atualizar objetos").clicked() {
                            cmds.push(Cmd::Atualizar(c.id.clone()));
                            ui.close();
                        }
                        ui.separator();
                        if ui.button("Editar...").clicked() {
                            cmds.push(Cmd::Editar(c.id.clone()));
                            ui.close();
                        }
                        if ui.button("Duplicar").clicked() {
                            cmds.push(Cmd::Duplicar(c.id.clone()));
                            ui.close();
                        }
                        if ui.button("Excluir...").clicked() {
                            cmds.push(Cmd::Excluir(c.id.clone()));
                            ui.close();
                        }
                    });
                }
            });

        if let Some(id) = alternar
            && !self.arvore_abertas.remove(&id)
        {
            self.arvore_abertas.insert(id);
        }
        if let Some(d) = nova {
            self.nova_conexao(d);
        }
        for c in cmds {
            self.executar_cmd_arvore(c);
        }
    }

    fn desenhar_objetos(
        &self,
        ui: &mut egui::Ui,
        con_id: &str,
        d: Dialeto,
        objs: &[Objeto],
        filtro: &str,
        cmds: &mut Vec<Cmd>,
    ) {
        if objs.is_empty() {
            ui.weak("(nenhuma tabela)");
            return;
        }
        // Agrupa por schema, mantendo a ordem em que vieram.
        let mut grupos: Vec<(Option<&str>, Vec<&Objeto>)> = Vec::new();
        for o in objs {
            if !filtro.is_empty() && !o.nome.to_lowercase().contains(filtro) {
                continue;
            }
            match grupos.iter_mut().find(|(s, _)| *s == o.schema.as_deref()) {
                Some((_, v)) => v.push(o),
                None => grupos.push((o.schema.as_deref(), vec![o])),
            }
        }
        if grupos.is_empty() {
            ui.weak("(nada encontrado)");
            return;
        }
        let uma_so = grupos.len() == 1;
        for (schema, lista) in grupos {
            let rotulo = schema.unwrap_or("(principal)");
            let mut corpo = |ui: &mut egui::Ui| {
                for o in lista.iter().take(MAX_ITENS) {
                    self.desenhar_objeto(ui, con_id, d, o, cmds);
                }
                if lista.len() > MAX_ITENS {
                    ui.weak(format!(
                        "... mais {} (use o filtro)",
                        lista.len() - MAX_ITENS
                    ));
                }
            };
            if uma_so && schema.is_none() {
                corpo(ui);
            } else {
                let mut cab = CollapsingHeader::new(format!("{rotulo}  ({})", lista.len()))
                    .id_salt((con_id, "schema", rotulo));
                if !filtro.is_empty() {
                    cab = cab.open(Some(true));
                } else if uma_so {
                    cab = cab.default_open(true);
                }
                cab.show(ui, corpo);
            }
        }
    }

    fn desenhar_objeto(
        &self,
        ui: &mut egui::Ui,
        con_id: &str,
        d: Dialeto,
        o: &Objeto,
        cmds: &mut Vec<Cmd>,
    ) {
        let icone = if o.tipo == TipoObjeto::Visao {
            "V"
        } else {
            "T"
        };
        let chave: ChaveObj = (o.schema.clone(), o.nome.clone());
        let cab =
            CollapsingHeader::new(format!("{icone} {}", o.nome)).id_salt((con_id, "obj", &chave));
        let r = cab.show(ui, |ui| {
            let v = self.vivas.iter().find(|v| v.cfg.id == con_id);
            match v.and_then(|v| v.colunas.get(&chave)) {
                None | Some(Carga::Nada) | Some(Carga::Carregando) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.weak("lendo colunas...");
                    });
                }
                Some(Carga::Erro(e)) => {
                    ui.colored_label(self.paleta.erro, e.as_str());
                }
                Some(Carga::Pronta(cols)) => {
                    for c in cols {
                        let pk = if c.pk.is_some() { "PK " } else { "" };
                        let nulo = if c.anulavel { "" } else { " NOT NULL" };
                        let l = ui
                            .add(
                                egui::Label::new(
                                    RichText::new(format!("{pk}{}  {}{nulo}", c.nome, c.tipo))
                                        .monospace(),
                                )
                                .sense(Sense::click()),
                            )
                            .on_hover_text("Duplo clique insere o nome no editor");
                        if l.double_clicked() {
                            cmds.push(Cmd::Inserir(d.citar(&c.nome)));
                        }
                        l.context_menu(|ui| {
                            if ui.button("Copiar nome").clicked() {
                                cmds.push(Cmd::Copiar(c.nome.clone()));
                                ui.close();
                            }
                            if ui.button("Inserir no editor").clicked() {
                                cmds.push(Cmd::Inserir(d.citar(&c.nome)));
                                ui.close();
                            }
                        });
                    }
                }
            }
        });
        // Abriu pela primeira vez: pede as colunas.
        if r.body_response.is_some() {
            cmds.push(Cmd::Colunas(con_id.to_string(), o.clone()));
        }
        let h = r.header_response;
        if h.double_clicked() {
            cmds.push(Cmd::Gerar(
                con_id.to_string(),
                o.clone(),
                AcaoObjeto::Select,
            ));
        }
        h.context_menu(|ui| {
            let mut item = |ui: &mut egui::Ui, t: &str, a: AcaoObjeto| {
                if ui.button(t).clicked() {
                    cmds.push(Cmd::Gerar(con_id.to_string(), o.clone(), a));
                    ui.close();
                }
            };
            item(ui, "SELECT (todas as colunas)", AcaoObjeto::Select);
            item(ui, "INSERT (modelo)", AcaoObjeto::Insert);
            item(ui, "UPDATE (modelo)", AcaoObjeto::Update);
            item(ui, "DELETE (modelo)", AcaoObjeto::Delete);
            item(ui, "DDL (CREATE)", AcaoObjeto::Ddl);
            ui.separator();
            if ui.button("Copiar nome").clicked() {
                cmds.push(Cmd::Copiar(o.qualificado(d)));
                ui.close();
            }
            if ui.button("Inserir nome no editor").clicked() {
                cmds.push(Cmd::Inserir(o.qualificado(d)));
                ui.close();
            }
        });
    }

    fn executar_cmd_arvore(&mut self, c: Cmd) {
        match c {
            Cmd::Conectar(id) => self.conectar(&id, true),
            Cmd::Desconectar(id) => self.desconectar(&id),
            Cmd::Editar(id) => {
                if let Some(cfg) = self.conexao_salva(&id) {
                    self.gerenciador.aberto = true;
                    self.gerenciador.edicao = Some(Edicao::nova(cfg, false));
                }
            }
            Cmd::Duplicar(id) => self.duplicar_conexao(&id),
            Cmd::Excluir(id) => self.dialogo = Dialogo::ExcluirConexao(id),
            Cmd::Atualizar(id) => {
                if let Some(v) = self.viva_mut(&id) {
                    v.colunas.clear();
                    v.oracle_antigo_tentado = false;
                }
                self.carregar_objetos(&id);
            }
            Cmd::NovaAba(id) => {
                self.nova_aba(None, String::new(), Some(id.clone()));
                if self.viva(&id).is_none() {
                    self.conectar(&id, false);
                }
            }
            Cmd::Colunas(id, o) => self.carregar_colunas(&id, &o),
            Cmd::Gerar(id, o, a) => self.gerar(&id, o, a),
            Cmd::Copiar(t) => {
                // Sem acesso ao contexto aqui: usa a área de transferência do sistema via egui no próximo quadro.
                self.copiar_pendente = Some(t);
            }
            Cmd::Inserir(t) => self.inserir_no_editor(&t),
        }
    }

    /// Insere texto na posição do cursor da aba ativa.
    pub fn inserir_no_editor(&mut self, t: &str) {
        let a = self.aba_mut();
        let pos = crate::util::byte_do_char(&a.texto, a.cursor);
        a.texto.insert_str(pos, t);
        a.mover_cursor = Some(a.cursor + t.chars().count());
        a.marcar_editado();
    }
}
