//! A stage: one worker process and what surrounds it. A city, or a battle on a copy of a city.
//!
//! The actor in this file owns the clock and closes a turn every 100 ms: the inputs that arrived get the first tick of the
//! turn, are written to the journal, and only then go to the worker and to whoever is watching. It never waits for the
//! worker: answers are handled when they come. What the events mean for the empire is up to [`effects`], which runs next to
//! it in order.

mod clock;
pub mod effects;
pub mod journal;
mod presence;
mod recovery;
pub mod snapshot;
mod turns;
mod watcher;

use crate::economy::Stock;
use crate::worker::Worker;
use crate::world::World;
use claudius_ipc::{Request, Response, Summary};
use claudius_protocol::{kinds, BattleId, CloseReason, RequestError, SimEvent, SimInput, StreamKey};
use clock::Clock;
use effects::{Effects, Job, Report};
use journal::{Denied, JournalError, StageId};
use presence::Presence;
pub use recovery::simulate_again;
use recovery::{Crash, Failures};
use snapshot::Snapshot;
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use turns::{Command, Control, Past};
pub use watcher::{ConnectionId, Watcher};

/// Waits longer every time.
#[derive(Default)]
pub struct Backoff(u32);

impl Backoff {
    pub async fn wait(&mut self) {
        tokio::time::sleep(self.next()).await;
    }

    fn next(&mut self) -> Duration {
        let delay = Duration::from_millis(50 << self.0.min(7));
        self.0 += 1;
        delay.min(Duration::from_secs(5))
    }
}

pub enum StageMessage {
    Join(Watcher),
    Leave {
        connection: ConnectionId,
        reason: CloseReason,
    },
    Resync {
        connection: ConnectionId,
    },
    Command {
        connection: ConnectionId,
        seq: u32,
        input: SimInput,
    },
    HashReport {
        connection: ConnectionId,
        tick: u32,
        hash: u64,
    },
    /// Save and stop: the battle goes on with the city.
    Freeze(BattleId),
    /// Somebody else needs the place: go to sleep if nobody is watching.
    MakeRoom,
    Shutdown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartReason {
    Player,
    /// Something in the inbox, or a journal that was left without its effects.
    Errand,
    /// It was running when the server stopped, or somebody else needed its place.
    GoOn,
    /// Only to give a battle the last state of the city.
    Freeze(BattleId),
    Battle,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Saved, without a worker until somebody needs it.
    Asleep,
    Frozen(BattleId),
    BattleOver,
    /// Saved because the server ends.
    Stopped,
    Denied(Denied),
    Failed(String),
    Fenced,
}

/// What is left of a stage.
pub struct Ended {
    pub key: StreamKey,
    pub outcome: Outcome,
    /// They asked to enter when it was too late.
    pub late: Vec<Watcher>,
}

/// Shared with the supervisor.
#[derive(Default)]
pub struct Status {
    pub watchers: AtomicUsize,
    /// It only goes on without its governor: others need the place more.
    pub resting: AtomicBool,
    /// Set by the supervisor when there may be new rows in the inbox.
    pub inbox: AtomicBool,
}

/// Why the normal life of the stage was interrupted.
enum Trouble {
    Crash(Crash),
    Fenced,
    Failed(String),
}

impl From<JournalError> for Trouble {
    fn from(error: JournalError) -> Self {
        match error {
            JournalError::Fenced => Trouble::Fenced,
            JournalError::Failed(error) => Trouble::Failed(format!("{error:#}")),
        }
    }
}

/// Reasons to stop, the most important last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Stop {
    Sleep,
    Shutdown,
    Freeze(BattleId),
    BattleFinished,
}

/// Something asked to the worker.
enum Question {
    Run {
        until: u32,
        inputs: Vec<Past>,
    },
    Save,
    /// What the city has, for the rules of its trade.
    Summary,
}

/// A snapshot on its way.
struct Saving {
    asked_at: Instant,
    /// The one after which nothing else runs.
    is_last: bool,
    store: bool,
    /// Set once the worker answered.
    compressing: Option<JoinHandle<anyhow::Result<Snapshot>>>,
}

struct Stage {
    world: Arc<World>,
    id: StageId,
    mailbox: mpsc::Receiver<StageMessage>,
    status: Arc<Status>,
    worker: Worker,
    effects: Effects,
    clock: Clock,
    /// 1 is the normal speed.
    pace: f64,
    presence: Presence,

    /// Last tick that everybody may simulate. Its inputs are in the journal.
    allowed: u32,
    /// Last tick that the worker simulated.
    ran: u32,
    /// All the events up to this tick were given to `effects`.
    handed: u32,
    asked: VecDeque<Question>,
    /// Since when the worker owes us the answer to the first question.
    waiting_since: Instant,
    failures: Failures,

    watchers: Vec<Watcher>,
    /// Waiting for a snapshot.
    joining: Vec<Watcher>,
    commands: Vec<Command>,
    inbox_waiting: bool,
    /// Last snapshot, with every input after it.
    latest: Option<Arc<Snapshot>>,
    history: VecDeque<Past>,
    saving: Option<Saving>,
    last_stored: Instant,
    /// Tick of the last snapshot given to `effects`, and of the last one that is in the database.
    storing: Option<u32>,
    stored: Option<u32>,

    hashes: VecDeque<(u32, u64)>,
    /// To be announced in the next turn.
    new_hash: Option<(u32, u64)>,

    had_players: bool,
    busy_at: Instant,
    /// Legions that walk out of the city or into it: `(march, formation)`. The empire waits for them, so it is an errand.
    walking: HashSet<(i64, i32)>,
    control: Control,

    stop: Option<Stop>,
    /// Hash of the final state of a battle.
    final_hash: Option<u64>,
    /// `EVT_BATTLE_FINISHED` and whatever came after it, for the unit that closes the battle.
    farewell: Vec<SimEvent>,
    /// The final state is with `effects`: the worker is of no use any more.
    closing: bool,
}

/// Runs a stage until it has nothing to do, the server ends, or it cannot go on.
pub async fn run(
    world: Arc<World>,
    key: StreamKey,
    reason: StartReason,
    mut mailbox: mpsc::Receiver<StageMessage>,
    status: Arc<Status>,
) -> Ended {
    let gauge = match key {
        StreamKey::City(_) => &world.metrics().cities_active,
        StreamKey::Battle(_) => &world.metrics().battles_active,
    };
    gauge.add(1);
    let _active = scopeguard(|| {
        gauge.add(-1);
        if status.resting.swap(false, Ordering::Relaxed) {
            world.metrics().cities_resting.add(-1);
        }
    });

    let mut stage = match Stage::start(world.clone(), key, reason, &mut mailbox, status.clone()).await {
        Ok(stage) => stage,
        Err((outcome, id)) => {
            report_end(&world, key, &outcome, id.as_ref()).await;
            return Ended { key, outcome, late: drain(&mut mailbox) };
        }
    };
    let outcome = stage.live().await;
    stage.say_goodbye(&outcome);
    report_end(&world, key, &outcome, Some(&stage.id)).await;
    let late = drain(&mut stage.mailbox);
    Ended { key, outcome, late }
}

struct ScopeGuard<F: Fn()>(F);

fn scopeguard<F: Fn()>(at_the_end: F) -> ScopeGuard<F> {
    ScopeGuard(at_the_end)
}

impl<F: Fn()> Drop for ScopeGuard<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

fn drain(mailbox: &mut mpsc::Receiver<StageMessage>) -> Vec<Watcher> {
    mailbox.close();
    let messages = std::iter::from_fn(|| mailbox.try_recv().ok());
    messages
        .filter_map(|message| if let StageMessage::Join(watcher) = message { Some(watcher) } else { None })
        .collect()
}

async fn report_end(world: &World, key: StreamKey, outcome: &Outcome, id: Option<&StageId>) {
    match outcome {
        Outcome::Failed(reason) => {
            tracing::error!(stage = ?key, reason, "the stage cannot go on");
            world.metrics().stages_failed_total.inc();
            if let Some(stage) = id {
                if let Err(error) = (journal::Journal { world, stage }).mark_failed(reason).await {
                    tracing::warn!(stage = ?key, error = format!("{error:#}"), "cannot mark the stage as failed");
                }
            }
        }
        Outcome::Fenced => tracing::error!(stage = ?key, "somebody else took the stage: is another server running?"),
        outcome => tracing::info!(stage = ?key, ?outcome, "stage ended"),
    }
}

impl Stage {
    async fn live(&mut self) -> Outcome {
        let mut turns = tokio::time::interval(self.world.config.simulation.turn);
        turns.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            let result = tokio::select! {
                message = self.mailbox.recv() => {
                    // without a supervisor there is nobody to work for
                    self.on_message(message.unwrap_or(StageMessage::Shutdown));
                    Ok(())
                }
                response = self.worker.receive(), if !self.closing => self.on_response(response).await,
                snapshot = compressed(&mut self.saving) => self.on_snapshot(snapshot),
                report = self.effects.report() => match report {
                    Some(Report::BattleClosed) => return Outcome::BattleOver,
                    Some(Report::Stored { tick }) => {
                        self.last_stored = Instant::now();
                        self.stored = Some(tick);
                        Ok(())
                    }
                    Some(Report::Fenced) => Err(Trouble::Fenced),
                    None => Err(Trouble::Failed("the task of the effects died".into())),
                },
                _ = turns.tick() => self.on_time().await,
            };
            let mut result = result;
            while let Err(trouble) = result {
                result = match trouble {
                    Trouble::Crash(crash) => self.recover(crash).await,
                    Trouble::Fenced => return Outcome::Fenced,
                    Trouble::Failed(reason) => return Outcome::Failed(reason),
                };
            }
            if let Some(outcome) = self.go_on_stopping() {
                return outcome;
            }
            let watchers = self.watchers.len() + self.joining.len();
            if self.status.watchers.swap(watchers, Ordering::Relaxed) != watchers {
                self.presence.update(watchers > 0, Instant::now());
            }
            let resting = self.is_resting();
            if self.status.resting.swap(resting, Ordering::Relaxed) != resting {
                self.world.metrics().cities_resting.add(if resting { 1 } else { -1 });
            }
        }
    }

    fn on_message(&mut self, message: StageMessage) {
        match message {
            StageMessage::Join(watcher) => self.on_join(watcher),
            StageMessage::Leave { connection, reason } => {
                for list in [&mut self.watchers, &mut self.joining] {
                    if let Some(index) = list.iter().position(|w| w.connection == connection) {
                        list.swap_remove(index).close_stream(self.id.key, reason);
                        self.busy_at = Instant::now();
                    }
                }
            }
            StageMessage::Resync { connection } => {
                if let Some(index) = self.watchers.iter().position(|w| w.connection == connection) {
                    let mut watcher = self.watchers.swap_remove(index);
                    watcher.asked_at = Instant::now();
                    self.join(watcher);
                }
            }
            StageMessage::Command { connection, seq, input } => self.on_command(connection, seq, input),
            StageMessage::HashReport { connection, tick, hash } => self.on_hash_report(connection, tick, hash),
            StageMessage::Freeze(battle) => self.begin_stop(Stop::Freeze(battle)),
            StageMessage::MakeRoom => {
                if self.is_idle() {
                    self.begin_stop(Stop::Sleep);
                }
            }
            StageMessage::Shutdown => self.begin_stop(Stop::Shutdown),
        }
    }

    fn on_join(&mut self, mut watcher: Watcher) {
        match self.stop {
            None => {}
            Some(Stop::Sleep) => {
                // it was only going to sleep, and everything is still here
                self.stop = None;
                if let Some(saving) = &mut self.saving {
                    saving.is_last = false;
                }
            }
            Some(Stop::Freeze(_)) => return watcher.refuse(RequestError::Besieged),
            Some(Stop::BattleFinished) => return watcher.refuse(RequestError::NotFound),
            Some(Stop::Shutdown) => return watcher.refuse(RequestError::Internal),
        }
        self.watchers.retain(|w| w.account != watcher.account);
        self.joining.retain(|w| w.account != watcher.account);
        watcher.accept();
        self.had_players = true;
        self.join(watcher);
    }

    async fn on_response(&mut self, response: Option<Response>) -> Result<(), Trouble> {
        let Some(response) = response else {
            let ending = self.worker.ending().await;
            return Err(Trouble::Crash(Crash::new(ending.to_string())));
        };
        self.waiting_since = Instant::now();
        match (self.asked.pop_front(), response) {
            (Some(Question::Run { until, inputs }), Response::Ran { tick, results, events, hash }) if tick == until => {
                self.on_ran(tick, &inputs, &results, events, hash);
                Ok(())
            }
            (Some(Question::Save), Response::Saved { tick, snapshot }) if self.saving.is_some() => {
                let compressing = tokio::spawn(Snapshot::compress(tick, self.world.sim_build.clone(), snapshot));
                self.saving.as_mut().expect("checked").compressing = Some(compressing);
                Ok(())
            }
            (Some(Question::Summary), Response::Summary(Summary { treasury, stored, .. })) => {
                self.effects.push(Job::Stock(Stock { treasury, stored }));
                Ok(())
            }
            (_, Response::Failed { code, message }) => {
                Err(Trouble::Crash(Crash::new(format!("the simulation refused to go on: {message} ({code})"))))
            }
            _ => Err(Trouble::Crash(Crash::new("the worker answered something else"))),
        }
    }

    fn on_ran(&mut self, tick: u32, inputs: &[Past], results: &[i32], events: Vec<SimEvent>, hash: Option<u64>) {
        let metrics = self.world.metrics();
        metrics.ticks_total.add(tick.saturating_sub(self.ran).into());
        if tick > self.ran {
            metrics.tick_lag_seconds.observe(self.clock.due(tick).elapsed());
        }
        self.ran = tick;
        self.failures.progress(tick, self.world.config.simulation.ticks_per_second);
        for (past, &result) in inputs.iter().zip(results) {
            self.on_result(past, result);
        }
        if let Some(hash) = hash {
            // there may be more turns to simulate, with or without a hash
            if self.stop == Some(Stop::BattleFinished) && tick == self.allowed {
                self.final_hash = Some(hash);
            }
            self.hashes.push_back((tick, hash));
            self.new_hash = Some((tick, hash));
            if self.hashes.len() > 32 {
                self.hashes.pop_front();
            }
        }
        self.take_events(tick, events);
    }

    /// Everything that happened after the last call, up to `tick`.
    fn take_events(&mut self, tick: u32, mut events: Vec<SimEvent>) {
        for event in &events {
            if let (kinds::EVT_LEGION_DEPARTED | kinds::EVT_LEGION_HOME, [low, high, formation, ..]) =
                (event.kind, &event.args[..])
            {
                self.walking.remove(&(claudius_protocol::ref_from_args(*low, *high), *formation));
            }
            self.control.on_event(event.kind);
        }
        // after a recovery the past happens again
        events.retain(|event| event.tick > self.handed);
        // a city that only woke up for an errand has to be able to go to sleep again
        let is_alive = self.stop.is_none() && (self.is_watched() || self.is_resting());
        let has_report = events.iter().any(|event| event.kind == kinds::EVT_CITY_REPORT);
        if has_report && is_alive && matches!(self.id.key, StreamKey::City(_)) {
            self.ask(&Request::Summary, Question::Summary);
        }
        if self.farewell.is_empty() && matches!(self.id.key, StreamKey::Battle(_)) {
            if let Some(index) = events.iter().position(|event| event.kind == kinds::EVT_BATTLE_FINISHED) {
                self.farewell = events.split_off(index);
                self.handed = self.farewell[0].tick - 1;
                self.effects.push(Job::Events { up_to: self.handed, events });
                self.begin_stop(Stop::BattleFinished);
                return;
            }
        }
        if self.farewell.is_empty() {
            self.handed = tick;
            self.effects.push(Job::Events { up_to: tick, events });
        } else {
            self.farewell.extend(events);
        }
    }

    fn on_snapshot(&mut self, snapshot: anyhow::Result<Snapshot>) -> Result<(), Trouble> {
        let Some(saving) = self.saving.take() else { return Ok(()) };
        let snapshot = match snapshot {
            Ok(snapshot) => Arc::new(snapshot),
            Err(error) => return Err(Trouble::Failed(format!("saving: {error:#}"))),
        };
        let metrics = self.world.metrics();
        metrics.snapshot_seconds.observe(saving.asked_at.elapsed());
        metrics.snapshot_bytes_total.add(snapshot.data.len() as u64);
        self.history.retain(|past| past.tick > snapshot.tick);
        self.latest = Some(snapshot.clone());
        for watcher in std::mem::take(&mut self.joining) {
            self.send_snapshot(watcher, &snapshot);
        }
        if self.stop == Some(Stop::BattleFinished) && saving.is_last {
            let (events, hash) = (std::mem::take(&mut self.farewell), self.final_hash.unwrap_or_default());
            self.closing = true;
            self.effects.push(Job::CloseBattle { snapshot, events, hash });
        } else if saving.store && self.farewell.is_empty() {
            // with a farewell, it would confirm the end of the battle before its effects
            self.storing = Some(snapshot.tick);
            self.effects.push(Job::Store(snapshot));
        }
        Ok(())
    }

    async fn on_time(&mut self) -> Result<(), Trouble> {
        let config = &self.world.config.simulation;
        if !self.asked.is_empty() && self.waiting_since.elapsed() > config.worker_timeout {
            return Err(Trouble::Crash(Crash::new("it does not answer")));
        }
        if self.stop.is_some() {
            return Ok(());
        }
        self.inbox_waiting |= self.status.inbox.swap(false, Ordering::AcqRel);
        let grace = if self.had_players { config.idle_grace } else { config.errand_grace };
        // a legion that never arrives must not keep the city awake for ever
        let errands = !self.walking.is_empty() && self.busy_at.elapsed() < config.errand_limit;
        let resting = self.is_resting();
        let is_informed = self.news_of_governor(Instant::now()).is_none();
        if self.is_idle() && !errands && !resting && is_informed && self.busy_at.elapsed() >= grace {
            self.begin_stop(Stop::Sleep);
            return Ok(());
        }
        let pace = if resting && !errands { config.absence_speed } else { 1.0 };
        if self.pace != pace {
            self.pace = pace;
            self.clock = Clock::new(config, pace, self.allowed, Instant::now());
        }
        if self.last_stored.elapsed() >= config.snapshot_interval.div_f64(pace) && self.saving.is_none() {
            self.last_stored = Instant::now();
            self.save(true, false);
        }
        self.close_turn().await
    }

    fn is_idle(&self) -> bool {
        matches!(self.id.key, StreamKey::City(_))
            && self.watchers.is_empty()
            && self.joining.is_empty()
            && !self.inbox_waiting
    }

    fn ask(&mut self, request: &Request, question: Question) {
        if self.asked.is_empty() {
            self.waiting_since = Instant::now();
        }
        self.worker.send(request);
        self.asked.push_back(question);
    }

    fn save(&mut self, store: bool, is_last: bool) {
        self.saving = Some(Saving { asked_at: Instant::now(), is_last, store, compressing: None });
        self.ask(&Request::Save, Question::Save);
    }

    /// No more turns. What was already allowed is simulated and saved.
    fn begin_stop(&mut self, stop: Stop) {
        if self.stop.is_some_and(|current| current >= stop) {
            return;
        }
        tracing::debug!(stage = ?self.id.key, ?stop, "stopping");
        self.stop = Some(stop);
        let reason = if matches!(stop, Stop::Freeze(_)) { RequestError::Besieged } else { RequestError::Internal };
        for command in std::mem::take(&mut self.commands) {
            self.refuse_command(command.connection, command.seq, reason);
        }
    }

    /// Asks for the last snapshot once the worker has nothing else to do, and ends when it is in the database.
    fn go_on_stopping(&mut self) -> Option<Outcome> {
        let stop = self.stop?;
        if !self.asked.is_empty() || self.saving.is_some() || self.closing {
            return None;
        }
        let outcome = match stop {
            Stop::BattleFinished if self.final_hash.is_some() => {
                self.save(true, true);
                return None;
            }
            Stop::BattleFinished => {
                self.run(self.ran, Vec::new(), true);
                return None;
            }
            Stop::Sleep => Outcome::Asleep,
            Stop::Shutdown => Outcome::Stopped,
            Stop::Freeze(battle) => Outcome::Frozen(battle),
        };
        if self.stored == Some(self.ran) {
            return Some(outcome);
        }
        if self.storing != Some(self.ran) {
            self.save(true, true);
        }
        None
    }

    fn say_goodbye(&mut self, outcome: &Outcome) {
        let reason = match outcome {
            Outcome::Frozen(battle) => CloseReason::Besieged(*battle),
            Outcome::BattleOver => CloseReason::BattleOver,
            _ => CloseReason::ServerError,
        };
        for watcher in self.watchers.drain(..).chain(self.joining.drain(..)) {
            watcher.close_stream(self.id.key, reason);
        }
        self.status.watchers.store(0, Ordering::Relaxed);
    }
}

async fn compressed(saving: &mut Option<Saving>) -> anyhow::Result<Snapshot> {
    match saving {
        Some(Saving { compressing: Some(task), .. }) => task.await?,
        _ => std::future::pending().await,
    }
}
