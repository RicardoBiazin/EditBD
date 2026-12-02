//! Cofre de conexões: arquivo cifrado com as conexões (e senhas) do usuário.
//!
//! Formato (tudo big-endian):
//! ```text
//! "EDBD" | versão u8 | modo u8
//! modo 1 (DPAPI): len u16 | chave de dados embrulhada pelo DPAPI
//! modo 2 (senha): salt[16] | m_kib u32 | t u32 | p u32 | nonce[24] | chave embrulhada[48]
//! nonce_dados[24] | JSON cifrado (XChaCha20-Poly1305)
//! ```
//! Uma chave de dados aleatória de 256 bits cifra o JSON. O cabeçalho inteiro
//! entra como dado autenticado (AAD): trocar qualquer byte dele quebra a
//! verificação. A chave de dados fica embrulhada pelo DPAPI do Windows (abre sem
//! senha, só na mesma conta) ou por uma chave derivada da senha-mestra com Argon2id.

use crate::config::Conexao;
use crate::disco::gravar_atomico;
use crate::erro::{Erro, Resultado};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use zeroize::{Zeroize, Zeroizing};

const MAGIA: &[u8; 4] = b"EDBD";
const VERSAO: u8 = 1;
const ENTROPIA_DPAPI: &[u8] = b"EditBD/cofre/v1";
const TAM_NONCE: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modo {
    Dpapi,
    Senha,
}

/// Custo do Argon2id. O padrão (64 MiB, 3 passes) leva cerca de 0,3 s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParamsArgon {
    pub m_kib: u32,
    pub t: u32,
    pub p: u32,
}

impl Default for ParamsArgon {
    fn default() -> Self {
        ParamsArgon {
            m_kib: 64 * 1024,
            t: 3,
            p: 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Estado {
    Inexistente,
    Dpapi,
    Senha,
}

#[derive(Serialize, Deserialize)]
struct Conteudo {
    versao: u32,
    conexoes: Vec<Conexao>,
}

pub struct Cofre {
    caminho: PathBuf,
    modo: Modo,
    cabecalho: Vec<u8>,
    chave_dados: Zeroizing<[u8; 32]>,
    /// Chave derivada da senha, guardada para regravar sem pedir a senha de novo.
    kek: Option<Zeroizing<[u8; 32]>>,
    pub conexoes: Vec<Conexao>,
}

impl std::fmt::Debug for Cofre {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cofre")
            .field("caminho", &self.caminho)
            .field("modo", &self.modo)
            .field("conexoes", &self.conexoes.len())
            .finish()
    }
}

fn aleatorio<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("sem fonte de aleatoriedade do sistema");
    b
}

fn cifra(chave: &[u8; 32]) -> XChaCha20Poly1305 {
    let k = Key::try_from(&chave[..]).expect("a chave tem 32 bytes");
    XChaCha20Poly1305::new(&k)
}

fn nonce_de(n: &[u8]) -> XNonce {
    XNonce::try_from(n).expect("o nonce tem 24 bytes")
}

fn selar(chave: &[u8; 32], nonce: &[u8; TAM_NONCE], aad: &[u8], msg: &[u8]) -> Resultado<Vec<u8>> {
    cifra(chave)
        .encrypt(&nonce_de(nonce), Payload { msg, aad })
        .map_err(|_| Erro::Cofre("falha ao cifrar".into()))
}

fn abrir_selo(chave: &[u8; 32], nonce: &[u8], aad: &[u8], ct: &[u8]) -> Resultado<Vec<u8>> {
    if nonce.len() != TAM_NONCE {
        return Err(Erro::Cofre("arquivo do cofre truncado".into()));
    }
    cifra(chave)
        .decrypt(&nonce_de(nonce), Payload { msg: ct, aad })
        .map_err(|_| Erro::SenhaIncorreta)
}

fn derivar(senha: &str, salt: &[u8; 16], p: ParamsArgon) -> Resultado<Zeroizing<[u8; 32]>> {
    let params = Params::new(p.m_kib, p.t, p.p, Some(32))
        .map_err(|e| Erro::Cofre(format!("parâmetros do Argon2 inválidos: {e}")))?;
    let a = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut saida = Zeroizing::new([0u8; 32]);
    a.hash_password_into(senha.as_bytes(), salt, &mut saida[..])
        .map_err(|e| Erro::Cofre(format!("falha ao derivar a chave: {e}")))?;
    Ok(saida)
}

fn u32_be(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

/// Cabeçalho lido do arquivo.
struct Lido {
    modo: Modo,
    /// Bytes do cabeçalho (entram como AAD).
    cabecalho: Vec<u8>,
    /// Onde começa o `nonce_dados`.
    inicio_dados: usize,
    chave_dados: Zeroizing<[u8; 32]>,
    kek: Option<Zeroizing<[u8; 32]>>,
}

fn ler_cabecalho(bytes: &[u8], senha: Option<&str>) -> Resultado<Lido> {
    if bytes.len() < 6 || &bytes[..4] != MAGIA {
        return Err(Erro::Cofre("o arquivo não é um cofre do EditBD".into()));
    }
    if bytes[4] != VERSAO {
        return Err(Erro::Cofre(format!(
            "versão {} do cofre não é suportada por este EditBD",
            bytes[4]
        )));
    }
    match bytes[5] {
        1 => {
            if bytes.len() < 8 {
                return Err(Erro::Cofre("arquivo do cofre truncado".into()));
            }
            let len = u16::from_be_bytes([bytes[6], bytes[7]]) as usize;
            let fim = 8 + len;
            if bytes.len() < fim + TAM_NONCE {
                return Err(Erro::Cofre("arquivo do cofre truncado".into()));
            }
            let k = crate::dpapi::desproteger(&bytes[8..fim], ENTROPIA_DPAPI)?;
            if k.len() != 32 {
                return Err(Erro::Cofre("chave de dados com tamanho inválido".into()));
            }
            let mut chave = Zeroizing::new([0u8; 32]);
            chave.copy_from_slice(&k);
            let mut k = k;
            k.zeroize();
            Ok(Lido {
                modo: Modo::Dpapi,
                cabecalho: bytes[..fim].to_vec(),
                inicio_dados: fim,
                chave_dados: chave,
                kek: None,
            })
        }
        2 => {
            // 6 + salt16 + 3*u32 + nonce24 + 48
            let fim_params = 6 + 16 + 12;
            let fim = fim_params + TAM_NONCE + 48;
            if bytes.len() < fim + TAM_NONCE {
                return Err(Erro::Cofre("arquivo do cofre truncado".into()));
            }
            let senha = senha.ok_or(Erro::PrecisaSenha)?;
            let mut salt = [0u8; 16];
            salt.copy_from_slice(&bytes[6..22]);
            let p = ParamsArgon {
                m_kib: u32_be(&bytes[22..26]),
                t: u32_be(&bytes[26..30]),
                p: u32_be(&bytes[30..34]),
            };
            // Defesa contra cabeçalho adulterado pedindo memória absurda.
            if p.m_kib > 1024 * 1024 || p.t > 64 || p.p > 16 || p.m_kib < 8 {
                return Err(Erro::Cofre("parâmetros do Argon2 fora do aceitável".into()));
            }
            let kek = derivar(senha, &salt, p)?;
            let k = abrir_selo(
                &kek,
                &bytes[fim_params..fim_params + TAM_NONCE],
                &bytes[..fim_params],
                &bytes[fim_params + TAM_NONCE..fim],
            )?;
            if k.len() != 32 {
                return Err(Erro::Cofre("chave de dados com tamanho inválido".into()));
            }
            let mut chave = Zeroizing::new([0u8; 32]);
            chave.copy_from_slice(&k);
            let mut k = k;
            k.zeroize();
            Ok(Lido {
                modo: Modo::Senha,
                cabecalho: bytes[..fim].to_vec(),
                inicio_dados: fim,
                chave_dados: chave,
                kek: Some(kek),
            })
        }
        m => Err(Erro::Cofre(format!("modo de proteção {m} desconhecido"))),
    }
}

fn cabecalho_dpapi(chave_dados: &[u8; 32]) -> Resultado<Vec<u8>> {
    let blob = crate::dpapi::proteger(chave_dados, ENTROPIA_DPAPI)?;
    if blob.len() > u16::MAX as usize {
        return Err(Erro::Cofre("blob do DPAPI grande demais".into()));
    }
    let mut c = Vec::with_capacity(8 + blob.len());
    c.extend_from_slice(MAGIA);
    c.push(VERSAO);
    c.push(1);
    c.extend_from_slice(&(blob.len() as u16).to_be_bytes());
    c.extend_from_slice(&blob);
    Ok(c)
}

fn cabecalho_senha(
    chave_dados: &[u8; 32],
    senha: &str,
    p: ParamsArgon,
) -> Resultado<(Vec<u8>, Zeroizing<[u8; 32]>)> {
    let salt: [u8; 16] = aleatorio();
    let kek = derivar(senha, &salt, p)?;
    let mut c = Vec::with_capacity(6 + 16 + 12 + TAM_NONCE + 48);
    c.extend_from_slice(MAGIA);
    c.push(VERSAO);
    c.push(2);
    c.extend_from_slice(&salt);
    c.extend_from_slice(&p.m_kib.to_be_bytes());
    c.extend_from_slice(&p.t.to_be_bytes());
    c.extend_from_slice(&p.p.to_be_bytes());
    let nonce: [u8; TAM_NONCE] = aleatorio();
    let embrulhada = selar(&kek, &nonce, &c, chave_dados)?;
    c.extend_from_slice(&nonce);
    c.extend_from_slice(&embrulhada);
    Ok((c, kek))
}

fn serializar(conexoes: &[Conexao]) -> Resultado<Zeroizing<Vec<u8>>> {
    let c = Conteudo {
        versao: 1,
        conexoes: conexoes.iter().map(Conexao::para_gravar).collect(),
    };
    Ok(Zeroizing::new(serde_json::to_vec(&c)?))
}

fn montar_arquivo(
    cabecalho: &[u8],
    chave_dados: &[u8; 32],
    conexoes: &[Conexao],
) -> Resultado<Vec<u8>> {
    let json = serializar(conexoes)?;
    let nonce: [u8; TAM_NONCE] = aleatorio();
    let ct = selar(chave_dados, &nonce, cabecalho, &json)?;
    let mut f = Vec::with_capacity(cabecalho.len() + TAM_NONCE + ct.len());
    f.extend_from_slice(cabecalho);
    f.extend_from_slice(&nonce);
    f.extend_from_slice(&ct);
    Ok(f)
}

fn extrair_conexoes(bytes: &[u8], l: &Lido) -> Resultado<Vec<Conexao>> {
    let nonce = &bytes[l.inicio_dados..l.inicio_dados + TAM_NONCE];
    let ct = &bytes[l.inicio_dados + TAM_NONCE..];
    let json = Zeroizing::new(abrir_selo(&l.chave_dados, nonce, &l.cabecalho, ct)?);
    let c: Conteudo = serde_json::from_slice(&json)?;
    Ok(c.conexoes)
}

impl Cofre {
    /// Diz como o cofre em `caminho` está protegido, sem abrir.
    pub fn estado(caminho: &Path) -> Resultado<Estado> {
        if !caminho.exists() {
            return Ok(Estado::Inexistente);
        }
        let b = std::fs::read(caminho)?;
        if b.len() < 6 || &b[..4] != MAGIA {
            return Err(Erro::Cofre("o arquivo não é um cofre do EditBD".into()));
        }
        match b[5] {
            1 => Ok(Estado::Dpapi),
            2 => Ok(Estado::Senha),
            m => Err(Erro::Cofre(format!("modo de proteção {m} desconhecido"))),
        }
    }

    /// Cria um cofre novo protegido pelo DPAPI e grava em disco.
    pub fn criar_dpapi(caminho: &Path) -> Resultado<Cofre> {
        let chave: [u8; 32] = aleatorio();
        let cabecalho = cabecalho_dpapi(&chave)?;
        let c = Cofre {
            caminho: caminho.to_path_buf(),
            modo: Modo::Dpapi,
            cabecalho,
            chave_dados: Zeroizing::new(chave),
            kek: None,
            conexoes: Vec::new(),
        };
        c.salvar()?;
        Ok(c)
    }

    /// Cria um cofre novo protegido por senha-mestra e grava em disco.
    pub fn criar_com_senha(caminho: &Path, senha: &str, p: ParamsArgon) -> Resultado<Cofre> {
        if senha.is_empty() {
            return Err(Erro::Invalido("a senha-mestra não pode ser vazia".into()));
        }
        let chave: [u8; 32] = aleatorio();
        let (cabecalho, kek) = cabecalho_senha(&chave, senha, p)?;
        let c = Cofre {
            caminho: caminho.to_path_buf(),
            modo: Modo::Senha,
            cabecalho,
            chave_dados: Zeroizing::new(chave),
            kek: Some(kek),
            conexoes: Vec::new(),
        };
        c.salvar()?;
        Ok(c)
    }

    /// Abre o cofre. `senha` só é usada no modo senha-mestra.
    pub fn abrir(caminho: &Path, senha: Option<&str>) -> Resultado<Cofre> {
        let bytes = std::fs::read(caminho)?;
        let l = ler_cabecalho(&bytes, senha)?;
        let conexoes = extrair_conexoes(&bytes, &l)?;
        Ok(Cofre {
            caminho: caminho.to_path_buf(),
            modo: l.modo,
            cabecalho: l.cabecalho,
            chave_dados: l.chave_dados,
            kek: l.kek,
            conexoes,
        })
    }

    pub fn modo(&self) -> Modo {
        self.modo
    }

    pub fn caminho(&self) -> &Path {
        &self.caminho
    }

    /// Grava o cofre (atômico, com `.bak` da versão anterior).
    pub fn salvar(&self) -> Resultado<()> {
        let f = montar_arquivo(&self.cabecalho, &self.chave_dados, &self.conexoes)?;
        gravar_atomico(&self.caminho, &f, true)?;
        Ok(())
    }

    /// Passa a exigir senha-mestra (ou troca a atual). Gira a chave de dados.
    pub fn definir_senha_mestra(&mut self, senha: &str, p: ParamsArgon) -> Resultado<()> {
        if senha.is_empty() {
            return Err(Erro::Invalido("a senha-mestra não pode ser vazia".into()));
        }
        let chave: [u8; 32] = aleatorio();
        let (cab, kek) = cabecalho_senha(&chave, senha, p)?;
        self.chave_dados = Zeroizing::new(chave);
        self.cabecalho = cab;
        self.kek = Some(kek);
        self.modo = Modo::Senha;
        self.salvar()
    }

    /// Volta para a proteção só por DPAPI (sem senha). Gira a chave de dados.
    pub fn remover_senha_mestra(&mut self) -> Resultado<()> {
        let chave: [u8; 32] = aleatorio();
        let cab = cabecalho_dpapi(&chave)?;
        self.chave_dados = Zeroizing::new(chave);
        self.cabecalho = cab;
        self.kek = None;
        self.modo = Modo::Dpapi;
        self.salvar()
    }

    /// Exporta as conexões (com as senhas guardadas) para um arquivo cifrado
    /// por uma senha de exportação. Serve para levar a outro PC.
    pub fn exportar(&self, destino: &Path, senha: &str, p: ParamsArgon) -> Resultado<()> {
        if senha.is_empty() {
            return Err(Erro::Invalido(
                "a senha de exportação não pode ser vazia".into(),
            ));
        }
        let chave: [u8; 32] = aleatorio();
        let (cab, _kek) = cabecalho_senha(&chave, senha, p)?;
        let f = montar_arquivo(&cab, &chave, &self.conexoes)?;
        gravar_atomico(destino, &f, false)?;
        Ok(())
    }

    /// Lê um arquivo de exportação e devolve as conexões (a mescla é com o chamador).
    pub fn importar(origem: &Path, senha: &str) -> Resultado<Vec<Conexao>> {
        let bytes = std::fs::read(origem)?;
        if bytes.len() > 5 && bytes[5] != 2 {
            return Err(Erro::Cofre(
                "este arquivo não é uma exportação com senha (é o cofre local?)".into(),
            ));
        }
        let l = ler_cabecalho(&bytes, Some(senha))?;
        extrair_conexoes(&bytes, &l)
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::config::Segredo;
    use crate::dialeto::Dialeto;
    use crate::util_teste::pasta_temp;

    const LEVE: ParamsArgon = ParamsArgon {
        m_kib: 256,
        t: 1,
        p: 1,
    };

    fn conexao(nome: &str, senha: &str) -> Conexao {
        let mut c = Conexao::nova(Dialeto::Postgres);
        c.nome = nome.to_string();
        c.usuario = "ricardo".into();
        c.senha = Some(Segredo::new(senha));
        c
    }

    fn contem(h: &[u8], agulha: &[u8]) -> bool {
        h.windows(agulha.len()).any(|w| w == agulha)
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_ida_e_volta_e_sem_texto_aberto() {
        let d = pasta_temp("cofre-dpapi");
        let f = d.join("c.cofre");
        let mut c = Cofre::criar_dpapi(&f).unwrap();
        c.conexoes.push(conexao("producao", "S3nh@-Muito-Secreta"));
        c.salvar().unwrap();

        let bytes = std::fs::read(&f).unwrap();
        assert!(!contem(&bytes, b"S3nh@-Muito-Secreta"));
        assert!(!contem(&bytes, b"producao"));
        assert!(!contem(&bytes, b"ricardo"));

        assert_eq!(Cofre::estado(&f).unwrap(), Estado::Dpapi);
        let a = Cofre::abrir(&f, None).unwrap();
        assert_eq!(a.conexoes.len(), 1);
        assert_eq!(a.conexoes[0].nome, "producao");
        assert_eq!(
            a.conexoes[0].senha.as_ref().unwrap().expor(),
            "S3nh@-Muito-Secreta"
        );
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn senha_mestra_ida_e_volta() {
        let d = pasta_temp("cofre-senha");
        let f = d.join("c.cofre");
        let mut c = Cofre::criar_com_senha(&f, "mestra-123", LEVE).unwrap();
        c.conexoes.push(conexao("a", "pw-da-conexao"));
        c.salvar().unwrap();
        let bytes = std::fs::read(&f).unwrap();
        assert!(!contem(&bytes, b"pw-da-conexao"));
        assert_eq!(Cofre::estado(&f).unwrap(), Estado::Senha);

        let a = Cofre::abrir(&f, Some("mestra-123")).unwrap();
        assert_eq!(
            a.conexoes[0].senha.as_ref().unwrap().expor(),
            "pw-da-conexao"
        );
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn senha_errada_e_sem_senha() {
        let d = pasta_temp("cofre-errada");
        let f = d.join("c.cofre");
        Cofre::criar_com_senha(&f, "certa", LEVE).unwrap();
        assert!(matches!(
            Cofre::abrir(&f, Some("errada")),
            Err(Erro::SenhaIncorreta)
        ));
        assert!(matches!(Cofre::abrir(&f, None), Err(Erro::PrecisaSenha)));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn byte_adulterado_e_detectado_em_qualquer_posicao() {
        let d = pasta_temp("cofre-adulterado");
        let f = d.join("c.cofre");
        let mut c = Cofre::criar_com_senha(&f, "k", LEVE).unwrap();
        c.conexoes.push(conexao("x", "y"));
        c.salvar().unwrap();
        let original = std::fs::read(&f).unwrap();
        // Cabeçalho (exceto bytes que mudam só o erro de formato), nonce e dados.
        for i in (0..original.len()).step_by(7) {
            let mut b = original.clone();
            b[i] ^= 0x01;
            std::fs::write(&f, &b).unwrap();
            assert!(
                Cofre::abrir(&f, Some("k")).is_err(),
                "adulterar o byte {i} deveria falhar"
            );
        }
        std::fs::write(&f, &original).unwrap();
        assert!(Cofre::abrir(&f, Some("k")).is_ok());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn arquivo_truncado_e_lixo() {
        let d = pasta_temp("cofre-trunc");
        let f = d.join("c.cofre");
        Cofre::criar_com_senha(&f, "k", LEVE).unwrap();
        let b = std::fs::read(&f).unwrap();
        for n in [0, 3, 6, 20, 60, b.len() - 1] {
            std::fs::write(&f, &b[..n]).unwrap();
            assert!(Cofre::abrir(&f, Some("k")).is_err(), "truncado em {n}");
        }
        std::fs::write(&f, b"isto nao e um cofre").unwrap();
        assert!(Cofre::abrir(&f, Some("k")).is_err());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn trocar_e_remover_senha_mestra() {
        let d = pasta_temp("cofre-trocar");
        let f = d.join("c.cofre");
        let mut c = Cofre::criar_com_senha(&f, "velha", LEVE).unwrap();
        c.conexoes.push(conexao("a", "p"));
        c.definir_senha_mestra("nova", LEVE).unwrap();
        assert!(Cofre::abrir(&f, Some("velha")).is_err());
        let a = Cofre::abrir(&f, Some("nova")).unwrap();
        assert_eq!(a.conexoes.len(), 1);
        #[cfg(windows)]
        {
            let mut a = a;
            a.remover_senha_mestra().unwrap();
            assert_eq!(Cofre::estado(&f).unwrap(), Estado::Dpapi);
            assert_eq!(Cofre::abrir(&f, None).unwrap().conexoes.len(), 1);
        }
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn salvar_senha_desmarcado_nao_grava() {
        let d = pasta_temp("cofre-semsenha");
        let f = d.join("c.cofre");
        let mut c = Cofre::criar_com_senha(&f, "k", LEVE).unwrap();
        let mut x = conexao("a", "nao-guardar");
        x.salvar_senha = false;
        c.conexoes.push(x);
        c.salvar().unwrap();
        let a = Cofre::abrir(&f, Some("k")).unwrap();
        assert!(a.conexoes[0].senha.is_none());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn exportar_e_importar() {
        let d = pasta_temp("cofre-export");
        let f = d.join("c.cofre");
        let e = d.join("saida.edbx");
        let mut c = Cofre::criar_com_senha(&f, "k", LEVE).unwrap();
        c.conexoes.push(conexao("a", "pw-exportada"));
        c.exportar(&e, "senha-de-viagem", LEVE).unwrap();
        let b = std::fs::read(&e).unwrap();
        assert!(!contem(&b, b"pw-exportada"));
        let v = Cofre::importar(&e, "senha-de-viagem").unwrap();
        assert_eq!(v[0].senha.as_ref().unwrap().expor(), "pw-exportada");
        assert!(Cofre::importar(&e, "outra").is_err());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn bak_da_versao_anterior() {
        let d = pasta_temp("cofre-bak");
        let f = d.join("c.cofre");
        let mut c = Cofre::criar_com_senha(&f, "k", LEVE).unwrap();
        c.conexoes.push(conexao("a", "p"));
        c.salvar().unwrap();
        assert!(d.join("c.cofre.bak").exists());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn cabecalho_com_custo_absurdo_e_recusado() {
        let d = pasta_temp("cofre-custo");
        let f = d.join("c.cofre");
        Cofre::criar_com_senha(&f, "k", LEVE).unwrap();
        let mut b = std::fs::read(&f).unwrap();
        b[22..26].copy_from_slice(&u32::MAX.to_be_bytes());
        std::fs::write(&f, &b).unwrap();
        assert!(matches!(Cofre::abrir(&f, Some("k")), Err(Erro::Cofre(_))));
        let _ = std::fs::remove_dir_all(d);
    }
}
