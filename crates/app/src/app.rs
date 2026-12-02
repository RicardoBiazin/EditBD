//! Estado principal do EditBD e o laço de eventos.

use crate::estado::*;
use crate::prefs::{Preferencias, Tema};
use crate::tema::{self, Paleta};
use crate::util::{hora_agora, nome_arquivo};
use editbd_nucleo::autosalvar::{ErroGravacao, IndiceSessao, Sessoes, gravar_arquivo, ler_arquivo};
use editbd_nucleo::cofre::{Cofre, Estado as EstadoArquivoCofre};
use editbd_nucleo::config::id_aleatorio;
use editbd_nucleo::disco::pasta_dados;
use editbd_nucleo::trabalhador::Trabalhador;
use editbd_nucleo::{Conexao, Dialeto, Segredo};
use eframe::egui;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub enum EstadoCofre {
    Aberto(Cofre),
    Travado {
        senha: String,
        erro: Option<String>,
    },
    /// Não foi possível abrir (outra conta do Windows, arquivo corrompido...).
    Falhou(String),
}

pub struct SenhaConexao {
    pub con_id: String,
    pub senha: String,
    pub abrir_aba: bool,
}

pub struct Confirmacao {
    pub aba_id: String,
    pub cmds: Vec<InfoCmd>,
    pub motivos: Vec<String>,
}

#[derive(Default)]
pub struct EdSenhaMestra {
    pub atual: String,
    pub nova: String,
    pub repete: String,
    pub erro: Option<String>,
}

#[derive(Default)]
pub struct EdArquivoCofre {
    pub senha: String,
    pub repete: String,
    pub erro: Option<String>,
    pub ok: Option<String>,
}

pub enum Dialogo {
    Nenhum,
    Preferencias,
    Sobre,
    Atalhos,
    SenhaConexao(SenhaConexao),
    Confirmar(Confirmacao),
    SenhaMestra(EdSenhaMestra),
    Exportar(EdArquivoCofre),
    Importar {
        caminho: PathBuf,
        estado: EdArquivoCofre,
    },
    ExcluirConexao(String),
}

pub struct Mensagem {
    pub texto: String,
    pub erro: bool,
    pub quando: Instant,
}

pub struct EditBdApp {
    pub dados: PathBuf,
    pub caminho_cofre: PathBuf,
    pub prefs: Preferencias,
    pub paleta: Paleta,
    pub tema_aplicado: Option<(Tema, u32)>,
    pub sessoes: Sessoes,
    pub cofre: EstadoCofre,
    pub abas: Vec<Aba>,
    pub ativa: usize,
    pub fechadas: Vec<AbaFechada>,
    pub vivas: Vec<ConexaoViva>,
    pub destinos: HashMap<u64, Destino>,
    pub prox_tag: u64,
    pub pendentes: Vec<AcaoPendente>,
    pub dialogo: Dialogo,
    pub gerenciador: crate::ui::conexoes::Gerenciador,
    pub salvo_as: Option<String>,
    pub mensagem: Option<Mensagem>,
    pub indice_sujo: bool,
    pub indice_gravado_em: Instant,
    pub ultima_atividade: Instant,
    pub filtro_arvore: String,
    pub mostrar_lateral: bool,
    pub repintar: Arc<dyn Fn() + Send + Sync>,
    pub contador_abas: usize,
    pub copiar_pendente: Option<String>,
    /// Conexões expandidas na árvore do painel lateral.
    pub arvore_abertas: std::collections::HashSet<String>,
    /// F6: leva o foco do teclado para a grade de resultados.
    pub foco_grade: bool,
}

impl EditBdApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> EditBdApp {
        let dados = pasta_dados();
        let _ = std::fs::create_dir_all(&dados);
        let prefs = Preferencias::carregar(&dados);
        let caminho_cofre = dados.join("conexoes.cofre");
        let cofre = match Cofre::estado(&caminho_cofre) {
            Ok(EstadoArquivoCofre::Inexistente) => match Cofre::criar_dpapi(&caminho_cofre) {
                Ok(c) => EstadoCofre::Aberto(c),
                Err(e) => EstadoCofre::Falhou(e.to_string()),
            },
            Ok(EstadoArquivoCofre::Dpapi) => match Cofre::abrir(&caminho_cofre, None) {
                Ok(c) => EstadoCofre::Aberto(c),
                Err(e) => EstadoCofre::Falhou(e.to_string()),
            },
            Ok(EstadoArquivoCofre::Senha) => EstadoCofre::Travado {
                senha: String::new(),
                erro: None,
            },
            Err(e) => EstadoCofre::Falhou(e.to_string()),
        };

        let sessoes = Sessoes::nova(&dados);
        let (indice, mut textos) = sessoes.carregar();
        let mut abas: Vec<Aba> = indice
            .abas
            .into_iter()
            .map(|s| {
                let t = textos.remove(&s.id).unwrap_or_default();
                Aba::de_salva(s, t)
            })
            .collect();
        let mut contador = abas.len();
        if abas.is_empty() {
            contador = 1;
            abas.push(Aba::nova(id_aleatorio(), "Script 1".into(), String::new()));
        }
        let ativa = indice.ativa.min(abas.len() - 1);
        let ctx = cc.egui_ctx.clone();
        let repintar: Arc<dyn Fn() + Send + Sync> = Arc::new(move || ctx.request_repaint());
        let paleta = tema::paleta(prefs.tema);
        let mut app = EditBdApp {
            dados,
            caminho_cofre,
            prefs,
            paleta,
            tema_aplicado: None,
            sessoes,
            cofre,
            abas,
            ativa,
            fechadas: Vec::new(),
            vivas: Vec::new(),
            destinos: HashMap::new(),
            prox_tag: 1,
            pendentes: Vec::new(),
            dialogo: Dialogo::Nenhum,
            gerenciador: Default::default(),
            salvo_as: None,
            mensagem: None,
            indice_sujo: false,
            indice_gravado_em: Instant::now(),
            ultima_atividade: Instant::now(),
            filtro_arvore: String::new(),
            mostrar_lateral: true,
            repintar,
            contador_abas: contador,
            copiar_pendente: None,
            arvore_abertas: Default::default(),
            foco_grade: false,
        };
        app.atualizar_tema(&cc.egui_ctx);
        app
    }

    // ---------------------------------------------------------------- mensagens

    pub fn avisar(&mut self, texto: impl Into<String>) {
        self.mensagem = Some(Mensagem {
            texto: texto.into(),
            erro: false,
            quando: Instant::now(),
        });
    }

    pub fn avisar_erro(&mut self, texto: impl Into<String>) {
        self.mensagem = Some(Mensagem {
            texto: texto.into(),
            erro: true,
            quando: Instant::now(),
        });
    }

    // -------------------------------------------------------------------- tema

    pub fn atualizar_tema(&mut self, ctx: &egui::Context) {
        let chave = (self.prefs.tema, self.prefs.tamanho_fonte.to_bits());
        if self.tema_aplicado != Some(chave) {
            tema::aplicar(ctx, self.prefs.tema, self.prefs.tamanho_fonte);
            self.paleta = tema::paleta(self.prefs.tema);
            self.tema_aplicado = Some(chave);
        }
    }

    pub fn salvar_prefs(&self) {
        self.prefs.salvar(&self.dados);
    }

    // -------------------------------------------------------------------- abas

    pub fn aba(&self) -> &Aba {
        &self.abas[self.ativa]
    }

    pub fn aba_mut(&mut self) -> &mut Aba {
        &mut self.abas[self.ativa]
    }

    pub fn indice_aba(&self, id: &str) -> Option<usize> {
        self.abas.iter().position(|a| a.id == id)
    }

    pub fn nova_aba(
        &mut self,
        titulo: Option<String>,
        texto: String,
        con: Option<String>,
    ) -> usize {
        self.contador_abas += 1;
        let titulo = titulo.unwrap_or_else(|| format!("Script {}", self.contador_abas));
        let mut a = Aba::nova(id_aleatorio(), titulo, texto);
        a.conexao_id = con;
        a.texto_sujo_sessao = true;
        a.mover_cursor = Some(0);
        self.abas.push(a);
        self.ativa = self.abas.len() - 1;
        self.indice_sujo = true;
        self.ativa
    }

    /// Nova aba herdando a conexão da aba atual.
    pub fn nova_aba_vazia(&mut self) {
        let con = self.aba().conexao_id.clone();
        self.nova_aba(None, String::new(), con);
    }

    pub fn trocar_aba(&mut self, i: usize) {
        if i < self.abas.len() && i != self.ativa {
            self.autosalvar(true);
            self.ativa = i;
            self.indice_sujo = true;
        }
    }

    pub fn fechar_aba(&mut self, i: usize) {
        if i >= self.abas.len() {
            return;
        }
        self.autosalvar(true);
        let a = self.abas.remove(i);
        if a.exec.executando
            && let Some(c) = a
                .conexao_id
                .as_deref()
                .and_then(|id| self.vivas.iter().find(|v| v.cfg.id == id))
        {
            c.trab.cancelar();
        }
        if !a.texto.trim().is_empty() {
            self.fechadas.push(AbaFechada {
                titulo: a.titulo.clone(),
                texto: a.texto.clone(),
                caminho: a.caminho.clone(),
                conexao_id: a.conexao_id.clone(),
            });
            if self.fechadas.len() > 20 {
                self.fechadas.remove(0);
            }
        }
        self.sessoes.remover_texto(&a.id);
        if self.abas.is_empty() {
            self.contador_abas += 1;
            let titulo = format!("Script {}", self.contador_abas);
            self.abas
                .push(Aba::nova(id_aleatorio(), titulo, String::new()));
            self.abas[0].texto_sujo_sessao = true;
            self.ativa = 0;
        } else if self.ativa >= self.abas.len() {
            self.ativa = self.abas.len() - 1;
        } else if i < self.ativa {
            self.ativa -= 1;
        }
        self.indice_sujo = true;
    }

    pub fn reabrir_aba(&mut self) {
        if let Some(f) = self.fechadas.pop() {
            let i = self.nova_aba(Some(f.titulo), f.texto, f.conexao_id);
            self.abas[i].caminho = f.caminho;
        }
    }

    // ----------------------------------------------------------------- arquivos

    pub fn abrir_arquivo_dialogo(&mut self) {
        let Some(p) = rfd::FileDialog::new()
            .add_filter("Scripts SQL", &["sql", "txt", "ddl", "dml", "prc", "pkg"])
            .add_filter("Todos os arquivos", &["*"])
            .pick_file()
        else {
            return;
        };
        self.abrir_arquivo(&p);
    }

    pub fn abrir_arquivo(&mut self, p: &Path) {
        if let Some(i) = self
            .abas
            .iter()
            .position(|a| a.caminho.as_deref() == Some(p))
        {
            self.trocar_aba(i);
            return;
        }
        match ler_arquivo(p) {
            Ok(l) => {
                let con = self.aba().conexao_id.clone();
                let i = self.nova_aba(Some(nome_arquivo(p)), l.texto, con);
                let a = &mut self.abas[i];
                a.caminho = Some(p.to_path_buf());
                a.crlf = l.crlf;
                a.codificacao = l.codificacao;
                a.assinatura = Some(l.assinatura);
                a.sujo_arquivo = false;
            }
            Err(e) => self.avisar_erro(format!("Não consegui abrir o arquivo: {e}")),
        }
    }

    pub fn salvar_como(&mut self) {
        let sugestao = self
            .aba()
            .caminho
            .as_deref()
            .map(nome_arquivo)
            .unwrap_or_else(|| format!("{}.sql", self.aba().titulo));
        let Some(p) = rfd::FileDialog::new()
            .set_file_name(sugestao)
            .add_filter("Scripts SQL", &["sql"])
            .save_file()
        else {
            return;
        };
        let a = &mut self.abas[self.ativa];
        match gravar_arquivo(&p, &a.texto, a.crlf, a.codificacao, None) {
            Ok(sig) => {
                a.titulo = nome_arquivo(&p);
                a.caminho = Some(p);
                a.assinatura = Some(sig);
                a.sujo_arquivo = false;
                a.conflito = false;
                self.indice_sujo = true;
                self.salvo_as = Some(hora_agora());
            }
            Err(e) => self.avisar_erro(format!("Não consegui salvar: {e}")),
        }
    }

    pub fn salvar(&mut self) {
        if self.aba().caminho.is_none() {
            self.salvar_como();
            return;
        }
        let a = &mut self.abas[self.ativa];
        let p = a.caminho.clone().expect("caminho conferido");
        match gravar_arquivo(&p, &a.texto, a.crlf, a.codificacao, a.assinatura.as_ref()) {
            Ok(sig) => {
                a.assinatura = Some(sig);
                a.sujo_arquivo = false;
                a.conflito = false;
                self.salvo_as = Some(hora_agora());
            }
            Err(ErroGravacao::MudouPorFora) => a.conflito = true,
            Err(e) => self.avisar_erro(format!("Não consegui salvar: {e}")),
        }
    }

    /// Conflito: o usuário escolheu sobrescrever o arquivo mesmo assim.
    pub fn sobrescrever_arquivo(&mut self) {
        let a = &mut self.abas[self.ativa];
        let Some(p) = a.caminho.clone() else { return };
        match gravar_arquivo(&p, &a.texto, a.crlf, a.codificacao, None) {
            Ok(sig) => {
                a.assinatura = Some(sig);
                a.sujo_arquivo = false;
                a.conflito = false;
                self.salvo_as = Some(hora_agora());
            }
            Err(e) => self.avisar_erro(format!("Não consegui salvar: {e}")),
        }
    }

    /// Conflito: descartar o texto da aba e recarregar o que está no disco.
    pub fn recarregar_do_disco(&mut self) {
        let a = &mut self.abas[self.ativa];
        let Some(p) = a.caminho.clone() else { return };
        match ler_arquivo(&p) {
            Ok(l) => {
                a.texto = l.texto;
                a.crlf = l.crlf;
                a.codificacao = l.codificacao;
                a.assinatura = Some(l.assinatura);
                a.sujo_arquivo = false;
                a.conflito = false;
                a.texto_sujo_sessao = true;
                a.ultima_edicao = Instant::now();
            }
            Err(e) => self.avisar_erro(format!("Não consegui recarregar: {e}")),
        }
    }

    // ---------------------------------------------------------------- auto save

    /// Grava no disco o que mudou. `forcar` ignora a espera de 1 s (troca de aba, saída).
    pub fn autosalvar(&mut self, forcar: bool) {
        let espera = Duration::from_millis(1000);
        let mut gravou = false;
        let mut erro: Option<String> = None;
        let salvar_arquivo = self.prefs.salvar_no_arquivo;
        for a in &mut self.abas {
            let ocioso = forcar || a.ultima_edicao.elapsed() >= espera;
            if a.texto_sujo_sessao && ocioso {
                match self.sessoes.gravar_texto(&a.id, &a.texto) {
                    Ok(()) => {
                        a.texto_sujo_sessao = false;
                        gravou = true;
                    }
                    Err(e) => erro = Some(format!("Auto save falhou: {e}")),
                }
            }
            if a.sujo_arquivo
                && salvar_arquivo
                && ocioso
                && !a.conflito
                && let Some(p) = a.caminho.clone()
            {
                match gravar_arquivo(&p, &a.texto, a.crlf, a.codificacao, a.assinatura.as_ref()) {
                    Ok(sig) => {
                        a.assinatura = Some(sig);
                        a.sujo_arquivo = false;
                        gravou = true;
                        self.indice_sujo = true;
                    }
                    Err(ErroGravacao::MudouPorFora) => a.conflito = true,
                    Err(e) => erro = Some(format!("Não consegui gravar {}: {e}", nome_arquivo(&p))),
                }
            }
        }
        if self.indice_sujo && (forcar || self.indice_gravado_em.elapsed() >= espera) {
            let idx = IndiceSessao {
                versao: 1,
                abas: self.abas.iter().map(Aba::para_salva).collect(),
                ativa: self.ativa,
            };
            match self.sessoes.gravar_indice(&idx) {
                Ok(()) => {
                    let ids: Vec<String> = self.abas.iter().map(|a| a.id.clone()).collect();
                    self.sessoes.limpar_orfas(&ids);
                    self.indice_sujo = false;
                    self.indice_gravado_em = Instant::now();
                    gravou = true;
                }
                Err(e) => erro = Some(format!("Auto save falhou: {e}")),
            }
        }
        if gravou {
            self.salvo_as = Some(hora_agora());
        }
        if let Some(e) = erro {
            self.avisar_erro(e);
        }
    }

    pub fn tem_pendencia_de_gravacao(&self) -> bool {
        self.indice_sujo
            || self.abas.iter().any(|a| {
                a.texto_sujo_sessao
                    || (a.sujo_arquivo && self.prefs.salvar_no_arquivo && !a.conflito)
            })
    }

    // ------------------------------------------------------------------- cofre

    pub fn cofre_aberto(&self) -> Option<&Cofre> {
        match &self.cofre {
            EstadoCofre::Aberto(c) => Some(c),
            _ => None,
        }
    }

    pub fn conexoes_salvas(&self) -> Vec<Conexao> {
        self.cofre_aberto()
            .map(|c| c.conexoes.clone())
            .unwrap_or_default()
    }

    pub fn conexao_salva(&self, id: &str) -> Option<Conexao> {
        self.cofre_aberto()?
            .conexoes
            .iter()
            .find(|c| c.id == id)
            .cloned()
    }

    pub fn destravar_cofre(&mut self, senha: &str) -> Result<(), String> {
        match Cofre::abrir(&self.caminho_cofre, Some(senha)) {
            Ok(c) => {
                self.cofre = EstadoCofre::Aberto(c);
                Ok(())
            }
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn travar_cofre(&mut self) {
        if let EstadoCofre::Aberto(c) = &self.cofre
            && c.modo() == editbd_nucleo::cofre::Modo::Senha
        {
            self.cofre = EstadoCofre::Travado {
                senha: String::new(),
                erro: None,
            };
        }
    }

    /// Cria um cofre novo quando o antigo não abre; o velho vira `.antigo-<data>`.
    pub fn recriar_cofre(&mut self) {
        let sufixo = chrono::Local::now().format("%Y%m%d-%H%M%S");
        let novo_nome = self
            .caminho_cofre
            .with_extension(format!("cofre.antigo-{sufixo}"));
        let _ = std::fs::rename(&self.caminho_cofre, novo_nome);
        match Cofre::criar_dpapi(&self.caminho_cofre) {
            Ok(c) => {
                self.cofre = EstadoCofre::Aberto(c);
                self.avisar(
                    "Cofre novo criado. O antigo foi guardado ao lado, com a data no nome.",
                );
            }
            Err(e) => self.cofre = EstadoCofre::Falhou(e.to_string()),
        }
    }

    pub fn salvar_cofre(&mut self) -> Result<(), String> {
        match &self.cofre {
            EstadoCofre::Aberto(c) => c.salvar().map_err(|e| e.to_string()),
            _ => Err("O cofre está fechado.".into()),
        }
    }

    // ---------------------------------------------------------------- conexões

    pub fn viva(&self, id: &str) -> Option<&ConexaoViva> {
        self.vivas.iter().find(|v| v.cfg.id == id)
    }

    pub fn viva_mut(&mut self, id: &str) -> Option<&mut ConexaoViva> {
        self.vivas.iter_mut().find(|v| v.cfg.id == id)
    }

    /// Abre a conexão `id` do cofre. Pede a senha antes se ela não foi guardada.
    pub fn conectar(&mut self, id: &str, abrir_aba: bool) {
        if self
            .viva(id)
            .is_some_and(|v| !matches!(v.estado, EstadoCon::Falha(_)))
        {
            return;
        }
        let Some(cfg) = self.conexao_salva(id) else {
            self.avisar_erro("Conexão não encontrada no cofre.");
            return;
        };
        let precisa = !cfg.salvar_senha && !cfg.auth_windows && cfg.dialeto != Dialeto::Sqlite;
        if precisa {
            self.dialogo = Dialogo::SenhaConexao(SenhaConexao {
                con_id: id.to_string(),
                senha: String::new(),
                abrir_aba,
            });
            return;
        }
        self.iniciar_conexao(cfg, abrir_aba);
    }

    pub fn conectar_com_senha(&mut self, id: &str, senha: String, abrir_aba: bool) {
        let Some(mut cfg) = self.conexao_salva(id) else {
            return;
        };
        cfg.senha = Some(Segredo::new(senha));
        self.iniciar_conexao(cfg, abrir_aba);
    }

    fn iniciar_conexao(&mut self, mut cfg: Conexao, abrir_aba: bool) {
        self.vivas.retain(|v| v.cfg.id != cfg.id);
        let id = cfg.id.clone();
        let autocommit = cfg.autocommit;
        let trab = Trabalhador::iniciar(cfg.clone(), self.repintar.clone());
        // A cópia da interface não guarda a senha.
        cfg.senha = None;
        self.vivas.push(ConexaoViva {
            cfg,
            trab,
            estado: EstadoCon::Conectando,
            objetos: Carga::Nada,
            colunas: HashMap::new(),
            autocommit,
            oracle_antigo_tentado: false,
        });
        if abrir_aba {
            let atual_vazia = self.aba().texto.is_empty() && self.aba().conexao_id.is_none();
            if atual_vazia {
                self.aba_mut().conexao_id = Some(id);
                self.indice_sujo = true;
            } else {
                self.nova_aba(None, String::new(), Some(id));
            }
        }
    }

    pub fn desconectar(&mut self, id: &str) {
        if let Some(pos) = self.vivas.iter().position(|v| v.cfg.id == id) {
            let v = self.vivas.remove(pos);
            v.trab.fechar();
        }
        self.destinos.retain(|_, d| match d {
            Destino::Aba { con_id, .. }
            | Destino::Objetos { con_id }
            | Destino::Colunas { con_id, .. }
            | Destino::Ddl { con_id, .. }
            | Destino::Mais { con_id, .. } => con_id != id,
        });
        for a in &mut self.abas {
            if a.conexao_id.as_deref() == Some(id) {
                a.exec.executando = false;
                a.exec.tag = None;
                a.exec.andamento = None;
            }
        }
    }

    pub fn nova_tag(&mut self) -> u64 {
        self.prox_tag += 1;
        self.prox_tag
    }

    /// Fecha tudo: usado ao sair.
    pub fn encerrar(&mut self) {
        self.autosalvar(true);
        for v in self.vivas.drain(..) {
            v.trab.fechar();
        }
    }
}
