use claudius_ipc::{Engine, Legion, Refusal, Summary};
use claudius_protocol::kinds::*;
use claudius_protocol::{ref_args, ref_from_args, SimEvent, SimInput, TICKS_PER_MONTH};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

const RESOURCES: usize = 22;
const CAPACITY: i32 = 64;
/// Of a legion, out of the city or into it.
const TICKS_TO_WALK: u32 = 30;

const OK: i32 = 0;
const UNKNOWN_INPUT: i32 = 1;
const BAD_ARGS: i32 = 2;
const NOT_ALLOWED: i32 = 3;
const REJECTED: i32 = 4;
const DUPLICATE_REF: i32 = 5;
const BAD_SNAPSHOT: i32 = 6;
const NO_CITY: i32 = 8;
const BAD_MAP: i32 = 9;

/// City commands that behave like bugs of the engine, only in the fake worker.
pub mod poison {
    /// Kills the worker while the input is applied.
    pub const CRASH: u16 = 0x3ffe;
    /// The worker never answers again.
    pub const HANG: u16 = 0x3ffd;
    /// Accepted, but the next tick kills the worker.
    pub const CRASH_IN_STEP: u16 = 0x3ffc;
}

/// A city simple enough to reason about: deterministic, exact when saved and loaded, and with an answer for every system
/// input, as `src/online/sim_types.h` says. City commands cost `args[0]` denarii.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FakeCity {
    tick: u32,
    random: u64,
    treasury: i32,
    goods: Vec<i32>,
    produces: Vec<u8>,
    legions: Vec<FakeLegion>,
    refs: Vec<i64>,
    /// Everything that the governor did, mixed.
    commands: u64,
    /// Legions that walk out or in: `(tick, march, formation)`
    leaving: Vec<(u32, i64, i32)>,
    entering: Vec<(u32, i64, i32)>,
    /// With the kind of the input: the same one is never applied twice.
    marches: Vec<(i64, u16)>,
    battle: Option<FakeBattle>,
    shield: i32,
    is_away: bool,
    doomed: bool,
    #[serde(skip)]
    events: VecDeque<SimEvent>,
    #[serde(skip)]
    seq: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct FakeLegion {
    /// Formation of a legion of the city, slot of those that come from outside.
    id: i32,
    figure_type: i32,
    initial: i32,
    alive: i32,
    max: i32,
    morale: i32,
    training: i32,
    away: bool,
}

impl FakeLegion {
    fn new(id: i32, alive: i32) -> FakeLegion {
        let (figure_type, training) = (11 + id % 3, id % 2);
        FakeLegion { id, figure_type, initial: 0, alive, max: 16, morale: 80, training, away: false }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct FakeBattle {
    id: i64,
    ends: u32,
    control: [i32; 2],
    attackers: Vec<FakeLegion>,
    allies: Vec<FakeLegion>,
    begun: bool,
    ended: bool,
}

fn refuse<T>(code: i32, message: &str) -> Result<T, Refusal> {
    Err(Refusal { code, message: message.into() })
}

impl FakeCity {
    pub fn treasury(&self) -> i32 {
        self.treasury
    }

    pub fn stored(&self, resource: usize) -> i32 {
        self.goods[resource]
    }

    pub fn soldiers(&self) -> i32 {
        self.legions.iter().filter(|legion| !legion.away).map(|legion| legion.alive).sum()
    }

    /// Who plays each side of the battle, defender first.
    pub fn control(&self) -> Option<[i32; 2]> {
        self.battle.as_ref().map(|battle| battle.control)
    }

    /// References of everything that crossed the gates, in order.
    pub fn refs(&self) -> &[i64] {
        &self.refs
    }

    /// Its governor is not there.
    pub fn is_away(&self) -> bool {
        self.is_away
    }

    pub fn is_doomed(&self) -> bool {
        self.doomed
    }

    fn random(&mut self, limit: i32) -> i32 {
        self.random = self.random.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
        ((self.random >> 33) % limit.max(1) as u64) as i32
    }

    fn emit(&mut self, stepping: bool, kind: u16, args: impl Into<Vec<i32>>) {
        let tick = if stepping { self.tick } else { self.tick + 1 };
        self.events.push_back(SimEvent { tick, seq: self.seq, kind, args: args.into() });
        self.seq += 1;
    }

    fn apply_economy(&mut self, input: &SimInput) -> i32 {
        let args = &input.args;
        let has_goods = matches!(input.kind, SYS_EXPORT | SYS_IMPORT);
        if args.len() < if has_goods { 4 } else { 3 } {
            return BAD_ARGS;
        }
        let (low, high) = (args[0], args[1]);
        let reference = ref_from_args(low, high);
        let resource = if has_goods { args[2] } else { 0 };
        let amount = if has_goods { args[3] } else { args[2] };
        if reference == 0 || amount <= 0 || (has_goods && !(1..RESOURCES as i32).contains(&resource)) {
            return BAD_ARGS;
        }
        if self.refs.contains(&reference) {
            return DUPLICATE_REF;
        }
        self.refs.push(reference);
        match input.kind {
            SYS_TREASURY_CREDIT => self.treasury += amount,
            SYS_TREASURY_DEBIT => {
                let taken = if self.treasury >= amount { amount } else { 0 };
                self.treasury -= taken;
                self.emit(false, EVT_TREASURY_DEBITED, [low, high, amount, taken]);
            }
            SYS_EXPORT => {
                let removed = amount.min(self.goods[resource as usize]);
                self.goods[resource as usize] -= removed;
                self.emit(false, EVT_EXPORTED, [low, high, resource, amount, removed]);
            }
            _ => {
                let stored = amount.min(CAPACITY - self.goods[resource as usize]);
                self.goods[resource as usize] += stored;
                self.emit(false, EVT_IMPORTED, [low, high, resource, amount, stored]);
            }
        }
        OK
    }

    fn apply_war(&mut self, input: &SimInput) -> i32 {
        let args = &input.args;
        let arg = |index: usize| args.get(index).copied().unwrap_or(0);
        let reference = ref_from_args(arg(0), arg(1));
        match input.kind {
            SYS_LEGION_DISPATCH | SYS_LEGION_RETURN if self.marches.contains(&(reference, input.kind)) => DUPLICATE_REF,
            SYS_LEGION_DISPATCH => {
                self.marches.push((reference, input.kind));
                self.leaving.push((self.tick + TICKS_TO_WALK, reference, arg(2)));
                OK
            }
            SYS_LEGION_RETURN => {
                if self.leaving.iter().any(|(_, march, _)| *march == reference) {
                    return NOT_ALLOWED;
                }
                let Some(legion) = self.legions.iter_mut().find(|legion| legion.id == arg(2)) else { return BAD_ARGS };
                self.marches.push((reference, input.kind));
                (legion.alive, legion.morale) = (arg(3).clamp(0, legion.max), arg(4));
                if legion.alive == 0 {
                    // the fort is free at once
                    legion.away = false;
                    self.emit(false, EVT_LEGION_HOME, [arg(0), arg(1), arg(2), 0]);
                } else {
                    self.entering.push((self.tick + TICKS_TO_WALK, reference, arg(2)));
                }
                OK
            }
            SYS_TRIBUTE => OK,
            SYS_BATTLE_BEGIN if self.battle.is_none() && args.len() >= 6 => {
                for legion in &mut self.legions {
                    // whoever is on the way to his fort will be there before the end, and may fall
                    let is_entering = self.entering.iter().any(|(.., formation)| *formation == legion.id);
                    legion.initial = if legion.away && !is_entering { 0 } else { legion.alive };
                }
                self.battle = Some(FakeBattle {
                    id: reference,
                    ends: self.tick + arg(2) as u32,
                    control: [arg(4), arg(5)],
                    attackers: Vec::new(),
                    allies: Vec::new(),
                    begun: false,
                    ended: false,
                });
                OK
            }
            SYS_BATTLE_ADD_LEGION if args.len() >= 8 => {
                let Some(battle) = &mut self.battle else { return NOT_ALLOWED };
                if battle.ended {
                    return NOT_ALLOWED;
                }
                // allies may come at any time, but there is no battle without attackers
                let side = if arg(8) == i32::from(FACTION_ALLY) { &mut battle.allies } else { &mut battle.attackers };
                side.push(FakeLegion {
                    id: arg(2),
                    figure_type: arg(3),
                    initial: arg(4),
                    alive: arg(4),
                    max: arg(5),
                    morale: arg(6),
                    training: arg(7),
                    away: false,
                });
                battle.begun = !battle.attackers.is_empty();
                OK
            }
            SYS_BATTLE_CONTROL => {
                let Some(battle) = &mut self.battle else { return NOT_ALLOWED };
                let side = if arg(0) == i32::from(FACTION_CITY) { 0 } else { 1 };
                battle.control[side] = arg(1);
                OK
            }
            SYS_BATTLE_FINISH => {
                if self.battle.as_ref().is_some_and(|battle| battle.id != reference || !battle.ended) {
                    return NOT_ALLOWED;
                }
                self.battle = None;
                let [low, high] = ref_args(reference);
                let coins = (i64::from(self.treasury.max(0)) * i64::from(arg(3)) / 100) as i32;
                self.treasury -= coins;
                self.emit(false, EVT_BATTLE_LOOT, [low, high, 0, coins]);
                for resource in 1..RESOURCES {
                    let taken = self.goods[resource] * arg(2) / 100;
                    if taken > 0 {
                        self.goods[resource] -= taken;
                        self.emit(false, EVT_BATTLE_LOOT, [low, high, resource as i32, taken]);
                    }
                }
                self.emit(false, EVT_BATTLE_FINISHED, [low, high]);
                OK
            }
            SYS_BATTLE_NUMBERS => match &self.battle {
                Some(battle) if battle.id == reference && battle.attackers.is_empty() => OK,
                _ => NOT_ALLOWED,
            },
            SYS_SET_SHIELD => {
                self.shield = arg(0);
                OK
            }
            SYS_SET_ABSENCE => {
                self.is_away = arg(0) == 1;
                OK
            }
            SYS_RAISE_TOWN if self.tick > 0 || args.len() < 5 => NOT_ALLOWED,
            SYS_RAISE_TOWN => {
                self.legions = (1..=arg(1)).map(|id| FakeLegion::new(id, arg(2))).collect();
                OK
            }
            CMD_BATTLE_RETREAT_ALL => {
                if input.faction != FACTION_ATTACKER || self.battle.is_none() {
                    return NOT_ALLOWED;
                }
                self.end_battle(false, FACTION_CITY, 1);
                OK
            }
            CMD_LEGION_MOVE..=CMD_LEGION_WITHDRAW => {
                let own = match input.faction {
                    FACTION_CITY => &self.legions,
                    FACTION_ALLY => return NOT_ALLOWED,
                    _ => match &self.battle {
                        Some(battle) => &battle.attackers,
                        None => return NOT_ALLOWED,
                    },
                };
                if !own.iter().any(|legion| legion.id == arg(0)) {
                    return NOT_ALLOWED;
                }
                self.mix(input);
                OK
            }
            _ => UNKNOWN_INPUT,
        }
    }

    fn mix(&mut self, input: &SimInput) {
        for value in [i32::from(input.kind), i32::from(input.faction)].iter().chain(&input.args) {
            self.commands = (self.commands ^ *value as u32 as u64).wrapping_mul(0x0100_0000_01b3).rotate_left(5);
        }
    }

    fn step_battle(&mut self) {
        let Some(battle) = &self.battle else { return };
        if battle.ended || !battle.begun {
            return;
        }
        let ends = battle.ends;
        if self.tick.is_multiple_of(10) {
            let victim = self.random(1000);
            let battle = self.battle.as_mut().expect("checked");
            // soldiers of a human fight better, so that the control matters for the outcome
            let advantage = 40 * (battle.control[0] - battle.control[1]);
            let mut alive: Vec<_> = match victim % 100 < 50 + advantage {
                true => self.legions.iter_mut().chain(&mut battle.allies).collect(),
                false => battle.attackers.iter_mut().collect(),
            };
            alive.retain(|legion| !legion.away && legion.alive > 0);
            if !alive.is_empty() {
                let index = victim as usize / 100 % alive.len();
                alive[index].alive -= 1;
            }
        }
        let count = |legions: &[FakeLegion]| legions.iter().map(|legion| legion.alive).sum::<i32>();
        let (attackers, allies) = self.battle.as_ref().map_or((0, 0), |b| (count(&b.attackers), count(&b.allies)));
        if attackers == 0 {
            self.end_battle(true, FACTION_CITY, 0);
        } else if self.soldiers() + allies == 0 {
            self.end_battle(true, FACTION_ATTACKER, 4);
        } else if self.tick >= ends {
            self.end_battle(true, FACTION_CITY, 2);
        }
    }

    fn end_battle(&mut self, stepping: bool, winner: u8, reason: i32) {
        let Some(battle) = &mut self.battle else { return };
        if std::mem::replace(&mut battle.ended, true) {
            return;
        }
        let [low, high] = ref_args(battle.id);
        let mut reports = Vec::new();
        let sides =
            [(FACTION_CITY, &self.legions), (FACTION_ATTACKER, &battle.attackers), (FACTION_ALLY, &battle.allies)];
        for (faction, legions) in sides {
            for l in legions.iter().filter(|legion| legion.initial > 0) {
                reports.push([low, high, faction.into(), l.id, l.figure_type, l.initial, l.alive, l.morale]);
            }
        }
        for report in reports {
            self.emit(stepping, EVT_BATTLE_LEGION, report);
        }
        self.emit(stepping, EVT_BATTLE_ENDED, [low, high, winner.into(), reason, 3, 40]);
    }
}

impl Engine for FakeCity {
    fn build_id(&self) -> String {
        "fake".into()
    }

    /// The path is not read: a name with "bad" is a map that cannot be loaded.
    fn new_city(&mut self, map_path: &str, rules: &str, seed: u32) -> Result<(), Refusal> {
        if map_path.contains("bad") {
            return refuse(BAD_MAP, "map cannot be loaded");
        }
        let rule = |name: &str| {
            let line = rules.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix('='))?;
            line.parse().ok()
        };
        *self = FakeCity {
            random: u64::from(seed),
            treasury: rule("starting_treasury").unwrap_or(5000),
            goods: (0..RESOURCES as i32).map(|resource| if resource % 2 == 1 { 20 } else { 0 }).collect(),
            produces: vec![1 + (seed % 5) as u8, 6 + (seed % 8) as u8],
            legions: (1..=3).map(|id| FakeLegion::new(id, 16)).collect(),
            ..Default::default()
        };
        Ok(())
    }

    fn load(&mut self, snapshot: &[u8]) -> Result<(), Refusal> {
        match postcard::from_bytes(snapshot) {
            Ok(city) => {
                *self = city;
                Ok(())
            }
            Err(_) => refuse(BAD_SNAPSHOT, "invalid snapshot"),
        }
    }

    fn save(&mut self) -> Result<Vec<u8>, Refusal> {
        if self.goods.is_empty() {
            return refuse(NO_CITY, "no city loaded");
        }
        Ok(postcard::to_stdvec(self).expect("plain data"))
    }

    fn apply(&mut self, input: &SimInput) -> i32 {
        match input.kind {
            poison::CRASH | poison::HANG => BAD_ARGS,
            poison::CRASH_IN_STEP => {
                self.doomed = true;
                OK
            }
            0 => UNKNOWN_INPUT,
            1..MILITARY_FIRST => {
                let cost = input.args.first().copied().unwrap_or(0);
                if self.battle.is_some() {
                    return NOT_ALLOWED;
                }
                if cost < 0 || cost > self.treasury {
                    return REJECTED;
                }
                self.treasury -= cost;
                self.mix(input);
                OK
            }
            SYS_TREASURY_CREDIT..=SYS_IMPORT => self.apply_economy(input),
            _ => self.apply_war(input),
        }
    }

    fn step(&mut self) {
        self.tick += 1;
        self.treasury += self.random(3) - 1;
        while let Some(index) = self.leaving.iter().position(|(due, ..)| *due <= self.tick) {
            let (_, march, formation) = self.leaving.remove(index);
            let [low, high] = ref_args(march);
            let legion = self.legions.iter_mut().find(|legion| legion.id == formation && !legion.away);
            let report = match legion {
                Some(l) => {
                    l.away = true;
                    [low, high, formation, l.figure_type, l.alive, l.max, l.morale, l.training]
                }
                None => [low, high, formation, 0, 0, 0, 0, 0],
            };
            self.emit(true, EVT_LEGION_DEPARTED, report);
        }
        while let Some(index) = self.entering.iter().position(|(due, ..)| *due <= self.tick) {
            let (_, march, formation) = self.entering.remove(index);
            let legion = self.legions.iter_mut().find(|legion| legion.id == formation).expect("nobody removes forts");
            legion.away = false;
            let ([low, high], alive) = (ref_args(march), legion.alive);
            self.emit(true, EVT_LEGION_HOME, [low, high, formation, alive]);
        }
        self.step_battle();
        if self.tick.is_multiple_of(TICKS_PER_MONTH) {
            let month = (self.tick / TICKS_PER_MONTH) as i32;
            let population = 100 + self.random(50);
            let legions = self.legions.len() as i32;
            let report =
                [month / 12, month % 12, population, self.treasury, 10, 20, 30, 40, 5, 6, 30, legions, 7, 0, 60, 0];
            self.emit(true, EVT_CITY_REPORT, report);
        }
        self.seq = 0;
    }

    fn tick(&self) -> u32 {
        self.tick
    }

    fn hash(&mut self) -> u64 {
        let state = postcard::to_stdvec(self).expect("plain data");
        state.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
    }

    fn poll_event(&mut self) -> Option<SimEvent> {
        self.events.pop_front()
    }

    fn summary(&mut self) -> Result<Summary, Refusal> {
        Ok(Summary {
            tick: self.tick,
            treasury: self.treasury,
            num_legions: self.legions.len() as i32,
            in_battle: self.battle.is_some(),
            stored: self.goods.clone(),
            is_coastal: self.produces[0] == 5,
            produces: self.produces.clone(),
            ..Default::default()
        })
    }

    fn legions(&mut self) -> Vec<Legion> {
        let attackers =
            self.battle.iter().flat_map(|battle| &battle.attackers).map(|legion| (FACTION_ATTACKER, legion));
        let allies = self.battle.iter().flat_map(|battle| &battle.allies).map(|legion| (FACTION_ALLY, legion));
        let own = self.legions.iter().map(|legion| (FACTION_CITY, legion));
        let legion = |(faction, l): (u8, &FakeLegion)| Legion {
            formation: l.id,
            faction,
            figure_type: l.figure_type,
            alive: l.alive,
            max: l.max,
            morale: l.morale,
            in_city: !l.away,
        };
        own.chain(attackers).chain(allies).map(legion).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn city() -> FakeCity {
        let mut city = FakeCity::default();
        city.new_city("a.map", "starting_treasury=300", 7).unwrap();
        city
    }

    fn events(city: &mut FakeCity) -> Vec<SimEvent> {
        std::iter::from_fn(|| city.poll_event()).collect()
    }

    #[test]
    fn a_loaded_city_evolves_like_the_one_that_kept_running() {
        let mut city = city();
        assert_eq!(city.apply(&SimInput::new(SYS_LEGION_DISPATCH, FACTION_CITY, [5, 0, 2])), OK);
        (0..20).for_each(|_| city.step());
        let mut copy = FakeCity::default();
        copy.load(&city.save().unwrap()).unwrap();
        for _ in 0..2000 {
            city.step();
            copy.step();
        }
        assert_eq!(city.hash(), copy.hash());
        assert_eq!(events(&mut city), events(&mut copy));
    }

    #[test]
    fn economy_answers_with_events_of_the_next_tick() {
        let mut city = city();
        assert_eq!(city.apply(&SimInput::new(SYS_TREASURY_DEBIT, FACTION_CITY, [1, 0, 1000])), OK);
        assert_eq!(city.apply(&SimInput::new(SYS_TREASURY_DEBIT, FACTION_CITY, [1, 0, 100])), DUPLICATE_REF);
        assert_eq!(city.apply(&SimInput::new(SYS_IMPORT, FACTION_CITY, [2, 0, 1, 100, 0])), OK);
        city.step();
        let answers: Vec<_> = events(&mut city).into_iter().map(|e| (e.tick, e.seq, e.kind, e.args)).collect();
        assert_eq!(
            answers,
            [(1, 0, EVT_TREASURY_DEBITED, vec![1, 0, 1000, 0]), (1, 1, EVT_IMPORTED, vec![2, 0, 1, 100, 44])]
        );
    }

    /// Also those of a legion that was going through the gates when the siege began.
    #[test]
    fn whoever_falls_in_a_siege_is_in_the_books_once() {
        let mut fell_at_home = 0;
        for ticks_before in 0..=2 * TICKS_TO_WALK + 5 {
            let mut city = city();
            let mut books = 48;
            let mut keep_books = |city: &mut FakeCity| {
                let events = events(city);
                for SimEvent { kind, args, .. } in &events {
                    match *kind {
                        EVT_LEGION_DEPARTED => books -= args[4],
                        EVT_LEGION_HOME => books += args[3],
                        EVT_BATTLE_LEGION if args[2] == i32::from(FACTION_CITY) => books -= args[5] - args[6],
                        _ => {}
                    }
                }
                (books, events.iter().any(|event| event.kind == EVT_BATTLE_ENDED))
            };
            assert_eq!(city.apply(&SimInput::new(SYS_LEGION_DISPATCH, FACTION_CITY, [5, 0, 2])), OK);
            for tick in 0..ticks_before {
                if tick == TICKS_TO_WALK {
                    assert_eq!(city.apply(&SimInput::new(SYS_LEGION_RETURN, FACTION_CITY, [5, 0, 2, 16, 80])), OK);
                }
                city.step();
            }
            let was_entering = !city.entering.is_empty();
            assert_eq!(city.apply(&SimInput::new(SYS_BATTLE_BEGIN, FACTION_CITY, [9, 0, 18000, 50, 1, 1])), OK);
            for slot in 0..3 {
                let args = [9, 0, slot, 11, 16, 16, 80, 1];
                assert_eq!(city.apply(&SimInput::new(SYS_BATTLE_ADD_LEGION, FACTION_ATTACKER, args)), OK);
            }
            let expected = loop {
                city.step();
                if let (books, true) = keep_books(&mut city) {
                    break books;
                }
            };
            assert_eq!(city.soldiers(), expected, "the siege began {ticks_before} ticks after the dispatch");
            fell_at_home += if was_entering { 16 - city.legions[1].alive } else { 0 };
        }
        assert!(fell_at_home > 0, "the legion that came home never fought");
    }

    #[test]
    fn allies_fight_for_the_city() {
        let mut city = city();
        city.legions.clear();
        assert_eq!(city.apply(&SimInput::new(SYS_BATTLE_BEGIN, FACTION_CITY, [9, 0, 18000, 50, 1, 1])), OK);
        let mut add = |slot, faction: u8| {
            let args = [9, 0, slot, 11, 16, 16, 80, 1, faction.into(), 0];
            assert_eq!(city.apply(&SimInput::new(SYS_BATTLE_ADD_LEGION, faction, args)), OK);
        };
        add(0, FACTION_ATTACKER);
        (0..3).for_each(|slot| add(slot, FACTION_ALLY));
        let mut reports = Vec::new();
        while !reports.iter().any(|event: &SimEvent| event.kind == EVT_BATTLE_ENDED) {
            city.step();
            reports.extend(events(&mut city));
        }
        reports.retain(|event| event.kind != EVT_CITY_REPORT);
        assert_eq!(reports.pop().unwrap().args[2], i32::from(FACTION_CITY));
        let known: Vec<_> = reports.iter().map(|event| (event.args[2], event.args[3])).collect();
        assert_eq!(known, [(2, 0), (3, 0), (3, 1), (3, 2)]);
    }

    #[test]
    fn a_battle_ends_and_says_goodbye() {
        let mut city = city();
        assert_eq!(city.apply(&SimInput::new(SYS_BATTLE_BEGIN, FACTION_CITY, [9, 0, 18000, 50, 1, 1])), OK);
        assert_eq!(
            city.apply(&SimInput::new(SYS_BATTLE_ADD_LEGION, FACTION_ATTACKER, [9, 0, 0, 11, 16, 16, 80, 1])),
            OK
        );
        assert_eq!(city.apply(&SimInput::new(1, FACTION_CITY, [1])), NOT_ALLOWED);
        let finish = SimInput::new(SYS_BATTLE_FINISH, FACTION_CITY, [9, 0, 10, 10]);
        assert_eq!(city.apply(&finish), NOT_ALLOWED);
        while !events(&mut city).iter().any(|event| event.kind == EVT_BATTLE_ENDED) {
            city.step();
            assert!(city.tick() < 18001);
        }
        assert_eq!(city.apply(&finish), OK);
        assert_eq!(events(&mut city).last().unwrap().kind, EVT_BATTLE_FINISHED);
    }
}
