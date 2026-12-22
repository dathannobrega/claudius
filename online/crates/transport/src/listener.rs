//! The server's side: accepts connections from both transports and keeps hostile ones from exhausting it.

use crate::connection::{connection, Connection, Kind};
use crate::quic::{self, Role};
use crate::{tls, ServerIdentity, TransportError};
use claudius_protocol::ALPN;
use quinn::crypto::rustls::{HandshakeData, QuicServerConfig};
use socket2::{Domain, Protocol, Socket, Type};
use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch, OwnedSemaphorePermit, Semaphore};
use tokio::time::{sleep, timeout};
use tokio_rustls::TlsAcceptor;

#[derive(Clone, Debug)]
pub struct Limits {
    /// Beyond this, new connections are dropped without a word. Tell players that the server is full before getting here.
    pub max_connections: usize,
    /// For IPv6, per /64 network.
    pub max_connections_per_ip: usize,
    /// For each of the two transports.
    pub max_handshakes_in_progress: usize,
    pub handshake_timeout: Duration,
    /// A connection that is silent for this long is lost. Both sides send keep-alives.
    pub idle_timeout: Duration,
    /// Largest bulk transfer accepted from a client. 0 by default, clients have no reason to send any.
    pub max_incoming_bulk: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_connections: 4096,
            max_connections_per_ip: 32,
            max_handshakes_in_progress: 256,
            handshake_timeout: Duration::from_secs(10),
            idle_timeout: Duration::from_secs(30),
            max_incoming_bulk: 0,
        }
    }
}

/// Accepts QUIC on UDP and TLS on TCP, on the same port number.
pub struct Listener {
    shared: Arc<Shared>,
    ready: tokio::sync::Mutex<mpsc::Receiver<Connection>>,
    local_addr: SocketAddr,
}

struct Shared {
    limits: Limits,
    stopped: watch::Sender<bool>,
    slots: Arc<Semaphore>,
    per_ip: Mutex<HashMap<IpAddr, usize>>,
    ready: mpsc::Sender<Connection>,
}

/// The place that a connection takes, from the first packet of its handshake until its last byte.
struct Admission {
    shared: Arc<Shared>,
    ip: IpAddr,
    _slot: OwnedSemaphorePermit,
}

impl Listener {
    /// With port 0 the system chooses one that is free for both. `[::]` also accepts IPv4.
    pub async fn bind(addr: SocketAddr, identity: &ServerIdentity, limits: Limits) -> Result<Self, TransportError> {
        let failed = |source| TransportError::Bind { addr, source };
        let invalid = |e: &dyn std::fmt::Display| failed(io::Error::other(e.to_string()));
        let tls_config = Arc::new(identity.server_config().map_err(|e| invalid(&e))?);
        let crypto = QuicServerConfig::try_from(tls_config.clone()).map_err(|e| invalid(&e))?;
        let mut quic_config = quinn::ServerConfig::with_crypto(Arc::new(crypto));
        quic_config
            .transport_config(Arc::new(
                Role::Server { max_bulk: limits.max_incoming_bulk }.transport_config(limits.idle_timeout),
            ))
            .max_incoming(limits.max_handshakes_in_progress)
            .incoming_buffer_size(64 * 1024)
            .incoming_buffer_size_total(16 * 1024 * 1024);

        let (tcp, udp) = bind_both(addr).map_err(failed)?;
        let tcp = TcpListener::from_std(tcp.into()).map_err(failed)?;
        let local_addr = tcp.local_addr().map_err(failed)?;
        let runtime = quinn::default_runtime().ok_or_else(|| failed(io::Error::other("no async runtime")))?;
        let endpoint = quinn::Endpoint::new(quinn::EndpointConfig::default(), Some(quic_config), udp.into(), runtime)
            .map_err(failed)?;

        let (ready_tx, ready_rx) = mpsc::channel(64);
        let shared = Arc::new(Shared {
            stopped: watch::Sender::new(false),
            slots: Arc::new(Semaphore::new(limits.max_connections)),
            per_ip: Mutex::default(),
            ready: ready_tx,
            limits,
        });
        tokio::spawn(accept_quic(shared.clone(), endpoint));
        tokio::spawn(accept_tcp(shared.clone(), tcp, TlsAcceptor::from(tls_config)));
        Ok(Listener { shared, ready: tokio::sync::Mutex::new(ready_rx), local_addr })
    }

    /// Next connection whose handshake is complete. `None` after [`Self::close`].
    ///
    /// A client that waits for its user's opinion on the server's key says nothing: limit the time until the first message.
    pub async fn accept(&self) -> Option<Connection> {
        let mut stopped = self.shared.stopped.subscribe();
        let mut ready = self.ready.lock().await;
        tokio::select! {
            biased;
            _ = stopped.wait_for(|stopped| *stopped) => None,
            connection = ready.recv() => connection,
        }
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Accepts nothing else. The connections that exist go on until they are closed.
    pub fn close(&self) {
        self.shared.stopped.send_replace(true);
    }

    /// Waits until every connection has ended, with what was queued in them delivered. Close them all first.
    pub async fn drain(&self) {
        let all = self.shared.limits.max_connections as u32;
        let _ = self.shared.slots.acquire_many(all).await;
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.close();
    }
}

impl Shared {
    fn admit(self: &Arc<Self>, ip: IpAddr) -> Option<Admission> {
        let slot = self.slots.clone().try_acquire_owned().ok()?;
        let ip = network(ip);
        let mut per_ip = self.per_ip.lock().unwrap();
        let count = per_ip.entry(ip).or_default();
        if *count >= self.limits.max_connections_per_ip {
            return None;
        }
        *count += 1;
        Some(Admission { shared: self.clone(), ip, _slot: slot })
    }

    fn connections_from(&self, ip: IpAddr) -> usize {
        self.per_ip.lock().unwrap().get(&network(ip)).copied().unwrap_or(0)
    }

    async fn deliver(&self, connection: Connection) -> bool {
        let mut stopped = self.stopped.subscribe();
        tokio::select! {
            result = self.ready.send(connection) => result.is_ok(),
            _ = stopped.wait_for(|stopped| *stopped) => false,
        }
    }
}

impl Drop for Admission {
    fn drop(&mut self) {
        let mut per_ip = self.shared.per_ip.lock().unwrap();
        if let Some(count) = per_ip.get_mut(&self.ip) {
            *count -= 1;
            if *count == 0 {
                per_ip.remove(&self.ip);
            }
        }
    }
}

/// Who is counted as one: an address, or a whole /64 in IPv6, which is what one customer gets.
fn network(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(ip) => IpAddr::V6(Ipv6Addr::from_bits(ip.to_bits() & !u128::from(u64::MAX))),
        ip => ip,
    }
}

fn canonical(addr: SocketAddr) -> SocketAddr {
    SocketAddr::new(addr.ip().to_canonical(), addr.port())
}

async fn accept_quic(shared: Arc<Shared>, endpoint: quinn::Endpoint) {
    let limits = &shared.limits;
    let handshakes = Arc::new(Semaphore::new(limits.max_handshakes_in_progress));
    let mut stopped = shared.stopped.subscribe();
    loop {
        let incoming = tokio::select! {
            _ = stopped.wait_for(|stopped| *stopped) => break,
            incoming = endpoint.accept() => incoming,
        };
        let Some(incoming) = incoming else { break };
        let ip = incoming.remote_address().ip();
        // The source of a UDP packet may be forged. When it matters, the peer must first prove that it receives there.
        let is_busy = handshakes.available_permits() <= limits.max_handshakes_in_progress / 2
            || shared.connections_from(ip) >= limits.max_connections_per_ip / 2;
        if is_busy && !incoming.remote_address_validated() {
            let _ = incoming.retry();
            continue;
        }
        let (Some(admission), Ok(handshake)) = (shared.admit(ip), handshakes.clone().try_acquire_owned()) else {
            incoming.refuse();
            continue;
        };
        let shared = shared.clone();
        tokio::spawn(async move {
            let Ok(connecting) = incoming.accept() else { return };
            let Ok(Ok(quic)) = timeout(shared.limits.handshake_timeout, connecting).await else { return };
            let data = quic.handshake_data().and_then(|data| data.downcast::<HandshakeData>().ok());
            if data.and_then(|data| data.protocol).as_deref() != Some(ALPN) {
                return;
            }
            let (connection, pump) = connection(Kind::Quic, canonical(quic.remote_address()));
            let role = Role::Server { max_bulk: shared.limits.max_incoming_bulk };
            let pumping = tokio::spawn(async move {
                let _admission = admission;
                quic::run(quic, role, pump).await;
            });
            if !shared.deliver(connection).await {
                pumping.abort();
            }
            drop(handshake);
        });
    }
    // connections in progress keep the socket open
    endpoint.set_server_config(None);
}

async fn accept_tcp(shared: Arc<Shared>, listener: TcpListener, acceptor: TlsAcceptor) {
    let handshakes = Arc::new(Semaphore::new(shared.limits.max_handshakes_in_progress));
    let mut stopped = shared.stopped.subscribe();
    loop {
        let accepted = tokio::select! {
            _ = stopped.wait_for(|stopped| *stopped) => break,
            accepted = listener.accept() => accepted,
        };
        let (stream, peer) = match accepted {
            Ok(accepted) => accepted,
            Err(error) => {
                tracing::warn!(%error, "cannot accept a TCP connection");
                sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let (Some(admission), Ok(handshake)) = (shared.admit(peer.ip()), handshakes.clone().try_acquire_owned()) else {
            continue;
        };
        let (shared, acceptor) = (shared.clone(), acceptor.clone());
        tokio::spawn(async move {
            let Some(stream) = tls_handshake(&acceptor, stream, shared.limits.handshake_timeout).await else { return };
            let (connection, pump) = connection(Kind::Tls, canonical(peer));
            let Limits { max_incoming_bulk, idle_timeout, .. } = shared.limits;
            let pumping = tokio::spawn(async move {
                let _admission = admission;
                tls::run(stream, max_incoming_bulk, idle_timeout, pump).await;
            });
            if !shared.deliver(connection).await {
                pumping.abort();
            }
            drop(handshake);
        });
    }
}

async fn tls_handshake(
    acceptor: &TlsAcceptor,
    stream: TcpStream,
    limit: Duration,
) -> Option<tokio_rustls::server::TlsStream<TcpStream>> {
    tls::prepare(&stream);
    let stream = timeout(limit, acceptor.accept(stream)).await.ok()?.ok()?;
    (stream.get_ref().1.alpn_protocol() == Some(ALPN)).then_some(stream)
}

/// The same port for both protocols. If the system chooses it for TCP, it may be taken for UDP: try another.
fn bind_both(addr: SocketAddr) -> io::Result<(Socket, Socket)> {
    let mut attempts = if addr.port() == 0 { 20 } else { 1 };
    loop {
        attempts -= 1;
        let tcp = bind_one(addr, Type::STREAM, Protocol::TCP)?;
        tcp.listen(1024)?;
        let port = tcp.local_addr()?.as_socket().expect("an IP socket").port();
        match bind_one(SocketAddr::new(addr.ip(), port), Type::DGRAM, Protocol::UDP) {
            Ok(udp) => {
                // the defaults are too small for many players, but the system may not allow more
                let _ = udp.set_recv_buffer_size(4 * 1024 * 1024);
                let _ = udp.set_send_buffer_size(4 * 1024 * 1024);
                return Ok((tcp, udp));
            }
            Err(error) if attempts == 0 => return Err(error),
            Err(_) => {}
        }
    }
}

fn bind_one(addr: SocketAddr, kind: Type, protocol: Protocol) -> io::Result<Socket> {
    let socket = Socket::new(Domain::for_address(addr), kind, Some(protocol))?;
    if addr.is_ipv6() {
        socket.set_only_v6(!addr.ip().is_unspecified())?;
    }
    #[cfg(unix)]
    if kind == Type::STREAM {
        socket.set_reuse_address(true)?;
    }
    socket.set_nonblocking(true)?;
    socket.bind(&addr.into())?;
    Ok(socket)
}
