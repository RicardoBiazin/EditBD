//! Painel inferior: mensagens do script e grades de resultado.

use crate::app::EditBdApp;
use crate::estado::{NivelLog, ResultadoSql};
use editbd_nucleo::banco::TipoCol;
use editbd_nucleo::{exportar, gerador};
use eframe::egui::{self, Align, Label, Layout, RichText, Sense};
use egui_extras::{Column, TableBuilder};

/// Nome da tabela do primeiro `FROM` do comando, para o gerador de INSERTs.
fn tabela_do_sql(sql: &str) -> Option<String> {
    let mut it = sql.split_whitespace();
    while let Some(p) = it.next() {
        if p.eq_ignore_ascii_case("from") {
            let t = it.next()?;
            let t = t.trim_end_matches([';', ',', ')']);
            return (!t.is_empty()).then(|| t.to_string());
        }
    }
    None
}

enum AcaoRes {
    CopiarTudo,
    ExportarCsv,
    GerarInserts,
    Mais,
}

impl EditBdApp {
    pub fn painel_resultados(&mut self, ui: &mut egui::Ui) {
        let i = self.ativa;
        let n = self.abas[i].exec.resultados.len();
        let mut painel = self.abas[i].exec.painel.min(n);

        ui.horizontal_wrapped(|ui| {
            let log = self.abas[i].exec.log.len();
            if ui
                .selectable_label(painel == 0, format!("Mensagens ({log})"))
                .clicked()
            {
                painel = 0;
            }
            for (k, r) in self.abas[i].exec.resultados.iter().enumerate() {
                let t = format!("{} ({})", r.titulo, r.saida.linhas.len());
                if ui.selectable_label(painel == k + 1, t).clicked() {
                    painel = k + 1;
                }
            }
        });
        self.abas[i].exec.painel = painel;
        ui.separator();

        if painel == 0 {
            self.mensagens(ui);
        } else {
            self.grade(ui, painel - 1);
        }
    }

    fn mensagens(&mut self, ui: &mut egui::Ui) {
        let i = self.ativa;
        let pal = self.paleta;
        let mut ir_para: Option<usize> = None;
        if self.abas[i].exec.log.is_empty() {
            ui.weak(
                "Execute um comando com Ctrl+Enter (comando sob o cursor) ou F5 (script inteiro).",
            );
            return;
        }
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                for l in &self.abas[i].exec.log {
                    let cor = match l.nivel {
                        NivelLog::Ok => pal.ok,
                        NivelLog::Erro => pal.erro,
                        NivelLog::Info => ui.visuals().weak_text_color(),
                    };
                    let r = ui
                        .horizontal_wrapped(|ui| {
                            ui.label(RichText::new(&l.hora).weak().monospace());
                            ui.add(Label::new(RichText::new(&l.texto).color(cor)).selectable(true))
                        })
                        .inner;
                    if let (Some(linha), true) = (l.linha, l.nivel == NivelLog::Erro)
                        && r.on_hover_text("Clique para ir à linha")
                            .interact(Sense::click())
                            .clicked()
                    {
                        ir_para = Some(linha);
                    }
                }
            });
        if let Some(linha) = ir_para {
            self.ir_para_linha(linha);
        }
    }

    pub fn ir_para_linha(&mut self, linha: usize) {
        let a = self.aba_mut();
        let mut pos = 0usize;
        let mut atual = 1usize;
        for (b, ch) in a.texto.char_indices() {
            if atual == linha {
                pos = b;
                break;
            }
            if ch == '\n' {
                atual += 1;
            }
            pos = a.texto.len();
        }
        let c = crate::util::char_do_byte(&a.texto, pos);
        a.mover_cursor = Some(c);
        a.rolar_ate_cursor = true;
    }

    fn grade(&mut self, ui: &mut egui::Ui, k: usize) {
        let i = self.ativa;
        let d = self.dialeto_da_aba(i);
        let pal = self.paleta;
        let altura_linha = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
        let mut acao: Option<AcaoRes> = None;
        let mut copiar: Option<String> = None;
        let Some(r) = self.abas[i].exec.resultados.get_mut(k) else {
            return;
        };

        ui.horizontal(|ui| {
            ui.label(format!(
                "{} linha(s) em {}{}",
                r.saida.linhas.len(),
                crate::util::duracao(r.tempo),
                if r.pode_mais {
                    " · há mais linhas"
                } else {
                    ""
                }
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if r.pode_mais && ui.button("Buscar mais").clicked() {
                    acao = Some(AcaoRes::Mais);
                }
                if ui.button("Gerar INSERTs").clicked() {
                    acao = Some(AcaoRes::GerarInserts);
                }
                if ui.button("Exportar CSV...").clicked() {
                    acao = Some(AcaoRes::ExportarCsv);
                }
                if ui.button("Copiar tudo").clicked() {
                    acao = Some(AcaoRes::CopiarTudo);
                }
            });
        });

        // Ctrl+C copia a célula selecionada quando o foco não está num campo de texto.
        if ui.ctx().memory(|m| m.focused().is_none())
            && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy)))
            && let Some((l, c)) = r.selecionada
        {
            copiar = r
                .saida
                .linhas
                .get(l)
                .and_then(|x| x.get(c))
                .map(|v| v.clone().unwrap_or_default());
        }

        let ncols = r.saida.colunas.len();
        if ncols > 0 {
            let mut tb = TableBuilder::new(ui)
                .id_salt(("grade", k))
                .striped(true)
                .resizable(true)
                .vscroll(true)
                .sense(Sense::click())
                .auto_shrink([false, false])
                .column(Column::initial(48.0).at_least(36.0).clip(true));
            for _ in 0..ncols {
                tb = tb.column(Column::initial(140.0).at_least(40.0).clip(true));
            }
            let sel = r.selecionada;
            let mut nova_sel = None;
            let mut ctx_copiar: Option<String> = None;
            tb.header(altura_linha, |mut h| {
                h.col(|ui| {
                    ui.weak("#");
                });
                for c in &r.saida.colunas {
                    h.col(|ui| {
                        ui.strong(&c.nome).on_hover_text(if c.tipo_nome.is_empty() {
                            format!("{:?}", c.tipo)
                        } else {
                            c.tipo_nome.clone()
                        });
                    });
                }
            })
            .body(|body| {
                body.rows(altura_linha, r.saida.linhas.len(), |mut row| {
                    let li = row.index();
                    row.col(|ui| {
                        ui.weak((li + 1).to_string());
                    });
                    for ci in 0..ncols {
                        let celula = &r.saida.linhas[li][ci];
                        let direita = matches!(r.saida.colunas[ci].tipo, TipoCol::Numero);
                        let escolhida = sel == Some((li, ci));
                        row.col(|ui| {
                            let texto = match celula {
                                Some(t) => RichText::new(primeira_linha(t)),
                                None => RichText::new("NULL").weak().italics(),
                            };
                            let texto = if escolhida {
                                texto.background_color(ui.visuals().selection.bg_fill)
                            } else {
                                texto
                            };
                            let alinhar = if direita {
                                Layout::right_to_left(Align::Center)
                            } else {
                                Layout::left_to_right(Align::Center)
                            };
                            let resp = ui
                                .with_layout(alinhar, |ui| {
                                    ui.add(Label::new(texto).truncate().sense(Sense::click()))
                                })
                                .inner;
                            if resp.clicked() || resp.secondary_clicked() {
                                nova_sel = Some((li, ci));
                            }
                            resp.context_menu(|ui| {
                                if ui.button("Copiar célula").clicked() {
                                    ctx_copiar = Some(celula.clone().unwrap_or_default());
                                    ui.close();
                                }
                                if ui.button("Copiar linha").clicked() {
                                    ctx_copiar = Some(
                                        r.saida.linhas[li]
                                            .iter()
                                            .map(|c| c.clone().unwrap_or_default())
                                            .collect::<Vec<_>>()
                                            .join("\t"),
                                    );
                                    ui.close();
                                }
                                if ui.button("Copiar coluna").clicked() {
                                    ctx_copiar = Some(
                                        r.saida
                                            .linhas
                                            .iter()
                                            .map(|l| l[ci].clone().unwrap_or_default())
                                            .collect::<Vec<_>>()
                                            .join("\n"),
                                    );
                                    ui.close();
                                }
                            });
                            if let Some(t) = celula
                                && (t.chars().count() > 40 || t.contains('\n'))
                            {
                                resp.on_hover_text(limitar(t, 2000));
                            }
                        });
                    }
                });
            });
            if nova_sel.is_some() {
                r.selecionada = nova_sel;
            }
            if ctx_copiar.is_some() {
                copiar = ctx_copiar;
            }
        } else {
            ui.weak("Este comando não devolveu colunas.");
        }

        let _ = pal;
        if let Some(t) = copiar {
            ui.ctx().copy_text(t);
        }
        match acao {
            Some(AcaoRes::CopiarTudo) => {
                let t = exportar::tsv(&self.abas[i].exec.resultados[k].saida);
                ui.ctx().copy_text(t);
                self.avisar("Resultado copiado.");
            }
            Some(AcaoRes::ExportarCsv) => {
                let r = &self.abas[i].exec.resultados[k];
                if let Some(p) = rfd::FileDialog::new()
                    .set_file_name("resultado.csv")
                    .add_filter("CSV", &["csv"])
                    .save_file()
                {
                    let bytes = exportar::csv_bytes(&r.saida, ';');
                    match std::fs::write(&p, bytes) {
                        Ok(()) => {
                            let m = format!("CSV salvo em {}", p.display());
                            self.avisar(m);
                        }
                        Err(e) => self.avisar_erro(format!("Não consegui salvar o CSV: {e}")),
                    }
                }
            }
            Some(AcaoRes::GerarInserts) => {
                let r: &ResultadoSql = &self.abas[i].exec.resultados[k];
                let tabela = tabela_do_sql(&r.sql).unwrap_or_else(|| "tabela".to_string());
                let texto = gerador::inserts_do_resultado(d, &tabela, &r.saida);
                let con = self.abas[i].conexao_id.clone();
                self.nova_aba(Some("INSERTs".into()), texto, con);
            }
            Some(AcaoRes::Mais) => self.buscar_mais(k),
            None => {}
        }
    }
}

fn primeira_linha(t: &str) -> String {
    let l = t.lines().next().unwrap_or("");
    limitar(l, 300)
}

fn limitar(t: &str, max: usize) -> String {
    if t.chars().count() <= max {
        t.to_string()
    } else {
        let mut s: String = t.chars().take(max).collect();
        s.push('…');
        s
    }
}
