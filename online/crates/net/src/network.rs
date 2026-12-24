//! The network thread: finds the server, logs in, comes back when the connection is lost, and hands over what arrives.

use crate::abi::ErrorCode;
use crate::address::Address;
use crate::client::{Settings, Timing};
use crate::clock::{Estimator, Offset};
use crate::keys::{KnownServers, PlayerKey};
use crate::queue::QueueSender;
use claudius_protocol::*;
use claudius_transport::{connect_with, Connected, Incoming, Kind, Receiver, Sender, TransportError, Trust};
use ring::rand::{SecureRandom, SystemRandom};
use std::collections::VecDeque;
use std::io::Read;
use std::mem::size_of;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};
use tokio::task::{spawn_blocking, JoinSet};
use tokio::time::{sleep, timeout};

/// Largest city that we accept, once decompressed.
const MAX_SNAPSHOT: usize = 64 * 1024 * 1024;
/// zstd: 2^27 is what its normal levels use at most.
const MAX_WINDOW_LOG: u32 = 27;
const LOGIN_TIMEOUT: Duration = Duration::from_secs(15);
/// Pings go faster at the beginning, to know the time soon.
const FIRST_PINGS: u32 = 5;
const FIRST_PING_INTERVAL: Duration = Duration::from_millis(250);
const PING_INTERVAL: Duration = Duration::from_secs(5);
/// In a city there is something new ten times per second. After this long without anything we ask, because a server that
/// was killed and started again does not know about us until we say something.
const QUIET: Duration = Duration::from_secs(1);
const MAX_WAITING_PINGS: usize = 32;
/// For what was said right before the end of the program.
const LAST_WORDS: Duration = Duration::from_secs(1);

pub enum Command {
    Connect {
        session: u32,
        address: Address,
        name: String,
    },
    /// The player accepts the key of the server.
    Confirm,
    Disconnect,
    Shutdown,
}

/// What the main thread learns. `session` tells apart what belongs to a server that the player already left.
pub struct Update {
    pub session: u32,
    pub kind: UpdateKind,
}

pub enum UpdateKind {
    Connecting,
    ConfirmServer {
        spki_sha256: [u8; 32],
    },
    LoggingIn,
    Welcome {
        welcome: Welcome,
        sender: Sender,
        version: u16,
        is_quic: bool,
    },
    Message(ServerMessage),
    /// `None` if it was damaged or too large.
    Snapshot {
        bulk: u32,
        data: Option<Vec<u8>>,
    },
    Clock {
        offset: Offset,
        round_trip: Duration,
    },
    /// The connection is lost and will be tried again.
    Lost,
    Failed {
        error: ErrorCode,
        detail: String,
    },
}

pub struct Context {
    pub settings: Settings,
    pub player: PlayerKey,
    pub known: Mutex<KnownServers>,
    pub updates: QueueSender<Update>,
    /// Zero of the clock.
    pub start: Instant,
    /// Of the last connection, to wait for its end.
    pub sender: Mutex<Option<Sender>>,
}

pub async fn run(context: Arc<Context>, mut commands: mpsc::UnboundedReceiver<Command>) {
    let mut sessions = JoinSet::new();
    let mut current = 0;
    let mut confirm = None;
    loop {
        tokio::select! {
            command = commands.recv() => match command {
                Some(Command::Connect { session, address, name }) => {
                    sessions.shutdown().await;
                    let (confirm_tx, confirm_rx) = oneshot::channel();
                    current = session;
                    confirm = Some(confirm_tx);
                    let session = Session { context: context.clone(), id: session, address, name };
                    sessions.spawn(session.run(confirm_rx));
                }
                Some(Command::Confirm) => {
                    if let Some(confirm) = confirm.take() {
                        let _ = confirm.send(());
                    }
                }
                Some(Command::Disconnect) => sessions.shutdown().await,
                Some(Command::Shutdown) | None => break,
            },
            Some(result) = sessions.join_next() => {
                if let Err(error) = result {
                    let kind = UpdateKind::Failed { error: ErrorCode::Lost, detail: error.to_string() };
                    context.updates.push_now(Update { session: current, kind });
                }
            }
        }
    }
    sessions.shutdown().await;
    let sender = context.sender.lock().unwrap().take();
    if let Some(sender) = sender {
        sender.close();
        let _ = timeout(LAST_WORDS, sender.finished()).await;
        // the packet that closes a QUIC connection
        sleep(Duration::from_millis(20)).await;
    }
}

/// One wish of the player to be in a server, through as many connections as it takes.
struct Session {
    context: Arc<Context>,
    id: u32,
    address: Address,
    name: String,
}

/// How a connection ended.
struct End {
    error: ErrorCode,
    detail: String,
    may_retry: bool,
}

impl End {
    fn lost(detail: impl Into<String>) -> Self {
        End { error: ErrorCode::Lost, detail: detail.into(), may_retry: true }
    }
}

impl Session {
    async fn run(self, confirmed: oneshot::Receiver<()>) {
        let options = self.context.settings.timing.connect.clone();
        let server = self.address.key();
        let known = self.context.known.lock().unwrap().get(&server);
        let mut trust = self.address.pin.or(known).map_or(Trust::FirstUse, Trust::Pinned);
        let mut confirmed = Some(confirmed);
        let mut retry = Retry::default();
        loop {
            self.tell(UpdateKind::Connecting).await;
            let end = match connect_with(&self.address.host, self.address.port, trust, options.clone()).await {
                Ok(Connected { connection, server_spki_sha256 }) if trust == Trust::FirstUse => {
                    // It ends here, without a word. The player may take long to decide.
                    drop(connection);
                    self.tell(UpdateKind::ConfirmServer { spki_sha256: server_spki_sha256 }).await;
                    let Some(confirmed) = confirmed.take() else { return };
                    if confirmed.await.is_err() {
                        return;
                    }
                    self.remember(&server, server_spki_sha256);
                    trust = Trust::Pinned(server_spki_sha256);
                    continue;
                }
                Ok(connected) => self.play(connected, &mut retry).await,
                Err(TransportError::WrongKey { .. }) => End {
                    error: ErrorCode::ServerChanged,
                    detail: TransportError::WrongKey { found: [0; 32] }.to_string(),
                    may_retry: false,
                },
                Err(error) => End { error: ErrorCode::Unreachable, detail: error.to_string(), may_retry: true },
            };
            let delay = if end.may_retry { retry.next(&self.context.settings.timing) } else { None };
            let Some(delay) = delay else {
                let error = match end.error {
                    ErrorCode::Unreachable if retry.was_online => ErrorCode::Lost,
                    error => error,
                };
                self.tell(UpdateKind::Failed { error, detail: end.detail }).await;
                return;
            };
            self.tell(UpdateKind::Lost).await;
            sleep(delay).await;
        }
    }

    async fn tell(&self, kind: UpdateKind) {
        self.context.updates.push(Update { session: self.id, kind }, 0).await;
    }

    fn remember(&self, server: &str, key: [u8; 32]) {
        // if it cannot be written the player will be asked again another day
        let _ = self.context.known.lock().unwrap().insert(server.to_owned(), key);
    }

    async fn play(&self, connected: Connected, retry: &mut Retry) -> End {
        let key = connected.server_spki_sha256;
        let is_quic = connected.connection.kind == Kind::Quic;
        let (sender, mut receiver) = (connected.connection.sender, connected.connection.receiver);
        *self.context.sender.lock().unwrap() = Some(sender.clone());
        self.tell(UpdateKind::LoggingIn).await;
        let (welcome, version) = match timeout(LOGIN_TIMEOUT, self.login(&sender, &mut receiver, &key)).await {
            Ok(Ok(login)) => login,
            Ok(Err(end)) => return end,
            Err(_) => return End::lost("the server did not finish the login"),
        };
        if self.address.pin.is_some() {
            self.remember(&self.address.key(), key);
        }
        retry.online();
        self.tell(UpdateKind::Welcome { welcome, sender: sender.clone(), version, is_quic }).await;

        let mut estimator = Estimator::default();
        let mut pings = 0;
        // without an answer yet, with their times
        let mut waiting = VecDeque::new();
        let ping = sleep(Duration::ZERO);
        let quiet = sleep(QUIET);
        tokio::pin!(ping, quiet);
        loop {
            let item = tokio::select! {
                item = receiver.recv() => item,
                () = &mut quiet => {
                    ping.as_mut().reset(tokio::time::Instant::now());
                    quiet.as_mut().reset(tokio::time::Instant::now() + QUIET);
                    continue;
                }
                () = &mut ping => {
                    pings += 1;
                    waiting.push_back((pings, Instant::now()));
                    if waiting.len() > MAX_WAITING_PINGS {
                        waiting.pop_front();
                    }
                    let _ = sender.send(encode(&ClientMessage::Ping { nonce: pings }));
                    let pause = if pings < FIRST_PINGS { FIRST_PING_INTERVAL } else { PING_INTERVAL };
                    ping.as_mut().reset(tokio::time::Instant::now() + pause);
                    continue;
                }
            };
            quiet.as_mut().reset(tokio::time::Instant::now() + QUIET);
            match item {
                None => return End::lost("the connection was lost"),
                Some(Incoming::Bulk { id, data }) => {
                    let data = spawn_blocking(move || decompress(&data)).await.ok().flatten();
                    let kind = UpdateKind::Snapshot { bulk: id, data };
                    self.context.updates.push_snapshot(Update { session: self.id, kind }).await;
                }
                Some(Incoming::Control(bytes)) => match decode::<ServerMessage>(&bytes) {
                    Err(error) => return End::lost(error.to_string()),
                    Ok(ServerMessage::Goodbye { reason, detail }) => return goodbye(reason, detail),
                    Ok(ServerMessage::Pong { nonce, server_time }) => {
                        if let Some(index) = waiting.iter().position(|&(ping, _)| ping == nonce) {
                            let (_, sent) = waiting[index];
                            waiting.drain(..=index);
                            let now = Instant::now();
                            let offset = estimator.add(self.context.start, sent, now, server_time);
                            self.tell(UpdateKind::Clock { offset, round_trip: now - sent }).await;
                        }
                    }
                    Ok(message) => {
                        let size = memory(&message, bytes.len());
                        let kind = UpdateKind::Message(message);
                        self.context.updates.push(Update { session: self.id, kind }, size).await;
                    }
                },
            }
        }
    }

    /// The version in which both sides talk comes too.
    async fn login(&self, sender: &Sender, receiver: &mut Receiver, server: &[u8; 32]) -> Result<(Welcome, u16), End> {
        let player = &self.context.player;
        let dialect = self.context.settings.dialect;
        let send = |message: &ClientMessage| sender.send(encode(message)).map_err(|e| End::lost(e.to_string()));
        let public_key = player.public();
        send(&ClientMessage::Hello(Hello {
            protocol: dialect.newest,
            sim_build: self.context.settings.sim_build.clone(),
            public_key,
            name: self.name.clone(),
        }))?;
        let ServerMessage::Challenge { nonce, protocol } = next(receiver).await? else {
            return Err(End::lost("the server does not follow the protocol"));
        };
        let Some(version) = dialect.common_with(protocol) else {
            let detail = format!("the server speaks version {protocol}, and this game {dialect:?}");
            return Err(goodbye(GoodbyeReason::ProtocolMismatch, detail));
        };
        let signature = player.sign(&auth_transcript(&nonce, server, &public_key));
        send(&ClientMessage::Auth { signature })?;
        match next(receiver).await? {
            ServerMessage::Welcome(welcome) => Ok((welcome, version)),
            _ => Err(End::lost("the server does not follow the protocol")),
        }
    }
}

/// The next message of the login. A goodbye is an error.
async fn next(receiver: &mut Receiver) -> Result<ServerMessage, End> {
    match receiver.recv().await {
        Some(Incoming::Control(bytes)) => match decode(&bytes) {
            Ok(ServerMessage::Goodbye { reason, detail }) => Err(goodbye(reason, detail)),
            Ok(message) => Ok(message),
            Err(error) => Err(End::lost(error.to_string())),
        },
        Some(Incoming::Bulk { .. }) => Err(End::lost("the server does not follow the protocol")),
        None => Err(End::lost("the connection was lost")),
    }
}

fn goodbye(reason: GoodbyeReason, detail: String) -> End {
    let may_retry = matches!(reason, GoodbyeReason::ServerFull | GoodbyeReason::TooSlow | GoodbyeReason::ShuttingDown);
    let detail = if detail.is_empty() { format!("{reason:?}") } else { detail };
    End { error: reason.into(), detail, may_retry }
}

/// What a message takes in memory, more or less: a list of tiny things is much larger than its bytes in the network.
fn memory(message: &ServerMessage, encoded: usize) -> usize {
    match message {
        ServerMessage::World(updates) => encoded + updates.len() * size_of::<WorldUpdate>(),
        // a small argument takes one byte in the network and four here
        ServerMessage::Turn(turn) => 4 * encoded + turn.inputs.len() * size_of::<TurnInput>(),
        _ => encoded,
    }
}

fn decompress(data: &[u8]) -> Option<Vec<u8>> {
    let mut decoder = zstd::stream::read::Decoder::with_buffer(data).ok()?;
    decoder.window_log_max(MAX_WINDOW_LOG).ok()?;
    let mut result = Vec::new();
    decoder.take(MAX_SNAPSHOT as u64 + 1).read_to_end(&mut result).ok()?;
    (result.len() <= MAX_SNAPSHOT).then_some(result)
}

/// When to try again. Only after having been online: at the beginning the player wants to know what is wrong.
#[derive(Default)]
struct Retry {
    was_online: bool,
    /// Of the connection that has just ended.
    login: Option<Instant>,
    failures: u32,
    trouble_since: Option<Instant>,
}

impl Retry {
    fn online(&mut self) {
        self.was_online = true;
        self.login = Some(Instant::now());
    }

    fn next(&mut self, timing: &Timing) -> Option<Duration> {
        if !self.was_online {
            return None;
        }
        // logging in and being thrown out again and again is not being online
        if self.login.take().is_some_and(|login| login.elapsed() > timing.stable_after) {
            self.failures = 0;
            self.trouble_since = None;
        }
        if self.trouble_since.get_or_insert_with(Instant::now).elapsed() > timing.give_up_after {
            return None;
        }
        let delay = timing.first_retry.saturating_mul(1 << self.failures.min(10)).min(timing.max_retry);
        self.failures += 1;
        Some(delay.mul_f64(0.5 + 0.5 * random_fraction()))
    }
}

/// So that a thousand players do not come back in the same instant after a restart.
fn random_fraction() -> f64 {
    let mut bytes = [0; 4];
    let _ = SystemRandom::new().fill(&mut bytes);
    f64::from(u32::from_le_bytes(bytes)) / f64::from(u32::MAX)
}
