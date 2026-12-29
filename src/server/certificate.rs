//! Which certificate is the server's: the one whose SHA-256 the link gave, which the container has made itself, or else one that the
//! system trusts, as a reverse proxy's.

use std::sync::Arc;

use rustls_platform_verifier::Verifier;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use tokio_rustls::rustls::crypto::{CryptoProvider, ring, verify_tls12_signature, verify_tls13_signature};
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use tokio_rustls::rustls::{CertificateError, ClientConfig, DigitallySignedStruct, Error, SignatureScheme};

use crate::secret;

#[derive(Debug)]
struct Known {
    certificate: Option<String>,
    crypto: Arc<CryptoProvider>,
}

// shortcut: without what holds against a quantum computer, take the one with aws-lc once Lootnap has that library anyway. Its updates on
// Linux use this one too.
#[expect(deprecated)]
pub fn crypto() -> CryptoProvider {
    ring::default_provider()
}

pub fn connector(certificate: Option<String>) -> TlsConnector {
    let crypto = Arc::new(crypto());
    let config = ClientConfig::builder_with_provider(crypto.clone()).with_safe_default_protocol_versions().expect("ring has them");
    let verifier = Arc::new(Known { certificate, crypto });
    Arc::new(config.dangerous().with_custom_certificate_verifier(verifier).with_no_client_auth()).into()
}

impl ServerCertVerifier for Known {
    fn verify_server_cert(
        &self,
        certificate: &CertificateDer<'_>,
        chain: &[CertificateDer<'_>],
        host: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        if self.certificate.as_ref().is_some_and(|known| *known == secret::hash(certificate)) {
            return Ok(ServerCertVerified::assertion());
        }
        let is_trusted = Verifier::new(self.crypto.clone()).and_then(|system| system.verify_server_cert(certificate, chain, host, ocsp, now));
        // One kind of error, by which src/server/client.rs knows it.
        is_trusted.map_err(|_| Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure))
    }

    // These two show that the server also has the certificate's key.

    fn verify_tls12_signature(&self, message: &[u8], certificate: &CertificateDer<'_>, signed: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        verify_tls12_signature(message, certificate, signed, &self.crypto.signature_verification_algorithms)
    }

    fn verify_tls13_signature(&self, message: &[u8], certificate: &CertificateDer<'_>, signed: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(message, certificate, signed, &self.crypto.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.crypto.signature_verification_algorithms.supported_schemes()
    }
}
