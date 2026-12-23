//! Turns, and the players who receive them.

use super::journal::{Entry, Journal};
use super::snapshot::Snapshot;
use super::watcher::{ConnectionId, Watcher};
use super::{Question, Stage, Trouble};
use crate::config::SimulationConfig;
use claudius_ipc::Request;
use claudius_protocol::kinds::*;
use claudius_protocol::{
    ref_from_args, RequestError, ServerMessage, SimInput, StreamKey, Turn, TurnInput, HASH_INTERVAL_TICKS,
};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Instant;

const MAX_COMMANDS_PER_TURN: usize = 200;
const MAX_INBOX_PER_TURN: usize = 200;
const MAX_WAITING_COMMANDS: usize = 2000;
/// Inputs in one of the turns that bring a new watcher up to date.
const MAX_INPUTS_PER_MESSAGE: usize = 1000;
/// Seconds that the clock may be ahead of the worker, or of the effects of the events.
const MAX_AHEAD: f64 = 2.0;
const MAX_WITHOUT_EFFECTS: f64 = 60.0;

/// A command that waits for the next turn.
pub struct Command {
    pub connection: ConnectionId,
    pub seq: u32,
    pub input: SimInput,
}

/// An input that is part of the history.
#[derive(Clone, Debug)]
pub struct Past {
    pub tick: u32,
    pub index: u32,
    pub input: SimInput,
    /// The connection that sent it, and its number there.
    pub origin: Option<(ConnectionId, u32)>,
}

/// Who plays each side of a battle: the human if there is one, otherwise the AI.
#[derive(Default)]
pub struct Control {
    /// `SYS_BATTLE_BEGIN` was applied and `EVT_BATTLE_ENDED` did not come yet.
    active: bool,
    sides: [Side; 2],
}

#[derive(Default)]
struct Side {
    /// What the simulation was told last.
    applied: Option<i32>,
    last_seen: Option<Instant>,
}

const FACTIONS: [u8; 2] = [FACTION_CITY, FACTION_ATTACKER];

impl Control {
    pub fn on_input(&mut self, input: &SimInput) {
        match (input.kind, &input.args[..]) {
            (SYS_BATTLE_BEGIN, [_, _, _, _, defender, attacker, ..]) => {
                self.active = true;
                self.sides[0].applied = Some(*defender);
                self.sides[1].applied = Some(*attacker);
            }
            (SYS_BATTLE_CONTROL, [faction, control, ..]) => {
                if let Some(side) = FACTIONS.iter().position(|&f| i32::from(f) == *faction) {
                    self.sides[side].applied = Some(*control);
                }
            }
            _ => {}
        }
    }

    pub fn on_event(&mut self, kind: u16) {
        if kind == EVT_BATTLE_ENDED {
            self.active = false;
        }
    }

    /// The inputs that make the simulation agree with who is here.
    fn changes(&mut self, watchers: &[&Watcher], config: &SimulationConfig, now: Instant) -> Vec<SimInput> {
        let mut inputs = Vec::new();
        for (side, faction) in self.sides.iter_mut().zip(FACTIONS) {
            let is_here = watchers.iter().any(|watcher| watcher.faction == faction);
            if is_here {
                side.last_seen = Some(now);
            }
            // after a restart of the server the players get some time to come back
            let last_seen = *side.last_seen.get_or_insert(now);
            let wanted = match (is_here, side.applied) {
                (true, _) => CONTROL_HUMAN,
                (false, Some(CONTROL_HUMAN)) if now - last_seen < config.control_grace => CONTROL_HUMAN,
                _ => CONTROL_AI,
            };
            if self.active && side.applied != Some(wanted) {
                inputs.push(SimInput::new(SYS_BATTLE_CONTROL, 0, [faction.into(), wanted]));
            }
        }
        inputs
    }
}

/// `SIM_ERR_DUPLICATE_REF` of the engine.
const DUPLICATE_REF: i32 = 5;

fn refusal(result: i32) -> RequestError {
    match result {
        1 | 2 => RequestError::Invalid,
        _ => RequestError::Refused,
    }
}

/// Number of a bulk transfer, unique for the whole server.
fn next_bulk() -> u32 {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Stage {
    /// Allows the ticks that are due. Their inputs are in the journal before anybody hears about them.
    pub(super) async fn close_turn(&mut self) -> Result<(), Trouble> {
        let config = &self.world.config.simulation;
        let ticks = |seconds: f64| (seconds * config.ticks_per_second).max(20.0) as u32;
        if self.allowed - self.ran > ticks(MAX_AHEAD)
            || self.handed.saturating_sub(self.effects.confirmed()) > ticks(MAX_WITHOUT_EFFECTS)
        {
            return Ok(());
        }
        let now = Instant::now();
        let Some(advance) = self.clock.advance(self.allowed, now) else { return Ok(()) };
        if advance.dropped > 0 {
            tracing::warn!(stage = ?self.id.key, ticks = advance.dropped, "too late to catch up, time was lost");
            self.world.metrics().ticks_dropped_total.add(advance.dropped.into());
        }

        let tick = self.allowed + 1;
        let mut inputs: Vec<(SimInput, Option<(ConnectionId, u32)>)> = Vec::new();
        let governor = self.news_of_governor(now);
        if let Some(is_there) = governor {
            inputs.push((SimInput::new(SYS_SET_ABSENCE, 0, [i32::from(!is_there)]), None));
        }
        let mut taken = Vec::new();
        if self.inbox_waiting {
            match (Journal { world: &self.world, stage: &self.id }).inbox(MAX_INBOX_PER_TURN).await {
                Ok(rows) => {
                    self.inbox_waiting = rows.len() == MAX_INBOX_PER_TURN;
                    for row in rows {
                        taken.push(row.id);
                        match row.input {
                            Some(input) => inputs.push((input, None)),
                            None => tracing::error!(stage = ?self.id.key, row = row.id, "unreadable input dropped"),
                        }
                    }
                }
                Err(error) => {
                    tracing::warn!(stage = ?self.id.key, error = format!("{error:#}"), "cannot read the inbox")
                }
            }
        }
        if matches!(self.id.key, StreamKey::Battle(_)) {
            for (input, _) in &inputs {
                self.control.on_input(input);
            }
            let watchers: Vec<&Watcher> = self.watchers.iter().chain(&self.joining).collect();
            for input in self.control.changes(&watchers, config, now) {
                self.control.on_input(&input);
                inputs.push((input, None));
            }
        }
        let count = self.commands.len().min(MAX_COMMANDS_PER_TURN);
        inputs.extend(self.commands.drain(..count).map(|c| (c.input, Some((c.connection, c.seq)))));

        let new: Vec<Past> =
            (0..).zip(inputs).map(|(index, (input, origin))| Past { tick, index, input, origin }).collect();
        if !new.is_empty() || !taken.is_empty() {
            let entry = |past: &Past| Entry { tick, index: past.index, input: past.input.clone() };
            let entries: Vec<Entry> = new.iter().map(entry).collect();
            Journal { world: &self.world, stage: &self.id }.write(&entries, &taken, governor).await?;
        }
        if let Some(is_there) = governor {
            self.presence.on_told(is_there, config.absence_time, Instant::now());
        }
        if !taken.is_empty() {
            self.busy_at = Instant::now();
        }

        // from here on it happened
        self.allowed = advance.until;
        let every = config.hash_every.saturating_mul(HASH_INTERVAL_TICKS);
        let hash = self.new_hash.take();
        self.broadcast(tick, advance.until, &new, hash);
        self.history.extend(new.iter().cloned());
        let hashed = advance.until / every * every;
        if hashed >= tick {
            self.run(hashed, new, true);
            if hashed < advance.until {
                self.run(advance.until, Vec::new(), false);
            }
        } else {
            self.run(advance.until, new, false);
        }
        Ok(())
    }

    pub(super) fn run(&mut self, until: u32, inputs: Vec<Past>, want_hash: bool) {
        let request = Request::Run {
            until,
            inputs: inputs.iter().map(|past| (past.tick, past.input.clone())).collect(),
            want_hash,
        };
        self.ask(&request, Question::Run { until, inputs });
    }

    fn broadcast(&mut self, from: u32, until: u32, inputs: &[Past], hash: Option<(u32, u64)>) {
        let before = self.watchers.len();
        self.watchers.retain(|watcher| {
            let hash = hash.filter(|(tick, _)| *tick > watcher.since);
            watcher.send(&ServerMessage::Turn(turn_for(watcher, from, until, inputs, hash)))
        });
        if self.watchers.len() < before {
            self.busy_at = Instant::now();
        }
    }

    /// The last snapshot if it is recent, or else a new one as soon as the worker has it.
    pub(super) fn join(&mut self, watcher: Watcher) {
        let config = &self.world.config.simulation;
        let max_age = (config.join_snapshot_age.as_secs_f64() * config.ticks_per_second) as u32;
        match self.latest.clone() {
            Some(latest) if self.allowed - latest.tick <= max_age => self.send_snapshot(watcher, &latest),
            _ => {
                self.joining.push(watcher);
                if self.saving.is_none() {
                    self.save(false, false);
                }
            }
        }
    }

    /// The snapshot, and every turn since then.
    pub(super) fn send_snapshot(&mut self, mut watcher: Watcher, snapshot: &Arc<Snapshot>) {
        let bulk = next_bulk();
        let coming = ServerMessage::SnapshotComing { stream: self.id.key, tick: snapshot.tick, bulk };
        watcher.since = snapshot.tick;
        if !watcher.send(&coming) || !watcher.check(watcher.sender.send_bulk(bulk, snapshot.data.clone())) {
            self.busy_at = Instant::now();
            return;
        }
        self.world.metrics().join_seconds.observe(watcher.asked_at.elapsed());

        let missed: Vec<Past> = self.history.iter().filter(|past| past.tick > snapshot.tick).cloned().collect();
        let mut from = snapshot.tick + 1;
        let mut rest = &missed[..];
        while from <= self.allowed {
            // the inputs of one tick stay together
            let mut count = rest.len();
            let mut until = self.allowed;
            if count > MAX_INPUTS_PER_MESSAGE {
                until = rest[MAX_INPUTS_PER_MESSAGE].tick.max(from + 1) - 1;
                count = rest.partition_point(|past| past.tick <= until);
            }
            let (now, later) = rest.split_at(count);
            if !watcher.send(&ServerMessage::Turn(turn_for(&watcher, from, until, now, None))) {
                return;
            }
            (from, rest) = (until + 1, later);
        }
        self.watchers.push(watcher);
    }

    pub(super) fn on_command(&mut self, connection: ConnectionId, seq: u32, mut input: SimInput) {
        let watcher = self.watchers.iter().chain(&self.joining).find(|watcher| watcher.connection == connection);
        let Some(watcher) = watcher else { return };
        input.faction = watcher.faction;
        let is_battle = matches!(self.id.key, StreamKey::Battle(_));
        let refused = if input.kind == 0 || input.is_system() {
            Some(RequestError::Invalid)
        } else if is_battle && !input.is_military() {
            Some(RequestError::Besieged)
        } else if input.faction == FACTION_ALLY {
            // whose legions help the city only watches
            Some(RequestError::Refused)
        } else if self.stop.is_some_and(|stop| stop != super::Stop::Sleep) {
            Some(RequestError::Internal)
        } else if self.commands.len() >= MAX_WAITING_COMMANDS {
            Some(RequestError::RateLimited)
        } else {
            None
        };
        match refused {
            Some(reason) => self.refuse_command(connection, seq, reason),
            None => self.commands.push(Command { connection, seq, input }),
        }
    }

    pub(super) fn refuse_command(&self, connection: ConnectionId, seq: u32, reason: RequestError) {
        let watcher = self.watchers.iter().chain(&self.joining).find(|watcher| watcher.connection == connection);
        if let Some(watcher) = watcher {
            watcher.send(&ServerMessage::CommandRefused { seq, reason });
        }
    }

    /// What the simulation said about an input.
    pub(super) fn on_result(&mut self, past: &Past, result: i32) {
        if result == 0 {
            return self.on_applied(&past.input);
        }
        match past.origin {
            Some((connection, seq)) => self.refuse_command(connection, seq, refusal(result)),
            // what is asked again after a crash or a long silence is done only once
            None if result == DUPLICATE_REF => {
                tracing::info!(stage = ?self.id.key, tick = past.tick, input = ?past.input, "it was done before");
            }
            None => {
                self.world.metrics().inputs_refused_by_simulation_total.inc();
                tracing::error!(stage = ?self.id.key, tick = past.tick, input = ?past.input, result,
                    "the simulation refused an input of the server");
            }
        }
    }

    pub(super) fn on_applied(&mut self, input: &SimInput) {
        if let (SYS_LEGION_DISPATCH | SYS_LEGION_RETURN, [low, high, formation, ..]) = (input.kind, &input.args[..]) {
            self.walking.insert((ref_from_args(*low, *high), *formation));
        }
    }

    pub(super) fn on_hash_report(&mut self, connection: ConnectionId, tick: u32, hash: u64) {
        let Some(&(_, ours)) = self.hashes.iter().find(|(known, _)| *known == tick) else { return };
        if ours == hash {
            self.world.metrics().hashes_matched_total.inc();
        } else {
            self.world.metrics().desyncs_total.inc();
            let account = self.watchers.iter().find(|w| w.connection == connection).map(|w| w.account);
            tracing::warn!(stage = ?self.id.key, account, tick, "the copy of a player is different");
        }
    }
}

fn turn_for(watcher: &Watcher, from: u32, until: u32, inputs: &[Past], hash: Option<(u32, u64)>) -> Turn {
    let input = |past: &Past| TurnInput {
        tick: past.tick,
        input: past.input.clone(),
        own_seq: past.origin.and_then(|(connection, seq)| (connection == watcher.connection).then_some(seq)),
    };
    Turn { from, until, inputs: inputs.iter().map(input).collect(), hash }
}

#[cfg(test)]
mod tests {
    use super::*;
    use claudius_protocol::{encode, MAX_FRAME};

    #[test]
    fn the_largest_turn_fits_in_a_frame() {
        let input = TurnInput {
            tick: u32::MAX,
            input: SimInput::new(u16::MAX, u8::MAX, vec![i32::MIN; claudius_protocol::MAX_ARGS]),
            own_seq: Some(u32::MAX),
        };
        let per_tick = MAX_COMMANDS_PER_TURN + MAX_INBOX_PER_TURN + FACTIONS.len();
        let inputs = vec![input; MAX_INPUTS_PER_MESSAGE + per_tick];
        let turn = Turn { from: u32::MAX, until: u32::MAX, inputs, hash: Some((u32::MAX, u64::MAX)) };
        assert!(encode(&ServerMessage::Turn(turn)).len() <= MAX_FRAME);
    }
}
