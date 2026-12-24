//! One connection of a player, from `Hello` to `Goodbye`.
//!
//! A session never waits for its peer: if it does not read, the queue of the connection fills up and it is dropped.
//! Requests that need the database run one after another in a task of their own, so they delay neither the commands for the
//! city nor the updates.

use crate::empire::Outgoing;
use crate::limits::Bucket;
use crate::server::Server;
use crate::stage::{ConnectionId, StageMessage, Watcher};
use crate::supervisor::Seat;
use crate::{atlas, empire, missed, society};
use anyhow::Result;
use claudius_protocol::{
    auth_transcript, decode, encode, kinds, AccountId, CityId, ClientMessage, GoalRequest, GoodbyeReason, Hello,
    ReplyValue, RequestError, ServerMessage, SocietyRequest, StreamKey, Welcome, WorldUpdate, MAX_FRAME,
    PROTOCOL_VERSION,
};
use claudius_transport::{Connection, Incoming, Receiver, SendError, Sender};
use ed25519_dalek::{Signature, VerifyingKey};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio_postgres::error::SqlState;

/// Requests of one player that may wait for their turn.
const MAX_WAITING_REQUESTS: usize = 32;
const UPDATES_PER_MESSAGE: usize = 200;

/// Why a connection ends.
enum End {
    /// It is already gone, or there is nothing to say.
    Closed,
    Goodbye(GoodbyeReason, String),
}

fn goodbye<T>(reason: GoodbyeReason, detail: impl Into<String>) -> Result<T, End> {
    Err(End::Goodbye(reason, detail.into()))
}

impl From<SendError> for End {
    fn from(error: SendError) -> Self {
        match error {
            SendError::TooSlow => End::Goodbye(GoodbyeReason::TooSlow, String::new()),
            _ => End::Closed,
        }
    }
}

/// A little more than the transport takes to give up.
const LAST_WORDS: Duration = Duration::from_secs(5);

struct Login {
    account: AccountId,
    name: String,
    cities: Vec<CityId>,
}

pub async fn serve(server: Arc<Server>, connection: Connection) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id: ConnectionId = NEXT.fetch_add(1, Ordering::Relaxed);
    let metrics = server.world.metrics();
    metrics.connections.add(1);
    let Connection { kind, peer, sender, mut receiver } = connection;

    let timeout = server.world.config.limits.handshake_timeout;
    let login =
        tokio::time::timeout(timeout, log_in(&server, &sender, &mut receiver)).await.unwrap_or(Err(End::Closed));
    let end = match login {
        Ok(login) => {
            tracing::info!(connection = id, ?kind, %peer, account = login.account, name = login.name, "player connected");
            let account = login.account;
            let end = play(&server, id, login, &sender, &mut receiver).await;
            tracing::info!(connection = id, account, "player gone");
            end
        }
        Err(end) => {
            metrics.logins_refused_total.inc();
            end
        }
    };
    if let End::Goodbye(reason, detail) = end {
        match reason {
            GoodbyeReason::TooSlow => metrics.peers_too_slow_total.inc(),
            GoodbyeReason::Misbehaving => metrics.peers_misbehaving_total.inc(),
            _ => {}
        }
        tracing::debug!(connection = id, %peer, ?reason, detail, "goodbye");
        let _ = sender.send(encode(&ServerMessage::Goodbye { reason, detail }));
    }
    sender.close();
    // without a receiver the transport may give up on the last words, but whoever does not read them cannot stay for ever
    let _ = tokio::time::timeout(LAST_WORDS, sender.finished()).await;
    drop(receiver);
    metrics.connections.add(-1);
}

fn send(sender: &Sender, message: &ServerMessage) -> Result<(), End> {
    Ok(sender.send(encode(message))?)
}

async fn next_message(receiver: &mut Receiver) -> Result<ClientMessage, End> {
    match receiver.recv().await {
        Some(Incoming::Control(bytes)) => match decode(&bytes) {
            Ok(message) => Ok(message),
            Err(error) => goodbye(GoodbyeReason::Misbehaving, error.to_string()),
        },
        Some(Incoming::Bulk { .. }) => goodbye(GoodbyeReason::Misbehaving, "clients do not send snapshots"),
        None => Err(End::Closed),
    }
}

async fn log_in(server: &Server, sender: &Sender, receiver: &mut Receiver) -> Result<Login, End> {
    let ClientMessage::Hello(hello) = next_message(receiver).await? else {
        return goodbye(GoodbyeReason::Misbehaving, "say hello first");
    };
    if hello.protocol != PROTOCOL_VERSION {
        return goodbye(GoodbyeReason::ProtocolMismatch, format!("the server speaks version {PROTOCOL_VERSION}"));
    }
    if hello.sim_build != server.world.sim_build {
        return goodbye(GoodbyeReason::SimulationMismatch, server.world.sim_build.clone());
    }
    let nonce: [u8; 32] = rand::random();
    send(sender, &ServerMessage::Challenge { nonce })?;
    let ClientMessage::Auth { signature: (first, second) } = next_message(receiver).await? else {
        return goodbye(GoodbyeReason::Misbehaving, "the challenge was not answered");
    };
    let mut signature = [0; 64];
    signature[..32].copy_from_slice(&first);
    signature[32..].copy_from_slice(&second);
    let transcript = auth_transcript(&nonce, &server.identity, &hello.public_key);
    let is_valid = VerifyingKey::from_bytes(&hello.public_key)
        .is_ok_and(|key| key.verify_strict(&transcript, &Signature::from_bytes(&signature)).is_ok());
    if !is_valid {
        return goodbye(GoodbyeReason::BadSignature, String::new());
    }
    match find_account(server, &hello).await {
        Ok(login) => login,
        Err(error) => {
            tracing::error!(error = format!("{error:#}"), "cannot look for an account");
            Err(End::Closed)
        }
    }
}

async fn find_account(server: &Server, hello: &Hello) -> Result<Result<Login, End>> {
    let client = server.world.pool.get().await?;
    let find = client.prepare_cached("select id, name, banned from accounts where public_key = $1").await?;
    let key = &&hello.public_key[..];
    let mut row = client.query_opt(&find, &[key]).await?;
    if row.is_none() {
        if !atlas::is_good_name(&hello.name) {
            return Ok(goodbye(GoodbyeReason::NameInvalid, String::new()));
        }
        // the same key may be connecting twice at once
        let sql = "insert into accounts (public_key, name, name_key) values ($1, $2, $3)
                   on conflict (public_key) do nothing";
        match client.execute(sql, &[key, &hello.name, &hello.name.to_lowercase()]).await {
            Err(error) if error.code() == Some(&SqlState::UNIQUE_VIOLATION) => {
                return Ok(goodbye(GoodbyeReason::NameTaken, String::new()));
            }
            result => result?,
        };
        row = client.query_opt(&find, &[key]).await?;
    }
    let Some(row) = row else { return Ok(Err(End::Closed)) };
    if row.get(2) {
        return Ok(goodbye(GoodbyeReason::Misbehaving, "this account is banned"));
    }
    let account: AccountId = row.get(0);
    let cities = client.query("select id from cities where owner = $1 order by id", &[&account]).await?;
    let cities = cities.iter().map(|row| row.get(0)).collect();
    Ok(Ok(Login { account, name: row.get(1), cities }))
}

async fn play(server: &Arc<Server>, id: ConnectionId, login: Login, sender: &Sender, receiver: &mut Receiver) -> End {
    let account = login.account;
    let Some(kicked) = server.players.enter(account, id) else {
        return End::Goodbye(GoodbyeReason::ServerFull, String::new());
    };
    let metrics = server.world.metrics();
    metrics.logins_total.inc();
    metrics.players_online.add(1);
    let seat = Seat::default();
    let has_cities = !login.cities.is_empty();
    let end = async {
        if has_cities {
            show_presence(server, account).await;
        }
        let welcome = Welcome {
            account,
            name: login.name.clone(),
            server_name: server.world.config.server.name.clone(),
            server_time: empire::now(),
            cities: login.cities,
        };
        send(sender, &ServerMessage::Welcome(welcome))?;
        // whoever knows the world hears what is said from then on
        let talk = server.players.listen();
        let updates = match send_world(server, account, sender).await {
            Ok(updates) => updates?,
            Err(error) => {
                tracing::error!(account, error = format!("{error:#}"), "cannot send the world");
                return Err(End::Closed);
            }
        };
        let (requests, requests_rx) = mpsc::channel(MAX_WAITING_REQUESTS);
        let (replies, replies_rx) = mpsc::unbounded_channel();
        let clerk = Clerk {
            server: server.clone(),
            id,
            account,
            name: login.name,
            sender: sender.clone(),
            seat: seat.clone(),
            replies,
        };
        tokio::spawn(clerk.work(requests_rx));
        let limits = &server.world.config.limits;
        let now = Instant::now();
        let mut session = Session {
            server,
            id,
            account,
            sender,
            seat: &seat,
            requests,
            command_limit: Bucket::new(limits.commands, now),
            request_limit: Bucket::new(limits.requests, now),
            chat_limit: Bucket::new(limits.chat, now),
            message_limit: Bucket::new(limits.messages, now),
            active_at: now,
        };
        session.run(receiver, updates, talk, replies_rx, kicked).await
    };
    let end = end.await.err().unwrap_or(End::Closed);
    seat.leave(id);
    metrics.players_online.add(-1);
    if server.players.leave(account, id) {
        let server = server.clone();
        tokio::spawn(async move { show_presence(&server, account).await });
    }
    end
}

/// Tells everybody that the governor of some cities came or left.
async fn show_presence(server: &Server, account: AccountId) {
    let publish = async {
        let mut unit = server.world.empire.begin().await?;
        for city in unit.cities_of(account).await? {
            unit.publish(WorldUpdate::City(city));
        }
        unit.commit().await
    };
    if let Err(error) = publish.await {
        tracing::warn!(account, error = format!("{error:#}"), "cannot show who is online");
    }
}

type Updates = broadcast::Receiver<Arc<Vec<Outgoing>>>;

/// Subscribes and reads everything inside the same unit: nothing is committed in between, so nothing is lost or repeated.
async fn send_world(server: &Server, account: AccountId, sender: &Sender) -> Result<Result<Updates, End>> {
    let unit = server.world.empire.begin().await?;
    let updates = server.world.empire.subscribe();
    let mut world: Vec<WorldUpdate> = atlas::slots(&unit).await?.into_iter().map(WorldUpdate::Slot).collect();
    world.extend(unit.cities().await?.into_iter().map(WorldUpdate::City));
    world.extend(server.world.rules.snapshot(&unit, account).await?);
    let chat = society::chat_history(&unit, account).await?;
    unit.rollback().await?;
    // what was said before comes before the end of the world, and so the client knows that it is not new
    let sent = send_updates(sender, world)
        .and_then(|()| chat.iter().try_for_each(|line| send(sender, line)))
        .and_then(|()| send_updates(sender, vec![WorldUpdate::SyncDone]));
    Ok(sent.map(|()| updates))
}

fn send_updates(sender: &Sender, mut updates: Vec<WorldUpdate>) -> Result<(), End> {
    while !updates.is_empty() {
        let mut count = updates.len().min(UPDATES_PER_MESSAGE);
        let (message, rest) = loop {
            let rest = updates.split_off(count);
            let message = encode(&ServerMessage::World(updates));
            if message.len() <= MAX_FRAME || count == 1 {
                break (message, rest);
            }
            // does not happen with the current types, but a frame that is too large would end the connection
            let Ok(ServerMessage::World(mut all)) = decode(&message) else { return Err(End::Closed) };
            all.extend(rest);
            updates = all;
            count /= 2;
        };
        sender.send(message)?;
        updates = rest;
    }
    Ok(())
}

struct Session<'a> {
    server: &'a Arc<Server>,
    id: ConnectionId,
    account: AccountId,
    sender: &'a Sender,
    seat: &'a Seat,
    requests: mpsc::Sender<ClientMessage>,
    command_limit: Bucket,
    request_limit: Bucket,
    chat_limit: Bucket,
    message_limit: Bucket,
    /// When he last did something that needs a person.
    active_at: Instant,
}

impl Session<'_> {
    async fn run(
        &mut self,
        receiver: &mut Receiver,
        mut updates: Updates,
        mut talk: broadcast::Receiver<Arc<ServerMessage>>,
        mut replies: mpsc::UnboundedReceiver<ServerMessage>,
        mut kicked: oneshot::Receiver<GoodbyeReason>,
    ) -> Result<(), End> {
        let mut stopping = self.server.stopping.subscribe();
        let idle_timeout = self.server.world.config.limits.idle_timeout;
        let attention_time = self.server.world.config.simulation.attention_time;
        let mut heard_at = Instant::now();
        loop {
            tokio::select! {
                biased;
                reason = &mut kicked => {
                    return goodbye(reason.unwrap_or(GoodbyeReason::ShuttingDown), "");
                }
                _ = stopping.wait_for(|stopping| *stopping) => return goodbye(GoodbyeReason::ShuttingDown, ""),
                // before the replies: what a request changed is known when its reply arrives
                batch = updates.recv() => match batch {
                    Ok(batch) => self.forward(&batch)?,
                    // some updates were lost, and the client has to start over
                    Err(_) => return Err(End::Closed),
                },
                Some(reply) = replies.recv() => send(self.sender, &reply)?,
                message = talk.recv() => {
                    if let Ok(message) = message {
                        send(self.sender, &message)?;
                    }
                }
                message = next_message(receiver) => {
                    heard_at = Instant::now();
                    self.on_message(message?)?;
                }
                _ = tokio::time::sleep_until((heard_at + idle_timeout).into()) => return Err(End::Closed),
                _ = tokio::time::sleep_until((self.active_at + attention_time).into()), if !attention_time.is_zero() => {
                    self.seat.leave_idle(self.id);
                    self.active_at = Instant::now();
                }
            }
        }
    }

    fn forward(&self, batch: &[Outgoing]) -> Result<(), End> {
        let mut updates = Vec::new();
        for outgoing in batch {
            match outgoing {
                Outgoing::World(update) => updates.push(update.clone()),
                Outgoing::Private(account, update) if *account == self.account => updates.push(update.clone()),
                Outgoing::Notice(account, notice) if *account == self.account => {
                    send_updates(self.sender, std::mem::take(&mut updates))?;
                    send(self.sender, &ServerMessage::Notice(notice.clone()))?;
                }
                Outgoing::Chat(line) => {
                    send_updates(self.sender, std::mem::take(&mut updates))?;
                    send(self.sender, line)?;
                }
                Outgoing::Unknown => return Err(End::Closed),
                _ => {}
            }
        }
        send_updates(self.sender, updates)
    }

    fn on_message(&mut self, message: ClientMessage) -> Result<(), End> {
        let now = Instant::now();
        if !self.message_limit.take(now) {
            return goodbye(GoodbyeReason::Misbehaving, "too many messages");
        }
        if !is_automatic(&message) {
            self.active_at = now;
        }
        match message {
            ClientMessage::Hello(_) | ClientMessage::Auth { .. } => {
                goodbye(GoodbyeReason::Misbehaving, "already logged in")
            }
            ClientMessage::Ping { nonce } => {
                send(self.sender, &ServerMessage::Pong { nonce, server_time: empire::now() })
            }
            ClientMessage::Chat { text } => {
                let is_allowed = self.chat_limit.take(now);
                let text = society::clean(&text);
                // it is written down with the other requests
                if !is_allowed || !text.is_empty() && self.requests.try_send(ClientMessage::Chat { text }).is_err() {
                    self.server.world.metrics().rate_limited_total.inc();
                }
                Ok(())
            }
            ClientMessage::Command { input, .. } if input.is_system() => {
                goodbye(GoodbyeReason::Misbehaving, "only the server may do this")
            }
            ClientMessage::Command { seq, input } => {
                let refused = if !self.command_limit.take(now) {
                    self.server.world.metrics().rate_limited_total.inc();
                    RequestError::RateLimited
                } else if self.seat.send(StageMessage::Command { connection: self.id, seq, input }) {
                    return Ok(());
                } else {
                    RequestError::NotInCity
                };
                send(self.sender, &ServerMessage::CommandRefused { seq, reason: refused })
            }
            ClientMessage::Resync => {
                // a snapshot is expensive, for the server and for the line
                if self.request_limit.take(now) {
                    self.seat.send(StageMessage::Resync { connection: self.id });
                }
                Ok(())
            }
            ClientMessage::HashReport { tick, hash } => {
                self.seat.send(StageMessage::HashReport { connection: self.id, tick, hash });
                Ok(())
            }
            request => {
                let number = request_number(&request);
                let is_free = matches!(request, ClientMessage::LeaveCity);
                let accepted = is_free || self.request_limit.take(now);
                if accepted && self.requests.try_send(request).is_ok() {
                    return Ok(());
                }
                self.server.world.metrics().rate_limited_total.inc();
                match number {
                    Some(request) => {
                        let result = Err(RequestError::RateLimited);
                        send(self.sender, &ServerMessage::Reply { request, result })
                    }
                    // the player would stay in the city without knowing it
                    None => goodbye(GoodbyeReason::Misbehaving, "too many requests"),
                }
            }
        }
    }
}

/// What the program sends by itself, some of it only while a window is open.
fn is_automatic(message: &ClientMessage) -> bool {
    matches!(
        message,
        ClientMessage::Ping { .. }
            | ClientMessage::Resync
            | ClientMessage::HashReport { .. }
            | ClientMessage::Goals { what: GoalRequest::Rankings | GoalRequest::HallOfFame, .. }
            | ClientMessage::Society { what: SocietyRequest::ReadMessages { .. }, .. }
    )
}

fn request_number(message: &ClientMessage) -> Option<u32> {
    match message {
        ClientMessage::FoundCity { request, .. }
        | ClientMessage::EnterCity { request, .. }
        | ClientMessage::PlaceOrder { request, .. }
        | ClientMessage::CancelOrder { request, .. }
        | ClientMessage::TradeWithRome { request, .. }
        | ClientMessage::SendMarch { request, .. }
        | ClientMessage::SendFleet { request, .. }
        | ClientMessage::Reinforce { request, .. }
        | ClientMessage::RecallMarch { request, .. }
        | ClientMessage::EnterBattle { request, .. }
        | ClientMessage::SetSiegeWindow { request, .. }
        | ClientMessage::Society { request, .. }
        | ClientMessage::Goals { request, .. }
        | ClientMessage::Works { request, .. }
        | ClientMessage::TradeRules { request, .. } => Some(*request),
        ClientMessage::Hello(_)
        | ClientMessage::Auth { .. }
        | ClientMessage::LeaveCity
        | ClientMessage::Command { .. }
        | ClientMessage::Resync
        | ClientMessage::HashReport { .. }
        | ClientMessage::Chat { .. }
        | ClientMessage::Ping { .. } => None,
    }
}

/// Does the requests of one player, one after another.
struct Clerk {
    server: Arc<Server>,
    id: ConnectionId,
    account: AccountId,
    name: String,
    sender: Sender,
    seat: Seat,
    replies: mpsc::UnboundedSender<ServerMessage>,
}

impl Clerk {
    async fn work(self, mut requests: mpsc::Receiver<ClientMessage>) {
        while let Some(message) = requests.recv().await {
            let number = request_number(&message);
            let result = match self.handle(&message).await {
                Ok(Some(result)) => result,
                Ok(None) => continue,
                Err(error) => {
                    tracing::error!(account = self.account, ?message, error = format!("{error:#}"), "a request failed");
                    Err(RequestError::Internal)
                }
            };
            if let Some(request) = number {
                let _ = self.replies.send(ServerMessage::Reply { request, result });
            }
        }
        // the player may have entered somewhere after the session ended
        self.seat.leave(self.id);
    }

    /// `None` if somebody else answers.
    async fn handle(&self, message: &ClientMessage) -> Result<Option<Result<ReplyValue, RequestError>>> {
        let world = &self.server.world;
        match message {
            ClientMessage::LeaveCity => {
                self.seat.leave(self.id);
                Ok(None)
            }
            ClientMessage::FoundCity { slot, name, .. } => {
                let city = atlas::found_city(world, self.account, *slot, name).await?;
                Ok(Some(city.map(ReplyValue::CityFounded)))
            }
            ClientMessage::EnterCity { request, city } => {
                let client = world.pool.get().await?;
                let sql = client.prepare_cached("select owner from cities where id = $1").await?;
                match client.query_opt(&sql, &[city]).await? {
                    None => Ok(Some(Err(RequestError::NotFound))),
                    Some(row) if row.get::<_, AccountId>(0) != self.account => Ok(Some(Err(RequestError::NotYours))),
                    Some(_) => {
                        // entering is what makes him present
                        if let Some(away) = missed::report(world, self.account, *city).await? {
                            let _ = send(&self.sender, &ServerMessage::Away(away));
                        }
                        self.enter(StreamKey::City(*city), kinds::FACTION_CITY, *request);
                        Ok(None)
                    }
                }
            }
            ClientMessage::EnterBattle { request, battle } => {
                let unit = world.empire.begin().await?;
                let faction = world.rules.faction_of(&unit, *battle, self.account).await?;
                unit.rollback().await?;
                let Some(faction) = faction else { return Ok(Some(Err(RequestError::NotYours))) };
                self.enter(StreamKey::Battle(*battle), faction, *request);
                Ok(None)
            }
            ClientMessage::Chat { text } => {
                let mut unit = world.empire.begin().await?;
                society::say(&mut unit, self.account, &self.name, text).await?;
                unit.commit().await?;
                Ok(None)
            }
            _ => {
                let mut unit = world.empire.begin().await?;
                let result = world.rules.handle_request(&mut unit, self.account, message).await?;
                match result {
                    Ok(_) => unit.commit().await?,
                    Err(_) => unit.rollback().await?,
                }
                Ok(Some(result))
            }
        }
    }

    fn enter(&self, key: StreamKey, faction: u8, request: u32) {
        self.seat.leave(self.id);
        let watcher = Watcher {
            connection: self.id,
            account: self.account,
            faction,
            sender: self.sender.clone(),
            metrics: self.server.world.empire.metrics().clone(),
            seat: self.seat.clone(),
            ticket: self.seat.reserve(),
            request: Some(request),
            asked_at: Instant::now(),
            since: 0,
        };
        self.server.supervisor.enter(key, watcher);
    }
}
