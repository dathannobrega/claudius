//! Starting a stage, and starting it again after its worker died: snapshot, then journal.
//!
//! A crash is tried again, slower every time. From the second attempt on the journal is applied input by input, so that a
//! crash has a culprit: an input that kills the worker again and again goes into quarantine, as if it had never existed. If
//! the worker dies in the tick after several inputs, they are left out one at a time until it does not.

use super::effects::Effects;
use super::journal::{self, Entry, Journal, StageId};
use super::presence::Presence;
use super::snapshot::Snapshot;
use super::turns::{Control, Past};
use super::{Backoff, Clock, Outcome, Stage, StageMessage, StartReason, Status, Stop, Trouble, Watcher};
use crate::config::SimulationConfig;
use crate::db;
use crate::neighbours;
use crate::worker::{Ending, Worker, WorkerError};
use crate::world::World;
use anyhow::Context;
use claudius_ipc::{Request, Response};
use claudius_protocol::{RequestError, SimEvent, StreamKey};
use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Ticks per request while replaying, so that a hung worker is noticed.
const REPLAY_CHUNK: u32 = 1000;
/// Seconds of simulation without trouble after which the past failures are forgotten.
const FORGIVEN_AFTER: f64 = 10.0;

#[derive(Debug)]
pub struct Crash {
    reason: String,
    blame: Blame,
    /// The replay simulated up to this tick.
    reached: u32,
    /// The snapshot that was being loaded.
    snapshot: Option<u32>,
}

#[derive(Debug, PartialEq, Eq)]
enum Blame {
    Nobody,
    /// It was being applied.
    Input(InputId),
    /// One of the inputs of a tick, which could not be simulated after them.
    OneOf(Vec<InputId>),
}

/// `(tick, index)`
type InputId = (u32, u32);

impl Crash {
    pub fn new(reason: impl Into<String>) -> Crash {
        Crash { reason: reason.into(), blame: Blame::Nobody, reached: 0, snapshot: None }
    }

    fn of(error: WorkerError) -> Crash {
        Crash::new(error.to_string())
    }

    /// Blames some input, unless somebody killed the process.
    fn during(error: WorkerError, blame: Blame) -> Crash {
        let killed = matches!(error, WorkerError::Died(Ending { killed: true, .. }));
        Crash { blame: if killed { Blame::Nobody } else { blame }, ..Crash::of(error) }
    }
}

/// Memory of what went wrong lately.
#[derive(Default)]
pub struct Failures {
    in_a_row: u32,
    at: u32,
    culprits: HashMap<InputId, u32>,
    ticks: HashMap<u32, u32>,
    /// Left out of the next replay, to see if it was the one that broke its tick.
    suspect: Option<InputId>,
    snapshots: HashMap<u32, u32>,
}

impl Failures {
    pub fn progress(&mut self, tick: u32, ticks_per_second: f64) {
        if self.in_a_row > 0 && f64::from(tick.saturating_sub(self.at)) > FORGIVEN_AFTER * ticks_per_second {
            *self = Failures::default();
        }
    }

    /// Returns the input to put in quarantine, if any.
    fn record(&mut self, crash: &Crash, tick: u32, config: &SimulationConfig) -> Option<InputId> {
        self.at = tick;
        if let Some(suspect) = self.suspect.filter(|suspect| crash.reached >= suspect.0) {
            // without it the tick went well. Whatever happened later is another story
            self.suspect = None;
            return Some(suspect);
        }
        if let Some(snapshot) = crash.snapshot {
            *self.snapshots.entry(snapshot).or_default() += 1;
        }
        // the first crash had no culprit, because the inputs were not applied one by one
        let is_enough = |count: u32| count + 1 >= config.poison_crashes;
        match &crash.blame {
            Blame::Nobody => {}
            Blame::Input(culprit) => {
                let count = self.culprits.entry(*culprit).or_default();
                *count += 1;
                if is_enough(*count) {
                    self.in_a_row = 0;
                    return Some(*culprit);
                }
            }
            Blame::OneOf(inputs) => {
                let tick = inputs[0].0;
                match self.suspect {
                    Some(innocent) => {
                        self.suspect = inputs.iter().filter(|&&input| input < innocent).max().copied();
                        if self.suspect.is_some() {
                            // not a new failure: there is an end to this
                            return None;
                        }
                    }
                    None => {
                        let count = self.ticks.entry(tick).or_default();
                        *count += 1;
                        // only once: if it is not the work of a single input, the stage will be given up
                        if *count == config.poison_crashes.max(2) - 1 {
                            self.suspect = inputs.last().copied();
                        }
                    }
                }
            }
        }
        self.in_a_row += 1;
        None
    }

    fn delay(&self) -> Duration {
        match self.in_a_row {
            0 | 1 => Duration::ZERO,
            n => Duration::from_millis(100 << (n - 2).min(7)).min(Duration::from_secs(10)),
        }
    }

    fn is_careful(&self) -> bool {
        self.in_a_row > 0 || self.suspect.is_some()
    }

    fn is_unloadable(&self, snapshot: u32) -> bool {
        self.snapshots.get(&snapshot).is_some_and(|&count| count >= 3)
    }
}

/// A worker that is up to date.
struct Revived {
    worker: Worker,
    snapshot: Snapshot,
    /// Every input after the snapshot, and what the simulation said about it.
    entries: Vec<(Entry, i32)>,
    events: Vec<SimEvent>,
    tick: u32,
}

/// Tries again while the database is not reachable.
async fn insist<T, F, Fut>(stage: &StageId, read: F) -> Result<T, Trouble>
where
    F: Fn() -> Fut,
    Fut: Future<Output = anyhow::Result<T>>,
{
    let mut backoff = Backoff::default();
    loop {
        match read().await {
            Ok(value) => return Ok(value),
            Err(error) if db::is_transient(&error) => {
                tracing::warn!(stage = ?stage.key, error = format!("{error:#}"), "the recovery waits for the database");
            }
            Err(error) => return Err(Trouble::Failed(format!("{error:#}"))),
        }
        backoff.wait().await;
    }
}

/// Goes through crashes until the stage is alive, or gives up.
async fn revive_insisting(
    world: &World,
    id: &StageId,
    at_least: u32,
    failures: &mut Failures,
    mut crash: Option<Crash>,
) -> Result<Revived, Trouble> {
    let config = &world.config.simulation;
    loop {
        if let Some(crash) = crash.take() {
            world.metrics().worker_deaths_total.inc();
            tracing::warn!(stage = ?id.key, reason = crash.reason, blame = ?crash.blame, "the worker is gone");
            if let Some(culprit) = failures.record(&crash, at_least, config) {
                quarantine(world, id, culprit).await?;
            }
            if failures.in_a_row > config.max_failures {
                return Err(Trouble::Failed(format!("{} failures in a row: {}", failures.in_a_row, crash.reason)));
            }
            tokio::time::sleep(failures.delay()).await;
        }
        match revive(world, id, at_least, failures).await {
            Ok(revived) => {
                if let Some(culprit) = failures.suspect.take() {
                    quarantine(world, id, culprit).await?;
                }
                return Ok(revived);
            }
            Err(Trouble::Crash(again)) => crash = Some(again),
            Err(trouble) => return Err(trouble),
        }
    }
}

async fn quarantine(world: &World, id: &StageId, (tick, index): InputId) -> Result<(), Trouble> {
    tracing::error!(stage = ?id.key, tick, index, "this input kills the simulation, it goes into quarantine");
    world.metrics().inputs_quarantined_total.inc();
    insist(id, || async move { Journal { world, stage: id }.quarantine(tick, index).await }).await
}

async fn revive(world: &World, id: &StageId, at_least: u32, failures: &Failures) -> Result<Revived, Trouble> {
    let journal = &Journal { world, stage: id };
    let _start = world.starts.acquire().await.expect("never closed");
    let started = Instant::now();
    let snapshots = insist(id, || journal.snapshots()).await?;
    for &tick in snapshots.iter().filter(|&&tick| !failures.is_unloadable(tick)) {
        let snapshot = insist(id, || journal.snapshot(tick)).await?;
        let Some((worker, build)) = load(world, id, &snapshot).await? else { continue };
        if build != world.sim_build {
            return Err(Trouble::Failed("the program of the workers changed, the server must be restarted".into()));
        }
        let mut entries = insist(id, || journal.entries_after(tick)).await?;
        let target = entries.last().map_or(at_least, |last| at_least.max(last.tick)).max(tick);
        entries.retain(|entry| failures.suspect != Some((entry.tick, entry.index)));
        if snapshot.sim_build != build && target > tick {
            tracing::warn!(stage = ?id.key, from = snapshot.sim_build, to = build, ticks = target - tick,
                inputs = entries.len(), "THE SIMULATION CHANGED WITH A JOURNAL PENDING: what happened since the last \
                snapshot is simulated again by another version and may end differently. Stopping the server cleanly \
                before an update avoids this");
        }
        let mut replay = Replay { worker, timeout: world.config.simulation.worker_timeout, tick, events: Vec::new() };
        let results = match replay.run(&entries, target, failures.is_careful()).await {
            Ok(results) => results,
            Err(crash) => return Err(Trouble::Crash(Crash { reached: replay.tick, ..crash })),
        };
        world.metrics().recovery_seconds.observe(started.elapsed());
        tracing::info!(stage = ?id.key, from = tick, to = target, inputs = entries.len(),
            ms = started.elapsed().as_millis() as u64, "the worker is ready");
        let entries = entries.into_iter().zip(results).collect();
        return Ok(Revived { worker: replay.worker, snapshot, entries, events: replay.events, tick: target });
    }
    Err(Trouble::Failed("there is no snapshot that can be loaded".into()))
}

/// `None` if the snapshot is of no use and an older one should be tried.
async fn load(world: &World, id: &StageId, snapshot: &Snapshot) -> Result<Option<(Worker, String)>, Trouble> {
    let tick = snapshot.tick;
    let crash = |crash: Crash| Trouble::Crash(Crash { snapshot: Some(tick), ..crash });
    let state = match snapshot.state().await {
        Ok(state) => state,
        Err(error) => {
            tracing::error!(stage = ?id.key, tick, error = format!("{error:#}"), "broken snapshot, trying an older one");
            return Ok(None);
        }
    };
    let config = &world.config.simulation;
    let mut worker =
        Worker::spawn(config, &format!("{:?}", id.key)).map_err(|e| crash(Crash::new(format!("{e:#}"))))?;
    world.metrics().worker_starts_total.inc();
    match worker.call(&Request::Load { snapshot: state }, config.worker_timeout).await {
        Ok(Response::Ready { tick: loaded, sim_build }) if loaded == tick => Ok(Some((worker, sim_build))),
        Ok(_) => Err(crash(Crash::new("the snapshot is not what it says"))),
        Err(WorkerError::Refused { code, message }) => {
            tracing::error!(stage = ?id.key, tick, code, message, "snapshot refused, trying an older one");
            Ok(None)
        }
        Err(error) => Err(crash(Crash::of(error))),
    }
}

struct Replay {
    worker: Worker,
    timeout: Duration,
    tick: u32,
    events: Vec<SimEvent>,
}

impl Replay {
    /// Returns the result of every input.
    async fn run(&mut self, entries: &[Entry], target: u32, one_by_one: bool) -> Result<Vec<i32>, Crash> {
        let mut results = Vec::with_capacity(entries.len());
        if !one_by_one {
            let mut rest = entries;
            while self.tick < target {
                let until = target.min(self.tick + REPLAY_CHUNK);
                let (now, later) = rest.split_at(rest.partition_point(|entry| entry.tick <= until));
                results.extend(self.advance(until, now).await.map_err(Crash::of)?);
                rest = later;
            }
            return Ok(results);
        }
        for entries in entries.chunk_by(|a, b| a.tick == b.tick) {
            let tick = entries[0].tick;
            self.quiet_until(tick - 1).await?;
            for Entry { index, input, .. } in entries {
                match self.worker.call(&Request::Apply { input: input.clone() }, self.timeout).await {
                    Ok(Response::Applied { result }) => results.push(result),
                    Ok(_) => return Err(Crash::of(WorkerError::Unexpected)),
                    Err(error) => return Err(Crash::during(error, Blame::Input((tick, *index)))),
                }
            }
            // whatever breaks the first tick after them is probably the work of one of them
            let blame = || Blame::OneOf(entries.iter().map(|entry| (tick, entry.index)).collect());
            self.advance(tick, &[]).await.map_err(|error| Crash::during(error, blame()))?;
        }
        self.quiet_until(target).await?;
        Ok(results)
    }

    async fn quiet_until(&mut self, target: u32) -> Result<(), Crash> {
        while self.tick < target {
            self.advance(target.min(self.tick + REPLAY_CHUNK), &[]).await.map_err(Crash::of)?;
        }
        Ok(())
    }

    async fn advance(&mut self, until: u32, entries: &[Entry]) -> Result<Vec<i32>, WorkerError> {
        let inputs = entries.iter().map(|entry| (entry.tick, entry.input.clone())).collect();
        match self.worker.call(&Request::Run { until, inputs, want_hash: false }, self.timeout).await? {
            Response::Ran { tick, results, events, .. } if tick == until && results.len() == entries.len() => {
                self.tick = tick;
                self.events.extend(events);
                Ok(results)
            }
            _ => Err(WorkerError::Unexpected),
        }
    }
}

/// Simulates again a whole history, for the replays of battles. Returns the hash at the end.
pub async fn simulate_again(
    config: &SimulationConfig,
    base: &Snapshot,
    inputs: Vec<(u32, claudius_protocol::SimInput)>,
    until: u32,
) -> anyhow::Result<u64> {
    let mut worker = Worker::spawn(config, "replay")?;
    let timeout = config.worker_timeout;
    worker.call(&Request::Load { snapshot: base.state().await? }, timeout).await?;
    let mut replay = Replay { worker, timeout, tick: base.tick, events: Vec::new() };
    let entry = |(tick, input)| Entry { tick, index: 0, input };
    let entries: Vec<Entry> = inputs.into_iter().map(entry).collect();
    replay.run(&entries, until, false).await.map_err(|crash| anyhow::anyhow!(crash.reason))?;
    let request = Request::Run { until, inputs: Vec::new(), want_hash: true };
    match replay.worker.call(&request, timeout).await? {
        Response::Ran { hash: Some(hash), .. } => Ok(hash),
        _ => Err(WorkerError::Unexpected.into()),
    }
}

impl Stage {
    pub(super) async fn start(
        world: Arc<World>,
        key: StreamKey,
        reason: StartReason,
        mailbox: &mut mpsc::Receiver<StageMessage>,
        status: Arc<Status>,
    ) -> Result<Stage, (Outcome, Option<StageId>)> {
        let for_battle = if let StartReason::Freeze(battle) = reason { Some(battle) } else { None };
        let mut backoff = Backoff::default();
        let (id, confirmed) = loop {
            let opened = async {
                if let StreamKey::Battle(battle) = key {
                    neighbours::raise_town(&world, battle).await.context("the town of a neighbour")?;
                }
                journal::open(&world, key, for_battle).await
            };
            match opened.await {
                Ok(Ok(opened)) => break opened,
                Ok(Err(denied)) => return Err((Outcome::Denied(denied), None)),
                Err(error) if db::is_transient(&error) => {
                    tracing::warn!(stage = ?key, error = format!("{error:#}"), "the stage waits for the database");
                }
                Err(error) => return Err((Outcome::Failed(format!("{error:#}")), None)),
            }
            backoff.wait().await;
        };
        let mut failures = Failures::default();
        let revived = revive_insisting(&world, &id, confirmed, &mut failures, None).await;
        let control = match key {
            StreamKey::Battle(_) => Stage::control_so_far(&world, &id).await,
            StreamKey::City(_) => Ok(Control::default()),
        };
        let journal = &Journal { world: &world, stage: &id };
        let governor = insist(&id, || journal.governor()).await;
        let (revived, control, (was_there, away)) = match (revived, control, governor) {
            (Ok(revived), Ok(control), Ok(governor)) => (revived, control, governor),
            (Err(trouble), ..) | (_, Err(trouble), _) | (.., Err(trouble)) => {
                let outcome = match trouble {
                    Trouble::Fenced => Outcome::Fenced,
                    Trouble::Failed(reason) => Outcome::Failed(reason),
                    Trouble::Crash(crash) => Outcome::Failed(crash.reason),
                };
                return Err((outcome, Some(id)));
            }
        };

        let config = &world.config.simulation;
        let now = Instant::now();
        let tick = revived.tick;
        let past = |(entry, _): &(Entry, i32)| Past {
            tick: entry.tick,
            index: entry.index,
            input: entry.input.clone(),
            origin: None,
        };
        // not all the cities that start together are saved together
        let spread = config.snapshot_interval.mul_f64(rand::random_range(0.0..0.5));
        let mut stage = Stage {
            effects: Effects::start(world.clone(), id.clone(), confirmed),
            clock: Clock::new(config, 1.0, tick, now),
            pace: 1.0,
            presence: Presence::new(was_there, away, config.absence_time, now),
            allowed: tick,
            ran: tick,
            handed: confirmed,
            asked: VecDeque::new(),
            waiting_since: now,
            failures,
            watchers: Vec::new(),
            joining: Vec::new(),
            commands: Vec::new(),
            inbox_waiting: for_battle.is_none(),
            history: revived.entries.iter().map(past).collect(),
            stored: (revived.entries.is_empty() && revived.snapshot.tick == tick).then_some(tick),
            storing: None,
            latest: Some(Arc::new(revived.snapshot)),
            saving: None,
            last_stored: now.checked_sub(spread).unwrap_or(now),
            hashes: VecDeque::new(),
            new_hash: None,
            had_players: reason == StartReason::Player || was_there,
            busy_at: now,
            walking: HashSet::new(),
            control,
            stop: None,
            final_hash: None,
            farewell: Vec::new(),
            closing: false,
            worker: revived.worker,
            mailbox: std::mem::replace(mailbox, mpsc::channel(1).1),
            status,
            id,
            world,
        };
        for (entry, result) in &revived.entries {
            if *result == 0 {
                stage.on_applied(&entry.input);
            }
        }
        stage.take_events(tick, revived.events);
        if let Some(battle) = for_battle {
            stage.begin_stop(Stop::Freeze(battle));
        }
        Ok(stage)
    }

    /// The journal of a battle is complete until its end.
    async fn control_so_far(world: &World, id: &StageId) -> Result<Control, Trouble> {
        let journal = &Journal { world, stage: id };
        let mut control = Control::default();
        for entry in insist(id, || journal.entries_after(0)).await? {
            control.on_input(&entry.input);
        }
        Ok(control)
    }

    /// The worker is gone. Everything that was allowed is simulated again by a new one, and the players start over from a
    /// snapshot too: an input that is now in quarantine never happened.
    pub(super) async fn recover(&mut self, crash: Crash) -> Result<(), Trouble> {
        self.asked.clear();
        self.saving = None;
        self.storing = None;
        self.stored = None;
        self.hashes.clear();
        self.new_hash = None;
        self.final_hash = None;
        self.farewell.clear();
        let known_results = self.ran;
        let revived = revive_insisting(&self.world, &self.id, self.allowed, &mut self.failures, Some(crash)).await?;
        self.worker = revived.worker;
        self.ran = revived.tick;
        self.allowed = revived.tick;

        let mut before: HashMap<_, _> = self.history.drain(..).map(|past| ((past.tick, past.index), past)).collect();
        for (entry, result) in revived.entries {
            let origin = before.remove(&(entry.tick, entry.index)).and_then(|past| past.origin);
            let past = Past { tick: entry.tick, index: entry.index, input: entry.input, origin };
            if entry.tick > known_results {
                self.on_result(&past, result);
            } else if result == 0 {
                self.on_applied(&past.input);
            }
            self.history.push_back(past);
        }
        // what is left was put in quarantine, or is older than the snapshot
        for past in before.into_values().filter(|past| past.tick > revived.snapshot.tick) {
            if let Some((connection, seq)) = past.origin {
                self.refuse_command(connection, seq, RequestError::Internal);
            }
        }
        self.latest = Some(Arc::new(revived.snapshot));
        self.take_events(revived.tick, revived.events);
        let now = Instant::now();
        self.waiting_since = now;
        let watchers: Vec<Watcher> = self.watchers.drain(..).chain(self.joining.drain(..)).collect();
        for watcher in watchers {
            self.join(Watcher { asked_at: now, ..watcher });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crash(blame: Blame, reached: u32) -> Crash {
        Crash { blame, reached, ..Crash::new("test") }
    }

    #[test]
    fn finds_the_culprit_of_a_broken_tick() {
        let config = SimulationConfig { poison_crashes: 3, ..Default::default() };
        let mut failures = Failures::default();
        let others = |left_out: Option<u32>| {
            let inputs = (0..4).filter(|&index| Some(index) != left_out).map(|index| (50, index));
            crash(Blame::OneOf(inputs.collect()), 49)
        };
        assert_eq!(failures.record(&crash(Blame::Nobody, 0), 60, &config), None);
        assert_eq!(failures.record(&others(None), 60, &config), None);
        assert_eq!(failures.suspect, None);
        assert_eq!(failures.record(&others(None), 60, &config), None);
        assert_eq!(failures.suspect, Some((50, 3)));
        assert_eq!(failures.record(&others(Some(3)), 60, &config), None);
        assert_eq!(failures.suspect, Some((50, 2)));
        // somebody kills the worker meanwhile: nothing was learned
        assert_eq!(failures.record(&crash(Blame::Nobody, 20), 60, &config), None);
        assert_eq!(failures.suspect, Some((50, 2)));
        // the tick goes well without it, and something else fails later
        assert_eq!(failures.record(&crash(Blame::Nobody, 55), 60, &config), Some((50, 2)));
        assert_eq!(failures.suspect, None);
    }

    #[test]
    fn gives_up_when_nobody_is_guilty() {
        let config = SimulationConfig { poison_crashes: 3, max_failures: 8, ..Default::default() };
        let mut failures = Failures::default();
        let mut crashes = 0;
        while failures.in_a_row <= config.max_failures {
            assert_eq!(failures.record(&crash(Blame::OneOf((0..5).map(|i| (50, i)).collect()), 49), 60, &config), None);
            crashes += 1;
            assert!(crashes < 30, "never gives up");
        }
    }
}
