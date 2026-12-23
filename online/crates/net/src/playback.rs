//! The city or battle that the player is in: its snapshot, and the turns that the game may simulate after it.
//!
//! Pure logic. What must be sent and told is left in [`Playback::requests`] and [`Playback::news`].

use crate::abi::CloseCode;
use claudius_protocol::{CloseReason, SimInput, StreamKey, Turn, HASH_INTERVAL_TICKS};
use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

/// Further behind than this (5 minutes), a new snapshot is better than simulating all of it.
const MAX_LAG: u32 = 5 * 60 * claudius_protocol::TICKS_PER_SECOND;
const MAX_WAITING_INPUTS: usize = 50_000;
/// Our hashes that wait for the server's.
const MAX_HASHES: usize = 64;
/// How long the server may take to send what was asked.
const PATIENCE: Duration = Duration::from_secs(60);
/// After this long without trouble, the next one counts as the first.
const FORGET: Duration = Duration::from_secs(120);
const MAX_DELAY: Duration = Duration::from_secs(30);
/// Snapshots in a row that could not be loaded.
const MAX_BAD_SNAPSHOTS: u32 = 4;

#[derive(Debug, PartialEq, Eq)]
pub enum Request {
    Enter(StreamKey),
    Leave,
    Resync,
    Hash { tick: u32, hash: u64 },
}

#[derive(Debug, PartialEq, Eq)]
pub enum News {
    Snapshot { stream: StreamKey, data: Vec<u8> },
    Closed { reason: CloseCode, battle: i64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// In no city.
    Out,
    /// Waiting for the announcement of a snapshot. Turns are of another stream, or useless.
    Asked,
    /// The snapshot of this tick was announced with this number. Turns are kept.
    Announced {
        tick: u32,
        bulk: u32,
    },
    /// The game is loading the snapshot of this tick.
    Loading {
        tick: u32,
    },
    Playing,
}

pub struct Playback {
    pub requests: Vec<Request>,
    pub news: Vec<News>,
    pub desyncs: i32,
    /// Hashes of the server that were compared with ours, for tests and measurements.
    pub compared: u32,

    stream: Option<StreamKey>,
    stage: Stage,
    /// Since when the server has to do something.
    waiting_since: Instant,
    /// A snapshot that arrived before its announcement: they travel in different streams.
    early: Option<(u32, Option<Vec<u8>>)>,

    /// Last tick that may be simulated, and last one that was.
    allowed: u32,
    simulated: u32,
    inputs: VecDeque<(u32, SimInput)>,
    /// A turn is missing: what comes after cannot be used.
    has_gap: bool,

    server_hashes: BTreeMap<u32, u64>,
    own_hashes: BTreeMap<u32, u64>,
    /// Last tick with a hash of the server, and distance to the one before.
    hash_rhythm: Option<(u32, u32)>,

    resync: Resync,
    troubles: u32,
    last_trouble: Option<Instant>,
    bad_snapshots: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Resync {
    No,
    At(Instant),
    Asked,
}

impl Playback {
    pub fn new() -> Self {
        Playback {
            requests: Vec::new(),
            news: Vec::new(),
            desyncs: 0,
            compared: 0,
            stream: None,
            stage: Stage::Out,
            waiting_since: Instant::now(),
            early: None,
            allowed: 0,
            simulated: 0,
            inputs: VecDeque::new(),
            has_gap: false,
            server_hashes: BTreeMap::new(),
            own_hashes: BTreeMap::new(),
            hash_rhythm: None,
            resync: Resync::No,
            troubles: 0,
            last_trouble: None,
            bad_snapshots: 0,
        }
    }

    /// Where the player is or wants to be.
    pub fn stream(&self) -> Option<StreamKey> {
        self.stream
    }

    pub fn is_playing(&self) -> bool {
        self.stage == Stage::Playing
    }

    pub fn buffered(&self) -> u32 {
        if self.is_playing() {
            self.allowed - self.simulated
        } else {
            0
        }
    }

    // ---------------------------------------------------------------- wishes of the player

    pub fn enter(&mut self, stream: StreamKey, now: Instant) {
        self.reset();
        self.troubles = 0;
        self.bad_snapshots = 0;
        self.stream = Some(stream);
        self.stage = Stage::Asked;
        self.waiting_since = now;
        self.requests.push(Request::Enter(stream));
    }

    pub fn leave(&mut self) {
        if self.stream.is_some() {
            self.requests.push(Request::Leave);
            self.close(CloseCode::Left, 0);
        }
    }

    /// Forgets the city without telling anybody.
    pub fn forget(&mut self) {
        self.reset();
        self.stream = None;
        self.stage = Stage::Out;
    }

    fn close(&mut self, reason: CloseCode, battle: i64) {
        self.forget();
        self.news.push(News::Closed { reason, battle });
    }

    // ---------------------------------------------------------------- the connection

    /// Nothing else will come from this connection. Remembers where the player was.
    pub fn connection_lost(&mut self) {
        self.reset();
        if self.stream.is_some() {
            self.stage = Stage::Asked;
        }
    }

    /// Again in the empire: back to where the player was.
    pub fn connected(&mut self, now: Instant) {
        if let Some(stream) = self.stream {
            self.enter(stream, now);
        }
    }

    fn reset(&mut self) {
        self.early = None;
        self.start_from(0);
        self.resync = Resync::No;
    }

    fn start_from(&mut self, tick: u32) {
        self.allowed = tick;
        self.simulated = tick;
        self.inputs.clear();
        self.has_gap = false;
        self.server_hashes.clear();
        self.own_hashes.clear();
        self.hash_rhythm = None;
    }

    // ---------------------------------------------------------------- what the server sends

    pub fn snapshot_coming(&mut self, stream: StreamKey, tick: u32, bulk: u32, now: Instant) {
        if self.stream != Some(stream) {
            // the city we were in before
            return;
        }
        self.start_from(tick);
        self.resync = Resync::No;
        self.stage = Stage::Announced { tick, bulk };
        self.waiting_since = now;
        if let Some((id, data)) = self.early.take() {
            self.snapshot(id, data, now);
        }
    }

    /// `data` is `None` if it was damaged.
    pub fn snapshot(&mut self, id: u32, data: Option<Vec<u8>>, now: Instant) {
        let (Some(stream), Stage::Announced { tick, bulk }) = (self.stream, self.stage) else {
            if self.stage != Stage::Out {
                self.early = Some((id, data));
            }
            return;
        };
        if bulk != id {
            // announced before and replaced since, or the next one
            self.early = Some((id, data));
            return;
        }
        match data {
            Some(data) => {
                self.stage = Stage::Loading { tick };
                self.news.push(News::Snapshot { stream, data });
            }
            None => self.bad_snapshot(now),
        }
    }

    pub fn turn(&mut self, turn: Turn, now: Instant) {
        if matches!(self.stage, Stage::Out | Stage::Asked) || self.has_gap {
            return;
        }
        let is_next = turn.from <= self.allowed.saturating_add(1);
        let mut last = self.inputs.back().map_or(0, |&(tick, _)| tick);
        let is_sane = turn.from <= turn.until.saturating_add(1)
            && turn.inputs.iter().all(|entry| {
                let is_sorted = last <= entry.tick || entry.tick <= self.allowed;
                last = last.max(entry.tick);
                is_sorted && (turn.from..=turn.until).contains(&entry.tick)
            });
        if !is_next || !is_sane {
            self.has_gap = true;
            self.ask_resync(now);
            return;
        }
        // the first turn may start before the snapshot
        let new = turn.inputs.into_iter().filter(|entry| entry.tick > self.allowed);
        self.inputs.extend(new.map(|entry| (entry.tick, entry.input)));
        self.allowed = self.allowed.max(turn.until);
        if let Some((tick, hash)) = turn.hash {
            self.server_hash(tick, hash, now);
        }
        if self.allowed - self.simulated > MAX_LAG || self.inputs.len() > MAX_WAITING_INPUTS {
            self.has_gap = true;
            self.inputs.clear();
            self.allowed = self.simulated;
            self.ask_resync(now);
        }
    }

    pub fn stream_closed(&mut self, stream: StreamKey, reason: CloseReason) {
        // of the last visit, when the player is already on the way back. A resync does not go through `Asked`
        let is_old = matches!(reason, CloseReason::Left | CloseReason::Idle) && self.stage == Stage::Asked;
        if self.stream == Some(stream) && !is_old {
            let battle = if let CloseReason::Besieged(battle) = reason { battle } else { 0 };
            self.close(reason.into(), battle);
        }
    }

    // ---------------------------------------------------------------- what the game does

    pub fn loaded(&mut self, ok: bool, tick: u32, now: Instant) {
        let Stage::Loading { tick: expected } = self.stage else { return };
        if ok && tick == expected {
            self.stage = Stage::Playing;
            self.bad_snapshots = 0;
        } else {
            self.bad_snapshot(now);
        }
    }

    pub fn can_step(&self, next: u32) -> bool {
        self.is_playing() && self.simulated < self.allowed && next == self.simulated + 1
    }

    pub fn next_input(&mut self, tick: u32) -> Option<SimInput> {
        if !self.can_step(tick) || self.inputs.front()?.0 != tick {
            return None;
        }
        self.inputs.pop_front().map(|(_, input)| input)
    }

    /// Returns whether the hash of this tick is wanted.
    pub fn tick_done(&mut self, tick: u32) -> bool {
        if !self.can_step(tick) {
            return false;
        }
        self.simulated = tick;
        while self.inputs.front().is_some_and(|&(at, _)| at <= tick) {
            self.inputs.pop_front();
        }
        // The hash of the server may come after we simulated its tick. They have a rhythm, so ours will be ready. Until it
        // is known, every tick that may have one: a bad snapshot shows itself in the first of them.
        let is_expected = match self.hash_rhythm {
            Some((last, step)) if step != u32::MAX => tick > last && (tick - last).is_multiple_of(step),
            _ => tick.is_multiple_of(HASH_INTERVAL_TICKS),
        };
        self.resync == Resync::No && (self.server_hashes.contains_key(&tick) || is_expected)
    }

    pub fn report_hash(&mut self, tick: u32, hash: u64, now: Instant) {
        if !self.is_playing() || self.resync != Resync::No || tick != self.simulated {
            return;
        }
        match self.server_hashes.remove(&tick) {
            Some(expected) => self.compare(tick, hash, expected, now),
            None => {
                self.own_hashes.insert(tick, hash);
                if self.own_hashes.len() > MAX_HASHES {
                    self.own_hashes.pop_first();
                }
            }
        }
        // those that were not asked for in time
        self.server_hashes = self.server_hashes.split_off(&tick);
    }

    fn server_hash(&mut self, tick: u32, hash: u64, now: Instant) {
        if let Some((last, _)) = self.hash_rhythm.filter(|&(last, _)| last < tick) {
            self.hash_rhythm = Some((tick, tick - last));
        } else if self.hash_rhythm.is_none() {
            self.hash_rhythm = Some((tick, u32::MAX));
        }
        if let Some(own) = self.own_hashes.remove(&tick) {
            self.compare(tick, own, hash, now);
        } else if tick > self.simulated && tick <= self.allowed {
            self.server_hashes.insert(tick, hash);
        }
    }

    fn compare(&mut self, tick: u32, own: u64, server: u64, now: Instant) {
        self.compared = self.compared.saturating_add(1);
        self.requests.push(Request::Hash { tick, hash: own });
        if own != server && self.resync == Resync::No {
            self.desyncs = self.desyncs.saturating_add(1);
            self.ask_resync(now);
        }
    }

    // ---------------------------------------------------------------- trouble

    /// Call often: does what was left for later.
    pub fn check(&mut self, now: Instant) {
        if let Resync::At(time) = self.resync {
            if now >= time {
                self.resync = Resync::Asked;
                self.waiting_since = now;
                self.requests.push(Request::Resync);
            }
        }
        if now - self.waiting_since > PATIENCE && !matches!(self.resync, Resync::At(_)) {
            match self.stage {
                Stage::Asked | Stage::Announced { .. } => {
                    self.resync = Resync::No;
                    self.bad_snapshot(now);
                }
                Stage::Playing if self.resync == Resync::Asked => {
                    self.resync = Resync::No;
                    self.ask_resync(now);
                }
                _ => {}
            }
        }
    }

    fn bad_snapshot(&mut self, now: Instant) {
        self.bad_snapshots += 1;
        if self.bad_snapshots >= MAX_BAD_SNAPSHOTS {
            self.requests.push(Request::Leave);
            self.close(CloseCode::ServerError, 0);
            return;
        }
        self.stage = Stage::Asked;
        self.ask_resync(now);
    }

    /// Asks for a snapshot: at once the first time, and later each time if it keeps on failing. The game goes on meanwhile.
    fn ask_resync(&mut self, now: Instant) {
        if self.resync != Resync::No {
            return;
        }
        if self.last_trouble.is_some_and(|last| now - last > FORGET) {
            self.troubles = 0;
        }
        let delay = match self.troubles {
            0 => Duration::ZERO,
            n => Duration::from_secs(1 << (n - 1).min(8)).min(MAX_DELAY),
        };
        self.troubles += 1;
        self.last_trouble = Some(now);
        self.resync = Resync::At(now + delay);
        self.check(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use claudius_protocol::TurnInput;
    use Request::{Enter, Hash, Leave};

    const CITY: StreamKey = StreamKey::City(1);
    const OTHER: StreamKey = StreamKey::City(2);

    fn turn(from: u32, until: u32, inputs: &[(u32, u16)]) -> Turn {
        let inputs =
            inputs.iter().map(|&(tick, kind)| TurnInput { tick, input: SimInput::new(kind, 1, vec![]), own_seq: None });
        Turn { from, until, inputs: inputs.collect(), hash: None }
    }

    fn hashed(from: u32, until: u32, tick: u32, hash: u64) -> Turn {
        Turn { hash: Some((tick, hash)), ..turn(from, until, &[]) }
    }

    fn sent(playback: &mut Playback) -> Vec<Request> {
        std::mem::take(&mut playback.requests)
    }

    /// In the city, at tick 100.
    fn playing(now: Instant) -> Playback {
        let mut playback = Playback::new();
        playback.enter(CITY, now);
        playback.snapshot_coming(CITY, 100, 1, now);
        playback.snapshot(1, Some(vec![1]), now);
        assert_eq!(playback.news, [News::Snapshot { stream: CITY, data: vec![1] }]);
        playback.news.clear();
        playback.loaded(true, 100, now);
        assert_eq!(sent(&mut playback), [Enter(CITY)]);
        assert!(playback.is_playing());
        playback
    }

    fn step(playback: &mut Playback, tick: u32) -> Vec<u16> {
        assert!(playback.can_step(tick));
        let inputs = std::iter::from_fn(|| playback.next_input(tick)).map(|input| input.kind).collect();
        playback.tick_done(tick);
        inputs
    }

    #[test]
    fn turns_wait_for_the_snapshot() {
        let now = Instant::now();
        let mut playback = Playback::new();
        playback.enter(CITY, now);
        // of the city that we were in before
        playback.turn(turn(7, 9, &[(8, 99)]), now);
        playback.snapshot_coming(OTHER, 7, 5, now);
        playback.turn(turn(8, 9, &[(8, 99)]), now);
        // the snapshot arrives before its announcement, and turns before the game has loaded it
        playback.snapshot(6, Some(vec![1]), now);
        playback.snapshot_coming(CITY, 100, 6, now);
        // starts before the snapshot
        playback.turn(turn(99, 102, &[(99, 9), (100, 9), (101, 1), (101, 2)]), now);
        playback.turn(turn(103, 104, &[(104, 3)]), now);
        assert!(!playback.can_step(101));
        playback.loaded(true, 100, now);
        assert_eq!(playback.buffered(), 4);
        assert!(!playback.can_step(100) && !playback.can_step(102));
        assert_eq!(step(&mut playback, 101), [1, 2]);
        assert_eq!(step(&mut playback, 102), [0; 0]);
        assert_eq!(step(&mut playback, 103), [0; 0]);
        assert_eq!(step(&mut playback, 104), [3]);
        assert!(!playback.can_step(105));
        assert_eq!(sent(&mut playback), [Enter(CITY)]);
    }

    #[test]
    fn a_gap_asks_for_a_snapshot_once() {
        let now = Instant::now();
        for bad in [
            turn(104, 105, &[]),
            turn(103, 101, &[]),
            turn(103, 104, &[(105, 1)]),
            turn(103, 104, &[(104, 1), (103, 1)]),
            turn(u32::MAX, u32::MAX, &[]),
        ] {
            let mut playback = playing(now);
            playback.turn(turn(101, 102, &[]), now);
            playback.turn(bad.clone(), now);
            playback.turn(turn(106, 107, &[]), now);
            assert_eq!(sent(&mut playback), [Request::Resync], "{bad:?}");
            // what was allowed goes on
            step(&mut playback, 101);
            step(&mut playback, 102);
            assert!(!playback.can_step(103));
            assert_eq!(playback.desyncs, 0);
            playback.snapshot_coming(CITY, 107, 2, now);
            playback.turn(turn(108, 108, &[]), now);
            playback.snapshot(2, Some(vec![2]), now);
            playback.loaded(true, 107, now);
            step(&mut playback, 108);
        }
    }

    #[test]
    fn hashes_meet_in_either_order() {
        let now = Instant::now();
        let mut playback = playing(now);
        playback.turn(hashed(101, 104, 102, 0xa), now);
        assert!(!playback.tick_done(101));
        assert!(playback.tick_done(102));
        playback.report_hash(102, 0xa, now);
        assert_eq!(sent(&mut playback), [Hash { tick: 102, hash: 0xa }]);
        playback.turn(hashed(105, 108, 104, 0xb), now);
        assert!(!playback.tick_done(103));
        assert!(playback.tick_done(104));
        playback.report_hash(104, 0xb, now);
        assert!(!playback.tick_done(105));
        // every two ticks: this one is due although the server did not send its own yet
        assert!(playback.tick_done(106));
        playback.report_hash(106, 0xc, now);
        assert_eq!(sent(&mut playback), [Hash { tick: 104, hash: 0xb }]);
        playback.turn(hashed(109, 110, 106, 0xc), now);
        assert_eq!(sent(&mut playback), [Hash { tick: 106, hash: 0xc }]);
        playback.tick_done(107);
        assert!(playback.tick_done(108));
        playback.report_hash(108, 0xd, now);
        assert_eq!(playback.desyncs, 0);
        playback.turn(hashed(111, 112, 108, 0xe), now);
        assert_eq!(sent(&mut playback), [Hash { tick: 108, hash: 0xd }, Request::Resync]);
        assert_eq!(playback.desyncs, 1);
    }

    #[test]
    fn the_first_hash_after_a_snapshot_is_compared() {
        let now = Instant::now();
        let mut playback = playing(now);
        let first = 2 * HASH_INTERVAL_TICKS;
        playback.turn(turn(101, first + 1, &[]), now);
        for tick in 101..first {
            assert!(!playback.tick_done(tick), "{tick}");
        }
        // nobody said yet that the server has one here
        assert!(playback.tick_done(first));
        playback.report_hash(first, 0xa, now);
        playback.turn(hashed(first + 2, first + 4, first, 0xb), now);
        assert_eq!(sent(&mut playback), [Hash { tick: first, hash: 0xa }, Request::Resync]);
        assert_eq!((playback.compared, playback.desyncs), (1, 1));
    }

    #[test]
    fn repeated_desyncs_are_slowed_down() {
        let start = Instant::now();
        let mut now = start;
        let mut playback = playing(now);
        let mut tick = 100;
        let mut asked = Vec::new();
        for round in 0..8 {
            playback.turn(hashed(tick + 1, tick + 2, tick + 1, 1), now);
            assert!(playback.tick_done(tick + 1));
            playback.report_hash(tick + 1, 2, now);
            // does not count twice, and the game is not stopped
            assert!(!playback.tick_done(tick + 2));
            let since = now;
            playback.check(now);
            while !playback.requests.contains(&Request::Resync) {
                now += Duration::from_millis(500);
                playback.check(now);
            }
            asked.push((now - since).as_secs());
            playback.requests.clear();
            tick += 10;
            playback.snapshot_coming(CITY, tick, round + 10, now);
            playback.snapshot(round + 10, Some(vec![]), now);
            playback.loaded(true, tick, now);
        }
        assert_eq!(asked, [0, 1, 2, 4, 8, 16, 30, 30]);
        assert_eq!(playback.desyncs, 8);
        now += FORGET * 2;
        playback.turn(turn(tick + 5, tick + 5, &[]), now);
        assert_eq!(sent(&mut playback), [Request::Resync]);
    }

    #[test]
    fn gives_up_if_no_snapshot_can_be_loaded() {
        let mut now = Instant::now();
        let mut playback = Playback::new();
        playback.enter(CITY, now);
        for round in 0..4 {
            playback.snapshot_coming(CITY, 5, round, now);
            // damaged, refused by the game, loaded at another tick, never arrives
            match round {
                0 => playback.snapshot(round, None, now),
                1 => {
                    playback.snapshot(round, Some(vec![]), now);
                    playback.loaded(false, 0, now);
                }
                2 => {
                    playback.snapshot(round, Some(vec![]), now);
                    playback.loaded(true, 4, now);
                }
                _ => {}
            }
            assert!(!playback.is_playing());
            now += PATIENCE;
            playback.check(now);
        }
        now += Duration::from_secs(1);
        playback.check(now);
        assert_eq!(playback.news.pop(), Some(News::Closed { reason: CloseCode::ServerError, battle: 0 }));
        assert_eq!(playback.requests.pop(), Some(Leave));
        assert_eq!(playback.stream(), None);
    }

    #[test]
    fn a_stream_ends_once() {
        let now = Instant::now();
        let mut playback = playing(now);
        playback.stream_closed(OTHER, CloseReason::BattleOver);
        assert!(playback.is_playing());
        playback.stream_closed(CITY, CloseReason::Besieged(9));
        playback.stream_closed(CITY, CloseReason::Besieged(9));
        assert_eq!(playback.news, [News::Closed { reason: CloseCode::Besieged, battle: 9 }]);

        let mut playback = playing(now);
        playback.leave();
        playback.leave();
        assert_eq!(playback.news, [News::Closed { reason: CloseCode::Left, battle: 0 }]);
        assert_eq!(sent(&mut playback), [Leave]);
        playback.news.clear();
        // back before the server has answered
        playback.enter(CITY, now);
        playback.stream_closed(CITY, CloseReason::Left);
        playback.stream_closed(CITY, CloseReason::Idle);
        playback.snapshot_coming(CITY, 1, 1, now);
        playback.snapshot(1, Some(vec![]), now);
        assert_eq!(playback.news.len(), 1);
    }

    #[test]
    fn comes_back_after_losing_the_connection() {
        let now = Instant::now();
        let mut playback = playing(now);
        playback.turn(turn(101, 110, &[(105, 1)]), now);
        playback.connection_lost();
        assert!(!playback.can_step(101));
        playback.connected(now);
        assert_eq!(sent(&mut playback), [Enter(CITY)]);
        playback.leave();
        sent(&mut playback);
        playback.connection_lost();
        playback.connected(now);
        assert_eq!(sent(&mut playback), []);
    }

    #[test]
    fn a_game_that_stops_does_not_fill_the_memory() {
        let now = Instant::now();
        let mut playback = playing(now);
        let mut tick = 100;
        while playback.requests.is_empty() {
            playback.turn(turn(tick + 1, tick + 1, &[(tick + 1, 1)]), now);
            tick += 1;
            assert!(tick < 100_000);
        }
        assert_eq!(sent(&mut playback), [Request::Resync]);
        assert_eq!(playback.inputs.len(), 0);
        assert!(!playback.can_step(101));
    }
}
