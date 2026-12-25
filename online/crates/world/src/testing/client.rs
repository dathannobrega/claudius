use super::FakeCity;
use crate::worker::Worker;
use anyhow::{bail, ensure, Context, Result};
use claudius_ipc::{Engine, Request, Response};
use claudius_protocol::{
    auth_transcript, decode, encode, AccountId, Away, City, CityId, ClientMessage, CloseReason, Dialect, GoodbyeReason,
    Hello, Notice, ReplyValue, RequestError, ServerMessage, SimInput, Slot, SlotId, StreamKey, Turn, Welcome,
    WorldUpdate, HASH_INTERVAL_TICKS, PROTOCOL_VERSION,
};
use claudius_transport::{Connection, Incoming};
use ed25519_dalek::{Signer, SigningKey};
use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

/// Longer than anything should take, also on a machine that is busy with other things.
const PATIENCE: Duration = Duration::from_secs(60);

/// Whoever says nothing for long is thrown out, and in a city that is besieged there is nothing to say. The game does the same.
const PING_INTERVAL: Duration = Duration::from_secs(5);
const STILL_HERE: u32 = u32::MAX;

/// The connection ended while waiting for something.
#[derive(Debug, thiserror::Error)]
#[error("the connection ended with {0:?}")]
pub struct Gone(pub Option<GoodbyeReason>);

/// The simulation of a player.
pub enum Copy {
    Fake(Box<FakeCity>),
    /// The real engine, in a process of its own.
    Process(Worker),
    /// Only looks at the messages.
    Nothing,
}

impl Copy {
    async fn load(&mut self, state: Vec<u8>, tick: u32) -> Result<u32> {
        match self {
            Copy::Fake(city) => {
                city.load(&state).map_err(|refusal| anyhow::anyhow!(refusal.message))?;
                Ok(city.tick())
            }
            Copy::Process(worker) => match worker.call(&Request::Load { snapshot: state }, PATIENCE).await? {
                Response::Ready { tick, .. } => Ok(tick),
                other => bail!("unexpected {other:?}"),
            },
            Copy::Nothing => Ok(tick),
        }
    }

    async fn run(&mut self, until: u32, inputs: Vec<(u32, SimInput)>) -> Result<(Vec<i32>, Option<u64>)> {
        // like the server, never at other ticks: only the ticks of the hashes are the same for everybody
        let want_hash = until.is_multiple_of(HASH_INTERVAL_TICKS);
        match self {
            Copy::Fake(city) => {
                let mut results = Vec::new();
                let mut inputs = inputs.into_iter().peekable();
                while city.tick() < until {
                    while let Some((_, input)) = inputs.next_if(|(tick, _)| *tick <= city.tick() + 1) {
                        results.push(city.apply(&input));
                    }
                    city.step();
                    while city.poll_event().is_some() {}
                }
                Ok((results, want_hash.then(|| city.hash())))
            }
            Copy::Process(worker) => match worker.call(&Request::Run { until, inputs, want_hash }, PATIENCE).await? {
                Response::Ran { results, hash, .. } => Ok((results, hash)),
                other => bail!("unexpected {other:?}"),
            },
            Copy::Nothing => Ok((Vec::new(), None)),
        }
    }
}

/// Follows a stage as the client does, and checks every rule of the lockstep on the way.
pub struct Mirror {
    pub copy: Copy,
    pub stream: Option<StreamKey>,
    pub tick: u32,
    /// A snapshot was loaded and turns are being simulated.
    pub is_live: bool,
    pub snapshots: u32,
    /// Hashes announced by the server that were the same here.
    pub matched: u32,
    pub mismatched: Vec<u32>,
    /// `seq` and result of the own commands, in the order of the simulation.
    pub own: Vec<(u32, i32)>,
    pub inputs: Vec<(u32, SimInput)>,
    coming: Option<(u32, u32)>,
    kept: Vec<Turn>,
    hashes: BTreeMap<u32, u64>,
}

impl Mirror {
    fn new(copy: Copy) -> Mirror {
        Mirror {
            copy,
            stream: None,
            tick: 0,
            is_live: false,
            snapshots: 0,
            matched: 0,
            mismatched: Vec::new(),
            own: Vec::new(),
            inputs: Vec::new(),
            coming: None,
            kept: Vec::new(),
            hashes: BTreeMap::new(),
        }
    }

    fn expect(&mut self, stream: StreamKey, tick: u32, bulk: u32) {
        self.stream = Some(stream);
        self.coming = Some((bulk, tick));
        self.is_live = false;
        self.kept.clear();
        self.hashes.clear();
    }

    async fn on_bulk(&mut self, id: u32, data: &[u8]) -> Result<Vec<(u32, u64)>> {
        let Some((_, tick)) = self.coming.filter(|(bulk, _)| *bulk == id) else { return Ok(Vec::new()) };
        self.tick = self.copy.load(zstd::decode_all(data)?, tick).await?;
        ensure!(self.tick == tick, "the snapshot is of tick {} instead of {tick}", self.tick);
        self.coming = None;
        self.is_live = true;
        self.snapshots += 1;
        let mut reports = Vec::new();
        for turn in std::mem::take(&mut self.kept) {
            reports.extend(self.on_turn(turn).await?);
        }
        Ok(reports)
    }

    /// Returns our hash of the tick whose hash was announced.
    async fn on_turn(&mut self, turn: Turn) -> Result<Option<(u32, u64)>> {
        if !self.is_live {
            self.kept.push(turn);
            return Ok(None);
        }
        ensure!(turn.from == self.tick + 1, "after tick {} comes a turn from {}", self.tick, turn.from);
        ensure!(turn.until >= turn.from, "a turn without ticks");
        let mut rest = &turn.inputs[..];
        while self.tick < turn.until {
            let until = ((self.tick / HASH_INTERVAL_TICKS + 1) * HASH_INTERVAL_TICKS).min(turn.until);
            let (now, later) = rest.split_at(rest.partition_point(|input| input.tick <= until));
            let inputs: Vec<_> = now.iter().map(|input| (input.tick, input.input.clone())).collect();
            ensure!(inputs.iter().all(|(tick, _)| *tick > self.tick), "an input for a tick that is over");
            self.inputs.extend(inputs.iter().cloned());
            let (results, hash) = self.copy.run(until, inputs).await?;
            self.own.extend(now.iter().zip(results).filter_map(|(input, result)| Some((input.own_seq?, result))));
            self.hashes.extend(hash.map(|hash| (until, hash)));
            (self.tick, rest) = (until, later);
        }
        ensure!(rest.is_empty(), "an input after the end of its turn");
        while self.hashes.len() > 200 {
            self.hashes.pop_first();
        }
        let Some((tick, theirs)) = turn.hash.filter(|_| !matches!(self.copy, Copy::Nothing)) else { return Ok(None) };
        let ours = *self.hashes.get(&tick).with_context(|| format!("unexpected hash of tick {tick}"))?;
        if ours == theirs {
            self.matched += 1;
        } else {
            self.mismatched.push(tick);
        }
        Ok(Some((tick, ours)))
    }

    pub fn fake_mut(&mut self) -> &mut FakeCity {
        match &mut self.copy {
            Copy::Fake(city) => city,
            _ => panic!("the copy is not a fake city"),
        }
    }

    pub fn fake(&self) -> &FakeCity {
        match &self.copy {
            Copy::Fake(city) => city,
            _ => panic!("the copy is not a fake city"),
        }
    }
}

/// Logs in with a new account unless it is given a key.
pub struct Player {
    pub key: SigningKey,
    pub name: String,
    pub identity: [u8; 32],
    pub sim_build: String,
    /// The version of the game. It breaks if it hears something that came later.
    pub protocol: u16,
    /// Who knows what came with each version.
    pub dialect: Dialect,
}

impl Player {
    pub fn new(name: &str) -> Player {
        Player {
            key: SigningKey::from_bytes(&rand::random()),
            name: name.into(),
            identity: [7; 32],
            sim_build: "fake".into(),
            protocol: PROTOCOL_VERSION,
            dialect: Dialect::default(),
        }
    }

    pub fn hello(&self) -> Hello {
        Hello {
            protocol: self.protocol,
            sim_build: self.sim_build.clone(),
            public_key: self.key.verifying_key().to_bytes(),
            name: self.name.clone(),
        }
    }

    pub fn sign(&self, nonce: &[u8; 32]) -> ClientMessage {
        let transcript = auth_transcript(nonce, &self.identity, &self.key.verifying_key().to_bytes());
        let signature = self.key.sign(&transcript).to_bytes();
        let half = |bytes: &[u8]| <[u8; 32]>::try_from(bytes).expect("half of 64");
        ClientMessage::Auth { signature: (half(&signature[..32]), half(&signature[32..])) }
    }

    /// The whole login until `SyncDone`. The error is what the server said before closing.
    pub async fn connect(&self, connection: Connection, copy: Copy) -> Result<TestClient, Option<GoodbyeReason>> {
        let mut client = TestClient {
            connection,
            protocol: self.protocol,
            dialect: self.dialect,
            account: 0,
            cities: Vec::new(),
            slots: BTreeMap::new(),
            world_cities: BTreeMap::new(),
            other_updates: Vec::new(),
            is_synced: false,
            mirror: Mirror::new(copy),
            replies: HashMap::new(),
            refused: Vec::new(),
            closed: Vec::new(),
            notices: Vec::new(),
            away: Vec::new(),
            chat: Vec::new(),
            pongs: Vec::new(),
            goodbye: None,
            next_number: 1,
            pinged: Instant::now(),
        };
        client.send(&ClientMessage::Hello(self.hello()));
        loop {
            match client.receive().await {
                Ok(Some(ServerMessage::Challenge { nonce, .. })) => client.send(&self.sign(&nonce)),
                Ok(Some(ServerMessage::Welcome(Welcome { account, cities, .. }))) => {
                    client.account = account;
                    client.cities = cities;
                }
                Ok(Some(_)) if client.is_synced => return Ok(client),
                Ok(Some(_)) => {}
                Ok(None) => return Err(client.goodbye),
                Err(error) => panic!("login: {error:#}"),
            }
        }
    }
}

pub struct TestClient {
    connection: Connection,
    protocol: u16,
    dialect: Dialect,
    pub account: AccountId,
    pub cities: Vec<CityId>,
    pub slots: BTreeMap<SlotId, Slot>,
    pub world_cities: BTreeMap<CityId, City>,
    pub other_updates: Vec<WorldUpdate>,
    pub is_synced: bool,
    pub mirror: Mirror,
    replies: HashMap<u32, Result<ReplyValue, RequestError>>,
    pub refused: Vec<(u32, RequestError)>,
    pub closed: Vec<(StreamKey, CloseReason)>,
    pub notices: Vec<Notice>,
    pub away: Vec<Away>,
    pub chat: Vec<(String, String)>,
    pub pongs: Vec<u32>,
    pub goodbye: Option<GoodbyeReason>,
    next_number: u32,
    pinged: Instant,
}

impl TestClient {
    pub fn send(&self, message: &ClientMessage) {
        let _ = self.connection.sender.send(encode(message));
    }

    pub fn send_raw(&self, bytes: Vec<u8>) {
        let _ = self.connection.sender.send(bytes);
    }

    pub fn send_bulk(&self, data: Vec<u8>) {
        let _ = self.connection.sender.send_bulk(1, data);
    }

    /// Reads until the connection ends, and returns what the server said last.
    pub async fn end(&mut self) -> Result<Option<GoodbyeReason>> {
        while self.receive().await?.is_some() {}
        Ok(self.goodbye)
    }

    pub fn is_closed(&self) -> bool {
        self.connection.sender.is_closed()
    }

    pub fn close(&self) {
        self.connection.sender.close();
    }

    /// Handles the next message and returns it. `None` when the connection is over. Fails if the server breaks a rule.
    pub async fn receive(&mut self) -> Result<Option<ServerMessage>> {
        let mut quiet = Duration::ZERO;
        let incoming = loop {
            if self.pinged.elapsed() >= PING_INTERVAL {
                self.pinged = Instant::now();
                self.send(&ClientMessage::Ping { nonce: STILL_HERE });
            }
            match tokio::time::timeout(PING_INTERVAL, self.connection.receiver.recv()).await {
                Ok(incoming) => break incoming,
                Err(_) => quiet += PING_INTERVAL,
            }
            ensure!(quiet < PATIENCE, "the server says nothing");
        };
        let message = match incoming {
            None => return Ok(None),
            Some(Incoming::Bulk { id, data }) => {
                for (tick, hash) in self.mirror.on_bulk(id, &data).await? {
                    self.send(&ClientMessage::HashReport { tick, hash });
                }
                return Box::pin(self.receive()).await;
            }
            Some(Incoming::Control(bytes)) => decode::<ServerMessage>(&bytes).context("message of the server")?,
        };
        // a game cannot read what came after it, and has to leave
        ensure!(self.dialect.is_known(&message, self.protocol), "too new for version {}: {message:?}", self.protocol);
        match message.clone() {
            ServerMessage::Goodbye { reason, .. } => self.goodbye = Some(reason),
            ServerMessage::Reply { request, result } => {
                ensure!(self.replies.insert(request, result).is_none(), "two answers for request {request}");
            }
            ServerMessage::SnapshotComing { stream, tick, bulk } => self.mirror.expect(stream, tick, bulk),
            ServerMessage::Turn(turn) => {
                if let Some((tick, hash)) = self.mirror.on_turn(turn).await? {
                    self.send(&ClientMessage::HashReport { tick, hash });
                }
            }
            ServerMessage::CommandRefused { seq, reason } => self.refused.push((seq, reason)),
            ServerMessage::StreamClosed { stream, reason } => {
                self.closed.push((stream, reason));
                if self.mirror.stream == Some(stream) {
                    self.mirror.stream = None;
                    self.mirror.is_live = false;
                }
            }
            ServerMessage::World(updates) => {
                for update in updates {
                    match update {
                        WorldUpdate::Slot(slot) => drop(self.slots.insert(slot.id, slot)),
                        WorldUpdate::City(city) => drop(self.world_cities.insert(city.id, city)),
                        WorldUpdate::SyncDone => self.is_synced = true,
                        other => self.other_updates.push(other),
                    }
                }
            }
            ServerMessage::Notice(notice) => self.notices.push(notice),
            ServerMessage::Away(away) => self.away.push(away),
            ServerMessage::Chat { from, text, .. } => self.chat.push((from, text)),
            ServerMessage::Pong { nonce, .. } => {
                if nonce != STILL_HERE {
                    self.pongs.push(nonce);
                }
            }
            ServerMessage::Challenge { .. } | ServerMessage::Welcome(_) => {}
        }
        Ok(Some(message))
    }

    /// Handles messages until something is true.
    pub async fn until(&mut self, what: &str, mut done: impl FnMut(&TestClient) -> bool) -> Result<()> {
        let started = Instant::now();
        while !done(self) {
            ensure!(started.elapsed() < PATIENCE, "waiting for {what}: too long");
            let message = self.receive().await.with_context(|| format!("waiting for {what}"))?;
            if message.is_none() {
                return Err(Gone(self.goodbye)).with_context(|| format!("waiting for {what}"));
            }
        }
        Ok(())
    }

    pub async fn request(
        &mut self,
        message: impl FnOnce(u32) -> ClientMessage,
    ) -> Result<Result<ReplyValue, RequestError>> {
        let number = self.next_number;
        self.next_number += 1;
        self.send(&message(number));
        self.until("an answer", |client| client.replies.contains_key(&number)).await?;
        Ok(self.replies.remove(&number).expect("just seen"))
    }

    pub async fn found_city(&mut self, slot: SlotId, name: &str) -> Result<CityId> {
        let name = name.to_owned();
        match self.request(|request| ClientMessage::FoundCity { request, slot, name }).await? {
            Ok(ReplyValue::CityFounded(city)) => {
                self.cities.push(city);
                Ok(city)
            }
            other => bail!("founding: {other:?}"),
        }
    }

    /// Enters a city and waits until the copy is live.
    pub async fn enter(&mut self, key: StreamKey) -> Result<()> {
        let before = self.mirror.snapshots;
        let reply = self
            .request(|request| match key {
                StreamKey::City(city) => ClientMessage::EnterCity { request, city },
                StreamKey::Battle(battle) => ClientMessage::EnterBattle { request, battle },
            })
            .await?;
        ensure!(reply == Ok(ReplyValue::Done), "entering {key:?}: {reply:?}");
        self.until("the snapshot", |client| client.mirror.is_live && client.mirror.snapshots > before).await
    }

    /// Returns its number.
    pub fn command(&mut self, kind: u16, args: impl Into<Vec<i32>>) -> u32 {
        let seq = self.next_number;
        self.next_number += 1;
        // the faction is wrong on purpose: the server decides
        self.send(&ClientMessage::Command { seq, input: SimInput::new(kind, 99, args) });
        seq
    }

    /// Follows the turns for some ticks.
    pub async fn follow(&mut self, ticks: u32) -> Result<()> {
        let mut last = self.mirror.tick;
        let mut seen = 0;
        self.until("the ticks", |client| {
            seen += client.mirror.tick.saturating_sub(last);
            last = client.mirror.tick;
            seen >= ticks
        })
        .await
    }
}
