//! The side of the main thread: everything that the functions of `net.h` read and do.

use crate::abi::{
    BlockadeEndCode, CloseCode, CnAlliance, CnAway, CnBattle, CnBlockade, CnCity, CnGarrison, CnGoals, CnGovernor,
    CnHelper, CnLootLeft, CnMarch, CnMessage, CnMissed, CnMonument, CnNews, CnOrder, CnOutside, CnPanel, CnPanelButton,
    CnPanelPart, CnPrice, CnPricePoint, CnRequestsState, CnRomanRequest, CnRomePart, CnRomeQuota, CnRuleLimits,
    CnShipment, CnSlot, CnSociety, CnStanding, CnStats, CnTitle, CnTradeRule, CnTribute, CnWork, CnWorkBoon,
    CnWorkNeed, ErrorCode, EventType, HelpEndCode, HelpEvent, Language, MissionCode, ReplyCode, State, SIDE_BUY,
    SIDE_SELL,
};
use crate::address::Address;
use crate::clock::Clock;
use crate::goals;
use crate::keys::{KnownServers, PlayerKey};
use crate::market;
use crate::network::{self, Command, Context, Update, UpdateKind};
use crate::panels;
use crate::playback::{self, News, Playback};
use crate::queue::{queue, QueueReceiver};
use crate::society::conversation;
use crate::text::{shorten, truncate};
use crate::works;
use crate::world::World;
use claudius_protocol::*;
use claudius_transport::{fingerprint, ConnectOptions, Sender};
use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Requests without an answer. The game does not get there unless something is wrong.
const MAX_PENDING: usize = 1024;
/// The game polls until there is nothing else, so a talkative server could stop it. After this it goes on next frame.
const MAX_EVENTS_PER_FRAME: u32 = 1000;
const MAX_TIME_PER_FRAME: Duration = Duration::from_millis(50);
const MAX_FORMATIONS: usize = 20;
const MAX_ERROR_TEXT: usize = 300;

#[derive(Clone, Debug)]
pub struct Settings {
    /// For the player's key and the known servers.
    pub data_dir: PathBuf,
    pub sim_build: String,
    pub timing: Timing,
    pub dialect: Dialect,
}

#[derive(Clone, Debug)]
pub struct Timing {
    pub connect: ConnectOptions,
    /// The wait doubles every time, from the first to the longest.
    pub first_retry: Duration,
    pub max_retry: Duration,
    /// A lost connection is tried again for this long.
    pub give_up_after: Duration,
    /// A connection that lasted this long was a good one.
    pub stable_after: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            connect: ConnectOptions::default(),
            first_retry: Duration::from_millis(500),
            max_retry: Duration::from_secs(15),
            give_up_after: Duration::from_secs(5 * 60),
            stable_after: Duration::from_secs(30),
        }
    }
}

/// `cn_event`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub kind: EventType,
    pub request: i32,
    pub value: i32,
    pub resource: i32,
    pub side: i32,
    /// Another number, see `net.h`.
    pub extra: i32,
    pub id: i64,
    pub city: i64,
    pub time: i64,
    pub data: Vec<u8>,
    pub name: String,
    pub text: String,
}

impl Event {
    pub(crate) fn new(kind: EventType) -> Self {
        Event {
            kind,
            request: 0,
            value: 0,
            resource: 0,
            side: 0,
            extra: 0,
            id: 0,
            city: 0,
            time: 0,
            data: Vec::new(),
            name: String::new(),
            text: String::new(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pending {
    /// The player waits for the answer.
    Asked,
    Enter,
    /// We came back after losing the connection: the player did not ask for anything.
    Return,
    /// The messages of a conversation. Nobody waits for the answer.
    Read,
}

struct Link {
    sender: Sender,
    /// In which the server and we talk. It may be older than ours.
    version: u16,
    is_quic: bool,
    commands: u32,
}

pub struct Client {
    commands: mpsc::UnboundedSender<Command>,
    updates: QueueReceiver<Update>,
    thread: Option<std::thread::JoinHandle<()>>,
    dialect: Dialect,
    session: u32,

    state: State,
    error: ErrorCode,
    fingerprint: String,
    server_name: String,
    link: Option<Link>,
    clock: Clock,
    round_trip: Duration,

    world: World,
    /// The one that is being received at login. The old one is shown until it is complete.
    next_world: Option<World>,
    /// It belongs to another server. The lists may only change in the next poll.
    is_world_old: bool,
    playback: Playback,
    pending: BTreeMap<i32, Pending>,
    last_request: i32,

    /// What the server told about the last absence.
    away: Option<CnAway>,
    missed: Vec<CnMissed>,

    events: VecDeque<Event>,
    world_changed: bool,
    frame: Option<(Instant, u32)>,
}

impl Client {
    pub fn new(settings: Settings) -> io::Result<Self> {
        std::fs::create_dir_all(&settings.data_dir)?;
        let player = PlayerKey::load_or_create(&settings.data_dir.join("player.key"))?;
        let known = KnownServers::load(settings.data_dir.join("known_servers"))?;
        let clock = Clock::new();
        let (updates, receiver) = queue();
        let dialect = settings.dialect;
        let context = Arc::new(Context {
            settings,
            player,
            known: Mutex::new(known),
            updates,
            start: clock.start(),
            sender: Mutex::new(None),
        });
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        let (commands, command_receiver) = mpsc::unbounded_channel();
        let thread = std::thread::Builder::new().name("claudius-net".into()).spawn(move || {
            runtime.block_on(network::run(context, command_receiver));
            // a name being resolved cannot be interrupted, and it does not matter
            runtime.shutdown_background();
        })?;
        Ok(Client {
            commands,
            updates: receiver,
            thread: Some(thread),
            dialect,
            session: 0,
            state: State::Offline,
            error: ErrorCode::None,
            fingerprint: String::new(),
            server_name: String::new(),
            link: None,
            clock,
            round_trip: Duration::ZERO,
            world: World::new(0),
            next_world: None,
            is_world_old: false,
            playback: Playback::new(),
            pending: BTreeMap::new(),
            last_request: 0,
            away: None,
            missed: Vec::new(),
            events: VecDeque::new(),
            world_changed: false,
            frame: None,
        })
    }

    // ---------------------------------------------------------------- connection

    pub fn connect(&mut self, address: &str, name: &str) {
        self.leave_server();
        // so that every attempt has its events, even if it ends as the one before
        self.state = State::Offline;
        self.playback.desyncs = 0;
        self.is_world_old = true;
        self.server_name.clear();
        self.fingerprint.clear();
        let Some(address) = Address::parse(address) else {
            self.fail(ErrorCode::BadAddress, truncate(address, 100).to_owned());
            return;
        };
        self.set_state(State::Connecting);
        // the server refuses the whole message if the name is longer
        let name = truncate(name.trim(), MAX_NAME * 4).to_owned();
        if self.commands.send(Command::Connect { session: self.session, address, name }).is_err() {
            self.fail(ErrorCode::Lost, "the network thread is gone".into());
        }
    }

    pub fn disconnect(&mut self) {
        self.leave_server();
        self.set_state(State::Offline);
    }

    fn leave_server(&mut self) {
        self.session = self.session.wrapping_add(1);
        // every request has its answer, wherever the player goes
        self.events.retain(|event| event.kind == EventType::Reply);
        self.link_lost();
        self.playback.forget();
        self.error = ErrorCode::None;
        let _ = self.commands.send(Command::Disconnect);
    }

    pub fn confirm_server(&mut self, accept: bool) {
        if self.state != State::ConfirmServer {
            return;
        }
        if accept {
            self.set_state(State::Connecting);
            let _ = self.commands.send(Command::Confirm);
        } else {
            self.disconnect();
        }
    }

    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    pub fn server_name(&self) -> &str {
        &self.server_name
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn error(&self) -> ErrorCode {
        self.error
    }

    pub fn stats(&self) -> CnStats {
        CnStats {
            rtt_ms: self.round_trip.as_millis().try_into().unwrap_or(i32::MAX),
            is_quic: self.link.as_ref().is_some_and(|link| link.is_quic).into(),
            buffered_ticks: self.playback.buffered().try_into().unwrap_or(i32::MAX),
            desyncs: self.playback.desyncs,
        }
    }

    /// Hashes of the server that were compared with ours since the program started.
    pub fn hashes_compared(&self) -> u32 {
        self.playback.compared
    }

    pub fn server_time(&mut self) -> Millis {
        self.clock.now()
    }

    fn set_state(&mut self, state: State) {
        self.set_state_with(state, String::new());
    }

    fn set_state_with(&mut self, state: State, text: String) {
        if self.state != state {
            self.state = state;
            self.events.push_back(Event { value: state as i32, text, ..Event::new(EventType::StateChanged) });
        }
    }

    fn fail(&mut self, error: ErrorCode, detail: String) {
        self.link_lost();
        self.playback.forget();
        self.error = error;
        self.set_state_with(State::Failed, shorten(detail, MAX_ERROR_TEXT));
    }

    fn link_lost(&mut self) {
        if let Some(link) = self.link.take() {
            link.sender.close();
        }
        self.next_world = None;
        self.playback.connection_lost();
        // nobody will answer them
        for (request, pending) in std::mem::take(&mut self.pending) {
            if pending == Pending::Enter {
                // told that it failed, so it must not happen later
                self.playback.forget();
            }
            if !matches!(pending, Pending::Return | Pending::Read) {
                self.reply(request, ReplyCode::Internal, 0);
            }
        }
    }

    // ---------------------------------------------------------------- events

    /// Next event, `None` if there is nothing else for this frame.
    pub fn poll(&mut self) -> Option<Event> {
        let now = Instant::now();
        let (start, count) = self.frame.unwrap_or((now, 0));
        if count >= MAX_EVENTS_PER_FRAME || (count > 0 && now - start > MAX_TIME_PER_FRAME) {
            self.frame = None;
            return None;
        }
        let event = self.next_event(start);
        self.frame = event.is_some().then_some((start, count + 1));
        event
    }

    fn next_event(&mut self, start: Instant) -> Option<Event> {
        if std::mem::take(&mut self.is_world_old) {
            self.world = World::new(0);
            self.world_changed = true;
        }
        loop {
            if self.state == State::Online {
                self.playback.check(Instant::now());
            }
            self.follow_playback();
            self.ask_for_messages();
            if let Some(event) = self.events.pop_front() {
                return Some(event);
            }
            if start.elapsed() > MAX_TIME_PER_FRAME {
                break;
            }
            let Some(update) = self.updates.try_recv() else { break };
            if update.session == self.session {
                self.update(update.kind);
            }
        }
        std::mem::take(&mut self.world_changed).then(|| Event::new(EventType::WorldChanged))
    }

    fn update(&mut self, update: UpdateKind) {
        match update {
            UpdateKind::Connecting => self.set_state(State::Connecting),
            UpdateKind::ConfirmServer { spki_sha256 } => {
                self.fingerprint = fingerprint(&spki_sha256);
                self.set_state(State::ConfirmServer);
            }
            UpdateKind::LoggingIn => self.set_state(State::LoggingIn),
            UpdateKind::Welcome { welcome, sender, version, is_quic } => {
                self.server_name = shorten(welcome.server_name, crate::abi::NAME_SIZE - 1);
                self.next_world = Some(World::new(welcome.account));
                self.link = Some(Link { sender, version, is_quic, commands: 0 });
            }
            UpdateKind::Message(message) => self.message(message),
            UpdateKind::Snapshot { bulk, data } => self.playback.snapshot(bulk, data, Instant::now()),
            UpdateKind::Clock { offset, round_trip } => {
                self.clock.set(offset);
                self.round_trip = round_trip;
            }
            UpdateKind::Lost => {
                self.link_lost();
                self.set_state(State::Connecting);
            }
            UpdateKind::Failed { error, detail } => self.fail(error, detail),
        }
    }

    fn message(&mut self, message: ServerMessage) {
        let now = Instant::now();
        match message {
            ServerMessage::World(updates) => self.world_updates(updates),
            ServerMessage::Turn(turn) => self.playback.turn(turn, now),
            ServerMessage::SnapshotComing { stream, tick, bulk } => {
                self.playback.snapshot_coming(stream, tick, bulk, now);
            }
            ServerMessage::StreamClosed { stream, reason } => self.playback.stream_closed(stream, reason),
            ServerMessage::Reply { request, result } => self.answer(request, result),
            ServerMessage::CommandRefused { seq, reason } => {
                let request = i32::try_from(seq).unwrap_or(0);
                let value = ReplyCode::from(reason) as i32;
                self.events.push_back(Event { request, value, ..Event::new(EventType::CommandRefused) });
            }
            ServerMessage::Chat { from, text, at } => {
                // those that come before the empire is complete were said while nobody was here
                let is_old = self.next_world.is_some();
                let world = self.next_world.as_ref().unwrap_or(&self.world);
                if !world.society.is_silenced(&from) {
                    let event = Event::new(EventType::Chat);
                    self.events.push_back(Event { name: from, text, time: at, value: is_old.into(), ..event });
                }
            }
            ServerMessage::Notice(notice) => {
                if let Notice::BattleOver { battle, outcome, .. } = &notice {
                    self.world.battle_over(*battle, outcome);
                    self.world_changed = true;
                }
                let event = match notice {
                    Notice::Society(notice) => Some(self.world.society_event(notice)),
                    other => notice_event(other),
                };
                self.events.extend(event);
            }
            ServerMessage::Away(away) => {
                self.missed = away.missed.iter().map(c_missed).collect();
                self.away = Some(CnAway {
                    city: away.city,
                    since: away.since.unwrap_or(0),
                    tick: away.tick,
                    population: away.population,
                    treasury: away.treasury,
                });
                self.events.push_back(Event { city: away.city, ..Event::new(EventType::Away) });
            }
            // of the login and of the clock, seen by the network thread
            ServerMessage::Challenge { .. }
            | ServerMessage::Welcome(_)
            | ServerMessage::Goodbye { .. }
            | ServerMessage::Pong { .. } => {}
        }
    }

    fn world_updates(&mut self, updates: Vec<WorldUpdate>) {
        for update in updates {
            if update == WorldUpdate::SyncDone {
                if let Some(world) = self.next_world.take() {
                    self.world = world;
                    self.set_state(State::Online);
                    self.playback.connected(Instant::now());
                    self.follow_playback_as(Pending::Return);
                }
            } else {
                if let (WorldUpdate::News(news), None) = (&update, &self.next_world) {
                    self.events.push_back(market::news_event(news));
                }
                if let WorldUpdate::Panel(sealed) = &update {
                    self.events.extend(panels::ignored_event(sealed));
                }
                self.next_world.as_mut().unwrap_or(&mut self.world).apply(update);
            }
        }
        self.world_changed |= self.next_world.is_none();
    }

    fn answer(&mut self, request: u32, result: Result<ReplyValue, RequestError>) {
        let Some((request, pending)) = i32::try_from(request).ok().and_then(|r| self.pending.remove_entry(&r)) else {
            return;
        };
        let (code, id) = match result {
            Ok(ReplyValue::Done) => (ReplyCode::Ok, 0),
            Ok(ReplyValue::CityFounded(id) | ReplyValue::OrderPlaced(id) | ReplyValue::MarchSent(id)) => {
                (ReplyCode::Ok, id)
            }
            Err(error) => (error.into(), 0),
        };
        if pending == Pending::Read {
            return;
        }
        // an answer about a place that the player already changed for another
        let is_entering = self.pending.values().any(|other| matches!(other, Pending::Enter | Pending::Return));
        let is_current = self.playback.stream().is_some() && !is_entering;
        if pending != Pending::Asked && code != ReplyCode::Ok && is_current {
            let siege = match self.playback.stream() {
                Some(StreamKey::City(city)) if code == ReplyCode::Besieged => self.world.siege_of(city),
                _ => None,
            };
            self.playback.forget();
            // if this was a change of city, for the server we are still in the old one
            self.send(&ClientMessage::LeaveCity);
            if pending == Pending::Return {
                let value = if siege.is_some() { CloseCode::Besieged } else { CloseCode::ServerError };
                let id = siege.unwrap_or(0);
                self.events.push_back(Event { value: value as i32, id, ..Event::new(EventType::StreamClosed) });
            }
        }
        if pending != Pending::Return {
            self.reply(request, code, id);
        }
    }

    fn reply(&mut self, request: i32, code: ReplyCode, id: i64) {
        self.events.push_back(Event { request, value: code as i32, id, ..Event::new(EventType::Reply) });
    }

    // ---------------------------------------------------------------- the city or battle being played

    pub fn enter(&mut self, stream: StreamKey) -> i32 {
        if self.state != State::Online {
            return self.refuse(ReplyCode::Internal);
        }
        // what was not told yet about the old place would be taken as something of the new one
        self.events.retain(|event| !matches!(event.kind, EventType::Snapshot | EventType::StreamClosed));
        self.playback.enter(stream, Instant::now());
        self.follow_playback_as(Pending::Enter)
    }

    pub fn leave(&mut self) {
        self.events.retain(|event| event.kind != EventType::Snapshot);
        self.playback.leave();
        self.follow_playback();
    }

    pub fn snapshot_loaded(&mut self, ok: bool, tick: u32) {
        self.playback.loaded(ok, tick, Instant::now());
        self.follow_playback();
    }

    /// Whether the server would hear a command now.
    pub fn can_send_input(&self) -> bool {
        self.link.is_some() && self.playback.is_playing()
    }

    pub fn send_input(&mut self, input: SimInput) {
        let link = self.link.as_mut().filter(|_| self.playback.is_playing());
        let Some(link) = link.filter(|_| input.args.len() <= MAX_ARGS) else {
            let value = ReplyCode::NotInCity as i32;
            self.events.push_back(Event { value, ..Event::new(EventType::CommandRefused) });
            return;
        };
        link.commands += 1;
        let seq = link.commands;
        self.send(&ClientMessage::Command { seq, input });
    }

    pub fn can_step(&self, next_tick: u32) -> bool {
        self.playback.can_step(next_tick)
    }

    pub fn next_input(&mut self, tick: u32) -> Option<SimInput> {
        self.playback.next_input(tick)
    }

    pub fn tick_done(&mut self, tick: u32) -> bool {
        self.playback.tick_done(tick)
    }

    pub fn report_hash(&mut self, tick: u32, hash: u64) {
        self.playback.report_hash(tick, hash, Instant::now());
        self.follow_playback();
    }

    fn follow_playback(&mut self) {
        self.follow_playback_as(Pending::Return);
    }

    /// Sends what the playback wants to say, and tells its news. Returns the number of the request to enter, if any.
    fn follow_playback_as(&mut self, enter: Pending) -> i32 {
        let mut number = 0;
        for request in std::mem::take(&mut self.playback.requests) {
            match request {
                playback::Request::Enter(stream) => {
                    number = self.new_request();
                    self.pending.insert(number, enter);
                    let request = number as u32;
                    self.send(&match stream {
                        StreamKey::City(city) => ClientMessage::EnterCity { request, city },
                        StreamKey::Battle(battle) => ClientMessage::EnterBattle { request, battle },
                    });
                }
                playback::Request::Leave => self.send(&ClientMessage::LeaveCity),
                playback::Request::Resync => self.send(&ClientMessage::Resync),
                playback::Request::Hash { tick, hash } => self.send(&ClientMessage::HashReport { tick, hash }),
            }
        }
        for news in std::mem::take(&mut self.playback.news) {
            self.events.push_back(match news {
                News::Snapshot { stream, data } => {
                    let (id, value) = match stream {
                        StreamKey::City(id) => (id, 0),
                        StreamKey::Battle(id) => (id, 1),
                    };
                    Event { id, value, data, ..Event::new(EventType::Snapshot) }
                }
                News::Closed { reason, battle } => {
                    Event { value: reason as i32, id: battle, ..Event::new(EventType::StreamClosed) }
                }
            });
        }
        number
    }

    // ---------------------------------------------------------------- the empire

    pub fn slots(&mut self) -> &[CnSlot] {
        self.world.slots()
    }

    pub fn cities(&mut self) -> &[CnCity] {
        self.world.cities()
    }

    pub fn orders(&mut self) -> &[CnOrder] {
        self.world.orders()
    }

    pub fn shipments(&mut self) -> &[CnShipment] {
        self.world.shipments()
    }

    pub fn marches(&mut self) -> &[CnMarch] {
        self.world.marches()
    }

    pub fn battles(&mut self) -> &[CnBattle] {
        self.world.battles()
    }

    pub fn helper_count(&self, battle: BattleId) -> usize {
        self.world.helper_count(battle)
    }

    pub fn helper(&self, battle: BattleId, index: usize) -> Option<CnHelper> {
        self.world.helper(battle, index)
    }

    pub fn rome(&mut self) -> &[CnRomeQuota] {
        self.world.rome()
    }

    pub fn rome_part(&self, city: i64, resource: i32) -> Option<CnRomePart> {
        self.world.rome_part(city, resource)
    }

    pub fn tributes(&mut self) -> &[CnTribute] {
        self.world.tributes()
    }

    pub fn away(&self) -> Option<CnAway> {
        self.away
    }

    pub fn missed(&self) -> &[CnMissed] {
        &self.missed
    }

    pub fn blockades(&mut self) -> &[CnBlockade] {
        self.world.blockades()
    }

    pub fn prices(&self) -> &[CnPrice] {
        self.world.market.prices()
    }

    pub fn price_point(&self, resource: i32, index: usize) -> Option<CnPricePoint> {
        self.world.market.point(self::resource(resource)?, index)
    }

    pub fn news(&self) -> &[CnNews] {
        self.world.market.news()
    }

    pub fn outside(&self) -> &[CnOutside] {
        self.world.market.goods_outside()
    }

    pub fn trade_rules(&self) -> &[CnTradeRule] {
        self.world.trade_rules.rules()
    }

    pub fn rule_limits(&self, city: CityId) -> Option<CnRuleLimits> {
        self.world.trade_rules.limits_of(city)
    }

    /// Whether an order of the market was placed by a rule of the player.
    pub fn is_of_rule(&self, order: OrderId) -> bool {
        self.world.trade_rules.placed(order)
    }

    pub fn garrison(&self, strength: i32) -> Option<CnGarrison> {
        self.world.garrison(strength)
    }

    /// `None` if the next victory gives all the loot.
    pub fn loot_left(&mut self, city: CityId) -> Option<CnLootLeft> {
        let now = self.server_time();
        self.world.loot_left(city, now)
    }

    /// Denarii for each legion of a fleet, 0 if there is no such mission.
    pub fn fleet_cost(&self, mission: i32) -> i32 {
        fleet_mission(mission).map_or(0, |mission| self.world.fleet_cost(mission))
    }

    // ---------------------------------------------------------------- goals

    pub fn goals(&self) -> Option<CnGoals> {
        self.world.goals.season()
    }

    pub fn roman_requests(&self) -> &[CnRomanRequest] {
        self.world.goals.requests()
    }

    pub fn requests_state(&self, city: CityId) -> Option<CnRequestsState> {
        self.world.goals.state_of(city)
    }

    pub fn standings(&self) -> &[CnStanding] {
        self.world.goals.standings()
    }

    pub fn titles(&self) -> &[CnTitle] {
        self.world.goals.titles()
    }

    pub fn hall(&self) -> &[CnTitle] {
        self.world.goals.hall()
    }

    pub fn title_of(&self, city: CityId) -> Option<CnTitle> {
        self.world.title_of(city)
    }

    pub fn exchange_request(&mut self, id: RequestId) -> i32 {
        self.ask_goals(GoalRequest::Exchange { id })
    }

    pub fn ask_rankings(&mut self) -> i32 {
        self.ask_goals(GoalRequest::Rankings)
    }

    pub fn ask_hall(&mut self) -> i32 {
        self.ask_goals(GoalRequest::HallOfFame)
    }

    fn ask_goals(&mut self, what: GoalRequest) -> i32 {
        self.ask(Some(()), |request, ()| ClientMessage::Goals { request, what })
    }

    // ---------------------------------------------------------------- the great work

    pub fn work(&self) -> Option<CnWork> {
        self.world.works.work()
    }

    pub fn work_needs(&self) -> &[CnWorkNeed] {
        self.world.works.needs()
    }

    pub fn work_builders(&self) -> &[CnStanding] {
        self.world.works.builders()
    }

    pub fn work_boons(&self) -> &[CnWorkBoon] {
        self.world.works.boons()
    }

    pub fn monuments(&self) -> &[CnMonument] {
        self.world.works.monuments()
    }

    /// The resource 0 is denarii.
    pub fn give_to_work(&mut self, city: CityId, resource: i32, quantity: i32) -> i32 {
        let what = if resource == 0 { Some(0) } else { self::resource(resource) };
        self.ask(what, |request, resource| ClientMessage::Works {
            request,
            what: WorkRequest::Give { city, resource, quantity },
        })
    }

    // ---------------------------------------------------------------- the windows that the server describes

    pub fn panel_count(&self) -> usize {
        self.world.panels.count()
    }

    pub fn panel(&self, index: usize, language: Language) -> Option<CnPanel> {
        self.world.panels.panel(index, language)
    }

    pub fn panel_part(&self, panel: usize, index: usize, language: Language) -> Option<CnPanelPart> {
        self.world.panels.part(panel, index, language)
    }

    pub fn panel_button(&self, panel: usize, index: usize, language: Language) -> Option<CnPanelButton> {
        self.world.panels.button(panel, index, language)
    }

    pub fn press_panel_button(&mut self, panel: String, button: String, numbers: Vec<PanelNumber>) -> i32 {
        let is_name = |name: &str| (1..=MAX_PANEL_NAME).contains(&name.len());
        let is_good = is_name(&panel) && is_name(&button) && numbers.iter().all(|number| is_name(&number.name));
        let what = PanelRequest::Press { panel, button, numbers };
        let what = (is_good
            && matches!(&what, PanelRequest::Press { numbers, .. } if numbers.len() <= MAX_PANEL_NUMBERS))
        .then_some(what);
        self.ask(what, |request, what| ClientMessage::Panel { request, what })
    }

    // ---------------------------------------------------------------- requests

    pub fn found_city(&mut self, slot: SlotId, name: &str) -> i32 {
        let name = truncate(name.trim(), MAX_NAME * 4).to_owned();
        self.ask(Some(()), |request, ()| ClientMessage::FoundCity { request, slot, name })
    }

    pub fn place_order(&mut self, city: CityId, side: i32, resource: i32, quantity: i32, unit_price: i32) -> i32 {
        self.ask(goods(side, resource), |request, (side, resource)| ClientMessage::PlaceOrder {
            request,
            city,
            side,
            resource,
            quantity,
            unit_price,
        })
    }

    pub fn cancel_order(&mut self, order: OrderId) -> i32 {
        self.ask(Some(()), |request, ()| ClientMessage::CancelOrder { request, order })
    }

    pub fn set_trade_rule(&mut self, city: CityId, side: i32, resource: i32, unit_price: i32, amount: i32) -> i32 {
        self.ask(goods(side, resource), |request, (side, resource)| {
            let rule = TradeRule { resource, side, unit_price, amount };
            ClientMessage::TradeRules { request, what: RuleRequest::Set { city, rule } }
        })
    }

    pub fn remove_trade_rule(&mut self, city: CityId, resource: i32) -> i32 {
        self.ask(self::resource(resource), |request, resource| ClientMessage::TradeRules {
            request,
            what: RuleRequest::Remove { city, resource },
        })
    }

    /// `budget` is what all the rules of the city may spend in an hour.
    pub fn limit_trade_rules(&mut self, city: CityId, budget: i32, is_paused: bool) -> i32 {
        self.ask(Some(()), |request, ()| ClientMessage::TradeRules {
            request,
            what: RuleRequest::Limit { city, budget, is_paused },
        })
    }

    pub fn trade_with_rome(&mut self, city: CityId, side: i32, resource: i32, quantity: i32) -> i32 {
        self.ask(goods(side, resource), |request, (side, resource)| ClientMessage::TradeWithRome {
            request,
            city,
            side,
            resource,
            quantity,
        })
    }

    /// `demand` is a resource, or 0 for nothing but the loot.
    pub fn send_march(&mut self, from: CityId, to: CityId, formations: &[i32], demand: i32) -> i32 {
        let formations = (1..=MAX_FORMATIONS).contains(&formations.len()).then(|| formations.to_vec());
        let demand = if demand == 0 { Some(None) } else { resource(demand).map(Some) };
        self.ask(formations.zip(demand), |request, (formations, demand)| ClientMessage::SendMarch {
            request,
            from,
            to,
            formations,
            demand,
        })
    }

    pub fn send_fleet(&mut self, from: CityId, to: CityId, formations: &[i32], mission: i32) -> i32 {
        let formations = (1..=MAX_FORMATIONS).contains(&formations.len()).then(|| formations.to_vec());
        self.ask(formations.zip(fleet_mission(mission)), |request, (formations, mission)| ClientMessage::SendFleet {
            request,
            from,
            to,
            formations,
            mission,
        })
    }

    pub fn reinforce(&mut self, from: CityId, to: CityId, formations: &[i32]) -> i32 {
        let formations = (1..=MAX_FORMATIONS).contains(&formations.len()).then(|| formations.to_vec());
        self.ask(formations, |request, formations| ClientMessage::Reinforce { request, from, to, formations })
    }

    pub fn recall_march(&mut self, march: MarchId) -> i32 {
        self.ask(Some(()), |request, ()| ClientMessage::RecallMarch { request, march })
    }

    pub fn set_siege_window(&mut self, city: CityId, start_minute: i32) -> i32 {
        let start = u16::try_from(start_minute).ok().filter(|&minute| minute < 24 * 60);
        self.ask(start, |request, start_minute| ClientMessage::SetSiegeWindow { request, city, start_minute })
    }

    pub fn send_chat(&mut self, text: &str) {
        let text: String = text.trim().chars().filter(|c| !c.is_control()).take(MAX_CHAT).collect();
        if !text.is_empty() && self.state == State::Online {
            self.send(&ClientMessage::Chat { text });
        }
    }

    // ---------------------------------------------------------------- pacts, alliances and messages

    pub fn society(&mut self) -> CnSociety {
        let now = self.clock.now();
        self.world.society.summary(now)
    }

    pub fn governors(&mut self) -> &[CnGovernor] {
        self.world.governors()
    }

    pub fn governor(&mut self, account: AccountId) -> Option<CnGovernor> {
        self.world.governor(account)
    }

    pub fn governor_of(&mut self, city: CityId) -> Option<CnGovernor> {
        self.world.governor_of(city)
    }

    pub fn alliances(&mut self) -> &[CnAlliance] {
        self.world.alliances()
    }

    pub fn member_count(&self, alliance: AllianceId) -> usize {
        self.world.society.members(alliance).len()
    }

    pub fn member(&mut self, alliance: AllianceId, index: usize) -> Option<CnGovernor> {
        self.world.member(alliance, index)
    }

    /// `with` is an account, or 0 for the alliance.
    pub fn message_count(&self, with: i64) -> usize {
        conversation(with).map_or(0, |with| self.world.society.message_count(with))
    }

    pub fn message_get(&mut self, with: i64, index: usize) -> Option<CnMessage> {
        self.world.message(conversation(with)?, index)
    }

    pub fn see_messages(&mut self, with: i64) {
        if let Some(with) = conversation(with) {
            self.world.see(with);
        }
    }

    /// What the player looks at, and what the server has to know that they have seen.
    fn ask_for_messages(&mut self) {
        if self.state != State::Online || self.pending.len() >= MAX_PENDING {
            return;
        }
        for (with, known) in self.world.society.what_to_ask(Instant::now()) {
            let request = self.new_request();
            self.pending.insert(request, Pending::Read);
            let what = SocietyRequest::ReadMessages { with, known };
            self.send(&ClientMessage::Society { request: request as u32, what });
        }
    }

    pub fn ask_society(&mut self, what: SocietyRequest) -> i32 {
        self.ask(Some(what), |request, what| ClientMessage::Society { request, what })
    }

    pub fn found_alliance(&mut self, name: &str) -> i32 {
        let name = truncate(name.trim(), MAX_NAME * 4).to_owned();
        self.ask_society(SocietyRequest::FoundAlliance { name })
    }

    pub fn send_message(&mut self, with: i64, text: &str) -> i32 {
        let to = conversation(with).filter(|_| !text.trim().is_empty());
        let text = text.trim().chars().filter(|c| !c.is_control()).take(MAX_CHAT).collect();
        self.ask(to, |request, to| ClientMessage::Society { request, what: SocietyRequest::SendMessage { to, text } })
    }

    pub fn send_goods(&mut self, from: CityId, to: CityId, resource: i32, quantity: i32) -> i32 {
        self.ask(self::resource(resource), |request, resource| ClientMessage::Society {
            request,
            what: SocietyRequest::SendGoods { from, to, resource, quantity },
        })
    }

    /// `arguments` is `None` if the server would refuse them anyway.
    fn ask<A>(&mut self, arguments: Option<A>, message: impl FnOnce(u32, A) -> ClientMessage) -> i32 {
        let Some(arguments) = arguments else { return self.refuse(ReplyCode::Invalid) };
        if self.state != State::Online {
            return self.refuse(ReplyCode::Internal);
        }
        if self.pending.len() >= MAX_PENDING {
            return self.refuse(ReplyCode::RateLimited);
        }
        let request = self.new_request();
        let message = message(request as u32, arguments);
        if !self.is_known(&message) {
            self.reply(request, ReplyCode::RealmTooOld, 0);
            return request;
        }
        self.pending.insert(request, Pending::Asked);
        self.send(&message);
        request
    }

    /// Answers by ourselves, in the next poll as the server would.
    fn refuse(&mut self, code: ReplyCode) -> i32 {
        let request = self.new_request();
        self.reply(request, code, 0);
        request
    }

    fn new_request(&mut self) -> i32 {
        self.last_request = self.last_request.checked_add(1).unwrap_or(1);
        self.last_request
    }

    /// Whether the server is new enough to read it.
    fn is_known(&self, message: &ClientMessage) -> bool {
        self.link.as_ref().is_none_or(|link| self.dialect.is_known(message, link.version))
    }

    fn send(&mut self, message: &ClientMessage) {
        // a server that cannot read a message ends the connection
        if let Some(link) = self.link.as_ref().filter(|_| self.is_known(message)) {
            if link.sender.send(encode(message)).is_err() {
                // the network thread notices, and connects again
                link.sender.close();
            }
        }
    }
}

impl Drop for Client {
    /// Waits a little for what was said last.
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Shutdown);
        if let Some(thread) = self.thread.take() {
            let start = Instant::now();
            while !thread.is_finished() && start.elapsed() < Duration::from_secs(2) {
                std::thread::sleep(Duration::from_millis(2));
            }
            if thread.is_finished() {
                let _ = thread.join();
            }
        }
    }
}

fn goods(side: i32, resource: i32) -> Option<(Side, Resource)> {
    let side = match side {
        SIDE_BUY => Side::Buy,
        SIDE_SELL => Side::Sell,
        _ => return None,
    };
    Some((side, self::resource(resource)?))
}

/// Those by land are no missions for a fleet.
fn fleet_mission(mission: i32) -> Option<Mission> {
    [Mission::Blockade, Mission::Escort].into_iter().find(|known| MissionCode::from(*known) as i32 == mission)
}

fn resource(resource: i32) -> Option<Resource> {
    Resource::try_from(resource).ok().filter(|&r| r > 0 && usize::from(r) < MAX_RESOURCES)
}

fn c_missed(missed: &Missed) -> CnMissed {
    CnMissed {
        kind: missed.kind as i32,
        resource: missed.resource.into(),
        city: missed.city,
        battle: missed.battle,
        times: missed.times,
        quantity: missed.quantity,
        denarii: missed.denarii,
    }
}

fn help(kind: HelpEvent, id: i64, city: CityId, soldiers: i32) -> Event {
    Event { side: kind as i32, id, city, value: soldiers, ..Event::new(EventType::Help) }
}

/// `None` for those that need to know the empire.
fn notice_event(notice: Notice) -> Option<Event> {
    Some(match notice {
        Notice::ArmyApproaching { march, city, arrives, soldiers, mission } => {
            let kind = if mission == Mission::Siege { EventType::ArmyApproaching } else { EventType::FleetApproaching };
            Event { id: march, city, time: arrives, value: soldiers, ..Event::new(kind) }
        }
        Notice::SiegeStarted { battle, city } => Event { id: battle, city, ..Event::new(EventType::SiegeStarted) },
        Notice::BattleOver { battle, city, .. } => Event { id: battle, city, ..Event::new(EventType::BattleOver) },
        Notice::TradeDone { city, side, resource, quantity, unit_price } => Event {
            city,
            value: quantity,
            id: unit_price.into(),
            resource: resource.into(),
            side: if side == Side::Buy { SIDE_BUY } else { SIDE_SELL },
            ..Event::new(EventType::TradeDone)
        },
        Notice::WarehousesFull { city, resource, waiting } => {
            Event { city, resource: resource.into(), value: waiting, ..Event::new(EventType::WarehousesFull) }
        }
        Notice::ServerRestart { at } => Event { time: at, ..Event::new(EventType::ServerRestart) },
        Notice::TradeFailed { city, side, resource, quantity, reason } => Event {
            city,
            value: ReplyCode::from(reason) as i32,
            id: quantity.into(),
            resource: resource.into(),
            side: if side == Side::Buy { SIDE_BUY } else { SIDE_SELL },
            ..Event::new(EventType::TradeFailed)
        },
        Notice::ArmyTooSmall { march, city, soldiers, needed } => {
            Event { id: march, city, value: soldiers, extra: needed, ..Event::new(EventType::ArmyTooSmall) }
        }
        Notice::FleetUnpaid { march, city, denarii } => {
            Event { id: march, city, value: denarii, ..Event::new(EventType::FleetUnpaid) }
        }
        Notice::BlockadeStarted { blockade, port, ends, soldiers } => {
            Event { id: blockade, city: port, time: ends, value: soldiers, ..Event::new(EventType::BlockadeStarted) }
        }
        Notice::BlockadeOver { blockade, port, reason, captured } => Event {
            id: blockade,
            city: port,
            value: BlockadeEndCode::from(reason) as i32,
            extra: captured,
            ..Event::new(EventType::BlockadeOver)
        },
        Notice::CargoHeld { port, resource, held, captured, until } => Event {
            city: port,
            resource: resource.into(),
            value: held,
            extra: captured,
            time: until,
            ..Event::new(EventType::CargoHeld)
        },
        Notice::CargoLost { city, resource, lost, left } => {
            Event { city, resource: resource.into(), value: lost, extra: left, ..Event::new(EventType::CargoLost) }
        }
        Notice::CargoSacked { battle, city, lost, taken } => {
            Event { id: battle, city, value: lost, extra: taken, ..Event::new(EventType::CargoSacked) }
        }
        Notice::Prize { battle, city, denarii } => {
            Event { id: battle, city, value: denarii, ..Event::new(EventType::Prize) }
        }
        Notice::SeaBattle { port, won, losses, enemy_losses } => Event {
            city: port,
            value: won.into(),
            extra: losses,
            id: enemy_losses.into(),
            ..Event::new(EventType::SeaBattle)
        },
        Notice::HelpComing { from, city, soldiers, arrives, .. } => {
            Event { time: arrives, ..help(HelpEvent::Coming, from, city, soldiers) }
        }
        Notice::HelpArrived { from, city, soldiers, battle, .. } => {
            Event { extra: battle.is_some().into(), ..help(HelpEvent::Arrived, from, city, soldiers) }
        }
        Notice::HelpLeft { from, city, soldiers, reason, .. } => {
            Event { extra: HelpEndCode::from(reason) as i32, ..help(HelpEvent::Left, from, city, soldiers) }
        }
        Notice::GarrisonChanged { march, city, allied_soldiers } => {
            help(HelpEvent::Changed, march, city, allied_soldiers)
        }
        Notice::HelpFought { battle, city, won, soldiers, losses } => {
            let kind = if won { HelpEvent::Won } else { HelpEvent::Lost };
            Event { extra: losses, ..help(kind, battle, city, soldiers) }
        }
        Notice::Goals(notice) => goals::event(notice),
        Notice::Works(notice) => works::event(notice),
        Notice::Society(_) => return None,
    })
}
