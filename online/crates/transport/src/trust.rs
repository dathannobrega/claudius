//! Who is at the other end: only the key counts.

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{ring, verify_tls13_signature, CryptoProvider, WebPkiSupportedAlgorithms};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::server::ParsedCertificate;
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, Error, PeerIncompatible, SignatureScheme,
    SupportedProtocolVersion,
};
use std::sync::{Arc, OnceLock};

pub(crate) const TLS_VERSIONS: &[&SupportedProtocolVersion] = &[&rustls::version::TLS13];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trust {
    /// Accept only the server whose public key has this SHA-256.
    Pinned([u8; 32]),
    /// Accept any server and report its key. The caller must ask the user before sending anything.
    FirstUse,
}

/// Short form of a key for people to compare: the first half of its SHA-256.
pub fn fingerprint(spki_sha256: &[u8; 32]) -> String {
    let groups: Vec<String> = spki_sha256[..16].chunks(2).map(|two| format!("{:02x}{:02x}", two[0], two[1])).collect();
    groups.join(" ")
}

pub(crate) fn provider() -> Arc<CryptoProvider> {
    static PROVIDER: OnceLock<Arc<CryptoProvider>> = OnceLock::new();
    // Deprecated for its lack of post-quantum algorithms. The alternative, aws-lc, is hard to build for Windows with MinGW.
    #[allow(deprecated)]
    PROVIDER.get_or_init(|| Arc::new(ring::default_provider())).clone()
}

pub(crate) fn spki_sha256(certificate: &CertificateDer<'_>) -> Result<[u8; 32], Error> {
    let spki = ParsedCertificate::try_from(certificate)?.subject_public_key_info();
    let hash = ::ring::digest::digest(&::ring::digest::SHA256, &spki);
    Ok(hash.as_ref().try_into().expect("SHA-256 has 32 bytes"))
}

/// Accepts the certificate by its key. The handshake signature is always verified, so the peer owns that key.
#[derive(Debug)]
pub(crate) struct KeyVerifier {
    trust: Trust,
    algorithms: WebPkiSupportedAlgorithms,
    /// Key shown by the server, also when it was refused.
    seen: OnceLock<[u8; 32]>,
}

impl KeyVerifier {
    pub fn new(trust: Trust) -> Arc<Self> {
        let algorithms = provider().signature_verification_algorithms;
        Arc::new(KeyVerifier { trust, algorithms, seen: OnceLock::new() })
    }

    pub fn seen(&self) -> Option<[u8; 32]> {
        self.seen.get().copied()
    }

    /// The key that made the handshake fail.
    pub fn refused(&self) -> Option<[u8; 32]> {
        self.seen().filter(|&seen| matches!(self.trust, Trust::Pinned(expected) if expected != seen))
    }

    pub fn client_config(self: &Arc<Self>) -> ClientConfig {
        let mut config = ClientConfig::builder_with_provider(provider())
            .with_protocol_versions(TLS_VERSIONS)
            .expect("the provider supports TLS 1.3")
            .dangerous()
            .with_custom_certificate_verifier(self.clone())
            .with_no_client_auth();
        config.alpn_protocols = vec![claudius_protocol::ALPN.to_vec()];
        config.enable_sni = false;
        // every connection must show the certificate again
        config.resumption = rustls::client::Resumption::disabled();
        config
    }
}

impl ServerCertVerifier for KeyVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let found = spki_sha256(end_entity)?;
        if *self.seen.get_or_init(|| found) != found {
            return Err(CertificateError::ApplicationVerificationFailure.into());
        }
        match self.trust {
            Trust::Pinned(expected) if expected != found => {
                Err(CertificateError::ApplicationVerificationFailure.into())
            }
            _ => Ok(ServerCertVerified::assertion()),
        }
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(PeerIncompatible::Tls12NotOffered.into())
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_is_readable() {
        let key: [u8; 32] = std::array::from_fn(|i| i as u8 * 7);
        assert_eq!(fingerprint(&key), "0007 0e15 1c23 2a31 383f 464d 545b 6269");
    }
}
