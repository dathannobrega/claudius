//! A server that does what each test says, a player that plays, and a city that is easy to simulate.

#![allow(dead_code)]

#[path = "../../../transport/tests/common/mod.rs"]
pub mod common;

use claudius_net::abi::{EventType, ReplyCode, State};
use claudius_net::{Client, Event, Settings, Timing};
use claudius_protocol::*;
use claudius_transport::{ConnectOptions, Connection, Incoming};
use common::{soon, Server, TempDir};
use ring::signature::{UnparsedPublicKey, ED25519};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::time::sleep;

pub const BUILD: &str = "0123456789abcdef";
pub const ACCOUNT: AccountId = 1;
const NONCE: [u8; 32] = [9; 32];

pub fn timing() -> Timing {
    Timing {
        connect: ConnectOptions { timeout: Duration::from_secs(5), ..Default::default() },
        first_retry: Duration::from_millis(50),
        max_retry: Duration::from_millis(200),
        give_up_after: Duration::from_secs(2),
        stable_after: Duration::from_millis(100),
    }
}

/// The address that a server gives to its players, with its key.
pub fn invitation(server: &Server) -> String {
    let key: String = server.key.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("claudius://127.0.0.1:{}#spki={key}", server.addr().port())
}

// ---------------------------------------------------------------- the city

/// A city that is only a number.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ToySim {
    pub tick: u32,
    pub state: u64,
}

impl ToySim {
    pub fn apply(&mut self, input: &SimInput) {
        for value in [i32::from(input.kind), input.faction.into()].iter().chain(&input.args) {
            self.state = (self.state ^ *value as u32 as u64).wrapping_mul(0x0100_0000_01b3);
        }
    }

    pub fn step(&mut self) {
        self.tick += 1;
        self.state = self.state.rotate_left(7).wrapping_add(u64::from(self.tick));
    }

    pub fn hash(&self) -> u64 {
        self.state ^ 0x5555
    }

    pub fn save(&self) -> Vec<u8> {
        [&self.tick.to_le_bytes()[..], &self.state.to_le_bytes()].concat()
    }

    pub fn load(data: &[u8]) -> Option<Self> {
        let (tick, state) = data.split_at_checked(4)?;
        Some(ToySim {
            tick: u32::from_le_bytes(tick.try_into().ok()?),
            state: u64::from_le_bytes(state.try_into().ok()?),
        })
    }
}

/// The server's copy of a city, and what it has told about it.
pub struct Stage {
    pub key: StreamKey,
    pub sim: ToySim,
    pub bulk: u32,
    announced: Option<ToySim>,
}

impl Stage {
    pub fn announce_snapshot(&mut self, guest: &mut Guest) {
        guest.bulks += 1;
        self.bulk = guest.bulks;
        self.announced = Some(self.sim);
        guest.send(ServerMessage::SnapshotComing { stream: self.key, tick: self.sim.tick, bulk: self.bulk });
    }

    /// Of the moment when it was announced, or of now.
    pub fn send_snapshot(&mut self, guest: &mut Guest) {
        if self.announced.is_none() {
            self.announce_snapshot(guest);
        }
        let data = zstd::encode_all(&self.announced.take().unwrap().save()[..], 1).unwrap();
        guest.connection.sender.send_bulk(self.bulk, data).unwrap();
    }

    /// One turn with these inputs in its first tick.
    pub fn advance(&mut self, guest: &mut Guest, ticks: u32, inputs: &[SimInput]) {
        self.turn(guest, ticks, inputs, false);
    }

    pub fn advance_with_hash(&mut self, guest: &mut Guest, ticks: u32) {
        self.turn(guest, ticks, &[], true);
    }

    fn turn(&mut self, guest: &mut Guest, ticks: u32, inputs: &[SimInput], with_hash: bool) {
        let from = self.sim.tick + 1;
        let entries =
            inputs.iter().map(|input| TurnInput { tick: from, input: input.clone(), own_seq: None }).collect();
        inputs.iter().for_each(|input| self.sim.apply(input));
        (0..ticks).for_each(|_| self.sim.step());
        let hash = with_hash.then(|| (self.sim.tick, self.sim.hash()));
        guest.send(ServerMessage::Turn(Turn { from, until: self.sim.tick, inputs: entries, hash }));
    }
}

// ---------------------------------------------------------------- the server

/// A player, seen by the server.
pub struct Guest {
    pub connection: Connection,
    pub hello: Hello,
    pub bulks: u32,
    pub time_offset: Millis,
}

impl Guest {
    /// Up to `Welcome`, without the empire.
    pub async fn enter(server: &Server) -> Self {
        let mut guest = Guest::greet(server, PROTOCOL_VERSION).await;
        let second = soon(guest.connection.receiver.recv()).await;
        let Some(ClientMessage::Auth { signature: (a, b) }) = second.map(message) else {
            panic!("expected a signature")
        };
        let transcript = auth_transcript(&NONCE, &server.key, &guest.hello.public_key);
        UnparsedPublicKey::new(&ED25519, guest.hello.public_key)
            .verify(&transcript, &[a, b].concat())
            .expect("a good signature");
        let welcome = Welcome {
            account: ACCOUNT,
            name: "Marcus".into(),
            server_name: "Test empire".into(),
            server_time: guest.time(),
            cities: vec![],
        };
        guest.send(ServerMessage::Welcome(welcome));
        guest
    }

    /// The first words, by a server of some version.
    pub async fn greet(server: &Server, protocol: u16) -> Self {
        let mut connection = server.accept().await;
        let first = soon(connection.receiver.recv()).await;
        let Some(ClientMessage::Hello(hello)) = first.map(message) else { panic!("expected a hello") };
        connection.sender.send(encode(&ServerMessage::Challenge { nonce: NONCE, protocol })).unwrap();
        Guest { connection, hello, bulks: 0, time_offset: 0 }
    }

    pub async fn login(server: &Server) -> Self {
        let mut guest = Guest::enter(server).await;
        guest.world(vec![WorldUpdate::SyncDone]);
        guest
    }

    pub fn time(&self) -> Millis {
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as Millis + self.time_offset
    }

    pub fn send(&mut self, message: ServerMessage) {
        self.connection.sender.send(encode(&message)).unwrap();
    }

    pub fn world(&mut self, updates: Vec<WorldUpdate>) {
        self.send(ServerMessage::World(updates));
    }

    pub fn reply(&mut self, request: i32, result: Result<ReplyValue, RequestError>) {
        self.send(ServerMessage::Reply { request: request as u32, result });
    }

    /// Next message that is not a ping. Those are answered.
    pub async fn next(&mut self) -> ClientMessage {
        soon(self.last_words()).await.expect("the player is connected")
    }

    pub async fn last_words(&mut self) -> Option<ClientMessage> {
        loop {
            match message(self.connection.receiver.recv().await?) {
                ClientMessage::Ping { nonce } => {
                    let pong = ServerMessage::Pong { nonce, server_time: self.time() };
                    let _ = self.connection.sender.send(encode(&pong));
                }
                message => return Some(message),
            }
        }
    }

    /// Accepts that the player enters where it wants, which must be this place.
    pub async fn let_in(&mut self, key: StreamKey) -> Stage {
        self.let_in_at(key, ToySim { tick: 1000, state: 5 }).await
    }

    pub async fn let_in_at(&mut self, key: StreamKey, sim: ToySim) -> Stage {
        let (request, wanted) = match self.next().await {
            ClientMessage::EnterCity { request, city } => (request, StreamKey::City(city)),
            ClientMessage::EnterBattle { request, battle } => (request, StreamKey::Battle(battle)),
            other => panic!("expected to enter, got {other:?}"),
        };
        assert_eq!(wanted, key);
        self.reply(request as i32, Ok(ReplyValue::Done));
        let mut stage = Stage { key, sim, bulk: 0, announced: None };
        stage.announce_snapshot(self);
        stage
    }

    /// Ends without a goodbye.
    pub async fn vanish(self) {
        drop(self.connection);
    }
}

fn message(item: Incoming) -> ClientMessage {
    match item {
        Incoming::Control(bytes) => decode(&bytes).expect("a valid message"),
        Incoming::Bulk { .. } => panic!("players do not send bulk"),
    }
}

// ---------------------------------------------------------------- the player

pub struct Player {
    pub client: Client,
    /// Every state since the beginning.
    pub seen: Vec<State>,
    pub sim: ToySim,
    pub place: Option<StreamKey>,
    /// Events that nobody has asked for yet.
    waiting: Vec<Event>,
}

impl Player {
    pub fn new(dir: &TempDir) -> Self {
        Player::who_speaks(dir, Dialect::default())
    }

    pub fn who_speaks(dir: &TempDir, dialect: Dialect) -> Self {
        let settings = Settings { data_dir: dir.0.clone(), sim_build: BUILD.into(), timing: timing(), dialect };
        let client = Client::new(settings).unwrap();
        Player { client, seen: Vec::new(), sim: ToySim::default(), place: None, waiting: Vec::new() }
    }

    pub fn connect(&mut self, server: &Server, name: &str) {
        self.client.connect(&format!("127.0.0.1:{}", server.addr().port()), name);
    }

    /// What the game does in every frame.
    fn frame(&mut self) {
        while let Some(event) = self.client.poll() {
            match event.kind {
                EventType::StateChanged => self.seen.push(self.client.state()),
                EventType::Snapshot => {
                    let loaded = ToySim::load(&event.data);
                    self.sim = loaded.unwrap_or_default();
                    self.place = Some(match event.value {
                        0 => StreamKey::City(event.id),
                        _ => StreamKey::Battle(event.id),
                    });
                    self.client.snapshot_loaded(loaded.is_some(), self.sim.tick);
                }
                _ => {}
            }
            self.waiting.push(event);
        }
        while self.client.can_step(self.sim.tick + 1) {
            let tick = self.sim.tick + 1;
            while let Some(input) = self.client.next_input(tick) {
                self.sim.apply(&input);
            }
            self.sim.step();
            if self.client.tick_done(tick) {
                self.client.report_hash(tick, self.sim.hash());
            }
        }
    }

    pub async fn until(&mut self, kind: EventType) -> Event {
        self.find(&format!("{kind:?}"), |event| event.kind == kind).await
    }

    /// The event that announced the state.
    pub async fn state(&mut self, state: State) -> Event {
        let name = format!("{state:?}");
        self.find(&name, |event| event.kind == EventType::StateChanged && event.value == state as i32).await
    }

    pub async fn reply(&mut self, request: i32) -> (ReplyCode, i64) {
        let event = self.find("reply", |event| event.kind == EventType::Reply && event.request == request).await;
        let code = [
            ReplyCode::Ok,
            ReplyCode::Invalid,
            ReplyCode::NoGoods,
            ReplyCode::NoMoney,
            ReplyCode::Besieged,
            ReplyCode::Internal,
            ReplyCode::Truce,
            ReplyCode::CampFull,
            ReplyCode::RealmTooOld,
        ];
        (code.into_iter().find(|&code| code as i32 == event.value).expect("a code of these tests"), event.id)
    }

    async fn find(&mut self, name: &str, wanted: impl Fn(&Event) -> bool) -> Event {
        let start = Instant::now();
        loop {
            self.frame();
            if let Some(index) = self.waiting.iter().position(&wanted) {
                let event = self.waiting.remove(index);
                return event;
            }
            assert!(
                start.elapsed() < Duration::from_secs(15),
                "no {name}: {:?} {:?}",
                self.client.state(),
                self.waiting
            );
            sleep(Duration::from_millis(3)).await;
        }
    }

    pub fn has(&self, kind: EventType) -> bool {
        self.waiting.iter().any(|event| event.kind == kind)
    }

    pub async fn play_until(&mut self, tick: u32) {
        let start = Instant::now();
        while self.sim.tick != tick {
            self.frame();
            assert!(start.elapsed() < Duration::from_secs(15), "stopped at {} of {tick}", self.sim.tick);
            sleep(Duration::from_millis(3)).await;
        }
    }

    pub async fn poll_for(&mut self, ms: u64) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(ms) {
            self.frame();
            sleep(Duration::from_millis(3)).await;
        }
    }

    pub async fn poll_forever(&mut self) {
        loop {
            self.frame();
            self.waiting.clear();
            sleep(Duration::from_millis(3)).await;
        }
    }

    /// Nothing happens for some time, apart from changes that were already waiting.
    pub async fn quiet(&mut self, ms: u64) {
        self.frame();
        self.waiting.clear();
        self.poll_for(ms).await;
        self.waiting.retain(|event| event.kind != EventType::WorldChanged);
        assert_eq!(self.waiting, []);
    }
}

// ---------------------------------------------------------------- the empire

pub fn slot(id: SlotId, city: Option<CityId>) -> WorldUpdate {
    WorldUpdate::Slot(Slot { id, name: format!("Land {id}"), x: 10, y: 20, produces: vec![1, 7], coastal: true, city })
}

pub fn city(id: CityId, slot: SlotId, owner: AccountId) -> WorldUpdate {
    WorldUpdate::City(City {
        id,
        slot,
        name: format!("City {id}"),
        owner,
        owner_name: format!("Player {owner}"),
        population: 500,
        online: owner == ACCOUNT,
        shield_until: Some(123),
        siege_window_start: 1200,
        siege_window_minutes: 120,
        truce_until: None,
        blockade_soldiers: 10,
        neighbour: 0,
        allied_legions: 0,
        allied_soldiers: 0,
    })
}

pub fn order(id: OrderId, city: CityId, resource: Resource, unit_price: i32) -> WorldUpdate {
    WorldUpdate::Order(Order { id, city, side: Side::Sell, resource, remaining: 4, unit_price })
}

pub fn battle(id: BattleId, city: CityId) -> WorldUpdate {
    WorldUpdate::Battle(Battle {
        id,
        march: 1,
        attacker: 99,
        defender: ACCOUNT,
        city,
        started: 1,
        ends: 2,
        outcome: None,
        helpers: Vec::new(),
    })
}
