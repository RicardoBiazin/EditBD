//! Tipos de estado da interface: abas, conexões abertas, resultados.

use crate::destaque::CacheDestaque;
use editbd_nucleo::Conexao;
use editbd_nucleo::autocompletar::Catalogo;
use editbd_nucleo::autosalvar::{AbaSalva, Assinatura, Codificacao};
use editbd_nucleo::banco::Saida;
use editbd_nucleo::metadados::{ColunaMeta, Objeto};
use editbd_nucleo::trabalhador::Trabalhador;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Chave de um objeto do catálogo: `(schema, nome)`.
pub type ChaveObj = (Option<String>, String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NivelLog {
    Ok,
    Erro,
    Info,
}

#[derive(Clone, Debug)]
pub struct LinhaLog {
    pub hora: String,
    pub nivel: NivelLog,
    pub texto: String,
    /// Linha do script onde o comando começa (ou onde o banco apontou o erro).
    pub linha: Option<usize>,
    /// Coluna do erro, quando o banco a informou.
    pub coluna: Option<usize>,
}

pub struct ResultadoSql {
    pub titulo: String,
    /// Texto do comando (para "buscar mais").
    pub sql: String,
    pub saida: Saida,
    pub tempo: Duration,
    pub pode_mais: bool,
    /// Célula selecionada `(linha, coluna)`.
    pub selecionada: Option<(usize, usize)>,
    /// A seleção mudou pelo teclado: rolar a grade até ela.
    pub rolar_sel: bool,
}

#[derive(Default)]
pub struct ExecAba {
    pub executando: bool,
    pub tag: Option<u64>,
    /// Índice do comando em andamento e total, para a barra de progresso.
    pub andamento: Option<(usize, usize)>,
    pub resultados: Vec<ResultadoSql>,
    pub log: Vec<LinhaLog>,
    /// 0 = mensagens; n = resultado n-1.
    pub painel: usize,
    pub inicio: Option<Instant>,
    /// Onde o último erro apontou no script: `(linha, coluna)`, a partir de 1.
    pub erro_marca: Option<(usize, Option<usize>)>,
}

pub struct Busca {
    pub texto: String,
    pub foco: bool,
    pub nao_achou: bool,
}

pub struct Aba {
    pub id: String,
    pub titulo: String,
    pub texto: String,
    pub caminho: Option<PathBuf>,
    pub conexao_id: Option<String>,
    pub crlf: bool,
    pub codificacao: Codificacao,
    pub assinatura: Option<Assinatura>,
    /// Cursor e seleção em caracteres, como o egui entrega.
    pub cursor: usize,
    pub selecao: Option<(usize, usize)>,
    pub texto_sujo_sessao: bool,
    pub sujo_arquivo: bool,
    pub conflito: bool,
    pub ultima_edicao: Instant,
    pub exec: ExecAba,
    pub busca: Option<Busca>,
    pub cache: CacheDestaque,
    /// Posição a restaurar no cursor no próximo desenho.
    pub mover_cursor: Option<usize>,
    /// Seleção (início, fim em caracteres) a aplicar no próximo desenho; vence `mover_cursor`.
    pub mover_selecao: Option<(usize, usize)>,
    /// Rolar o editor até o cursor depois de movê-lo por código.
    pub rolar_ate_cursor: bool,
    pub sugestoes: Option<SugestoesAbertas>,
}

pub struct SugestoesAbertas {
    pub inicio_byte: usize,
    pub itens: Vec<editbd_nucleo::autocompletar::Item>,
    pub escolhido: usize,
}

impl Aba {
    pub fn nova(id: String, titulo: String, texto: String) -> Aba {
        Aba {
            id,
            titulo,
            texto,
            caminho: None,
            conexao_id: None,
            crlf: false,
            codificacao: Codificacao::Utf8,
            assinatura: None,
            cursor: 0,
            selecao: None,
            texto_sujo_sessao: false,
            sujo_arquivo: false,
            conflito: false,
            ultima_edicao: Instant::now(),
            exec: ExecAba::default(),
            busca: None,
            cache: CacheDestaque::default(),
            mover_cursor: None,
            mover_selecao: None,
            rolar_ate_cursor: false,
            sugestoes: None,
        }
    }

    pub fn de_salva(s: AbaSalva, texto: String) -> Aba {
        let mut a = Aba::nova(s.id, s.titulo, texto);
        a.caminho = s.caminho;
        a.conexao_id = s.conexao_id;
        a.cursor = s.cursor;
        a.mover_cursor = Some(s.cursor);
        a.crlf = s.crlf;
        a.codificacao = s.codificacao;
        a.assinatura = s.assinatura;
        a.sujo_arquivo = s.sujo;
        a
    }

    pub fn para_salva(&self) -> AbaSalva {
        AbaSalva {
            id: self.id.clone(),
            titulo: self.titulo.clone(),
            caminho: self.caminho.clone(),
            conexao_id: self.conexao_id.clone(),
            cursor: self.cursor,
            crlf: self.crlf,
            codificacao: self.codificacao,
            assinatura: self.assinatura,
            sujo: self.sujo_arquivo,
        }
    }

    /// Chamar sempre que o texto muda (digitação ou edição programática).
    pub fn marcar_editado(&mut self) {
        self.ultima_edicao = Instant::now();
        self.texto_sujo_sessao = true;
        if self.caminho.is_some() {
            self.sujo_arquivo = true;
        }
        self.sugestoes = None;
    }
}

pub struct AbaFechada {
    pub titulo: String,
    pub texto: String,
    pub caminho: Option<PathBuf>,
    pub conexao_id: Option<String>,
}

#[derive(Clone, Debug)]
pub enum EstadoCon {
    Conectando,
    Pronta { versao: String },
    Falha(String),
}

pub enum Carga<T> {
    Nada,
    Carregando,
    Pronta(T),
    Erro(String),
}

pub struct ConexaoViva {
    /// Configuração sem a senha (ela só existe no cofre e dentro da thread).
    pub cfg: Conexao,
    pub trab: Trabalhador,
    pub estado: EstadoCon,
    pub objetos: Carga<Vec<Objeto>>,
    pub colunas: HashMap<ChaveObj, Carga<Vec<ColunaMeta>>>,
    pub autocommit: bool,
    pub oracle_antigo_tentado: bool,
}

impl ConexaoViva {
    pub fn pronta(&self) -> bool {
        matches!(self.estado, EstadoCon::Pronta { .. })
    }
}

/// Visão do catálogo da conexão para o autocompletar.
pub struct CatalogoVivo<'a>(pub Option<&'a ConexaoViva>);

impl Catalogo for CatalogoVivo<'_> {
    fn tabelas(&self) -> Vec<(Option<String>, String)> {
        match self.0.map(|c| &c.objetos) {
            Some(Carga::Pronta(v)) => v
                .iter()
                .map(|o| (o.schema.clone(), o.nome.clone()))
                .collect(),
            _ => Vec::new(),
        }
    }

    fn colunas(&self, schema: Option<&str>, tabela: &str) -> Option<Vec<String>> {
        let c = self.0?;
        // Procura ignorando maiúsculas; se o schema não foi dito, vale o primeiro que casar.
        for (chave, carga) in &c.colunas {
            let ok_nome = chave.1.eq_ignore_ascii_case(tabela);
            let ok_schema = match (schema, &chave.0) {
                (None, _) => true,
                (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                (Some(_), None) => false,
            };
            if ok_nome
                && ok_schema
                && let Carga::Pronta(cols) = carga
            {
                return Some(cols.iter().map(|c| c.nome.clone()).collect());
            }
        }
        None
    }
}

/// Para onde vão os eventos de uma execução.
pub enum Destino {
    Aba {
        aba_id: String,
        con_id: String,
        cmds: Vec<InfoCmd>,
    },
    Objetos {
        con_id: String,
    },
    Colunas {
        con_id: String,
        chave: ChaveObj,
    },
    Ddl {
        con_id: String,
        obj: Objeto,
        col: usize,
    },
    Mais {
        aba_id: String,
        con_id: String,
        indice_res: usize,
    },
}

#[derive(Clone, Debug)]
pub struct InfoCmd {
    pub linha: usize,
    /// Coluna (a partir de 1) onde o comando começa na sua linha.
    pub coluna: usize,
    pub texto: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcaoObjeto {
    Select,
    Insert,
    Update,
    Delete,
    Ddl,
}

pub struct AcaoPendente {
    pub con_id: String,
    pub obj: Objeto,
    pub acao: AcaoObjeto,
}
