//! Execução de comandos, eventos das conexões, árvore de objetos e geradores.

use crate::app::{Confirmacao, Dialogo, EditBdApp};
use crate::estado::*;
use crate::util::{duracao, hora_agora};
use editbd_nucleo::Dialeto;
use editbd_nucleo::divisor::{comando_em, dividir, eh_escrita, escrita_sem_where};
use editbd_nucleo::erro::Posicao;
use editbd_nucleo::gerador;
use editbd_nucleo::metadados::{self, Objeto};
use editbd_nucleo::trabalhador::{ComandoExec, Evento, Pedido};
use std::time::{Duration, Instant};

/// Linha (a partir de 1) do byte `b` no texto.
pub fn linha_do_byte(texto: &str, b: usize) -> usize {
    let b = b.min(texto.len());
    texto.as_bytes()[..b]
        .iter()
        .filter(|&&c| c == b'\n')
        .count()
        + 1
}

impl EditBdApp {
    pub fn dialeto_da_aba(&self, i: usize) -> Dialeto {
        self.abas
            .get(i)
            .and_then(|a| a.conexao_id.as_deref())
            .and_then(|id| {
                self.viva(id)
                    .map(|v| v.cfg.dialeto)
                    .or_else(|| self.conexao_salva(id).map(|c| c.dialeto))
            })
            .unwrap_or(Dialeto::Postgres)
    }

    // ---------------------------------------------------------------- executar

    /// Roda o comando sob o cursor, a seleção ou o script inteiro.
    pub fn executar(&mut self, tudo: bool) {
        let i = self.ativa;
        if self.abas[i].exec.executando {
            return;
        }
        let Some(con_id) = self.abas[i].conexao_id.clone() else {
            self.avisar_erro("Escolha uma conexão para esta aba (barra acima do editor).");
            return;
        };
        match self.viva(&con_id).map(|v| v.estado.clone()) {
            Some(EstadoCon::Pronta { .. }) => {}
            Some(EstadoCon::Conectando) => {
                self.avisar("Ainda conectando. Tente de novo em instantes.");
                return;
            }
            _ => {
                self.conectar(&con_id, false);
                if matches!(self.dialogo, Dialogo::Nenhum) {
                    self.avisar("Conectando. Rode de novo quando a conexão estiver pronta.");
                }
                return;
            }
        }
        let d = self.dialeto_da_aba(i);
        let a = &self.abas[i];
        let texto: &str = &a.texto;
        let (base, trecho, so_um): (usize, &str, bool) = match a.selecao {
            Some((x, y)) if x != y && !tudo => {
                let bx = crate::util::byte_do_char(texto, x);
                let by = crate::util::byte_do_char(texto, y);
                (bx, &texto[bx..by], false)
            }
            _ => (0, texto, !tudo),
        };
        let mut cmds = dividir(trecho, d);
        if so_um {
            let cursor_byte = crate::util::byte_do_char(texto, a.cursor);
            match comando_em(&cmds, cursor_byte) {
                Some(k) => cmds = vec![cmds[k].clone()],
                None => cmds.clear(),
            }
        }
        let base_linha = linha_do_byte(texto, base);
        let infos: Vec<InfoCmd> = cmds
            .iter()
            .map(|c| InfoCmd {
                linha: base_linha + c.linha.saturating_sub(1),
                coluna: editbd_nucleo::banco::posicao_do_byte(texto, base + c.ini)
                    .coluna
                    .unwrap_or(1),
                texto: c.texto(trecho).trim().to_string(),
            })
            .filter(|c| !c.texto.is_empty())
            .collect();
        if infos.is_empty() {
            self.avisar("Não há nenhum comando para executar.");
            return;
        }
        let producao = self.viva(&con_id).is_some_and(|v| v.cfg.producao);
        let mut motivos = Vec::new();
        for c in &infos {
            if producao && eh_escrita(&c.texto, d) {
                motivos.push(format!(
                    "Linha {}: comando de escrita em conexão de PRODUÇÃO.",
                    c.linha
                ));
            } else if self.prefs.confirmar_sem_where
                && let Some(m) = escrita_sem_where(&c.texto, d)
            {
                motivos.push(format!("Linha {}: {m}", c.linha));
            }
        }
        if !motivos.is_empty() {
            motivos.truncate(8);
            self.dialogo = Dialogo::Confirmar(Confirmacao {
                aba_id: self.abas[i].id.clone(),
                cmds: infos,
                motivos,
            });
            return;
        }
        let id = self.abas[i].id.clone();
        self.disparar(&id, infos);
    }

    pub fn disparar(&mut self, aba_id: &str, infos: Vec<InfoCmd>) {
        let Some(i) = self.indice_aba(aba_id) else {
            return;
        };
        let Some(con_id) = self.abas[i].conexao_id.clone() else {
            return;
        };
        let tag = self.nova_tag();
        let limite = self.prefs.limite_linhas;
        let parar = self.prefs.parar_no_erro;
        let comandos: Vec<ComandoExec> = infos
            .iter()
            .map(|c| ComandoExec {
                texto: c.texto.clone(),
                linha: c.linha,
            })
            .collect();
        let total = comandos.len();
        let a = &mut self.abas[i];
        a.exec.executando = true;
        a.exec.tag = Some(tag);
        a.exec.andamento = Some((0, total));
        a.exec.resultados.clear();
        a.exec.log.clear();
        a.exec.erro_marca = None;
        a.exec.painel = 0;
        a.exec.inicio = Some(Instant::now());
        self.destinos.insert(
            tag,
            Destino::Aba {
                aba_id: aba_id.to_string(),
                con_id: con_id.clone(),
                cmds: infos,
            },
        );
        if let Some(v) = self.viva(&con_id) {
            v.trab.enviar(Pedido::Executar {
                tag,
                comandos,
                limite,
                parar_no_erro: parar,
            });
        }
    }

    pub fn cancelar_execucao(&mut self) {
        let Some(con_id) = self.aba().conexao_id.clone() else {
            return;
        };
        if !self.aba().exec.executando {
            return;
        }
        if let Some(v) = self.viva(&con_id) {
            v.trab.cancelar();
        }
        let a = self.aba_mut();
        a.exec.log.push(LinhaLog {
            hora: hora_agora(),
            nivel: NivelLog::Info,
            texto: "Cancelando...".into(),
            linha: None,
            coluna: None,
        });
    }

    pub fn commit(&mut self) {
        if let Some(v) = self
            .aba()
            .conexao_id
            .as_deref()
            .and_then(|id| self.viva(id))
        {
            v.trab.enviar(Pedido::Commit);
        }
    }

    pub fn rollback(&mut self) {
        if let Some(v) = self
            .aba()
            .conexao_id
            .as_deref()
            .and_then(|id| self.viva(id))
        {
            v.trab.enviar(Pedido::Rollback);
        }
    }

    pub fn definir_autocommit(&mut self, con_id: &str, ligado: bool) {
        if let Some(v) = self.viva_mut(con_id) {
            v.autocommit = ligado;
            v.trab.enviar(Pedido::Autocommit(ligado));
        }
    }

    /// Pede mais linhas de um resultado: repete o comando com um limite maior.
    pub fn buscar_mais(&mut self, indice_res: usize) {
        let i = self.ativa;
        let Some(con_id) = self.abas[i].conexao_id.clone() else {
            return;
        };
        let Some(r) = self.abas[i].exec.resultados.get(indice_res) else {
            return;
        };
        let sql = r.sql.clone();
        let novo_limite = r.saida.linhas.len() + self.prefs.limite_linhas;
        let aba_id = self.abas[i].id.clone();
        let tag = self.nova_tag();
        self.destinos.insert(
            tag,
            Destino::Mais {
                aba_id,
                con_id: con_id.clone(),
                indice_res,
            },
        );
        if let Some(v) = self.viva(&con_id) {
            v.trab.enviar(Pedido::Executar {
                tag,
                comandos: vec![ComandoExec {
                    texto: sql,
                    linha: 1,
                }],
                limite: novo_limite,
                parar_no_erro: true,
            });
        }
    }

    // -------------------------------------------------------------- catálogo

    pub fn carregar_objetos(&mut self, con_id: &str) {
        let Some(v) = self.viva_mut(con_id) else {
            return;
        };
        if !v.pronta() {
            return;
        }
        v.objetos = Carga::Carregando;
        let d = v.cfg.dialeto;
        let sql = if d == Dialeto::Oracle && v.oracle_antigo_tentado {
            metadados::sql_objetos_oracle_antigo()
        } else {
            metadados::sql_objetos(d)
        };
        let tag = self.nova_tag();
        self.destinos.insert(
            tag,
            Destino::Objetos {
                con_id: con_id.to_string(),
            },
        );
        self.enviar_interno(con_id, tag, sql);
    }

    pub fn carregar_colunas(&mut self, con_id: &str, obj: &Objeto) {
        let chave: ChaveObj = (obj.schema.clone(), obj.nome.clone());
        let Some(v) = self.viva_mut(con_id) else {
            return;
        };
        if !v.pronta() {
            return;
        }
        if matches!(
            v.colunas.get(&chave),
            Some(Carga::Carregando) | Some(Carga::Pronta(_))
        ) {
            return;
        }
        v.colunas.insert(chave.clone(), Carga::Carregando);
        let sql = metadados::sql_colunas(v.cfg.dialeto, obj.schema.as_deref(), &obj.nome);
        let tag = self.nova_tag();
        self.destinos.insert(
            tag,
            Destino::Colunas {
                con_id: con_id.to_string(),
                chave,
            },
        );
        self.enviar_interno(con_id, tag, sql);
    }

    fn enviar_interno(&self, con_id: &str, tag: u64, sql: String) {
        if let Some(v) = self.viva(con_id) {
            v.trab.enviar(Pedido::Executar {
                tag,
                comandos: vec![ComandoExec {
                    texto: sql,
                    linha: 1,
                }],
                limite: 200_000,
                parar_no_erro: true,
            });
        }
    }

    // ---------------------------------------------------------------- geradores

    pub fn gerar(&mut self, con_id: &str, obj: Objeto, acao: AcaoObjeto) {
        self.pendentes.push(AcaoPendente {
            con_id: con_id.to_string(),
            obj,
            acao,
        });
    }

    /// Conclui as ações do menu de botão direito assim que as colunas chegam.
    pub fn processar_pendentes(&mut self) {
        if self.pendentes.is_empty() {
            return;
        }
        let lista = std::mem::take(&mut self.pendentes);
        for p in lista {
            let chave: ChaveObj = (p.obj.schema.clone(), p.obj.nome.clone());
            let Some(v) = self.viva(&p.con_id) else {
                continue;
            };
            if !v.pronta() {
                self.avisar_erro("A conexão não está pronta.");
                continue;
            }
            let d = v.cfg.dialeto;
            // DDL nativo: pergunta ao banco.
            if p.acao == AcaoObjeto::Ddl
                && let Some((sql, col)) = metadados::sql_ddl_nativo(d, &p.obj)
            {
                let tag = self.nova_tag();
                self.destinos.insert(
                    tag,
                    Destino::Ddl {
                        con_id: p.con_id.clone(),
                        obj: p.obj.clone(),
                        col,
                    },
                );
                self.enviar_interno(&p.con_id, tag, sql);
                continue;
            }
            let estado = v.colunas.get(&chave).map(|c| match c {
                Carga::Pronta(cols) => Ok(Some(cols.clone())),
                Carga::Erro(e) => Err(e.clone()),
                _ => Ok(None),
            });
            match estado {
                Some(Ok(Some(cols))) => {
                    let (titulo, texto) = match p.acao {
                        AcaoObjeto::Select => (
                            format!("SELECT {}", p.obj.nome),
                            gerador::select_basico(d, &p.obj, &cols),
                        ),
                        AcaoObjeto::Insert => (
                            format!("INSERT {}", p.obj.nome),
                            gerador::insert_modelo(d, &p.obj, &cols),
                        ),
                        AcaoObjeto::Update => (
                            format!("UPDATE {}", p.obj.nome),
                            gerador::update_modelo(d, &p.obj, &cols),
                        ),
                        AcaoObjeto::Delete => (
                            format!("DELETE {}", p.obj.nome),
                            gerador::delete_modelo(d, &p.obj, &cols),
                        ),
                        AcaoObjeto::Ddl => (
                            format!("DDL {}", p.obj.nome),
                            gerador::ddl_montado(d, &p.obj, &cols),
                        ),
                    };
                    self.nova_aba(Some(titulo), texto, Some(p.con_id.clone()));
                }
                Some(Err(e)) => {
                    if p.acao == AcaoObjeto::Select {
                        let t = d.previa_select(&p.obj.qualificado(d), 100);
                        self.nova_aba(
                            Some(format!("SELECT {}", p.obj.nome)),
                            t,
                            Some(p.con_id.clone()),
                        );
                    } else {
                        self.avisar_erro(format!(
                            "Não consegui ler as colunas de {}: {e}",
                            p.obj.nome
                        ));
                    }
                }
                _ => {
                    // Ainda não chegaram: pede e tenta de novo no próximo quadro.
                    self.carregar_colunas(&p.con_id, &p.obj);
                    self.pendentes.push(p);
                }
            }
        }
    }

    // ------------------------------------------------------------------ eventos

    pub fn processar_eventos(&mut self) {
        let mut todos: Vec<(String, Evento)> = Vec::new();
        for v in &self.vivas {
            for e in v.trab.sondar() {
                todos.push((v.cfg.id.clone(), e));
            }
        }
        for (con_id, e) in todos {
            self.tratar_evento(&con_id, e);
        }
    }

    fn tratar_evento(&mut self, con_id: &str, e: Evento) {
        match e {
            Evento::Conectado { versao } => {
                if let Some(v) = self.viva_mut(con_id) {
                    v.estado = EstadoCon::Pronta { versao };
                }
                self.arvore_abertas.insert(con_id.to_string());
                self.carregar_objetos(con_id);
            }
            Evento::FalhaConexao(m) => {
                if let Some(v) = self.viva_mut(con_id) {
                    v.estado = EstadoCon::Falha(m.clone());
                }
                self.avisar_erro(format!("Falha ao conectar: {m}"));
            }
            Evento::Fechada => {
                let mut falhou = false;
                if let Some(v) = self.viva_mut(con_id)
                    && !matches!(v.estado, EstadoCon::Falha(_))
                {
                    v.estado = EstadoCon::Falha("Conexão encerrada.".into());
                    falhou = true;
                }
                if falhou {
                    self.liberar_abas(con_id, "A conexão foi encerrada.");
                }
            }
            Evento::Iniciou { tag, indice } => {
                if let Some(Destino::Aba { aba_id, cmds, .. }) = self.destinos.get(&tag) {
                    let total = cmds.len();
                    let id = aba_id.clone();
                    if let Some(i) = self.indice_aba(&id) {
                        self.abas[i].exec.andamento = Some((indice + 1, total));
                    }
                }
            }
            Evento::Saida {
                tag,
                indice,
                saidas,
                tempo,
            } => self.tratar_saida(con_id, tag, indice, saidas, tempo),
            Evento::Falhou {
                tag,
                indice,
                mensagem,
                posicao,
                tempo,
            } => self.tratar_falha(con_id, tag, indice, mensagem, posicao, tempo),
            Evento::Terminou { tag, cancelado } => {
                if let Some(Destino::Aba { aba_id, .. }) = self.destinos.get(&tag) {
                    let id = aba_id.clone();
                    if let Some(i) = self.indice_aba(&id) {
                        let a = &mut self.abas[i];
                        a.exec.executando = false;
                        a.exec.tag = None;
                        a.exec.andamento = None;
                        let total = a.exec.inicio.map(|t| t.elapsed()).unwrap_or_default();
                        a.exec.log.push(LinhaLog {
                            hora: hora_agora(),
                            nivel: if cancelado {
                                NivelLog::Erro
                            } else {
                                NivelLog::Info
                            },
                            texto: if cancelado {
                                format!("Execução cancelada ({}).", duracao(total))
                            } else {
                                format!("Fim do script ({}).", duracao(total))
                            },
                            linha: None,
                            coluna: None,
                        });
                        // Mostra o último resultado com linhas; com erro ou sem resultado, as mensagens.
                        a.exec.painel =
                            if a.exec.resultados.is_empty() || a.exec.erro_marca.is_some() {
                                0
                            } else {
                                a.exec.resultados.len()
                            };
                    }
                }
                self.destinos.remove(&tag);
            }
            Evento::Transacao(r) => match r {
                Ok(t) => self.avisar(t),
                Err(t) => self.avisar_erro(t),
            },
        }
    }

    fn liberar_abas(&mut self, con_id: &str, motivo: &str) {
        for a in &mut self.abas {
            if a.conexao_id.as_deref() == Some(con_id) && a.exec.executando {
                a.exec.executando = false;
                a.exec.tag = None;
                a.exec.andamento = None;
                a.exec.log.push(LinhaLog {
                    hora: hora_agora(),
                    nivel: NivelLog::Erro,
                    texto: motivo.to_string(),
                    linha: None,
                    coluna: None,
                });
            }
        }
        self.destinos.retain(|_, d| match d {
            Destino::Aba { con_id: c, .. } => c != con_id,
            _ => true,
        });
    }

    fn tratar_saida(
        &mut self,
        con_id: &str,
        tag: u64,
        indice: usize,
        saidas: Vec<editbd_nucleo::banco::Saida>,
        tempo: Duration,
    ) {
        let Some(dest) = self.destinos.get(&tag) else {
            return;
        };
        match dest {
            Destino::Aba { aba_id, cmds, .. } => {
                let id = aba_id.clone();
                let info = cmds.get(indice).cloned();
                let Some(i) = self.indice_aba(&id) else {
                    return;
                };
                let a = &mut self.abas[i];
                let linha = info.as_ref().map(|c| c.linha);
                let sql = info.map(|c| c.texto).unwrap_or_default();
                let n = saidas.len();
                for (k, s) in saidas.into_iter().enumerate() {
                    let mut partes = Vec::new();
                    if s.tem_colunas() {
                        let mut t = format!("{} linha(s)", s.linhas.len());
                        if s.mais {
                            t.push_str(" (há mais)");
                        }
                        partes.push(t);
                    } else if let Some(n) = s.afetadas {
                        partes.push(format!("{n} linha(s) afetada(s)"));
                    } else {
                        partes.push("Comando executado".to_string());
                    }
                    if let Some(m) = s.mensagem.as_deref().filter(|m| !m.trim().is_empty()) {
                        partes.push(m.trim().to_string());
                    }
                    a.exec.log.push(LinhaLog {
                        hora: hora_agora(),
                        nivel: NivelLog::Ok,
                        texto: format!("{} em {}", partes.join(" | "), duracao(tempo)),
                        linha,
                        coluna: None,
                    });
                    if s.tem_colunas() {
                        let pode_mais = s.mais;
                        let titulo = if n > 1 {
                            format!("Resultado {}.{}", indice + 1, k + 1)
                        } else {
                            format!("Resultado {}", indice + 1)
                        };
                        a.exec.resultados.push(ResultadoSql {
                            titulo,
                            sql: sql.clone(),
                            saida: s,
                            tempo,
                            pode_mais,
                            selecionada: None,
                            rolar_sel: false,
                        });
                    }
                }
                // Resultado novo: foca nele enquanto roda.
                if !a.exec.resultados.is_empty() {
                    a.exec.painel = a.exec.resultados.len();
                }
            }
            Destino::Objetos { .. } => {
                let obj = saidas
                    .first()
                    .map(|s| metadados::objetos_de_linhas(&s.linhas))
                    .unwrap_or_default();
                if let Some(v) = self.viva_mut(con_id) {
                    v.objetos = Carga::Pronta(obj);
                }
            }
            Destino::Colunas { chave, .. } => {
                let cols = saidas
                    .first()
                    .map(|s| metadados::colunas_de_linhas(&s.linhas))
                    .unwrap_or_default();
                let chave = chave.clone();
                if let Some(v) = self.viva_mut(con_id) {
                    v.colunas.insert(chave, Carga::Pronta(cols));
                }
            }
            Destino::Ddl { obj, col, .. } => {
                let obj = obj.clone();
                let col = *col;
                let texto = saidas
                    .first()
                    .and_then(|s| s.linhas.first())
                    .and_then(|l| l.get(col))
                    .and_then(|c| c.clone());
                match texto {
                    Some(t) if !t.trim().is_empty() => {
                        let t = metadados::finalizar_ddl(&t);
                        self.nova_aba(
                            Some(format!("DDL {}", obj.nome)),
                            t,
                            Some(con_id.to_string()),
                        );
                    }
                    _ => self.avisar_erro(format!("O banco não devolveu o DDL de {}.", obj.nome)),
                }
            }
            Destino::Mais {
                aba_id, indice_res, ..
            } => {
                let id = aba_id.clone();
                let k = *indice_res;
                let Some(i) = self.indice_aba(&id) else {
                    return;
                };
                if let (Some(s), Some(r)) = (
                    saidas.into_iter().next(),
                    self.abas[i].exec.resultados.get_mut(k),
                ) {
                    r.pode_mais = s.mais;
                    r.saida = s;
                    r.tempo = tempo;
                }
            }
        }
    }

    fn tratar_falha(
        &mut self,
        con_id: &str,
        tag: u64,
        indice: usize,
        mensagem: String,
        posicao: Option<Posicao>,
        tempo: Duration,
    ) {
        let Some(dest) = self.destinos.get(&tag) else {
            return;
        };
        match dest {
            Destino::Aba { aba_id, cmds, .. } => {
                let id = aba_id.clone();
                let info = cmds.get(indice).cloned();
                let Some(i) = self.indice_aba(&id) else {
                    return;
                };
                let a = &mut self.abas[i];
                // Linha e coluna dentro do script inteiro: o banco conta a partir do começo do comando.
                let (linha, coluna, preciso) = match (&info, posicao) {
                    (Some(c), Some(p)) => (
                        Some(c.linha + p.linha.saturating_sub(1)),
                        p.coluna.map(|x| {
                            if p.linha <= 1 {
                                c.coluna + x.saturating_sub(1)
                            } else {
                                x
                            }
                        }),
                        true,
                    ),
                    (Some(c), None) => (Some(c.linha), None, false),
                    (None, _) => (None, None, false),
                };
                let onde = match (linha, coluna, preciso) {
                    (Some(l), Some(c), true) => format!("Linha {l}, coluna {c}: "),
                    (Some(l), None, true) => format!("Linha {l}: "),
                    (Some(l), _, false) => format!("Linha {l} (começo do comando): "),
                    (None, _, _) => String::new(),
                };
                // Trecho da linha com o problema, para ver o erro sem sair do painel.
                let trecho = match (&info, posicao) {
                    (Some(c), Some(p)) => c
                        .texto
                        .lines()
                        .nth(p.linha.saturating_sub(1))
                        .map(|l| l.trim())
                        .filter(|l| !l.is_empty())
                        .map(|l| {
                            let mut t: String = l.chars().take(160).collect();
                            if l.chars().count() > 160 {
                                t.push('…');
                            }
                            format!("\n    » {t}")
                        })
                        .unwrap_or_default(),
                    _ => String::new(),
                };
                a.exec.log.push(LinhaLog {
                    hora: hora_agora(),
                    nivel: NivelLog::Erro,
                    texto: format!("{onde}{} ({}){trecho}", mensagem.trim(), duracao(tempo)),
                    linha,
                    coluna,
                });
                a.exec.painel = 0;
                // O primeiro erro do script marca a linha e leva o cursor até ela.
                if a.exec.erro_marca.is_none()
                    && let Some(l) = linha
                {
                    a.exec.erro_marca = Some((l, coluna));
                    a.mover_cursor = Some(crate::util::char_de_linha_coluna(&a.texto, l, coluna));
                    a.rolar_ate_cursor = true;
                }
            }
            Destino::Objetos { .. } => {
                let tentar_antigo = self
                    .viva(con_id)
                    .is_some_and(|v| v.cfg.dialeto == Dialeto::Oracle && !v.oracle_antigo_tentado);
                if tentar_antigo {
                    // Oracle antes da 12c não tem FETCH FIRST etc.: usa a consulta simples.
                    if let Some(v) = self.viva_mut(con_id) {
                        v.oracle_antigo_tentado = true;
                    }
                    self.carregar_objetos(con_id);
                } else if let Some(v) = self.viva_mut(con_id) {
                    v.objetos = Carga::Erro(mensagem);
                }
            }
            Destino::Colunas { chave, .. } => {
                let chave = chave.clone();
                if let Some(v) = self.viva_mut(con_id) {
                    v.colunas.insert(chave, Carga::Erro(mensagem));
                }
            }
            Destino::Ddl { obj, .. } => {
                let n = obj.nome.clone();
                self.avisar_erro(format!(
                    "Não consegui obter o DDL de {n}: {}",
                    mensagem.trim()
                ));
            }
            Destino::Mais { .. } => self.avisar_erro(format!(
                "Não consegui buscar mais linhas: {}",
                mensagem.trim()
            )),
        }
    }
}
