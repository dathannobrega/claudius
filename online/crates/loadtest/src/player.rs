//! One player: a client of the game that founds a city and follows it.

use crate::builder::{Builder, Gifts};
use crate::governor::Governor;
use crate::merchant::{Merchant, Trades};
use crate::simulation::Simulation;
use crate::warrior::{Warrior, Wars};
use crate::Options;
use anyhow::{bail, ensure, Context, Result};
use claudius_net::abi::{CloseCode, EventType, ReplyCode, State};
use claudius_net::{Client, Event, Settings, Timing};
use claudius_protocol::{CityId, Dialect, StreamKey, TICKS_PER_SECOND};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

/// How long anything may take before the player gives up.
const PATIENCE: Duration = Duration::from_secs(120);
/// Before asking again to enter somewhere: a city closes and opens some moments before and after its siege.
const BEFORE_ENTERING_AGAIN: Duration = Duration::from_millis(500);
/// As often as the game draws.
const FRAME: Duration = Duration::from_millis(16);
/// Where the envelope of a snapshot has its tick, see `src/online/sim.c`.
const TICK_IN_SNAPSHOT: std::ops::Range<usize> = 16..20;

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub is_mirror: bool,
    pub is_quic: bool,
    pub connected_in: Duration,
    pub founded_in: Duration,
    pub entered_in: Duration,
    pub followed_for: Duration,
    pub ticks: u64,
    /// The longest time in which nothing could be simulated.
    pub longest_wait: Duration,
    pub round_trip: i32,
    pub snapshots: u64,
    pub compared: u64,
    pub desyncs: u64,
    pub lost: u64,
    pub commands: u64,
    pub refused: u64,
    /// Commands of this player that came back in the turns, to be applied by every copy of the city.
    pub inputs: u64,
    pub trades: Trades,
    pub wars: Wars,
    pub gifts: Gifts,
}

pub struct Player {
    number: usize,
    name: String,
    server: String,
    client: Client,
    mirror: Option<Simulation>,
    tick: u32,
    last_step: Instant,
    governor: Governor,
    pause: Option<Duration>,
    last_command: Instant,
    merchant: Merchant,
    trade_pause: Option<Duration>,
    last_trade: Instant,
    warrior: Warrior,
    march_pause: Option<Duration>,
    last_march: Instant,
    builder: Builder,
    gift_pause: Option<Duration>,
    last_gift: Instant,
    /// The city or the battle that this player is in.
    place: Option<StreamKey>,
    /// The place where he asked to go, and the request.
    entering: Option<(i32, StreamKey)>,
    last_entry: Option<Instant>,
    report: Report,
}

impl Player {
    pub fn new(number: usize, options: &Options, sim_build: String) -> Result<Player> {
        let data_dir = std::path::absolute(&options.data)?.join(number.to_string());
        let is_mirror = number < options.mirrors;
        let mirror = is_mirror.then(|| Simulation::start(&options.worker, data_dir.join("simulation"))).transpose()?;
        let (timing, dialect) = (Timing::default(), Dialect::default());
        let client = Client::new(Settings { data_dir, sim_build, timing, dialect })?;
        Ok(Player {
            number,
            name: format!("{} {number}", options.name),
            server: options.server.clone(),
            client,
            mirror,
            tick: 0,
            last_step: Instant::now(),
            governor: Governor::new(number as u64 + 1),
            pause: (options.commands > 0.0).then(|| Duration::from_secs_f64(1.0 / options.commands)),
            last_command: Instant::now(),
            merchant: Merchant::new(number as u64 + 1),
            trade_pause: (options.orders > 0.0).then(|| Duration::from_secs_f64(1.0 / options.orders)),
            last_trade: Instant::now(),
            warrior: Warrior::new(number as u64 + 1),
            march_pause: (options.marches > 0.0).then(|| Duration::from_secs_f64(60.0 / options.marches)),
            last_march: Instant::now(),
            builder: Builder::new(number as u64 + 1),
            gift_pause: (options.gifts > 0.0).then(|| Duration::from_secs_f64(60.0 / options.gifts)),
            last_gift: Instant::now(),
            place: None,
            entering: None,
            last_entry: None,
            report: Report { is_mirror, ..Default::default() },
        })
    }

    pub fn play(mut self, stop: &AtomicBool, entered: Sender<()>) -> Result<Report> {
        let started = Instant::now();
        self.client.connect(&self.server, &self.name);
        self.until("the empire", |player, _| Ok(player.client.state() == State::Online))?;
        self.report.connected_in = started.elapsed();

        let started = Instant::now();
        let city = self.own_city()?;
        self.report.founded_in = started.elapsed();

        let started = Instant::now();
        // it may be besieged at this moment, and then he plays the siege
        while self.report.snapshots == 0 {
            while let Some(event) = self.client.poll() {
                self.on_event(&event)?;
            }
            self.go_where_needed(city);
            ensure!(started.elapsed() < PATIENCE, "the city stays closed");
            std::thread::sleep(Duration::from_millis(2));
        }
        self.report.entered_in = started.elapsed();
        let _ = entered.send(());
        drop(entered);

        let started = Instant::now();
        self.last_step = started;
        while !stop.load(Ordering::Relaxed) {
            while let Some(event) = self.client.poll() {
                self.on_event(&event)?;
            }
            self.go_where_needed(city);
            self.govern();
            self.trade(city);
            self.attack(city);
            self.build(city);
            self.step()?;
            std::thread::sleep(FRAME);
        }
        let stats = self.client.stats();
        self.report.followed_for = started.elapsed();
        self.report.longest_wait = self.report.longest_wait.max(self.last_step.elapsed());
        self.report.round_trip = stats.rtt_ms;
        self.report.is_quic = stats.is_quic != 0;
        self.report.compared = self.client.hashes_compared().into();
        self.report.desyncs = stats.desyncs as u64;
        self.report.trades = self.merchant.trades;
        self.report.wars = self.warrior.wars;
        self.report.gifts = self.builder.gifts;
        Ok(self.report)
    }

    /// The city of this player, founded now if there is none.
    fn own_city(&mut self) -> Result<CityId> {
        if let Some(city) = self.client.cities().iter().find(|city| city.mine != 0) {
            return Ok(city.id);
        }
        // others may be taking the same places
        for attempt in 0..50 {
            let free: Vec<i32> = self.client.slots().iter().filter(|slot| slot.city == 0).map(|slot| slot.id).collect();
            ensure!(!free.is_empty(), "there is no place left for a city");
            let slot = free[(self.number + attempt * 7) % free.len()];
            let request = self.client.found_city(slot, &format!("City of {}", self.name));
            let mut answer = None;
            self.until("the new city", |_, event| {
                if let Some(event) = event.filter(|event| event.kind == EventType::Reply && event.request == request) {
                    answer = Some((event.value, event.id));
                }
                Ok(answer.is_some())
            })?;
            match answer.expect("waited for it") {
                (code, city) if code == ReplyCode::Ok as i32 => return Ok(city),
                (code, _) if code == ReplyCode::Taken as i32 => {}
                (code, _) if code == ReplyCode::RateLimited as i32 => std::thread::sleep(Duration::from_millis(500)),
                (code, _) => bail!("no city can be founded: {code}"),
            }
        }
        bail!("every place was taken by somebody else")
    }

    fn until(&mut self, what: &str, mut is_done: impl FnMut(&Player, Option<&Event>) -> Result<bool>) -> Result<()> {
        let started = Instant::now();
        loop {
            while let Some(event) = self.client.poll() {
                self.on_event(&event)?;
                if is_done(self, Some(&event))? {
                    return Ok(());
                }
            }
            if is_done(self, None)? {
                return Ok(());
            }
            self.step()?;
            ensure!(started.elapsed() < PATIENCE, "waited too long for {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn on_event(&mut self, event: &Event) -> Result<()> {
        match event.kind {
            EventType::StateChanged if event.value == State::ConfirmServer as i32 => self.client.confirm_server(true),
            EventType::StateChanged if event.value == State::Failed as i32 => {
                bail!("the connection failed: {:?} {}", self.client.error(), event.text)
            }
            EventType::StateChanged if event.value == State::Connecting as i32 && self.report.snapshots > 0 => {
                self.report.lost += 1;
            }
            EventType::Snapshot => {
                let tick = match &mut self.mirror {
                    Some(mirror) => mirror.load(event.data.clone()),
                    None => tick_of(&event.data),
                };
                self.client.snapshot_loaded(tick.is_ok(), tick.as_ref().copied().unwrap_or(0));
                self.tick = tick.context("the snapshot is bad")?;
                self.report.snapshots += 1;
                // going from one place to another is no wait
                self.last_step = Instant::now();
            }
            EventType::CommandRefused => self.report.refused += 1,
            EventType::Reply if self.entering.is_some_and(|(request, _)| request == event.request) => {
                let place =
                    self.entering.take().map(|(_, place)| place).filter(|_| event.value == ReplyCode::Ok as i32);
                place.into_iter().for_each(|place| self.warrior.entered(place));
                self.place = place;
            }
            EventType::Reply => {
                self.merchant.on_reply(event);
                self.builder.on_reply(event);
                self.warrior.on_event(&mut self.client, event);
            }
            EventType::ArmyApproaching
            | EventType::FleetApproaching
            | EventType::SiegeStarted
            | EventType::BattleOver
            | EventType::BlockadeStarted
            | EventType::SeaBattle => {
                self.warrior.on_event(&mut self.client, event);
            }
            EventType::Works => self.builder.on_event(event),
            EventType::TradeDone => self.merchant.trades.done += 1,
            EventType::TradeFailed => self.merchant.trades.failed += 1,
            EventType::StreamClosed if event.value == CloseCode::ServerError as i32 => bail!("{:?} broke", self.place),
            EventType::StreamClosed => self.place = None,
            _ => {}
        }
        Ok(())
    }

    /// To the siege of this player, if there is one, or else to his city.
    fn go_where_needed(&mut self, city: CityId) {
        let battle = self.warrior.battle(&mut self.client).map(|battle| StreamKey::Battle(battle.id));
        let wanted = battle.unwrap_or(StreamKey::City(city));
        let is_time = self.last_entry.is_none_or(|entry| entry.elapsed() >= BEFORE_ENTERING_AGAIN);
        if self.place == Some(wanted) || self.entering.is_some() || !is_time || self.client.state() != State::Online {
            return;
        }
        self.last_entry = Some(Instant::now());
        self.place = None;
        self.entering = Some((self.client.enter(wanted), wanted));
    }

    fn govern(&mut self) {
        let is_time = self.pause.is_some_and(|pause| self.last_command.elapsed() >= pause);
        // the game does not let the player touch anything while there is no connection
        if is_time && self.client.can_send_input() {
            self.last_command = Instant::now();
            self.report.commands += 1;
            let command = match self.place {
                Some(StreamKey::Battle(_)) => {
                    let faction = self.warrior.battle(&mut self.client).map_or(0, |battle| battle.my_faction);
                    self.warrior.next_order(faction as u8)
                }
                _ => self.governor.next_command(),
            };
            self.client.send_input(command);
        }
    }

    fn trade(&mut self, city: CityId) {
        let is_time = self.trade_pause.is_some_and(|pause| self.last_trade.elapsed() >= pause);
        if is_time && self.client.can_send_input() {
            self.last_trade = Instant::now();
            self.merchant.trade(&mut self.client, city);
        }
    }

    fn attack(&mut self, city: CityId) {
        let is_time = self.march_pause.is_some_and(|pause| self.last_march.elapsed() >= pause);
        if is_time && self.client.can_send_input() {
            self.last_march = Instant::now();
            self.warrior.attack(&mut self.client, city);
        }
    }

    fn build(&mut self, city: CityId) {
        let is_time = self.gift_pause.is_some_and(|pause| self.last_gift.elapsed() >= pause);
        if is_time && self.client.can_send_input() {
            self.last_gift = Instant::now();
            self.builder.give(&mut self.client, city);
        }
    }

    /// Simulates what the server allows, but not everything at once, as the game does.
    fn step(&mut self) -> Result<()> {
        for _ in 0..TICKS_PER_SECOND {
            let next = self.tick + 1;
            if !self.client.can_step(next) {
                return Ok(());
            }
            let mut inputs = Vec::new();
            while let Some(input) = self.client.next_input(next) {
                inputs.push((next, input));
                self.report.inputs += 1;
            }
            let want_hash = self.client.tick_done(next);
            if let Some(mirror) = &mut self.mirror {
                let hash = mirror.run(next, inputs, want_hash)?;
                if let Some(hash) = hash {
                    self.client.report_hash(next, hash);
                }
            }
            self.tick = next;
            self.report.ticks += 1;
            self.report.longest_wait = self.report.longest_wait.max(self.last_step.elapsed());
            self.last_step = Instant::now();
        }
        Ok(())
    }
}

fn tick_of(snapshot: &[u8]) -> Result<u32> {
    ensure!(snapshot.starts_with(b"CLSN"), "this is not a snapshot");
    let tick = snapshot.get(TICK_IN_SNAPSHOT).context("the snapshot is too short")?;
    Ok(u32::from_le_bytes(tick.try_into().expect("four bytes")))
}
