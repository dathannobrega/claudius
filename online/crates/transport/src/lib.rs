//! Connections between clients and the world server, the same over QUIC (UDP) and TLS (TCP).
//!
//! A [`Connection`] carries two kinds of payload: ordered control messages, and bulk transfers (snapshots) that must not
//! delay the control messages. This crate moves bytes; what they mean is up to `claudius-protocol`.
//!
//! The server has a self-signed certificate. Its identity is the SHA-256 of its public key (SPKI): names, issuers and
//! dates mean nothing here.

mod connect;
mod connection;
#[cfg(feature = "server")]
mod identity;
#[cfg(feature = "server")]
mod listener;
mod quic;
pub mod secret_file;
mod tls;
mod trust;

pub use connect::{connect, connect_with, ConnectOptions, Connected};
pub use connection::{memory_pair, Connection, Incoming, Kind, Receiver, SendError, Sender};
#[cfg(feature = "server")]
pub use identity::ServerIdentity;
#[cfg(feature = "server")]
pub use listener::{Limits, Listener};
pub use trust::{fingerprint, Trust};

use std::io;
use std::time::Duration;

/// How long a connection that is being closed may take to deliver what was queued.
const FLUSH_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, thiserror::Error)]
pub enum TransportError {
    #[error("cannot find {host}: {source}")]
    Resolve { host: String, source: io::Error },
    #[error("the server does not answer: {0}")]
    Unreachable(String),
    /// Somebody answered with another key: the server was changed, or this is not the server.
    #[error("the server has another key")]
    WrongKey { found: [u8; 32] },
    #[error("server identity in {path}: {reason}")]
    Identity { path: String, reason: String },
    #[error("cannot listen on {addr}: {source}")]
    Bind { addr: std::net::SocketAddr, source: io::Error },
}
