//! The client's side: finds the way to the server that works first.

use crate::connection::{connection, Connection, Kind};
use crate::quic::{self, Role};
use crate::trust::{spki_sha256, KeyVerifier, Trust};
use crate::{tls, TransportError};
use claudius_protocol::MAX_BULK_FRAME;
use quinn::crypto::rustls::QuicClientConfig;
use rustls::pki_types::{CertificateDer, ServerName};
use std::collections::VecDeque;
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::task::JoinSet;
use tokio::time::{sleep_until, timeout, Instant};
use tokio_rustls::TlsConnector;

/// Not verified nor sent, but both libraries want one.
const SERVER_NAME: &str = "claudius";
/// Head start of an address over the next one.
const STAGGER: Duration = Duration::from_millis(250);
const MAX_ADDRESSES: usize = 8;

pub struct Connected {
    pub connection: Connection,
    /// SHA-256 of the public key of the server, which proved to own it.
    pub server_spki_sha256: [u8; 32],
}

#[derive(Clone, Debug)]
pub struct ConnectOptions {
    /// Use only this transport, without falling back to the other.
    pub only: Option<Kind>,
    /// Head start of QUIC over TLS on TCP.
    pub tcp_after: Duration,
    /// How long to wait for the server.
    pub timeout: Duration,
    /// Once connected, a server that is silent for this long is lost.
    pub idle_timeout: Duration,
}

impl Default for ConnectOptions {
    fn default() -> Self {
        ConnectOptions {
            only: None,
            tcp_after: Duration::from_millis(1500),
            timeout: Duration::from_secs(10),
            idle_timeout: Duration::from_secs(15),
        }
    }
}

enum Failure {
    WrongKey([u8; 32]),
    Other(String),
}

impl<E: std::error::Error> From<E> for Failure {
    fn from(error: E) -> Self {
        Failure::Other(error.to_string())
    }
}

/// Connects by QUIC, or by TLS on TCP if there is no answer soon.
pub async fn connect(host: &str, port: u16, trust: Trust) -> Result<Connected, TransportError> {
    connect_with(host, port, trust, ConnectOptions::default()).await
}

pub async fn connect_with(
    host: &str,
    port: u16,
    trust: Trust,
    options: ConnectOptions,
) -> Result<Connected, TransportError> {
    let start = Instant::now();
    let end = start + options.timeout;
    let resolve_error = |source| TransportError::Resolve { host: host.to_owned(), source };
    let addresses = timeout(options.timeout, tokio::net::lookup_host((host, port)))
        .await
        .map_err(|_| resolve_error(io::ErrorKind::TimedOut.into()))?
        .map_err(resolve_error)?;
    let addresses = alternate_families(addresses.collect());
    if addresses.is_empty() {
        return Err(resolve_error(io::ErrorKind::NotFound.into()));
    }

    let mut plan: VecDeque<(Instant, Kind, SocketAddr)> = VecDeque::new();
    let mut started = Instant::now();
    let kinds = [Kind::Quic, Kind::Tls].into_iter().filter(|&kind| options.only.is_none_or(|only| only == kind));
    for kind in kinds {
        plan.extend(addresses.iter().zip(0..).map(|(&addr, i)| (started + STAGGER * i, kind, addr)));
        started += options.tcp_after;
    }
    // stable: with the same instant QUIC goes first
    plan.make_contiguous().sort_by_key(|&(at, ..)| at);

    let mut attempts = JoinSet::new();
    let mut tcp_left = addresses.len();
    let mut give_up = end;
    let mut wrong_key = None;
    let mut reason = String::from("no answer");
    loop {
        if attempts.is_empty() {
            // nothing to wait for
            if let Some(next) = plan.front_mut() {
                next.0 = Instant::now();
            } else {
                break;
            }
        }
        let next = plan.front().map_or(end, |&(at, ..)| at);
        tokio::select! {
            biased;
            Some(result) = attempts.join_next() => match result {
                Ok((_, Ok(connected))) => return Ok(connected),
                Ok((kind, Err(failure))) => {
                    match failure {
                        Failure::WrongKey(found) => wrong_key = Some(found),
                        Failure::Other(text) => reason = text,
                    }
                    if kind == Kind::Tls {
                        tcp_left -= 1;
                        if tcp_left == 0 {
                            // the server listens on both, so it is most likely down
                            give_up = end.min(Instant::now() + options.tcp_after);
                        }
                    }
                }
                Err(panic) => reason = panic.to_string(),
            },
            () = sleep_until(give_up) => break,
            () = sleep_until(next), if !plan.is_empty() => {
                if let Some((_, kind, addr)) = plan.pop_front() {
                    let idle_timeout = options.idle_timeout;
                    attempts.spawn(async move {
                        let result = match kind {
                            Kind::Tls => connect_tls(addr, trust, idle_timeout).await,
                            _ => connect_quic(addr, trust, idle_timeout).await,
                        };
                        (kind, result)
                    });
                }
            }
        }
    }
    Err(match wrong_key {
        Some(found) => TransportError::WrongKey { found },
        None => TransportError::Unreachable(reason),
    })
}

/// IPv6 and IPv4 in turns, starting with the family that the system prefers.
fn alternate_families(addresses: Vec<SocketAddr>) -> Vec<SocketAddr> {
    let mut unique: Vec<SocketAddr> = Vec::new();
    for addr in addresses {
        if !unique.contains(&addr) {
            unique.push(addr);
        }
    }
    let first_is_v6 = unique.first().is_some_and(SocketAddr::is_ipv6);
    let (mut first, mut second): (VecDeque<_>, VecDeque<_>) =
        unique.into_iter().partition(|addr| addr.is_ipv6() == first_is_v6);
    let mut result = Vec::new();
    while result.len() < MAX_ADDRESSES && !(first.is_empty() && second.is_empty()) {
        result.extend(first.pop_front());
        result.extend(second.pop_front());
    }
    result
}

async fn connect_quic(addr: SocketAddr, trust: Trust, idle_timeout: Duration) -> Result<Connected, Failure> {
    let verifier = KeyVerifier::new(trust);
    let mut config = quinn::ClientConfig::new(Arc::new(QuicClientConfig::try_from(verifier.client_config())?));
    config.transport_config(Arc::new(Role::Client.transport_config(idle_timeout)));
    let any: SocketAddr = match addr {
        SocketAddr::V4(_) => (Ipv4Addr::UNSPECIFIED, 0).into(),
        SocketAddr::V6(_) => (Ipv6Addr::UNSPECIFIED, 0).into(),
    };
    let endpoint = quinn::Endpoint::client(any)?;
    let quic = match endpoint.connect_with(config, addr, SERVER_NAME)?.await {
        Ok(quic) => quic,
        Err(error) => return Err(failure(&verifier, &error)),
    };
    let certificates = quic.peer_identity().and_then(|any| any.downcast::<Vec<CertificateDer<'static>>>().ok());
    let server_spki_sha256 = proven_key(certificates.as_deref().map(Vec::as_slice), trust)?;
    let (connection, pump) = connection(Kind::Quic, addr);
    tokio::spawn(async move {
        quic::run(quic, Role::Client, pump).await;
        // so that the server hears about the end
        let _ = timeout(Duration::from_secs(1), endpoint.wait_idle()).await;
    });
    Ok(Connected { connection, server_spki_sha256 })
}

async fn connect_tls(addr: SocketAddr, trust: Trust, idle_timeout: Duration) -> Result<Connected, Failure> {
    let verifier = KeyVerifier::new(trust);
    let stream = TcpStream::connect(addr).await?;
    tls::prepare(&stream);
    let connector = TlsConnector::from(Arc::new(verifier.client_config()));
    let stream = match connector.connect(ServerName::try_from(SERVER_NAME)?, stream).await {
        Ok(stream) => stream,
        Err(error) => return Err(failure(&verifier, &error)),
    };
    let session = stream.get_ref().1;
    if session.alpn_protocol() != Some(claudius_protocol::ALPN) {
        return Err(Failure::Other("this is not a server of Claudius Online".into()));
    }
    let server_spki_sha256 = proven_key(session.peer_certificates(), trust)?;
    let (connection, pump) = connection(Kind::Tls, addr);
    tokio::spawn(tls::run(stream, MAX_BULK_FRAME, idle_timeout, pump));
    Ok(Connected { connection, server_spki_sha256 })
}

fn failure(verifier: &KeyVerifier, error: &dyn std::error::Error) -> Failure {
    match verifier.refused() {
        Some(found) => Failure::WrongKey(found),
        None => Failure::Other(error.to_string()),
    }
}

/// The key of the certificate used in the handshake. The verifier already checked it, but this is what everything depends on.
fn proven_key(certificates: Option<&[CertificateDer<'_>]>, trust: Trust) -> Result<[u8; 32], Failure> {
    let certificate = certificates.and_then(<[_]>::first).ok_or(Failure::Other("no certificate".into()))?;
    let found = spki_sha256(certificate)?;
    match trust {
        Trust::Pinned(expected) if expected != found => Err(Failure::WrongKey(found)),
        _ => Ok(found),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn families_take_turns() {
        let addr = |text: &str| text.parse::<SocketAddr>().unwrap();
        let sorted = alternate_families(vec![
            addr("[::1]:1"),
            addr("[::2]:1"),
            addr("[::1]:1"),
            addr("1.1.1.1:1"),
            addr("2.2.2.2:1"),
            addr("3.3.3.3:1"),
        ]);
        let expected = ["[::1]:1", "1.1.1.1:1", "[::2]:1", "2.2.2.2:1", "3.3.3.3:1"].map(addr);
        assert_eq!(sorted, expected);
    }
}
