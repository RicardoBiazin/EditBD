//! Uma thread por conexão aberta. A interface manda `Pedido`s por um canal e
//! recebe `Evento`s de volta, então nada do que o banco demora trava a janela.

use crate::banco::{self, Cancelar, Driver, Saida};
use crate::config::Conexao;
use crate::erro::Posicao;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Um comando de um script, com a linha onde começa (para mostrar erros).
#[derive(Clone, Debug)]
pub struct ComandoExec {
    pub texto: String,
    pub linha: usize,
}

pub enum Pedido {
    Executar {
        /// Identifica quem pediu (aba, árvore...). Volta em todos os eventos.
        tag: u64,
        comandos: Vec<ComandoExec>,
        limite: usize,
        parar_no_erro: bool,
    },
    Commit,
    Rollback,
    Autocommit(bool),
    Fechar,
}

pub enum Evento {
    Conectado {
        versao: String,
    },
    FalhaConexao(String),
    Iniciou {
        tag: u64,
        indice: usize,
    },
    Saida {
        tag: u64,
        indice: usize,
        saidas: Vec<Saida>,
        tempo: Duration,
    },
    Falhou {
        tag: u64,
        indice: usize,
        mensagem: String,
        /// Onde o banco apontou o erro dentro do comando, quando informou.
        posicao: Option<Posicao>,
        tempo: Duration,
    },
    Terminou {
        tag: u64,
        cancelado: bool,
    },
    /// Resultado de Commit/Rollback/Autocommit: `Ok(texto)` ou `Err(texto)`.
    Transacao(Result<String, String>),
    /// A thread acabou (conexão fechada ou falha fatal).
    Fechada,
}

pub struct Trabalhador {
    tx: Sender<Pedido>,
    rx: Receiver<Evento>,
    cancelar: Arc<std::sync::Mutex<Option<Cancelar>>>,
    cancelado: Arc<AtomicBool>,
    junta: Option<JoinHandle<()>>,
}

type Repintar = Arc<dyn Fn() + Send + Sync>;

impl Trabalhador {
    /// Abre a conexão em segundo plano. `repintar` acorda a interface a cada evento.
    pub fn iniciar(cfg: Conexao, repintar: Repintar) -> Trabalhador {
        let (tx, rx_pedidos) = channel::<Pedido>();
        let (tx_ev, rx) = channel::<Evento>();
        let cancelar: Arc<std::sync::Mutex<Option<Cancelar>>> = Arc::default();
        let cancelado = Arc::new(AtomicBool::new(false));
        let c2 = cancelar.clone();
        let f2 = cancelado.clone();
        let junta = std::thread::Builder::new()
            .name(format!("editbd-conexao-{}", cfg.nome))
            .spawn(move || laco(cfg, rx_pedidos, tx_ev, repintar, c2, f2))
            .ok();
        Trabalhador {
            tx,
            rx,
            cancelar,
            cancelado,
            junta,
        }
    }

    pub fn enviar(&self, p: Pedido) {
        let _ = self.tx.send(p);
    }

    /// Eventos que chegaram desde a última chamada.
    pub fn sondar(&self) -> Vec<Evento> {
        let mut v = Vec::new();
        loop {
            match self.rx.try_recv() {
                Ok(e) => v.push(e),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    v.push(Evento::Fechada);
                    break;
                }
            }
        }
        v
    }

    /// Interrompe o comando em andamento e descarta os que faltam do script.
    pub fn cancelar(&self) {
        self.cancelado.store(true, Ordering::SeqCst);
        let c = self.cancelar.lock().ok().and_then(|g| g.clone());
        if let Some(c) = c {
            // Em outra thread: alguns drivers abrem uma conexão auxiliar para cancelar.
            std::thread::spawn(move || c());
        }
    }

    pub fn fechar(mut self) {
        let _ = self.tx.send(Pedido::Fechar);
        if let Some(j) = self.junta.take() {
            // Não espera para sempre: a conexão pode estar presa num comando.
            std::thread::spawn(move || {
                let _ = j.join();
            });
        }
    }
}

fn texto_do_panico(p: Box<dyn std::any::Any + Send>) -> String {
    let m = p
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| p.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "erro desconhecido".into());
    format!("Erro interno no driver: {m}")
}

fn laco(
    cfg: Conexao,
    pedidos: Receiver<Pedido>,
    eventos: Sender<Evento>,
    repintar: Repintar,
    cancelar_slot: Arc<std::sync::Mutex<Option<Cancelar>>>,
    cancelado: Arc<AtomicBool>,
) {
    let enviar = |e: Evento| {
        let _ = eventos.send(e);
        repintar();
    };

    let mut driver: Box<dyn Driver> = match catch_unwind(AssertUnwindSafe(|| banco::conectar(&cfg)))
    {
        Ok(Ok(d)) => d,
        Ok(Err(e)) => {
            enviar(Evento::FalhaConexao(e.to_string()));
            enviar(Evento::Fechada);
            return;
        }
        Err(p) => {
            enviar(Evento::FalhaConexao(texto_do_panico(p)));
            enviar(Evento::Fechada);
            return;
        }
    };
    if let Ok(mut g) = cancelar_slot.lock() {
        *g = Some(driver.cancelador());
    }
    let versao = driver.versao_servidor();
    enviar(Evento::Conectado { versao });

    while let Ok(p) = pedidos.recv() {
        match p {
            Pedido::Fechar => break,
            Pedido::Commit => {
                let r = driver
                    .commit()
                    .map(|_| "Commit feito.".to_string())
                    .map_err(|e| e.to_string());
                enviar(Evento::Transacao(r));
            }
            Pedido::Rollback => {
                let r = driver
                    .rollback()
                    .map(|_| "Rollback feito.".to_string())
                    .map_err(|e| e.to_string());
                enviar(Evento::Transacao(r));
            }
            Pedido::Autocommit(on) => {
                let r = driver
                    .definir_autocommit(on)
                    .map(|_| {
                        if on {
                            "Auto-commit ligado.".to_string()
                        } else {
                            "Auto-commit desligado: use Commit/Rollback.".to_string()
                        }
                    })
                    .map_err(|e| e.to_string());
                enviar(Evento::Transacao(r));
            }
            Pedido::Executar {
                tag,
                comandos,
                limite,
                parar_no_erro,
            } => {
                cancelado.store(false, Ordering::SeqCst);
                let mut foi_cancelado = false;
                for (indice, c) in comandos.iter().enumerate() {
                    if cancelado.load(Ordering::SeqCst) {
                        foi_cancelado = true;
                        break;
                    }
                    enviar(Evento::Iniciou { tag, indice });
                    let t0 = Instant::now();
                    let r = catch_unwind(AssertUnwindSafe(|| driver.executar(&c.texto, limite)));
                    let tempo = t0.elapsed();
                    match r {
                        Ok(Ok(saidas)) => enviar(Evento::Saida {
                            tag,
                            indice,
                            saidas,
                            tempo,
                        }),
                        Ok(Err(e)) => {
                            let cancel = cancelado.load(Ordering::SeqCst);
                            let msg = if cancel {
                                "Comando cancelado.".to_string()
                            } else {
                                e.to_string()
                            };
                            enviar(Evento::Falhou {
                                tag,
                                indice,
                                mensagem: msg,
                                posicao: if cancel { None } else { e.posicao() },
                                tempo,
                            });
                            if cancel {
                                foi_cancelado = true;
                                break;
                            }
                            if parar_no_erro {
                                break;
                            }
                        }
                        Err(p) => {
                            enviar(Evento::Falhou {
                                tag,
                                indice,
                                mensagem: texto_do_panico(p),
                                posicao: None,
                                tempo,
                            });
                            if parar_no_erro {
                                break;
                            }
                        }
                    }
                }
                enviar(Evento::Terminou {
                    tag,
                    cancelado: foi_cancelado,
                });
            }
        }
    }
    enviar(Evento::Fechada);
}
