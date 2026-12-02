//! Configuração de TLS (rustls) compartilhada pelos drivers que a usam.

use crate::config::{Conexao, Tls};
use crate::erro::{Erro, Resultado};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms, ring};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use std::sync::Arc;

/// Aceita qualquer certificado: criptografa o tráfego, mas não prova quem
/// está do outro lado. É o que os modos "Preferir" e "Exigir" prometem.
#[derive(Debug)]
struct SemConferencia(WebPkiSupportedAlgorithms);

impl ServerCertVerifier for SemConferencia {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.0)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.0)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.supported_schemes()
    }
}

fn provedor() -> Arc<CryptoProvider> {
    Arc::new(ring::default_provider())
}

/// Define o provedor de criptografia do processo. Necessário porque o grafo
/// de dependências traz o `ring` e o `aws-lc-rs`, e o rustls se recusa a
/// escolher sozinho quando há dois.
pub fn iniciar_cripto() {
    static UMA_VEZ: std::sync::Once = std::sync::Once::new();
    UMA_VEZ.call_once(|| {
        let _ = ring::default_provider().install_default();
    });
}

/// Lê as autoridades certificadoras: loja do Windows + arquivo `.pem` opcional.
fn raizes(ca_arquivo: &str) -> Resultado<RootCertStore> {
    let mut loja = RootCertStore::empty();
    let nativos = rustls_native_certs::load_native_certs();
    loja.add_parsable_certificates(nativos.certs);
    let ca = ca_arquivo.trim();
    if !ca.is_empty() {
        let mut achou = false;
        let it = CertificateDer::pem_file_iter(ca)
            .map_err(|e| Erro::Invalido(format!("não consegui ler o arquivo de CA '{ca}': {e}")))?;
        for c in it {
            let c = c.map_err(|e| Erro::Invalido(format!("CA inválida em '{ca}': {e}")))?;
            loja.add(c)
                .map_err(|e| Erro::Invalido(format!("CA inválida em '{ca}': {e}")))?;
            achou = true;
        }
        if !achou {
            return Err(Erro::Invalido(format!(
                "nenhum certificado encontrado em '{ca}'"
            )));
        }
    }
    Ok(loja)
}

/// Monta o `ClientConfig` do modo de TLS escolhido na conexão.
pub fn config_cliente(cfg: &Conexao) -> Resultado<Arc<ClientConfig>> {
    let prov = provedor();
    let builder = ClientConfig::builder_with_provider(prov.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| Erro::Indisponivel(format!("TLS indisponível: {e}")))?;
    let c = match cfg.tls {
        Tls::Verificar => builder
            .with_root_certificates(raizes(&cfg.ca_arquivo)?)
            .with_no_client_auth(),
        _ => builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(SemConferencia(
                prov.signature_verification_algorithms,
            )))
            .with_no_client_auth(),
    };
    Ok(Arc::new(c))
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::dialeto::Dialeto;

    #[test]
    fn monta_config_em_todos_os_modos() {
        for t in Tls::TODOS {
            let mut c = Conexao::nova(Dialeto::Postgres);
            c.tls = t;
            assert!(config_cliente(&c).is_ok(), "{t:?}");
        }
    }

    #[test]
    fn ca_inexistente_da_erro_claro() {
        let mut c = Conexao::nova(Dialeto::Postgres);
        c.tls = Tls::Verificar;
        c.ca_arquivo = "C:\\nao\\existe\\ca.pem".into();
        let e = config_cliente(&c).unwrap_err().to_string();
        assert!(e.contains("CA"), "{e}");
    }
}
