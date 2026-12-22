//! The network, seen from the server. The only file that knows `claudius_transport::Listener`.

use anyhow::{Context, Result};
use claudius_transport::{Connection, Limits, ServerIdentity};
use claudius_world::config::Config;
use std::net::SocketAddr;
use std::time::Duration;

/// Connections beyond the limit of the server that still get an answer saying that it is full.
const MARGIN: usize = 64;

pub struct Listener {
    inner: claudius_transport::Listener,
    identity: [u8; 32],
}

impl Listener {
    pub async fn bind(config: &Config) -> Result<Listener> {
        let directory = &config.server.data_dir;
        std::fs::create_dir_all(directory).with_context(|| format!("creating {}", directory.display()))?;
        let identity = ServerIdentity::load_or_create(directory)?;
        let limits = Limits {
            max_connections: config.limits.max_connections + MARGIN,
            max_connections_per_ip: config.limits.max_connections_per_address,
            handshake_timeout: config.limits.handshake_timeout,
            idle_timeout: config.limits.idle_timeout,
            ..Limits::default()
        };
        let inner = claudius_transport::Listener::bind(config.server.listen, &identity, limits).await?;
        tracing::info!(key = claudius_transport::fingerprint(&identity.spki_sha256()), "identity of the server");
        Ok(Listener { inner, identity: identity.spki_sha256() })
    }

    pub fn identity(&self) -> [u8; 32] {
        self.identity
    }

    pub fn address(&self) -> SocketAddr {
        self.inner.local_addr()
    }

    pub async fn accept(&self) -> Option<Connection> {
        self.inner.accept().await
    }

    /// Lets the last words arrive.
    pub async fn close(&self) {
        self.inner.close();
        let _ = tokio::time::timeout(Duration::from_secs(3), self.inner.drain()).await;
    }
}
