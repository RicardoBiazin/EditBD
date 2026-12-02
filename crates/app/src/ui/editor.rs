//! Editor de SQL: destaque, números de linha, busca, comentário e autocompletar.

use crate::app::EditBdApp;
use crate::estado::{Busca, CatalogoVivo, SugestoesAbertas};
use crate::util::{byte_do_char, char_do_byte};
use editbd_nucleo::autocompletar::{TipoItem, sugerir};
use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::{
    self, Align, Frame, Id, Margin, Order, Sense, TextBuffer, TextStyle, text_edit::TextEditState,
};
use std::sync::Arc;

fn eh_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$' || c == '#'
}

impl EditBdApp {
    pub fn abrir_busca(&mut self) {
        let sel = {
            let a = self.aba();
            match a.selecao {
                Some((x, y)) if x != y && y - x < 200 => {
                    let bx = byte_do_char(&a.texto, x);
                    let by = byte_do_char(&a.texto, y);
                    let t = a.texto[bx..by].to_string();
                    (!t.contains('\n')).then_some(t)
                }
                _ => None,
            }
        };
        let a = self.aba_mut();
        match &mut a.busca {
            Some(b) => {
                b.foco = true;
                if let Some(t) = sel {
                    b.texto = t;
                }
            }
            None => {
                a.busca = Some(Busca {
                    texto: sel.unwrap_or_default(),
                    foco: true,
                    nao_achou: false,
                })
            }
        }
    }

    /// Procura o texto da barra de busca a partir do cursor. Ignora maiúsculas (ASCII).
    pub fn buscar_proximo(&mut self, para_frente: bool) {
        let a = self.aba_mut();
        let Some(b) = &mut a.busca else { return };
        if b.texto.is_empty() {
            return;
        }
        let texto = a.texto.to_ascii_lowercase();
        let agulha = b.texto.to_ascii_lowercase();
        let (lo, hi) = match a.selecao {
            Some((x, y)) if x != y => (x.min(y), x.max(y)),
            _ => (a.cursor, a.cursor),
        };
        let achou = if para_frente {
            let de = byte_do_char(&a.texto, hi);
            texto[de..]
                .find(&agulha)
                .map(|p| p + de)
                .or_else(|| texto.find(&agulha))
        } else {
            let ate = byte_do_char(&a.texto, lo);
            texto[..ate].rfind(&agulha).or_else(|| texto.rfind(&agulha))
        };
        match achou {
            Some(p) => {
                b.nao_achou = false;
                let ini = char_do_byte(&a.texto, p);
                let fim = char_do_byte(&a.texto, p + agulha.len());
                a.mover_selecao = Some((ini, fim));
                a.rolar_ate_cursor = true;
            }
            None => b.nao_achou = true,
        }
    }

    /// Ctrl+/: comenta ou descomenta as linhas tocadas pela seleção.
    pub fn alternar_comentario(&mut self) {
        let a = self.aba_mut();
        let (lo, hi) = match a.selecao {
            Some((x, y)) if x != y => (x.min(y), x.max(y)),
            _ => (a.cursor, a.cursor),
        };
        let blo = byte_do_char(&a.texto, lo);
        let bhi = byte_do_char(&a.texto, hi);
        let ini = a.texto[..blo].rfind('\n').map(|p| p + 1).unwrap_or(0);
        // Seleção que termina logo após uma quebra não inclui a linha seguinte.
        let fim_busca = if bhi > blo && a.texto[..bhi].ends_with('\n') {
            bhi - 1
        } else {
            bhi
        };
        let fim = a.texto[fim_busca..]
            .find('\n')
            .map(|p| p + fim_busca)
            .unwrap_or(a.texto.len());
        let bloco = a.texto[ini..fim].to_string();
        let linhas: Vec<&str> = bloco.split('\n').collect();
        let todas_comentadas = linhas
            .iter()
            .filter(|l| !l.trim().is_empty())
            .all(|l| l.trim_start().starts_with("--"));
        let novas: Vec<String> = linhas
            .iter()
            .map(|l| {
                if l.trim().is_empty() {
                    return l.to_string();
                }
                let recuo = l.len() - l.trim_start().len();
                if todas_comentadas {
                    let resto = &l[recuo + 2..];
                    let resto = resto.strip_prefix(' ').unwrap_or(resto);
                    format!("{}{}", &l[..recuo], resto)
                } else {
                    format!("{}-- {}", &l[..recuo], &l[recuo..])
                }
            })
            .collect();
        let novo = novas.join("\n");
        a.texto.replace_range(ini..fim, &novo);
        let ini_c = char_do_byte(&a.texto, ini);
        let fim_c = char_do_byte(&a.texto, ini + novo.len());
        a.mover_selecao = Some((ini_c, fim_c));
        a.marcar_editado();
    }

    /// Ctrl+Shift+F: formata a seleção ou, sem seleção, o script inteiro.
    pub fn formatar_sql(&mut self) {
        let i = self.ativa;
        let d = self.dialeto_da_aba(i);
        let a = &mut self.abas[i];
        let (ini, fim, sel) = match a.selecao {
            Some((x, y)) if x != y => (
                byte_do_char(&a.texto, x),
                byte_do_char(&a.texto, y),
                Some(x),
            ),
            _ => (0, a.texto.len(), None),
        };
        let trecho = a.texto[ini..fim].to_string();
        let novo = editbd_nucleo::formatador::formatar_script(&trecho, d);
        if novo == trecho {
            self.avisar("Nada a formatar: o SQL já está no formato, ou é um bloco que o formatador não mexe.");
            return;
        }
        a.texto.replace_range(ini..fim, &novo);
        a.marcar_editado();
        match sel {
            Some(x) => a.mover_selecao = Some((x, x + novo.chars().count())),
            None => a.mover_cursor = Some(crate::util::mapear_cursor(&trecho, &novo, a.cursor)),
        }
        self.avisar("SQL formatado.");
    }

    /// Ctrl+Espaço.
    pub fn autocompletar_agora(&mut self) {
        let i = self.ativa;
        self.calcular_sugestoes(i, true);
    }

    fn calcular_sugestoes(&mut self, i: usize, forcar: bool) {
        let d = self.dialeto_da_aba(i);
        let viva = self.abas[i]
            .conexao_id
            .as_deref()
            .and_then(|id| self.vivas.iter().find(|v| v.cfg.id == id));
        let a = &self.abas[i];
        let cursor_byte = byte_do_char(&a.texto, a.cursor);
        let r = sugerir(&a.texto, cursor_byte, d, &CatalogoVivo(viva), forcar);
        // Colunas de tabelas citadas ainda não carregadas: pede em segundo plano.
        let pedir = self.tabelas_para_carregar(i);
        let a = &mut self.abas[i];
        a.sugestoes = r.and_then(|s| {
            (!s.itens.is_empty()).then_some(SugestoesAbertas {
                inicio_byte: s.inicio,
                itens: s.itens,
                escolhido: 0,
            })
        });
        for (con, obj) in pedir {
            self.carregar_colunas(&con, &obj);
        }
    }

    /// Tabelas do catálogo cujo nome aparece no comando atual e que ainda não têm colunas.
    fn tabelas_para_carregar(&self, i: usize) -> Vec<(String, editbd_nucleo::metadados::Objeto)> {
        let a = &self.abas[i];
        let Some(con) = a.conexao_id.as_deref() else {
            return Vec::new();
        };
        let Some(v) = self.viva(con) else {
            return Vec::new();
        };
        let crate::estado::Carga::Pronta(objs) = &v.objetos else {
            return Vec::new();
        };
        let d = v.cfg.dialeto;
        let byte = byte_do_char(&a.texto, a.cursor);
        let cmds = editbd_nucleo::divisor::dividir(&a.texto, d);
        let Some(k) = editbd_nucleo::divisor::comando_em(&cmds, byte) else {
            return Vec::new();
        };
        let trecho = cmds[k].texto(&a.texto).to_ascii_lowercase();
        let mut saida = Vec::new();
        for o in objs {
            if v.colunas.contains_key(&(o.schema.clone(), o.nome.clone())) {
                continue;
            }
            if trecho.contains(&o.nome.to_ascii_lowercase()) {
                saida.push((con.to_string(), o.clone()));
                if saida.len() >= 6 {
                    break;
                }
            }
        }
        saida
    }

    pub fn aplicar_sugestao(&mut self, escolhido: usize) {
        let a = self.aba_mut();
        let Some(s) = a.sugestoes.take() else { return };
        let Some(item) = s.itens.get(escolhido) else {
            return;
        };
        let fim = byte_do_char(&a.texto, a.cursor);
        let ini = s.inicio_byte.min(fim);
        a.texto.replace_range(ini..fim, &item.texto);
        let novo = char_do_byte(&a.texto, ini + item.texto.len());
        a.mover_cursor = Some(novo);
        a.marcar_editado();
    }

    fn faixa_conflito(&mut self, ui: &mut egui::Ui) {
        if !self.aba().conflito {
            return;
        }
        let mut acao = 0;
        Frame::group(ui.style()).fill(self.paleta.aviso.gamma_multiply(0.25)).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(self.paleta.aviso, "O arquivo foi alterado por outro programa. Não gravei para não perder o que está lá.");
                if ui.button("Sobrescrever o arquivo").clicked() {
                    acao = 1;
                }
                if ui.button("Recarregar do disco").clicked() {
                    acao = 2;
                }
                if ui.button("Manter só na sessão").clicked() {
                    acao = 3;
                }
            });
        });
        match acao {
            1 => self.sobrescrever_arquivo(),
            2 => self.recarregar_do_disco(),
            3 => {
                let a = self.aba_mut();
                a.caminho = None;
                a.assinatura = None;
                a.conflito = false;
                a.sujo_arquivo = false;
                self.indice_sujo = true;
            }
            _ => {}
        }
    }

    fn barra_busca(&mut self, ui: &mut egui::Ui) {
        if self.aba().busca.is_none() {
            return;
        }
        let mut fechar = false;
        let mut prox: Option<bool> = None;
        let erro = self.paleta.erro;
        if let Some(b) = &mut self.abas[self.ativa].busca {
            ui.horizontal(|ui| {
                ui.label("Buscar:");
                let r = ui.add(egui::TextEdit::singleline(&mut b.texto).desired_width(240.0));
                if b.foco {
                    r.request_focus();
                    b.foco = false;
                }
                if r.changed() {
                    b.nao_achou = false;
                }
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    prox = Some(!ui.input(|i| i.modifiers.shift));
                    b.foco = true;
                }
                if ui.button("Próximo").clicked() {
                    prox = Some(true);
                }
                if ui.button("Anterior").clicked() {
                    prox = Some(false);
                }
                if b.nao_achou {
                    ui.colored_label(erro, "não encontrado");
                }
                if ui.button("×").clicked() {
                    fechar = true;
                }
            });
        }
        if let Some(f) = prox {
            self.buscar_proximo(f);
        }
        if fechar {
            self.aba_mut().busca = None;
        }
    }

    pub fn editor(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.faixa_conflito(ui);
        self.barra_busca(ui);

        let i = self.ativa;
        let d = self.dialeto_da_aba(i);
        let pal = self.paleta;
        let destaque = self.prefs.destaque;
        let numeros = self.prefs.numeros_de_linha;
        let fonte = TextStyle::Monospace.resolve(ui.style());
        let cor_padrao = ui.visuals().text_color();
        let altura_linha = ctx.fonts_mut(|f| f.row_height(&fonte));
        let altura_livre = ui.available_height();
        let id = Id::unique(("editor", self.abas[i].id.clone()));

        // Posição pedida por código (restaurar sessão, buscar, comentar...).
        let mut moveu = false;
        {
            let a = &mut self.abas[i];
            let alvo = a
                .mover_selecao
                .take()
                .or_else(|| a.mover_cursor.take().map(|c| (c, c)));
            if let Some((x, y)) = alvo {
                let n = a.texto.chars().count();
                let (x, y) = (x.min(n), y.min(n));
                let mut st = TextEditState::load(&ctx, id).unwrap_or_default();
                st.cursor
                    .set_char_range(Some(CCursorRange::two(CCursor::new(x), CCursor::new(y))));
                st.store(&ctx, id);
                ctx.memory_mut(|m| m.request_focus(id));
                a.cursor = y;
                a.selecao = (x != y).then_some((x.min(y), x.max(y)));
                moveu = true;
            }
        }
        let rolar = moveu && std::mem::take(&mut self.abas[i].rolar_ate_cursor);
        let pedir_foco = self.abas[i].texto.is_empty()
            && self.abas[i].cursor == 0
            && !ctx.memory(|m| m.focused().is_some());

        let a = &mut self.abas[i];
        let linhas = a.texto.bytes().filter(|&b| b == b'\n').count() + 1;
        let cursor_antes = a.cursor;
        let mut texto_mudou = false;
        let mut novo_cursor = a.cursor;
        let mut nova_selecao = a.selecao;
        let mut clicou_sugestao: Option<usize> = None;
        let mut sug_pos: Option<egui::Pos2> = None;
        let cache = &mut a.cache;
        let marca_erro = a.exec.erro_marca;

        egui::ScrollArea::both()
            .id_salt(("rolagem_editor", a.id.clone()))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.horizontal_top(|ui| {
                    if numeros {
                        let digitos = linhas.to_string().len().max(2);
                        let larg_char = ctx.fonts_mut(|f| f.glyph_width(&fonte, '0'));
                        let larg = larg_char * digitos as f32 + 14.0;
                        let alt = (linhas as f32 * altura_linha).max(altura_livre);
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(larg, alt), Sense::hover());
                        let visivel = ui.clip_rect();
                        let primeira = (((visivel.top() - rect.top()) / altura_linha)
                            .floor()
                            .max(0.0)) as usize;
                        let ultima = ((((visivel.bottom() - rect.top()) / altura_linha)
                            .ceil()
                            .max(0.0)) as usize
                            + 1)
                        .min(linhas);
                        let p = ui.painter();
                        for n in primeira..ultima {
                            let com_erro = marca_erro.is_some_and(|(l, _)| l == n + 1);
                            let y = rect.top() + n as f32 * altura_linha;
                            if com_erro {
                                p.circle_filled(
                                    egui::pos2(rect.left() + 5.0, y + altura_linha / 2.0),
                                    3.0,
                                    pal.erro,
                                );
                            }
                            p.text(
                                egui::pos2(rect.right() - 8.0, y),
                                egui::Align2::RIGHT_TOP,
                                (n + 1).to_string(),
                                fonte.clone(),
                                if com_erro { pal.erro } else { pal.numero_linha },
                            );
                        }
                    }
                    let mut layouter = |ui: &egui::Ui,
                                        texto: &dyn TextBuffer,
                                        _largura: f32|
                     -> Arc<egui::Galley> {
                        let mut job =
                            cache.job(texto.as_str(), d, &pal, &fonte, destaque, cor_padrao);
                        job.wrap.max_width = f32::INFINITY;
                        ui.ctx().fonts_mut(|f| f.layout_job(job))
                    };
                    let linhas_visiveis = (altura_livre / altura_linha).ceil() as usize;
                    let out = egui::TextEdit::multiline(&mut a.texto)
                        .id(id)
                        .font(TextStyle::Monospace)
                        .desired_width(f32::INFINITY)
                        .desired_rows(linhas_visiveis.max(4))
                        .frame(Frame::NONE)
                        .margin(Margin::ZERO)
                        .lock_focus(true)
                        .layouter(&mut layouter)
                        .show(ui);
                    if pedir_foco {
                        out.response.request_focus();
                    }
                    // Faixa vermelha na linha do erro.
                    if let Some((l, _)) = marca_erro {
                        let idx = crate::util::char_de_linha_coluna(a.texto.as_str(), l, None);
                        let r = out
                            .galley
                            .pos_from_cursor(CCursor::new(idx))
                            .translate(out.galley_pos.to_vec2());
                        let faixa = egui::Rect::from_min_max(
                            egui::pos2(out.response.rect.left(), r.top()),
                            egui::pos2(out.response.rect.right(), r.bottom()),
                        );
                        ui.painter()
                            .rect_filled(faixa, 0.0, pal.erro.gamma_multiply(0.16));
                    }
                    if out.response.changed() {
                        texto_mudou = true;
                    }
                    if let Some(r) = out.cursor_range {
                        novo_cursor = r.primary.index.0;
                        let [lo, hi] = r.sorted_cursors();
                        nova_selecao =
                            (lo.index.0 != hi.index.0).then_some((lo.index.0, hi.index.0));
                    }
                    let alvo = out
                        .galley
                        .pos_from_cursor(CCursor::new(novo_cursor))
                        .translate(out.galley_pos.to_vec2());
                    if rolar {
                        ui.scroll_to_rect(
                            alvo.expand2(egui::vec2(40.0, 30.0)),
                            Some(Align::Center),
                        );
                    }
                    sug_pos = Some(alvo.left_bottom());
                });
            });

        // Reflete no estado o que o egui informou.
        let a = &mut self.abas[i];
        a.cursor = novo_cursor;
        a.selecao = nova_selecao;
        if texto_mudou {
            a.marcar_editado();
            a.exec.erro_marca = None;
        } else if novo_cursor != cursor_antes && !moveu {
            a.sugestoes = None;
        }
        if novo_cursor != cursor_antes {
            // A posição do cursor também volta ao reabrir.
            self.indice_sujo = true;
        }
        let a = &mut self.abas[i];
        if texto_mudou {
            // Abre a lista ao digitar uma letra ou um ponto.
            let byte = byte_do_char(&a.texto, a.cursor);
            let ultimo = a.texto[..byte].chars().next_back();
            if ultimo.is_some_and(|c| eh_ident(c) || c == '.') {
                self.calcular_sugestoes(i, false);
            }
        }

        // Lista de sugestões: o texto à esquerda e, em cinza, de onde ele vem.
        let a = &self.abas[i];
        if let (Some(s), Some(pos)) = (&a.sugestoes, sug_pos) {
            let chave = (s.escolhido, s.itens.len(), s.inicio_byte);
            let id_chave = Id::unique("sugestao_vista");
            let mudou = ctx.data(|d| d.get_temp::<(usize, usize, usize)>(id_chave)) != Some(chave);
            if mudou {
                ctx.data_mut(|d| d.insert_temp(id_chave, chave));
            }
            let mono = TextStyle::Monospace.resolve(&ctx.global_style());
            let pequena = egui::FontId::new(mono.size - 1.0, egui::FontFamily::Proportional);
            let largura = s
                .itens
                .iter()
                .map(|it| it.texto.chars().count())
                .max()
                .unwrap_or(0)
                .min(40)
                + 3;
            egui::Area::new(Id::unique("lista_sugestoes"))
                .order(Order::Foreground)
                .fixed_pos(pos + egui::vec2(0.0, 2.0))
                .show(&ctx, |ui| {
                    Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_min_width(240.0);
                        egui::ScrollArea::vertical()
                            .max_height(300.0)
                            .auto_shrink([true, true])
                            .show(ui, |ui| {
                                for (k, it) in s.itens.iter().enumerate() {
                                    let marca = match it.tipo {
                                        TipoItem::Coluna => "col ",
                                        TipoItem::Tabela => "tab ",
                                        TipoItem::Schema => "sch ",
                                        TipoItem::Palavra => "    ",
                                    };
                                    let mut job = egui::text::LayoutJob::default();
                                    job.append(
                                        &format!("{marca}{}", it.texto),
                                        0.0,
                                        egui::text::TextFormat {
                                            font_id: mono.clone(),
                                            color: ui.visuals().text_color(),
                                            ..Default::default()
                                        },
                                    );
                                    if !it.detalhe.is_empty() {
                                        let folga =
                                            largura.saturating_sub(it.texto.chars().count());
                                        job.append(
                                            &format!("{}{}", " ".repeat(folga), it.detalhe),
                                            0.0,
                                            egui::text::TextFormat {
                                                font_id: pequena.clone(),
                                                color: ui.visuals().weak_text_color(),
                                                ..Default::default()
                                            },
                                        );
                                    }
                                    let r = ui.selectable_label(k == s.escolhido, job);
                                    if k == s.escolhido && mudou {
                                        r.scroll_to_me(None);
                                    }
                                    if r.clicked() {
                                        clicou_sugestao = Some(k);
                                    }
                                }
                            });
                    });
                });
        }
        if let Some(k) = clicou_sugestao {
            self.aplicar_sugestao(k);
        }
    }
}
