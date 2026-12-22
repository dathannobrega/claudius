use crate::trust::{provider, spki_sha256, TLS_VERSIONS};
use crate::{secret_file, TransportError};
use rcgen::{CertificateParams, DistinguishedName, DnType, KeyPair};
use ring::hmac;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

const KEY_FILE: &str = "server-key.pem";
/// After a crash every player needs one, and all at the same time.
const MIN_RESET_INTERVAL: Duration = Duration::from_millis(1);

/// The key of the server, and a certificate signed with it. Players recognize the server by [`Self::spki_sha256`], so the
/// file `server-key.pem` must be kept for as long as the empire lives.
pub struct ServerIdentity {
    certificate: CertificateDer<'static>,
    key: PrivatePkcs8KeyDer<'static>,
    spki_sha256: [u8; 32],
}

impl ServerIdentity {
    /// The key is created on the first use. A damaged file is an error: replacing it would lock out every player.
    pub fn load_or_create(dir: &Path) -> Result<Self, TransportError> {
        let path = dir.join(KEY_FILE);
        let error = |reason: &dyn std::fmt::Display| TransportError::Identity {
            path: path.display().to_string(),
            reason: reason.to_string(),
        };
        let pem = secret_file::load_or_create(&path, || {
            KeyPair::generate().map(|key| key.serialize_pem().into_bytes()).map_err(io::Error::other)
        })
        .map_err(|e| error(&e))?;
        let pem = std::str::from_utf8(&pem).map_err(|e| error(&e))?;
        let key = KeyPair::from_pem(pem).map_err(|e| error(&e))?;

        let mut params = CertificateParams::default();
        params.distinguished_name = DistinguishedName::new();
        params.distinguished_name.push(DnType::CommonName, "Claudius Online");
        let certificate = params.self_signed(&key).map_err(|e| error(&e))?.der().clone();
        let spki_sha256 = spki_sha256(&certificate).map_err(|e| error(&e))?;
        Ok(ServerIdentity { certificate, key: PrivatePkcs8KeyDer::from(key.serialize_der()), spki_sha256 })
    }

    pub fn spki_sha256(&self) -> [u8; 32] {
        self.spki_sha256
    }

    /// The QUIC endpoint after a crash speaks for the one before: it tells the players at once that their connections are
    /// gone, instead of leaving them to wait for the idle timeout. Whoever knows these keys can end connections, so they
    /// come from the private key.
    pub(crate) fn endpoint_config(&self) -> quinn::EndpointConfig {
        let root = hmac::Key::new(hmac::HMAC_SHA256, self.key.secret_pkcs8_der());
        let reset_key = hmac::sign(&root, b"claudius quic stateless reset");
        let cid_key = hmac::sign(&root, b"claudius quic connection id");
        let cid_key = u64::from_le_bytes(cid_key.as_ref()[..8].try_into().expect("8 bytes"));
        let mut config = quinn::EndpointConfig::new(Arc::new(hmac::Key::new(hmac::HMAC_SHA256, reset_key.as_ref())));
        config
            .cid_generator(move || Box::new(quinn_proto::HashedConnectionIdGenerator::from_key(cid_key)))
            .min_reset_interval(MIN_RESET_INTERVAL);
        config
    }

    pub(crate) fn server_config(&self) -> Result<rustls::ServerConfig, rustls::Error> {
        let mut config = rustls::ServerConfig::builder_with_provider(provider())
            .with_protocol_versions(TLS_VERSIONS)?
            .with_no_client_auth()
            .with_single_cert(vec![self.certificate.clone()], PrivateKeyDer::Pkcs8(self.key.clone_key()))?;
        config.alpn_protocols = vec![claudius_protocol::ALPN.to_vec()];
        config.session_storage = std::sync::Arc::new(rustls::server::NoServerSessionStorage {});
        config.send_tls13_tickets = 0;
        Ok(config)
    }
}
