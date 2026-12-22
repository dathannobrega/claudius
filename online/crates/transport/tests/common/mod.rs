#![allow(dead_code)]

use claudius_transport::{
    connect_with, ConnectOptions, Connected, Connection, Kind, Limits, Listener, ServerIdentity, Trust,
};
use std::collections::hash_map::{Entry, HashMap};
use std::future::Future;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tokio::time::{sleep_until, timeout, Instant};

/// A directory of its own for each caller, deleted at the end.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = format!("claudius-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path).unwrap();
        TempDir(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub struct Server {
    pub listener: Arc<Listener>,
    pub key: [u8; 32],
    _dir: TempDir,
}

impl Server {
    pub async fn start(limits: Limits) -> Self {
        let dir = TempDir::new();
        let identity = ServerIdentity::load_or_create(&dir.0).unwrap();
        let listener = Listener::bind("127.0.0.1:0".parse().unwrap(), &identity, limits).await.unwrap();
        Server { listener: Arc::new(listener), key: identity.spki_sha256(), _dir: dir }
    }

    pub fn addr(&self) -> SocketAddr {
        self.listener.local_addr()
    }

    pub async fn accept(&self) -> Connection {
        soon(self.listener.accept()).await.expect("the listener is open")
    }

    /// Both ends of a new connection.
    pub async fn pair(&self, kind: Kind) -> (Connection, Connection) {
        self.pair_through(kind, self.addr().port()).await
    }

    pub async fn pair_through(&self, kind: Kind, port: u16) -> (Connection, Connection) {
        let options = ConnectOptions { only: Some(kind), ..Default::default() };
        let (client, server) =
            tokio::join!(connect_with("127.0.0.1", port, Trust::Pinned(self.key), options), self.accept());
        let Connected { connection, server_spki_sha256 } = client.unwrap();
        assert_eq!(server_spki_sha256, self.key);
        assert_eq!((connection.kind, server.kind), (kind, kind));
        (connection, server)
    }
}

pub async fn soon<F: std::future::Future>(future: F) -> F::Output {
    timeout(Duration::from_secs(20), future).await.expect("took too long")
}

/// The network between a client and the server.
#[derive(Clone, Copy)]
pub struct NetworkPath {
    pub loss_percent: u64,
    pub one_way: Duration,
    /// 0 for no limit.
    pub bytes_per_second: u64,
    /// Packets that would wait longer than this for their turn are lost.
    pub max_queue: Duration,
}

impl Default for NetworkPath {
    fn default() -> Self {
        NetworkPath {
            loss_percent: 0,
            one_way: Duration::from_millis(20),
            bytes_per_second: 0,
            max_queue: Duration::from_millis(100),
        }
    }
}

/// Forwards UDP between clients and a server through a [`NetworkPath`].
pub struct LossyProxy {
    pub port: u16,
    pub lost: Arc<AtomicU64>,
}

impl LossyProxy {
    pub async fn start(server: SocketAddr, path: NetworkPath) -> Self {
        let front = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
        let port = front.local_addr().unwrap().port();
        let lost = Arc::new(AtomicU64::new(0));
        let dropped = lost.clone();
        tokio::spawn(async move {
            let mut routes: HashMap<SocketAddr, mpsc::UnboundedSender<Vec<u8>>> = HashMap::new();
            let mut buffer = vec![0; 65536];
            loop {
                let Ok((size, client)) = front.recv_from(&mut buffer).await else { continue };
                if let Entry::Vacant(route) = routes.entry(client) {
                    let back = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
                    back.connect(server).await.unwrap();
                    let seed = u64::from(client.port());
                    let (to, source) = (back.clone(), back);
                    let forward = move |packet: Vec<u8>| {
                        let to = to.clone();
                        async move { drop(to.send(&packet).await) }
                    };
                    route.insert(wire(Dice::new(seed), path, dropped.clone(), forward));
                    let to = front.clone();
                    let backward = move |packet: Vec<u8>| {
                        let to = to.clone();
                        async move { drop(to.send_to(&packet, client).await) }
                    };
                    let answers = wire(Dice::new(seed + 1), path, dropped.clone(), backward);
                    tokio::spawn(async move {
                        let mut buffer = vec![0; 65536];
                        while let Ok(size) = source.recv(&mut buffer).await {
                            let _ = answers.send(buffer[..size].to_vec());
                        }
                    });
                }
                let _ = routes[&client].send(buffer[..size].to_vec());
            }
        });
        LossyProxy { port, lost }
    }
}

/// One direction. Packets keep their order.
fn wire<F: Future<Output = ()> + Send>(
    mut dice: Dice,
    path: NetworkPath,
    lost: Arc<AtomicU64>,
    send: impl Fn(Vec<u8>) -> F + Send + 'static,
) -> mpsc::UnboundedSender<Vec<u8>> {
    let (entry, mut exit) = mpsc::unbounded_channel::<Vec<u8>>();
    let (transit_in, mut transit_out) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let mut free_at = Instant::now();
        while let Some(packet) = exit.recv().await {
            let now = Instant::now();
            free_at = free_at.max(now);
            if dice.percent() < path.loss_percent || free_at - now > path.max_queue {
                lost.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            if path.bytes_per_second > 0 {
                free_at += Duration::from_secs_f64(packet.len() as f64 / path.bytes_per_second as f64);
            }
            let _ = transit_in.send((free_at + path.one_way, packet));
        }
    });
    tokio::spawn(async move {
        while let Some((due, packet)) = transit_out.recv().await {
            sleep_until(due).await;
            send(packet).await;
        }
    });
    entry
}

/// xorshift, so that every run loses the same proportion
struct Dice(u64);

impl Dice {
    fn new(seed: u64) -> Self {
        Dice((seed + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    fn percent(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % 100
    }
}
