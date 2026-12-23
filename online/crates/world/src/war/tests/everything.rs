//! Some cities with legions and goods, thousands of random things, crashes in the middle of them, and at the end not a
//! soldier nor a load missing, nobody besieged and nobody on the road.
//!
//! The cities here do what `src/online/war_march.c` and `war_battle.c` do, without a map. `CLAUDIUS_FUZZ_SEED` repeats one
//! run and `CLAUDIUS_FUZZ_STEPS` makes it longer.

use super::scene::{Governor, Scene, NOON};
use crate::empire::{Outgoing, Unit};
use crate::testing;
use crate::{economy, goals, society, war};
use claudius_protocol::kinds::*;
use claudius_protocol::{
    ref_args, ref_from_args, AccountId, Battle, BattleId, BattleOutcome, Blockade, BlockadeId, CityId, ClientMessage,
    HelpEnd, March, MarchId, MarchState, Millis, Mission, Notice, Resource, Side, SimEvent, SimInput, SocietyNotice,
    SocietyRequest, StreamKey, TributeId, WorldUpdate, MIN_ARMY_SOLDIERS,
};
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::time::Duration;

const CITIES: usize = 8;
const FORTS: i32 = 6;
/// Denarii, wheat, iron, oil.
const GOODS: [Resource; 4] = [0, 1, 10, 17];
const LAND: [Resource; 2] = [1, 10];

const SECOND: Millis = 1000;
const MINUTE: Millis = 60 * SECOND;
const HOUR: Millis = 60 * MINUTE;
const DAY: Millis = 24 * HOUR;
/// Of the simulation.
const TICK: Millis = 50;
const LONGEST_WALK: u32 = 4800;

#[derive(Clone, Debug)]
struct Fort {
    figure_type: i32,
    soldiers: i32,
    morale: i32,
    is_out: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Road {
    /// Up to this tick.
    Leaving(u32),
    Away,
    Entering(u32),
}

#[derive(Clone, Debug)]
struct Walker {
    formation: i32,
    road: Road,
    alive: i32,
    has_fort: bool,
    /// Those who will not make it to the gate, nor to the fort when they come back. Known from the beginning, so that the
    /// same happens again when a battle is given up and its city goes back in time.
    unlucky: i32,
}

/// A legion that came from outside, of the attacker or of an ally.
#[derive(Clone, Debug)]
struct Foreigner {
    faction: u8,
    slot: i32,
    figure_type: i32,
    initial: i32,
    alive: i32,
    morale: i32,
}

#[derive(Clone, Debug)]
struct Fight {
    decided_at: u32,
    foreigners: Vec<Foreigner>,
    winner: Option<u8>,
}

/// What the snapshot of a city has.
#[derive(Clone, Debug)]
struct State {
    tick: u32,
    forts: BTreeMap<i32, Fort>,
    walkers: BTreeMap<i64, Walker>,
    /// With the kind of the input.
    refs: HashSet<(i64, u16)>,
    goods: BTreeMap<Resource, i64>,
    fight: Option<Fight>,
    /// Own soldiers that died in this city, minus the new ones.
    buried: i64,
    /// Soldiers of each legion that left the city, and that came home.
    legions: BTreeMap<i64, [i32; 2]>,
}

/// A battle on a copy of the city.
struct Siege {
    battle: BattleId,
    /// If the battle is given up, the city goes on from here.
    before: State,
    /// It said its last word.
    is_closing: bool,
    /// It did not simulate for some time.
    was_broken: bool,
    /// Times that the order to finish got lost.
    lost_ends: u32,
    outcome: Option<BattleOutcome>,
    /// `(faction, slot, alive)`
    survivors: Vec<(u8, i32, i32)>,
}

struct City {
    id: CityId,
    owner: AccountId,
    position: (i32, i32),
    state: State,
    siege: Option<Siege>,
    asleep: bool,
    /// Its simulation does not run until then.
    broken_until: Millis,
    /// Until then it reads its inbox, but does not simulate: the worker dies again and again.
    stuck_until: Millis,
    /// Read, not yet simulated.
    journal: Vec<SimInput>,
    ran_at: Millis,
    soldiers_at_first: i64,
    /// What the empire has not heard yet, in order.
    events: VecDeque<(StreamKey, SimEvent)>,
    seq: u32,
}

impl City {
    fn stage(&self) -> StreamKey {
        self.siege.as_ref().map_or(StreamKey::City(self.id), |siege| StreamKey::Battle(siege.battle))
    }

    fn tell(&mut self, kind: u16, reference: i64, args: &[i32]) {
        match kind {
            EVT_LEGION_DEPARTED => self.state.legions.entry(reference).or_default()[0] = args[2],
            EVT_LEGION_HOME => self.state.legions.entry(reference).or_default()[1] = args[1],
            _ => {}
        }
        self.seq += 1;
        let args = ref_args(reference).into_iter().chain(args.iter().copied()).collect();
        self.events.push_back((self.stage(), SimEvent { tick: self.state.tick, seq: self.seq, kind, args }));
    }

    fn is_walking(&self) -> bool {
        self.state.walkers.values().any(|walker| walker.road != Road::Away)
    }

    /// Alive in the city or away from it.
    fn soldiers(&self) -> i64 {
        let inside: i32 = self.state.forts.values().map(|fort| fort.soldiers).sum();
        inside.into()
    }

    fn departed(&mut self, reference: i64, formation: i32, alive: i32) {
        let fort = self.state.forts.get(&formation);
        let (figure_type, morale) = fort.map_or((0, 0), |fort| (fort.figure_type, fort.morale));
        self.tell(EVT_LEGION_DEPARTED, reference, &[formation, figure_type, alive, 16, morale, formation % 2]);
    }

    /// Time passes up to this tick.
    fn run(&mut self, until: u32, random: &mut StdRng) {
        self.state.tick = until;
        let arrived = |(reference, walker): (&i64, &Walker)| match walker.road {
            Road::Leaving(at) | Road::Entering(at) if at <= until => Some(*reference),
            _ => None,
        };
        let arrived: Vec<i64> = self.state.walkers.iter().filter_map(arrived).collect();
        for reference in arrived {
            let walker = self.state.walkers[&reference].clone();
            let fort = self.state.forts.get_mut(&walker.formation).expect("those without a fort do not walk");
            match walker.road {
                Road::Leaving(_) => {
                    let dead = fort.soldiers.min(walker.unlucky);
                    let alive = std::mem::take(&mut fort.soldiers) - dead;
                    self.state.buried += i64::from(dead);
                    self.departed(reference, walker.formation, alive);
                    if alive == 0 {
                        self.state.walkers.remove(&reference);
                        self.state.forts.get_mut(&walker.formation).unwrap().is_out = false;
                    } else {
                        let walker = self.state.walkers.get_mut(&reference).unwrap();
                        (walker.road, walker.alive) = (Road::Away, alive);
                    }
                }
                Road::Entering(_) => {
                    let dead = fort.soldiers.min(walker.unlucky);
                    fort.soldiers -= dead;
                    fort.is_out = false;
                    let alive = fort.soldiers;
                    self.state.buried += i64::from(dead);
                    self.state.walkers.remove(&reference);
                    self.tell(EVT_LEGION_HOME, reference, &[walker.formation, alive]);
                }
                Road::Away => {}
            }
        }
        if self.state.fight.as_ref().is_some_and(|fight| fight.winner.is_none() && fight.decided_at <= until) {
            self.decide(random);
        }
    }

    fn decide(&mut self, random: &mut StdRng) {
        let siege = self.siege.as_mut().expect("battles happen in sieges");
        let fight = self.state.fight.as_mut().expect("checked");
        let (winner, reason) = match random.random_range(0..10) {
            _ if fight.foreigners.iter().all(|legion| legion.faction == FACTION_ALLY) => (FACTION_CITY, 0),
            0..6 => (FACTION_ATTACKER, random.random_range(3..=4)),
            _ => (FACTION_CITY, random.random_range(0..=2)),
        };
        fight.winner = Some(winner);
        let destroyed = random.random_range(0..=8);
        let mut reports = Vec::new();
        let mut losses = [0; 4];
        for (&formation, fort) in self.state.forts.iter_mut().filter(|(_, fort)| fort.soldiers > 0) {
            let dead = random.random_range(0..=fort.soldiers / 2);
            reports.push([1, formation, fort.figure_type, fort.soldiers, fort.soldiers - dead, 50]);
            fort.soldiers -= dead;
            losses[usize::from(FACTION_CITY)] += dead;
            self.state.buried += i64::from(dead);
        }
        for legion in &mut fight.foreigners {
            let is_beaten = reason == 0 && legion.faction == FACTION_ATTACKER;
            let dead = if is_beaten { legion.initial } else { random.random_range(0..=legion.initial) };
            legion.alive -= dead;
            legion.morale = random.random_range(0..=100);
            losses[usize::from(legion.faction)] += dead;
            let Foreigner { faction, slot, figure_type, initial, alive, morale } = *legion;
            reports.push([faction.into(), slot, figure_type, initial, alive, morale]);
        }
        siege.survivors = fight.foreigners.iter().map(|legion| (legion.faction, legion.slot, legion.alive)).collect();
        siege.outcome = Some(BattleOutcome {
            attacker_won: winner == FACTION_ATTACKER,
            reason,
            attacker_losses: losses[usize::from(FACTION_ATTACKER)],
            defender_losses: losses[usize::from(FACTION_CITY)],
            ally_losses: losses[usize::from(FACTION_ALLY)],
            buildings_destroyed: destroyed,
            loot: Vec::new(),
        });
        let battle = siege.battle;
        for report in reports {
            self.tell(EVT_BATTLE_LEGION, battle, &report);
        }
        self.tell(EVT_BATTLE_ENDED, battle, &[winner.into(), reason, destroyed, 40]);
    }

    /// The same answers as the real simulation. `false` if it refuses the input, which has no event then.
    fn apply(&mut self, input: &SimInput, random: &mut StdRng) -> bool {
        let args = &input.args[2..];
        let reference = ref_from_args(input.args[0], input.args[1]);
        let tick = self.state.tick;
        let is_battle_input = matches!(input.kind, SYS_BATTLE_BEGIN | SYS_BATTLE_ADD_LEGION | SYS_BATTLE_FINISH);
        assert_eq!(is_battle_input, self.siege.is_some(), "{input:?} for {:?}", self.stage());
        let is_unique = !is_battle_input && input.kind != SYS_TRIBUTE;
        if is_unique && !self.state.refs.insert((reference, input.kind)) {
            return false;
        }
        match input.kind {
            SYS_LEGION_DISPATCH => {
                let formation = args[0];
                let can_leave = !random.random_ratio(1, 20);
                let fort = self.state.forts.get_mut(&formation);
                match fort.filter(|fort| can_leave && !fort.is_out && fort.soldiers > 0) {
                    Some(fort) => {
                        fort.is_out = true;
                        let road = Road::Leaving(tick + random.random_range(60..=LONGEST_WALK));
                        let unlucky = [16, 3, 1].get(random.random_range(0..12)).copied().unwrap_or(0);
                        let walker = Walker { formation, road, alive: 0, has_fort: true, unlucky };
                        self.state.walkers.insert(reference, walker);
                    }
                    None => self.departed(reference, formation, 0),
                }
            }
            SYS_LEGION_RETURN => {
                let &[formation, alive, morale] = args else { panic!("{input:?}") };
                let Some(walker) = self.state.walkers.get_mut(&reference) else {
                    self.tell(EVT_LEGION_HOME, reference, &[formation, 0]);
                    return true;
                };
                assert_eq!(walker.formation, formation);
                if walker.road != Road::Away {
                    self.state.refs.remove(&(reference, input.kind));
                    return false;
                }
                let alive = alive.clamp(0, walker.alive);
                if walker.has_fort && alive > 0 {
                    let fort = self.state.forts.get_mut(&formation).unwrap();
                    (fort.soldiers, fort.morale) = (alive, morale);
                    walker.road = Road::Entering(tick + random.random_range(60..=LONGEST_WALK));
                    return true;
                }
                if let Some(fort) = self.state.forts.get_mut(&formation).filter(|_| walker.has_fort) {
                    fort.is_out = false;
                }
                self.state.buried += i64::from(alive);
                self.state.walkers.remove(&reference);
                self.tell(EVT_LEGION_HOME, reference, &[formation, 0]);
            }
            SYS_BATTLE_BEGIN => {
                let &[duration, damage_cap, CONTROL_AI, CONTROL_AI] = args else { panic!("{input:?}") };
                assert!((1..=1_000_000).contains(&duration) && (0..=100).contains(&damage_cap));
                if self.state.fight.is_some() {
                    return false;
                }
                let decided_at = tick + random.random_range(duration as u32 / 3..=duration as u32);
                self.state.fight = Some(Fight { decided_at, foreigners: Vec::new(), winner: None });
            }
            SYS_BATTLE_ADD_LEGION => {
                let (faction, args) = match args {
                    [.., faction, by_road] if args.len() == 8 => {
                        assert!(*faction == i32::from(FACTION_ALLY) && (0..=1).contains(by_road), "{input:?}");
                        (FACTION_ALLY, &args[..6])
                    }
                    _ => (FACTION_ATTACKER, args),
                };
                let &[slot, figure_type, alive, max, morale, training] = args else { panic!("{input:?}") };
                assert!(0 < alive && alive <= max && max <= 16 && slot >= 0, "{input:?}");
                assert!((0..=100).contains(&morale) && (0..=1).contains(&training), "{input:?}");
                let Some(fight) = &mut self.state.fight else { return false };
                let same = || fight.foreigners.iter().filter(|legion| legion.faction == faction);
                assert!(same().all(|legion| legion.slot != slot) && same().count() < 12);
                // no room for it on the map, or too late
                if random.random_ratio(1, 20) || fight.winner.is_some() {
                    return false;
                }
                fight.foreigners.push(Foreigner { faction, slot, figure_type, initial: alive, alive, morale });
            }
            SYS_BATTLE_FINISH => {
                let &[goods_percent, denarii_percent] = args else { panic!("{input:?}") };
                let winner = match self.state.fight.take() {
                    Some(Fight { winner: None, .. }) => unreachable!("checked by the caller"),
                    fight => fight.and_then(|fight| fight.winner),
                };
                let is_loot = winner == Some(FACTION_ATTACKER);
                assert!(is_loot || (goods_percent, denarii_percent) == (0, 0), "loot for the loser");
                assert!((0..=20).contains(&goods_percent) && (0..=10).contains(&denarii_percent));
                let mut loot = Vec::new();
                for (&resource, stored) in &mut self.state.goods {
                    let percent = if resource == 0 { denarii_percent } else { goods_percent };
                    let taken = *stored * i64::from(percent) / 100;
                    if taken > 0 {
                        *stored -= taken;
                        loot.push((resource, taken as i32));
                    }
                }
                for &(resource, taken) in &loot {
                    self.tell(EVT_BATTLE_LOOT, reference, &[resource.into(), taken]);
                }
                self.tell(EVT_BATTLE_FINISHED, reference, &[]);
                let siege = self.siege.as_mut().unwrap();
                siege.is_closing = true;
                if let Some(outcome) = &mut siege.outcome {
                    outcome.loot = loot;
                }
            }
            SYS_TREASURY_CREDIT => *self.state.goods.get_mut(&0).unwrap() += i64::from(args[0]),
            SYS_TREASURY_DEBIT => {
                let treasury = self.state.goods.get_mut(&0).unwrap();
                let taken = if *treasury >= args[0].into() { args[0] } else { 0 };
                *treasury -= i64::from(taken);
                self.tell(EVT_TREASURY_DEBITED, reference, &[args[0], taken]);
            }
            SYS_EXPORT => {
                let stored = self.state.goods.entry(args[0] as Resource).or_default();
                let taken = (*stored).min(args[1].into()) as i32;
                *stored -= i64::from(taken);
                self.tell(EVT_EXPORTED, reference, &[args[0], args[1], taken]);
            }
            SYS_IMPORT => {
                *self.state.goods.entry(args[0] as Resource).or_default() += i64::from(args[1]);
                self.tell(EVT_IMPORTED, reference, &[args[0], args[1], args[1]]);
            }
            SYS_TRIBUTE => {}
            other => panic!("the war does not send {other:x}"),
        }
        true
    }

    /// The governor removes a fort. Whoever is out has nowhere to come back to.
    fn delete_fort(&mut self, formation: i32) {
        let Some(fort) = self.state.forts.remove(&formation) else { return };
        self.state.buried += i64::from(fort.soldiers);
        let walkers = self.state.walkers.iter().filter(|(_, walker)| walker.formation == formation && walker.has_fort);
        let Some((reference, walker)) = walkers.map(|(reference, walker)| (*reference, walker.clone())).next() else {
            return;
        };
        match walker.road {
            Road::Leaving(_) => self.departed(reference, formation, 0),
            Road::Entering(_) => self.tell(EVT_LEGION_HOME, reference, &[formation, 0]),
            Road::Away => {
                self.state.walkers.get_mut(&reference).unwrap().has_fort = false;
                return;
            }
        }
        self.state.walkers.remove(&reference);
    }
}

/// What a player knows from the updates.
#[derive(Clone, Debug, Default, PartialEq)]
struct View {
    marches: BTreeMap<MarchId, March>,
    battles: BTreeMap<BattleId, Battle>,
    blockades: BTreeMap<BlockadeId, Blockade>,
}

impl View {
    fn apply(&mut self, update: &WorldUpdate) {
        match update.clone() {
            WorldUpdate::March(march) => drop(self.marches.insert(march.id, march)),
            WorldUpdate::MarchGone(id) => {
                self.marches.remove(&id).unwrap_or_else(|| panic!("nobody told about the march {id}"));
            }
            WorldUpdate::Battle(battle) => drop(self.battles.insert(battle.id, battle)),
            WorldUpdate::BattleGone(id) => {
                self.battles.remove(&id).unwrap_or_else(|| panic!("nobody told about the battle {id}"));
            }
            WorldUpdate::Blockade(blockade) => drop(self.blockades.insert(blockade.id, blockade)),
            WorldUpdate::BlockadeGone(id) => {
                self.blockades.remove(&id).unwrap_or_else(|| panic!("nobody told about the blockade {id}"));
            }
            _ => {}
        }
    }
}

#[derive(Debug, Default)]
struct Count {
    requests: u32,
    refused: u32,
    refusals: BTreeMap<String, u32>,
    recalled: u32,
    /// Armies that turned back because nearly nobody came.
    small: u32,
    seen: u32,
    battles: u32,
    won: u32,
    /// Tributes that ended because the city repelled its collector.
    freed: u32,
    plundered: u32,
    hidden: u32,
    without_winner: u32,
    given_up: u32,
    crashes: u32,
    repeated: u32,
    lost_inputs: u32,
    /// Legions that left after the empire had given them up.
    left_late: u32,
    /// And that came home.
    home_late: u32,
    stopped: u32,
    fleets: u32,
    unpaid: u32,
    blockades: u32,
    /// How they ended.
    ends: BTreeMap<String, u32>,
    sea_battles: u32,
    /// Times that a fleet stopped goods, and the loads that all of them took.
    held: u32,
    captured: i64,
    /// Pacts and alliances that somebody entered, and armies that went home because of it.
    peaces: u32,
    called_off: i64,
    /// Denarii that Rome paid for its requests.
    rewards: i64,
    /// Armies that went to an ally, those that camped there and those that came in the middle of a siege.
    reinforcements: u32,
    camped: u32,
    came_late: u32,
    /// Armies that fought for an ally, and those that went home because he was none any more, or because he wanted it.
    helped: u32,
    forsaken: u32,
    sent_home: u32,
    /// Times that an attacker heard about them.
    warned: u32,
}

/// What everybody hears about a city: its shield, its hours and the truce of its port.
type Protection = (Option<Millis>, u16, Option<Millis>);

#[derive(Clone, Copy, PartialEq)]
enum End {
    Commit,
    Crash,
}

struct World {
    scene: Scene,
    random: StdRng,
    cities: Vec<City>,
    views: HashMap<AccountId, View>,
    protections: BTreeMap<CityId, Protection>,
    /// Legions and soldiers of allies in each city, as everybody hears.
    camps: BTreeMap<CityId, (i32, i32)>,
    ports: BTreeSet<CityId>,
    /// Soldiers that the last battles at sea have cost, and that nobody has buried yet.
    lost_at_sea: i64,
    /// Soldiers that each legion on the road has, by its reference.
    away: HashMap<i64, i32>,
    /// Soldiers of each city that fell in front of another one.
    fallen: BTreeMap<CityId, i64>,
    /// Inputs that always break the simulation.
    cursed: HashSet<Vec<u8>>,
    detected: BTreeSet<MarchId>,
    /// Armies that turned back because nearly nobody came.
    small: BTreeSet<MarchId>,
    /// Cities whose armies have left.
    attackers: BTreeSet<CityId>,
    /// Payer and collector, as everybody hears.
    tributes: BTreeMap<TributeId, (CityId, CityId)>,
    goods_at_first: BTreeMap<Resource, i64>,
    /// Sieges and blockades that have just begun: who against whom.
    begun: Vec<(AccountId, AccountId)>,
    count: Count,
}

impl World {
    async fn new(seed: u64) -> World {
        let mut scene = Scene::new().await;
        let mut random = StdRng::seed_from_u64(seed);
        let mut cities: Vec<City> = Vec::new();
        let mut ports = BTreeSet::new();
        for index in 0..CITIES {
            // two provinces: whoever has an ally in his own can help him in the middle of a siege
            let center = if index % 2 == 0 { 200 } else { 800 };
            let mut around = || center + random.random_range(-80..=80);
            let position = (around(), around());
            let (owner, id): Governor = if index < CITIES - 1 {
                scene.city(&format!("City {index}"), position).await
            } else {
                // one player has two cities
                let unit = scene.unit().await;
                let id = testing::add_city(&unit, cities[0].owner, "Second", position).await.unwrap();
                unit.commit().await.unwrap();
                (cities[0].owner, id)
            };
            let fort = |random: &mut StdRng| Fort {
                figure_type: random.random_range(11..=13),
                soldiers: random.random_range(1..=16),
                morale: random.random_range(0..=100),
                is_out: false,
            };
            // most of them can pay for ships, for a while
            let most = if random.random_ratio(1, 4) { 1000 } else { 30_000 };
            let mut goods: BTreeMap<Resource, i64> =
                GOODS.iter().map(|&resource| (resource, random.random_range(0..5000))).collect();
            goods.insert(0, random.random_range(0..most));
            let state = State {
                tick: random.random_range(0..100_000),
                forts: (1..=FORTS).map(|formation| (formation, fort(&mut random))).collect(),
                walkers: BTreeMap::new(),
                refs: HashSet::new(),
                goods,
                fight: None,
                buried: 0,
                legions: BTreeMap::new(),
            };
            let start = random.random_range(0..24) * 60;
            let population = random.random_range(200..3000);
            let is_coastal = random.random_ratio(3, 4);
            let sql = format!(
                "update cities set siege_window_start = {start}, population = {population} where id = {id};
                 update slots set produces = '{{1, 10}}', coastal = {is_coastal}
                     where id = (select slot from cities where id = {id})"
            );
            scene.execute(&sql).await;
            if is_coastal {
                ports.insert(id);
            }
            let mut city = City {
                id,
                owner,
                position: (position.0.into(), position.1.into()),
                state,
                siege: None,
                asleep: false,
                broken_until: 0,
                stuck_until: 0,
                journal: Vec::new(),
                ran_at: NOON,
                soldiers_at_first: 0,
                events: VecDeque::new(),
                seq: 0,
            };
            city.soldiers_at_first = city.soldiers();
            cities.push(city);
        }
        scene.outgoing();
        let mut goods_at_first = BTreeMap::new();
        for city in &cities {
            for (&resource, stored) in &city.state.goods {
                *goods_at_first.entry(resource).or_default() += stored;
            }
        }
        let views = cities.iter().map(|city| (city.owner, View::default())).collect();
        let mut world = World {
            scene,
            random,
            cities,
            views,
            protections: BTreeMap::new(),
            camps: BTreeMap::new(),
            ports,
            lost_at_sea: 0,
            away: HashMap::new(),
            fallen: BTreeMap::new(),
            cursed: HashSet::new(),
            detected: BTreeSet::new(),
            small: BTreeSet::new(),
            attackers: BTreeSet::new(),
            tributes: BTreeMap::new(),
            goods_at_first,
            begun: Vec::new(),
            count: Count::default(),
        };
        world.protections = world.protections_now().await;
        world.camps = world.camps_now().await;
        let friends: Vec<AccountId> = world.cities[1..4].iter().map(|city| city.owner).collect();
        world.scene.ally(&friends).await;
        world.scene.outgoing();
        world
    }

    async fn camps_now(&self) -> BTreeMap<CityId, (i32, i32)> {
        let cities = self.scene.unit().await.cities().await.unwrap();
        cities.iter().map(|city| (city.id, (city.allied_legions, city.allied_soldiers))).collect()
    }

    async fn protections_now(&self) -> BTreeMap<CityId, Protection> {
        let cities = self.scene.unit().await.cities().await.unwrap();
        cities.iter().map(|city| (city.id, (city.shield_until, city.siege_window_start, city.truce_until))).collect()
    }

    fn any_city(&mut self) -> usize {
        self.random.random_range(0..self.cities.len())
    }

    fn owner_of(&self, city: CityId) -> AccountId {
        self.cities.iter().find(|known| known.id == city).expect("a city").owner
    }

    /// Whether the server crashes during the next unit.
    fn fate(&mut self) -> End {
        if self.random.random_ratio(1, 12) {
            self.count.crashes += 1;
            End::Crash
        } else {
            End::Commit
        }
    }

    /// Runs one unit up to its end, or lets it fall somewhere in the middle.
    async fn unit<T>(&mut self, end: End, work: impl AsyncFnOnce(&mut Unit) -> anyhow::Result<T>) -> Option<T> {
        let mut unit = self.scene.unit().await;
        match end {
            End::Commit => {
                let result = work(&mut unit).await.unwrap();
                unit.commit().await.unwrap();
                Some(result)
            }
            End::Crash => {
                let limit = Duration::from_micros(self.random.random_range(0..20_000));
                let _ = tokio::time::timeout(limit, work(&mut unit)).await;
                None
            }
        }
    }

    /// Gives to every player what was sent since the last time, and checks that it may be so.
    fn listen(&mut self) -> Vec<(AccountId, Notice)> {
        let mut notices = Vec::new();
        let (mut besiegers, mut departed, mut turned_back) = (Vec::new(), Vec::new(), Vec::new());
        for outgoing in self.scene.outgoing() {
            match outgoing {
                Outgoing::World(WorldUpdate::City(city)) => {
                    self.protections.insert(city.id, (city.shield_until, city.siege_window_start, city.truce_until));
                    assert!((0..=3).contains(&city.allied_legions), "{city:?}");
                    self.camps.insert(city.id, (city.allied_legions, city.allied_soldiers));
                }
                Outgoing::World(update) => {
                    assert!(!matches!(update, WorldUpdate::March(_) | WorldUpdate::MarchGone(_)), "a secret");
                    match &update {
                        WorldUpdate::Battle(battle) => besiegers.extend(self.check_battle(battle)),
                        WorldUpdate::Blockade(blockade) => besiegers.extend(self.check_blockade(blockade)),
                        WorldUpdate::Tribute(new) => drop(self.tributes.insert(new.id, (new.from, new.to))),
                        WorldUpdate::TributeGone(id) => drop(self.tributes.remove(id).expect("it was there")),
                        _ => {}
                    }
                    self.views.values_mut().for_each(|view| view.apply(&update));
                }
                Outgoing::Private(account, update) => {
                    if let WorldUpdate::March(march) = &update {
                        self.check_march(account, march);
                        let is_friend = matches!(march.mission, Mission::Escort | Mission::Reinforce);
                        if march.state == MarchState::Marching && !is_friend {
                            departed.push(march.from);
                        }
                    }
                    self.views.get_mut(&account).unwrap().apply(&update);
                }
                Outgoing::Notice(account, notice) => {
                    if let Notice::ArmyApproaching { march, city, arrives, soldiers, mission } = notice {
                        assert_eq!(account, self.owner_of(city));
                        assert!(self.detected.insert(march), "the scouts saw the march {march} twice");
                        let seen = &self.views[&account].marches[&march];
                        assert_eq!((seen.to, seen.arrives, seen.soldiers), (city, arrives, soldiers));
                        assert!(seen.mission == mission, "{seen:?}");
                        assert!(matches!(mission, Mission::Siege | Mission::Blockade), "{seen:?}");
                        self.count.seen += 1;
                    }
                    if let Notice::ArmyTooSmall { march, city, soldiers, needed } = notice {
                        let seen = &self.views[&account].marches[&march];
                        assert_eq!((seen.owner, seen.to, seen.state), (account, city, MarchState::Mobilizing));
                        assert!((0..needed).contains(&soldiers), "{soldiers} soldiers are an army");
                        assert!(needed == MIN_ARMY_SOLDIERS || seen.mission == Mission::Blockade, "{needed} needed");
                        turned_back.push((seen.from, self.protections[&seen.from].0));
                        assert!(self.small.insert(march), "the army {march} turned back twice");
                        self.count.small += 1;
                    }
                    self.hear_from_the_sea(account, &notice);
                    self.hear_of_help(account, &notice);
                    notices.push((account, notice));
                }
                Outgoing::Chat(line) => panic!("nobody said {line:?}"),
                Outgoing::Unknown => panic!("the connection broke"),
            }
        }
        for city in &besiegers {
            assert_eq!(self.protections[city].0, None, "{city} besieges another city from behind its shield");
        }
        for (city, shield) in turned_back {
            // the timer may have sent another army of the same city in the same unit
            if !besiegers.contains(&city) && !departed.contains(&city) {
                assert_eq!(self.protections[&city].0, shield, "a handful of soldiers cost {city} its shield");
            }
        }
        notices
    }

    fn hear_from_the_sea(&mut self, account: AccountId, notice: &Notice) {
        match *notice {
            Notice::FleetUnpaid { march, city, denarii } => {
                // it may be home already
                assert!(self.owner_of(city) != 0 && denarii > 0 && !self.small.contains(&march));
                self.count.unpaid += 1;
            }
            Notice::BlockadeOver { port, reason, .. } if account == self.owner_of(port) => {
                *self.count.ends.entry(format!("{reason:?}")).or_default() += 1;
            }
            // whoever governs the port hears it once
            Notice::SeaBattle { port, losses, enemy_losses, .. } if account == self.owner_of(port) => {
                assert!(losses >= 0 && enemy_losses >= 0 && losses + enemy_losses > 0, "{notice:?}");
                self.lost_at_sea += i64::from(losses + enemy_losses);
                self.count.sea_battles += 1;
            }
            Notice::CargoHeld { port, held, captured, until, .. } => {
                assert!(self.ports.contains(&port) && until > self.scene.now, "{notice:?}");
                assert!(captured == 0 || account == self.owner_of(port), "a stranger pays: {notice:?}");
                assert!(captured * 4 <= held + captured + 4, "too much: {notice:?}");
                self.count.held += 1;
            }
            _ => {}
        }
    }

    fn hear_of_help(&mut self, account: AccountId, notice: &Notice) {
        match *notice {
            Notice::HelpComing { march, from, city, soldiers, .. } => {
                assert_eq!(account, self.owner_of(city));
                let seen = &self.views[&account].marches[&march];
                assert_eq!((seen.from, seen.soldiers, seen.state), (from, soldiers, MarchState::Marching));
                self.count.reinforcements += 1;
            }
            Notice::HelpArrived { march, city, soldiers, battle, .. } if account == self.owner_of(city) => {
                let seen = &self.views[&account].marches[&march];
                let state = battle.map_or(MarchState::Camped, MarchState::Fighting);
                assert_eq!((seen.soldiers, seen.state), (soldiers, state));
                self.count.camped += 1;
                self.count.came_late += u32::from(battle.is_some());
            }
            Notice::HelpLeft { from, reason, .. } if account == self.owner_of(from) => match reason {
                HelpEnd::NoAlliance => self.count.forsaken += 1,
                HelpEnd::SentHome => self.count.sent_home += 1,
                HelpEnd::Recalled => panic!("he did it himself"),
            },
            Notice::GarrisonChanged { march, city, allied_soldiers } => {
                let seen = &self.views[&account].marches[&march];
                assert_eq!((seen.owner, seen.to, seen.mission), (account, city, Mission::Siege));
                assert_eq!(self.camps[&city].1, allied_soldiers);
                self.count.warned += 1;
            }
            Notice::HelpFought { soldiers, losses, .. } => {
                assert!(soldiers >= 0 && losses >= 0 && soldiers + losses > 0);
                self.count.helped += 1;
            }
            _ => {}
        }
    }

    /// The soldiers of the fleets that fell are those that the players heard of.
    async fn bury(&mut self) {
        let sql = "select l.ref, l.alive, m.origin from legions l join marches m on m.id = l.march
                   where m.mission <> 0 and l.departed > 0 and l.state in (1, 2)";
        let mut fallen = 0;
        for row in self.scene.client.query(sql, &[]).await.unwrap() {
            let (reference, alive, origin): (i64, i32, CityId) = (row.get(0), row.get(1), row.get(2));
            let Some(before) = self.away.insert(reference, alive) else { panic!("{reference} never left") };
            assert!(alive <= before, "soldiers from nowhere in {reference}");
            fallen += i64::from(before - alive);
            *self.fallen.entry(origin).or_default() += i64::from(before - alive);
        }
        assert_eq!(fallen, std::mem::take(&mut self.lost_at_sea), "soldiers that fell at sea");
    }

    /// Never outside of the hours, against a shield, during a truce, or twice at once. Returns the city of the fleet if the
    /// blockade is a new one.
    fn check_blockade(&mut self, blockade: &Blockade) -> Option<CityId> {
        let owner = self.owner_of(blockade.from);
        let view = &self.views[&owner];
        if let Some(old) = view.blockades.get(&blockade.id) {
            assert_eq!(&Blockade { soldiers: old.soldiers, ..blockade.clone() }, old);
            assert!(blockade.soldiers <= old.soldiers);
            return None;
        }
        self.count.blockades += 1;
        let now = self.scene.now;
        assert_eq!((blockade.started, blockade.ends), (now, now + 6 * HOUR));
        let (shield, start, truce) = self.protections[&blockade.port];
        assert!(shield.is_none_or(|until| until <= now), "a blockade of a protected city: {blockade:?}");
        assert!(truce.is_none_or(|until| until <= now), "a blockade in a truce: {blockade:?}");
        let minute = (now / MINUTE) % 1440;
        assert!((minute - i64::from(start)).rem_euclid(1440) < 240, "minute {minute}, hours from {start}");
        assert!(view.blockades.values().all(|other| other.port != blockade.port), "two at once: {blockade:?}");
        assert!(self.ports.contains(&blockade.port) && self.ports.contains(&blockade.from), "{blockade:?}");
        assert_ne!(owner, self.owner_of(blockade.port));
        self.begun.push((owner, self.owner_of(blockade.port)));
        Some(blockade.from)
    }

    /// Nobody hears about a march too early, and nobody else ever.
    fn check_march(&mut self, account: AccountId, march: &March) {
        let is_friend = matches!(march.mission, Mission::Escort | Mission::Reinforce);
        assert!(march.state != MarchState::Camped || march.mission == Mission::Reinforce, "{march:?}");
        if let MarchState::Stationed { until } = march.state {
            let is_fleet = matches!(march.mission, Mission::Blockade | Mission::Escort);
            assert!(is_fleet && until <= self.scene.now + 6 * HOUR, "{march:?}");
        }
        if account == march.owner {
            // a fleet may lose soldiers later
            let is_whole = matches!(march.state, MarchState::Marching | MarchState::Waiting);
            assert!(!is_whole || march.soldiers >= MIN_ARMY_SOLDIERS, "too few: {march:?}");
            if !matches!(march.state, MarchState::Mobilizing | MarchState::Returning) {
                assert!(!self.small.contains(&march.id), "too few: {march:?}");
                if !is_friend {
                    self.attackers.insert(march.from);
                }
            }
            return;
        }
        assert_eq!(account, self.owner_of(march.to), "a stranger sees {march:?}");
        if is_friend {
            assert!(!matches!(march.state, MarchState::Mobilizing | MarchState::Returning), "{march:?}");
            return;
        }
        let journey = march.arrives - march.departed;
        let visible_at = (march.arrives - 15 * MINUTE).max(march.departed + journey / 2);
        assert!(self.scene.now >= visible_at, "too early for {march:?}");
        assert!(!matches!(march.state, MarchState::Mobilizing | MarchState::Returning), "{march:?}");
    }

    /// Never outside of the hours, against a shield, or twice at once. Returns the city of the attacker if it is a new one.
    fn check_battle(&mut self, battle: &Battle) -> Option<CityId> {
        let view = &self.views[&battle.attacker];
        if view.battles.contains_key(&battle.id) {
            return None;
        }
        self.count.battles += 1;
        let now = self.scene.now;
        assert_eq!((battle.started, &battle.outcome), (now, &None));
        let (shield, start, _) = self.protections[&battle.city];
        assert!(shield.is_none_or(|until| until <= now), "a siege of a protected city: {battle:?}");
        let minute = (now / MINUTE) % 1440;
        assert!((minute - i64::from(start)).rem_euclid(1440) < 240, "minute {minute}, hours from {start}: {battle:?}");
        let others = view.battles.values().filter(|other| other.city == battle.city && other.outcome.is_none());
        assert_eq!(others.count(), 0, "two battles at once: {battle:?}");
        let march = &view.marches[&battle.march];
        assert!(march.arrives <= now && march.to == battle.city && march.owner == battle.attacker);
        assert!(self.detected.contains(&march.id), "nobody told the governor: {battle:?}");
        assert_eq!(battle.defender, self.owner_of(battle.city));
        assert_ne!(battle.attacker, battle.defender);
        let from = march.from;
        self.begun.push((battle.attacker, battle.defender));
        Some(from)
    }

    async fn request(&mut self) {
        let (from, mut to) = (self.any_city(), self.any_city());
        let (city, owner) = (self.cities[from].id, self.cities[from].owner);
        let (mut sender, mut account) = (city, owner);
        // most wars are against those who pay, or who collect
        let others = self.tributes.values().filter_map(|&pair| match pair {
            (payer, collector) if payer == city => Some(collector),
            (payer, collector) if collector == city => Some(payer),
            _ => None,
        });
        let others: Vec<CityId> = others.collect();
        if !others.is_empty() && self.random.random_ratio(4, 5) {
            let other = others[self.random.random_range(0..others.len())];
            to = self.cities.iter().position(|city| city.id == other).expect("a city");
        }
        let message = match self.random.random_range(0..48) {
            36..39 => {
                let allies = self.allies_of(account).await;
                let known = self.cities.iter().filter(|city| allies.contains(&city.owner)).map(|city| city.id);
                let known: Vec<CityId> = known.collect();
                let to = match known.len() {
                    0 => self.cities[to].id,
                    count => known[self.random.random_range(0..count)],
                };
                let first = self.random.random_range(1..=6);
                let formations = (first..=(first + self.random.random_range(0..2)).min(6)).collect();
                ClientMessage::Reinforce { request: 1, from: city, to, formations }
            }
            20..36 => {
                // the others have no ships
                let ports: Vec<&City> = self.cities.iter().filter(|city| self.ports.contains(&city.id)).collect();
                let (from, to) = (self.random.random_range(0..ports.len()), self.random.random_range(0..ports.len()));
                let (city, to, all) = (ports[from], ports[to].id, self.random.random_ratio(9, 10));
                (sender, account) = if all { (city.id, city.owner) } else { (sender, account) };
                let mission = if self.random.random_ratio(3, 5) { Mission::Blockade } else { Mission::Escort };
                let friends = self.allies_of(account).await;
                let foes: Vec<CityId> =
                    ports.iter().filter(|port| !friends.contains(&port.owner)).map(|port| port.id).collect();
                let to = match mission {
                    Mission::Blockade if !foes.is_empty() => foes[self.random.random_range(0..foes.len())],
                    _ => to,
                };
                // most of them go where a fleet of the other kind is, but nobody blockades a friend
                let mut busy: Vec<CityId> = match mission {
                    Mission::Blockade => {
                        let fleets = self.views.values().flat_map(|view| view.marches.values());
                        let escorts = fleets.filter(|march| march.mission == Mission::Escort).map(|march| march.to);
                        escorts.filter(|port| foes.contains(port)).collect()
                    }
                    _ => self.views[&account].blockades.values().map(|known| known.port).collect(),
                };
                busy.sort();
                let to = match busy.len() {
                    count if count > 0 && self.random.random_ratio(2, 3) => busy[self.random.random_range(0..count)],
                    _ => to,
                };
                let first = self.random.random_range(1..=4);
                let formations = (first..=(first + self.random.random_range(0..4)).min(6)).collect();
                ClientMessage::SendFleet { request: 1, from: sender, to, formations, mission }
            }
            0..12 | 39.. => {
                let count = self.random.random_range(1..=4);
                // the seventh fort does not exist
                let formations = (0..count).map(|_| self.random.random_range(1..=7)).collect::<BTreeSet<i32>>();
                let demand = self.random.random_ratio(3, 4).then(|| LAND[self.random.random_range(0..LAND.len())]);
                let formations = formations.into_iter().collect();
                // many of them go where others help, few to their own friends
                let allies = self.allies_of(account).await;
                let others = self.cities.iter().filter(|city| !allies.contains(&city.owner)).map(|city| city.id);
                let others: Vec<CityId> = others.collect();
                let helped: Vec<CityId> = others.iter().copied().filter(|city| self.camps[city].0 > 0).collect();
                let payers = self.tributes.values().filter(|(payer, collector)| *collector == city && *payer != city);
                let payers: Vec<CityId> = payers.map(|(payer, _)| *payer).collect();
                let to = match self.random.random_range(0..9) {
                    0..4 if !helped.is_empty() => helped[self.random.random_range(0..helped.len())],
                    // who repels its collector is free
                    5..8 if !payers.is_empty() => payers[self.random.random_range(0..payers.len())],
                    0..8 => others[self.random.random_range(0..others.len())],
                    _ => self.cities[to].id,
                };
                ClientMessage::SendMarch { request: 1, from: city, to, formations, demand }
            }
            12..15 => {
                let view = &self.views[&owner];
                let fleets = view.marches.values().filter(|march| matches!(march.state, MarchState::Stationed { .. }));
                let mut known: Vec<MarchId> = fleets.map(|march| march.id).collect();
                if known.is_empty() || self.random.random() {
                    known = view.marches.keys().copied().collect();
                }
                let march = if known.is_empty() { 1 } else { known[self.random.random_range(0..known.len())] };
                ClientMessage::RecallMarch { request: 1, march }
            }
            15..17 => {
                let start_minute = self.random.random_range(0..1440);
                ClientMessage::SetSiegeWindow { request: 1, city, start_minute }
            }
            _ => {
                let side = if self.random.random() { Side::Sell } else { Side::Buy };
                let (quantity, unit_price) = (self.random.random_range(1..=50), self.random.random_range(20..=60));
                ClientMessage::PlaceOrder { request: 1, city, side, resource: 1, quantity, unit_price }
            }
        };
        self.give_order(sender, account, message).await;
    }

    /// Whoever has an ally that is attacked, or will be, sends what he has at home.
    async fn hurry_to_help(&mut self) {
        let is_coming = |city: &City| {
            let is_it = |march: &March| march.to == city.id && march.mission == Mission::Siege;
            self.views[&city.owner].marches.values().any(is_it)
        };
        let mut hosts: Vec<&City> = self.cities.iter().filter(|city| city.siege.is_some()).collect();
        let is_urgent = !hosts.is_empty();
        if !is_urgent {
            hosts.extend(self.cities.iter().filter(|city| is_coming(city)));
        }
        let mut pairs = Vec::new();
        for host in hosts {
            let allies = self.allies_of(host.owner).await;
            let helpers = self.cities.iter().filter(|city| allies.contains(&city.owner) && city.siege.is_none());
            for helper in helpers {
                let forts = helper.state.forts.iter().filter(|(_, fort)| !fort.is_out && fort.soldiers > 0);
                let formations: Vec<i32> = forts.map(|(&formation, _)| formation).collect();
                let away = |a: i32, b: i32| (a - b).pow(2);
                let distance = away(helper.position.0, host.position.0) + away(helper.position.1, host.position.1);
                if !formations.is_empty() {
                    pairs.push((distance, helper.id, helper.owner, host.id, formations));
                }
            }
        }
        if pairs.is_empty() {
            return;
        }
        // in the middle of a siege only those who are near come in time
        pairs.sort();
        let index = if is_urgent { 0 } else { self.random.random_range(0..pairs.len()) };
        let (_, from, owner, to, mut formations) = pairs.swap_remove(index);
        formations.truncate(self.random.random_range(1..=2));
        self.give_order(from, owner, ClientMessage::Reinforce { request: 1, from, to, formations }).await;
    }

    /// The governor of a city asks for something.
    async fn give_order(&mut self, city: CityId, owner: AccountId, message: ClientMessage) {
        self.count.requests += 1;
        let end = self.fate();
        let before = self.views[&owner].clone();
        let mut unit = self.scene.unit().await;
        let is_trade = matches!(message, ClientMessage::PlaceOrder { .. });
        let reply = match is_trade {
            true => economy::handle_request(&mut unit, owner, &message).await.unwrap(),
            false => war::handle_request(&mut unit, owner, &message).await.unwrap(),
        };
        if let Err(refusal) = &reply {
            *self.count.refusals.entry(format!("{refusal:?}")).or_default() += 1;
        }
        if reply.is_err() || end == End::Crash {
            drop(unit);
            assert_eq!(self.listen(), []);
            self.count.refused += u32::from(reply.is_err());
            return;
        }
        unit.commit().await.unwrap();
        self.listen();
        match message {
            ClientMessage::SendMarch { to, .. } => {
                let (shield, ..) = self.protections[&to];
                assert!(shield.is_none_or(|until| until <= self.scene.now), "an army against a protected city");
                self.check_departure(owner, city).await;
            }
            ClientMessage::SendFleet { to, mission, .. } => {
                let (shield, _, truce) = self.protections[&to];
                if mission == Mission::Blockade {
                    let is_over = |until: Option<Millis>| until.is_none_or(|until| until <= self.scene.now);
                    assert!(is_over(shield) && is_over(truce), "a fleet against a protected port");
                    assert_ne!(self.owner_of(to), owner);
                }
                assert!(self.ports.contains(&city) && self.ports.contains(&to), "a fleet on land");
                self.count.fleets += 1;
                self.check_departure(owner, city).await;
            }
            ClientMessage::Reinforce { to, .. } => {
                assert!(self.allies_of(owner).await.contains(&self.owner_of(to)), "help for a stranger");
                self.check_departure(owner, city).await;
            }
            ClientMessage::RecallMarch { march, .. } => {
                self.count.recalled += 1;
                let (old, new) = (&before.marches[&march], &self.views[&owner].marches);
                // the way back is not longer than the way that was made
                let made = match old.state {
                    MarchState::Mobilizing => 0,
                    MarchState::Marching => self.scene.now - old.departed,
                    MarchState::Waiting | MarchState::Stationed { .. } | MarchState::Camped => {
                        old.arrives - old.departed
                    }
                    other => panic!("called back from {other:?}"),
                };
                if let Some(new) = new.get(&march) {
                    let journey = old.arrives - old.departed;
                    assert_eq!((new.state, new.arrives), (MarchState::Returning, self.scene.now + made.min(journey)));
                    assert_eq!(new.soldiers, old.soldiers);
                }
            }
            _ => {}
        }
    }

    async fn allies_of(&self, account: AccountId) -> Vec<AccountId> {
        let sql = "select b.account from alliance_members a join alliance_members b using (alliance)
                   where a.account = $1 and b.account <> $1 order by b.account";
        let rows = self.scene.client.query(sql, &[&account]).await.unwrap();
        rows.iter().map(|row| row.get(0)).collect()
    }

    /// Somebody joins the largest alliance, or leaves it. If there is none, some of them begin one.
    async fn change_friends(&mut self) {
        // what is left of the peace is short, otherwise nobody would fight
        let soon = self.scene.now + 10 * MINUTE;
        self.scene.execute(&format!("update pacts set ends = least(ends, {soon}) where ends is not null")).await;
        let index = self.any_city();
        let account = self.cities[index].owner;
        let sql =
            "select founder, count(*), bool_or(account = $1) from alliances join alliance_members on alliance = id
                   group by id order by 2 desc, 1 limit 1";
        let Some(row) = self.scene.client.query_opt(sql, &[&account]).await.unwrap() else {
            self.ask(account, SocietyRequest::FoundAlliance { name: format!("Foedus {account}") }).await;
            for _ in 0..3 {
                let other = self.any_city();
                self.invite(account, self.cities[other].owner).await;
            }
            return;
        };
        let (founder, count, is_in): (AccountId, i64, bool) = (row.get(0), row.get(1), row.get(2));
        let is_free = self.allies_of(account).await.is_empty();
        if is_in {
            if self.random.random_ratio(1, 6) {
                self.ask(account, SocietyRequest::LeaveAlliance).await;
            }
        } else if count < 4 && is_free {
            self.invite(founder, account).await;
        }
    }

    /// If nothing goes wrong, the other one accepts.
    async fn invite(&mut self, founder: AccountId, account: AccountId) {
        // nobody counts the invitations of a day here
        self.scene.execute("update proposals set at = 0").await;
        self.ask(founder, SocietyRequest::Invite { to: account }).await;
        let sql = "select id from proposals where receiver = $1 and alliance is not null and not closed limit 1";
        if let Some(row) = self.scene.client.query_opt(sql, &[&account]).await.unwrap() {
            self.ask(account, SocietyRequest::Answer { proposal: row.get(0), accept: true }).await;
        }
    }

    /// A city that has just called some legions.
    async fn check_departure(&self, owner: AccountId, city: CityId) {
        let mine = self.views[&owner].marches.values().filter(|march| march.from == city).count();
        assert!(mine <= 3, "{mine} armies");
        let sql = "select l.formation from legions l join marches m on m.id = l.march
                   where m.origin = $1 and l.state < 3 group by l.formation having count(*) > 1
                   and max(m.id) = (select max(id) from marches)";
        let twice = self.scene.client.query(sql, &[&city]).await.unwrap();
        assert!(twice.is_empty(), "a formation that was already on the road is sent again");
    }

    /// The simulation of a city, or of the battle in it, does what it was asked.
    async fn simulate(&mut self, index: usize) {
        let id = self.cities[index].id;
        let now = self.scene.now;
        let ran_at = std::mem::replace(&mut self.cities[index].ran_at, now);
        let sql = "select battle, exists (select 1 from inbox where kind = 0 and stage = $1 and wake)
                   from cities where id = $1";
        let row = self.scene.client.query_one(sql, &[&id]).await.unwrap();
        let (besieged, is_called): (Option<BattleId>, bool) = (row.get(0), row.get(1));
        let city = &mut self.cities[index];
        if let Some(siege) = city.siege.take_if(|siege| besieged != Some(siege.battle)) {
            // given up: whatever happened in the battle did not happen. It is no wonder if the empire heard nothing for an
            // hour, which only this model can do: the server writes the events of a tick together with it
            let has_heard = city.events.is_empty();
            let could_finish = siege.outcome.is_some() && has_heard && !siege.was_broken && siege.lost_ends <= 1;
            assert!(!could_finish, "the battle {} had a winner and only had to finish", siege.battle);
            city.state = siege.before;
            city.events.clear();
            city.broken_until = 0;
            self.count.given_up += 1;
        }
        if now < city.broken_until {
            return;
        }
        if now < city.stuck_until && city.siege.is_none() {
            if besieged.is_none() {
                let unit = self.scene.unit().await;
                let inputs = testing::take_inbox(&unit, StreamKey::City(id)).await.unwrap();
                unit.commit().await.unwrap();
                self.cities[index].journal.extend(inputs);
            }
            return;
        }
        for input in std::mem::take(&mut city.journal) {
            self.apply(index, &input);
        }
        let city = &mut self.cities[index];
        if let (Some(battle), None) = (besieged, &city.siege) {
            // the city ends what it was doing before its state goes to the battle
            if !city.events.is_empty() {
                return;
            }
            let before = city.state.clone();
            city.siege = Some(Siege {
                battle,
                before,
                is_closing: false,
                was_broken: false,
                lost_ends: 0,
                outcome: None,
                survivors: Vec::new(),
            });
            let sql = "insert into snapshots (kind, stage, tick, sim_build, data) values (1, $1, $2, 'test', '')";
            self.scene.client.execute(sql, &[&battle, &i64::from(city.state.tick)]).await.unwrap();
            if self.random.random_ratio(1, 15) {
                let hours = if self.random.random_ratio(1, 2) { 1 } else { 10_000 };
                city.broken_until = now + self.random.random_range(1..=hours) * HOUR;
                city.siege.as_mut().unwrap().was_broken = true;
            }
        } else if city.asleep && city.siege.is_none() && !is_called && !city.is_walking() {
            return;
        }
        if city.siege.as_ref().is_some_and(|siege| siege.is_closing) {
            return;
        }
        let ticks = (now - ran_at) / TICK;
        city.run(city.state.tick + ticks as u32, &mut self.random);
        let stage = city.stage();

        let unit = self.scene.unit().await;
        let inputs = testing::take_inbox(&unit, stage).await.unwrap();
        let (kind, stage_id) = crate::empire::stage_key(stage);
        let sql = "update stages set confirmed_tick = $3 where kind = $1 and id = $2";
        let tick = i64::from(self.cities[index].state.tick);
        unit.db().execute(sql, &[&kind, &stage_id, &tick]).await.unwrap();
        unit.commit().await.unwrap();
        for input in &inputs {
            // whatever comes after the end of a battle is thrown away
            if !self.cities[index].siege.as_ref().is_some_and(|siege| siege.is_closing) {
                self.apply(index, input);
            }
        }
    }

    fn apply(&mut self, index: usize, input: &SimInput) {
        let city = &mut self.cities[index];
        let reference = ref_from_args(input.args[0], input.args[1]);
        if input.kind == SYS_LEGION_RETURN {
            assert_eq!(self.away.get(&reference), Some(&input.args[3]), "soldiers of {input:?}");
        }
        let is_of_war = matches!(input.kind, 0x8100..0x8200);
        let bytes = postcard::to_stdvec(input).unwrap();
        let mut lose = |city: &mut City| {
            self.count.lost_inputs += 1;
            if let Some(siege) = city.siege.as_mut().filter(|_| input.kind == SYS_BATTLE_FINISH) {
                siege.lost_ends += 1;
            }
        };
        if self.cursed.contains(&bytes) {
            return lose(city);
        }
        if is_of_war && self.random.random_ratio(1, 30) {
            // the simulation broke with it, and it was put aside
            lose(city);
            if self.random.random_ratio(1, 4) {
                self.cursed.insert(bytes);
            }
            return;
        }
        let is_march = matches!(input.kind, SYS_LEGION_DISPATCH | SYS_LEGION_RETURN);
        if is_march && self.random.random_ratio(1, 25) {
            // for longer than the empire has patience
            city.stuck_until = self.scene.now + self.random.random_range(HOUR..4 * HOUR);
        }
        let is_fighting = city.state.fight.as_ref().is_some_and(|fight| fight.winner.is_none());
        if input.kind == SYS_BATTLE_FINISH && is_fighting {
            return;
        }
        city.apply(input, &mut self.random);
    }

    /// The empire hears one event of a city. After a crash it hears it again.
    async fn hear(&mut self, index: usize) {
        let id = self.cities[index].id;
        let Some((stage, event)) = self.cities[index].events.front().cloned() else { return };
        let sql = "select battle from cities where id = $1";
        let battle: Option<BattleId> = self.scene.client.query_one(sql, &[&id]).await.unwrap().get(0);
        if let StreamKey::Battle(theirs) = stage {
            if battle != Some(theirs) {
                // the battle was given up: its last events are not for the empire any more
                return;
            }
        }
        let end = self.fate();
        let late = match event.kind {
            EVT_LEGION_DEPARTED if event.args[4] > 0 => Some(&mut self.count.left_late),
            EVT_LEGION_HOME if event.args[3] > 0 => Some(&mut self.count.home_late),
            _ => None,
        };
        if let Some(count) = late {
            let reference = ref_from_args(event.args[0], event.args[1]);
            let sql = format!("select count(*) from legions where ref = {reference} and state = 3 and home = 0");
            *count += self.scene.number(&sql).await as u32;
        }
        let march = self.march_of(&event).await;
        let market = self.market_of(id).await;
        let tributes = self.tributes.clone();
        let on_event = async |unit: &mut Unit| match event.kind {
            0x100..0x200 => economy::on_event(unit, id, &event).await,
            EVT_BATTLE_FINISHED => {
                war::on_event(unit, stage, &event).await?;
                // what the server does in the same unit
                let battle = ref_from_args(event.args[0], event.args[1]);
                for sql in [
                    "update cities set battle = null where battle = $1",
                    "delete from inbox where kind = 1 and stage = $1",
                    "delete from stages where kind = 1 and id = $1",
                ] {
                    unit.db().execute(sql, &[&battle]).await?;
                }
                Ok(())
            }
            _ => war::on_event(unit, stage, &event).await,
        };
        if self.unit(end, on_event).await.is_none() {
            assert_eq!(self.listen(), [], "nothing was committed");
            return;
        }
        self.cities[index].events.pop_front();
        let notices = self.listen();
        let reference = ref_from_args(event.args[0], event.args[1]);
        match event.kind {
            EVT_LEGION_DEPARTED if event.args[4] > 0 => {
                self.away.entry(reference).or_insert(event.args[4]);
            }
            EVT_BATTLE_FINISHED => {
                let siege = self.cities[index].siege.take().expect("a siege");
                // when a port opens its market changes at once
                if !notices.iter().any(|(_, notice)| matches!(notice, Notice::BlockadeOver { .. })) {
                    self.check_plunder(id, siege.battle, market).await;
                }
                self.check_outcome(id, siege, march.expect("a march"), &notices, &tributes).await;
            }
            _ => {}
        }
        if self.random.random_ratio(1, 10) {
            self.count.repeated += 1;
            self.unit(End::Commit, async |unit: &mut Unit| match event.kind {
                0x100..0x200 => economy::on_event(unit, id, &event).await,
                _ => war::on_event(unit, stage, &event).await,
            })
            .await;
            assert_eq!(self.scene.outgoing(), [], "an old event changed something: {event:?}");
        }
    }

    /// Of the battle that finishes with this event: the march, its origin and what it demands.
    async fn march_of(&self, event: &SimEvent) -> Option<(MarchId, CityId, Option<i16>)> {
        if event.kind != EVT_BATTLE_FINISHED {
            return None;
        }
        let sql = "select m.id, m.origin, m.demand from battles b join marches m on m.id = b.march where b.id = $1";
        let battle = ref_from_args(event.args[0], event.args[1]);
        let row = self.scene.client.query_one(sql, &[&battle]).await.unwrap();
        Some((row.get(0), row.get(1), row.get(2)))
    }

    /// Loads for sale, denarii of the orders to buy, and loads that are not for sale because Rome asks less.
    async fn market_of(&self, city: CityId) -> [i64; 3] {
        let cities = self.scene.number("select count(*) from cities where neighbour = 0").await;
        let wheat = economy::GOODS.iter().find(|good| good.id == 1).unwrap();
        let (_, of_rome) = economy::config().rome.prices(wheat, cities);
        let sql = "select coalesce(sum(remaining) filter (where is_sell and unit_price <= $2), 0)::bigint,
                       coalesce(sum(remaining::bigint * unit_price) filter (where not is_sell), 0)::bigint,
                       coalesce(sum(remaining) filter (where is_sell and unit_price > $2), 0)::bigint
                   from orders where city = $1 and is_open";
        let row = self.scene.client.query_one(sql, &[&city, &of_rome]).await.unwrap();
        [row.get(0), row.get(1), row.get(2)]
    }

    /// The market of the loser gives the same part as its warehouses, and everything that was only hidden there. The model
    /// trades one resource only.
    async fn check_plunder(&mut self, city: CityId, battle: BattleId, [loads, denarii, hidden]: [i64; 3]) {
        let sql = "select goods_percent, denarii_percent, attacker_won from battles where id = $1";
        let row = self.scene.client.query_one(sql, &[&battle]).await.unwrap();
        let [goods_percent, denarii_percent] = [0, 1].map(|column| i64::from(row.get::<_, i32>(column)));
        let is_lost: Option<bool> = row.get(2);
        let [loads_left, denarii_left, hidden_left] = self.market_of(city).await;
        assert_eq!(hidden_left, if is_lost == Some(true) { 0 } else { hidden }, "{hidden} loads were hidden in {city}");
        self.count.hidden += u32::from(hidden_left < hidden);
        assert_eq!(loads - loads_left, loads * goods_percent / 100, "{loads} loads were for sale in {city}");
        // of the denarii only what a whole load costs, sixty at the most
        let (taken, share) = (denarii - denarii_left, denarii * denarii_percent / 100);
        assert!((share - 59..=share).contains(&taken) && taken >= 0, "{taken} of {denarii} denarii in {city}");
        self.count.plundered += u32::from(loads_left < loads) + u32::from(taken > 0);
    }

    /// The empire says what the simulation did, and draws the consequences.
    async fn check_outcome(
        &mut self,
        city: CityId,
        siege: Siege,
        (march, origin, demand): (MarchId, CityId, Option<i16>),
        notices: &[(AccountId, Notice)],
        tributes: &BTreeMap<TributeId, (CityId, CityId)>,
    ) {
        let sql = "select l.ref, l.slot, 2, m.origin, m.id from legions l join marches m on m.id = l.march
                       where m.id = $1 and l.departed > 0
                   union all
                   select l.ref, a.slot, 3, m.origin, m.id from battle_allies a join legions l on l.ref = a.legion
                       join marches m on m.id = l.march where a.battle = $2";
        // of each army that helped: soldiers and losses
        let mut helpers: BTreeMap<MarchId, (AccountId, i32, i32)> = BTreeMap::new();
        // those for whom there was no room on the map are still in the camp
        let mut waited: Vec<(MarchId, i32)> = Vec::new();
        for row in self.scene.client.query(sql, &[&march, &siege.battle]).await.unwrap() {
            let (slot, faction): (i16, i32) = (row.get(1), row.get(2));
            let is_it = |(side, known, _): &&(u8, i32, i32)| (i32::from(*side), *known) == (faction, slot.into());
            let Some(&(.., alive)) = siege.survivors.iter().find(is_it) else {
                if faction == FACTION_ALLY.into() {
                    waited.push((row.get(4), self.away[&row.get(0)]));
                }
                continue;
            };
            let before = self.away.insert(row.get(0), alive).expect("it left");
            *self.fallen.entry(row.get(3)).or_default() += i64::from(before - alive);
            if faction == FACTION_ALLY.into() {
                let army = helpers.entry(row.get(4)).or_insert((self.owner_of(row.get(3)), 0, 0));
                (army.1, army.2) = (army.1 + alive, army.2 + before - alive);
            }
        }
        for (march, soldiers) in waited {
            if let Some(army) = helpers.get_mut(&march) {
                army.1 += soldiers;
            }
        }
        let has_winner = siege.outcome.is_some();
        self.count.without_winner += u32::from(!has_winner);
        let expected = siege.outcome.unwrap_or(BattleOutcome {
            attacker_won: false,
            reason: 2,
            attacker_losses: 0,
            defender_losses: 0,
            ally_losses: 0,
            buildings_destroyed: 0,
            loot: Vec::new(),
        });
        self.count.won += u32::from(expected.attacker_won);
        let (attacker, defender) = (self.owner_of(origin), self.owner_of(city));
        let over = |account| (account, Notice::BattleOver { battle: siege.battle, city, outcome: expected.clone() });
        let mut told = notices.to_vec();
        told.retain(|(_, notice)| matches!(notice, Notice::BattleOver { .. }));
        assert_eq!(told, [over(attacker), over(defender)]);
        let fought = |&(account, soldiers, losses): &(AccountId, i32, i32)| {
            let (battle, won) = (siege.battle, !expected.attacker_won);
            (account, Notice::HelpFought { battle, city, won, soldiers, losses })
        };
        let mut told = notices.to_vec();
        told.retain(|(_, notice)| matches!(notice, Notice::HelpFought { .. }));
        assert_eq!(told.len(), helpers.len(), "{told:?}");
        assert!(helpers.values().all(|army| told.contains(&fought(army))), "{told:?} instead of {helpers:?}");
        // whoever loses leaves the ports of the winner
        let (loser, winner) = if expected.attacker_won { (city, attacker) } else { (origin, defender) };
        if has_winner {
            let closed = self.views[&attacker].blockades.values();
            let left = closed.filter(|blockade| blockade.from == loser && self.owner_of(blockade.port) == winner);
            assert_eq!(left.count(), 0, "{loser} lost a siege against {winner}");
        }

        let shield = self.protections[&city].0.unwrap_or(0) - self.scene.now;
        let least = match expected.attacker_won {
            true => 2 * DAY,
            false => (i64::from(expected.attacker_losses) * 5 * MINUTE).min(8 * HOUR),
        };
        assert!(least == 0 || shield >= least, "the shield lasts {shield} instead of {least}");
        let sql = "select count(*) filter (where payer = $1 and collector = $2 and resource = $3),
                       count(*) filter (where payer = $2 and collector = $1) from tributes where ended is null";
        let row = self.scene.client.query_one(sql, &[&city, &origin, &demand.unwrap_or(-1)]).await.unwrap();
        if expected.attacker_won {
            assert_eq!((row.get(0), row.get(1)), (i64::from(demand.is_some()), 0_i64), "tribute and freedom");
            if demand.is_some() {
                // a tribute lasts little longer than the shield. Without it there is time for the next war between them
                self.scene.execute(&format!("update cities set shield_until = null where id = {city}")).await;
                self.protections.get_mut(&city).expect("a city").0 = None;
            }
        } else {
            // whoever repels its collector is free from it, and nothing else changes
            let mut left = tributes.clone();
            left.retain(|_, pair| !has_winner || *pair != (city, origin));
            assert_eq!(self.tributes, left, "freedom at the walls of {city} against {origin}, {has_winner}");
            self.count.freed += (tributes.len() - left.len()) as u32;
        }
    }

    /// Governors who make peace, end it, or enter and leave alliances, whatever their armies are doing.
    async fn talk(&mut self) {
        let (one, other) = (self.any_city(), self.any_city());
        let (one, other) = (self.cities[one].owner, self.cities[other].owner);
        if one == other {
            return;
        }
        let requests = match self.random.random_range(0..10) {
            0..3 => {
                vec![(one, SocietyRequest::OfferPact { to: other }), (other, SocietyRequest::OfferPact { to: one })]
            }
            3 => {
                let name = format!("Pax {one}");
                vec![(one, SocietyRequest::FoundAlliance { name }), (one, SocietyRequest::Invite { to: other })]
            }
            // peace is short, otherwise nobody would fight
            _ => {
                let pacts =
                    self.scene.client.query("select one, other from pacts where ends is null", &[]).await.unwrap();
                let ends = pacts.iter().map(|row| (row.get(0), SocietyRequest::EndPact { with: row.get(1) }));
                // whoever helps somebody needs more time
                let sql = "select account from alliance_members where $1";
                let is_over = self.random.random_ratio(1, 5);
                let members = self.scene.client.query(sql, &[&is_over]).await.unwrap();
                ends.chain(members.iter().map(|row| (row.get(0), SocietyRequest::LeaveAlliance))).collect()
            }
        };
        for (account, request) in requests {
            self.ask(account, request).await;
        }
        let sql = "select id from proposals where receiver = $1 and alliance is not null and not closed limit 1";
        let invitation = self.scene.client.query_opt(sql, &[&other]).await.unwrap();
        if let Some(row) = invitation {
            self.ask(other, SocietyRequest::Answer { proposal: row.get(0), accept: true }).await;
        }
    }

    async fn ask(&mut self, account: AccountId, request: SocietyRequest) {
        let on_the_way = "select count(*) from marches where state in (0, 1, 2, 6)";
        let before = self.scene.number(on_the_way).await;
        let end = self.fate();
        let mut unit = self.scene.unit().await;
        let is_done = society::handle_request(&mut unit, account, &request).await.unwrap().is_ok();
        if !is_done || end == End::Crash {
            drop(unit);
            return;
        }
        unit.commit().await.unwrap();
        for (_, notice) in self.listen() {
            if let Notice::Society(SocietyNotice::PactMade { .. } | SocietyNotice::MemberJoined { .. }) = notice {
                self.count.peaces += 1;
            }
        }
        self.count.called_off += before - self.scene.number(on_the_way).await;
        self.check_armies().await;
    }

    /// Nobody is on the way against somebody with whom there is peace.
    async fn check_armies(&self) {
        let sql = "select distinct m.owner, c.owner from marches m join cities c on c.id = m.target
                   where m.state in (0, 1, 2, 6) and m.mission in (0, 1)";
        let unit = self.scene.unit().await;
        for row in unit.db().query(sql, &[]).await.unwrap() {
            let (owner, target) = (row.get(0), row.get(1));
            assert!(!society::are_at_peace(&unit, owner, target).await.unwrap(), "{owner} marches against {target}");
        }
    }

    /// One unit of each timer.
    async fn timer(&mut self) {
        let end = self.fate();
        let failed = self.unit(end, war::timer::run).await;
        assert_eq!(failed.unwrap_or(0), 0, "the timer could not do something, see the log");
        let tributes = self.tributes.clone();
        self.listen();
        self.bury().await;
        assert_eq!(self.tributes, tributes, "a battle that is given up frees nobody");
        for (attacker, defender) in std::mem::take(&mut self.begun) {
            let unit = self.scene.unit().await;
            assert!(!society::are_at_peace(&unit, attacker, defender).await.unwrap(), "{attacker} breaks the peace");
        }
        self.unit(End::Commit, economy::on_timer).await;
        self.listen();
        let end = self.fate();
        self.unit(end, society::on_timer).await;
        let end = self.fate();
        self.unit(end, goals::on_timer).await;
        self.listen();
    }

    async fn wait(&mut self, time: Millis) {
        self.scene.now += time;
        self.timer().await;
    }

    /// Nothing happens for a while: up to the next moment in which the timer has something to do, or a legion arrives.
    async fn skip(&mut self, longest: Millis) {
        let sql = "select min(at) from (
                       select due as at from marches union all select detect_at from marches
                       union all select look_at from legions union all select look_at from battles
                       union all select siege_window_next_at from cities
                       union all select arrives from shipments where not at_gates) moments where at > $1";
        let now = self.scene.now;
        let next: Option<Millis> = self.scene.client.query_one(sql, &[&now]).await.unwrap().get(0);
        let mut until = next.unwrap_or(Millis::MAX).min(now + longest);
        for city in self.cities.iter().filter(|city| now >= city.broken_until.max(city.stuck_until)) {
            let walkers = city.state.walkers.values().filter_map(|walker| match walker.road {
                Road::Leaving(at) | Road::Entering(at) => Some(at),
                Road::Away => None,
            });
            let fight = city.state.fight.iter().filter(|fight| fight.winner.is_none()).map(|fight| fight.decided_at);
            for tick in walkers.chain(fight) {
                until = until.min(city.ran_at + (i64::from(tick) - i64::from(city.state.tick)).max(1) * TICK);
            }
        }
        // meanwhile the server was working
        self.scene.now = until.max(now + 1);
        self.scene.client.execute("update war_clock set ran_at = $1", &[&self.scene.now]).await.unwrap();
        self.timer().await;
    }

    /// Nobody simulates anything meanwhile, and nobody looks at the clock.
    async fn stop(&mut self) {
        self.count.stopped += 1;
        self.scene.now += self.random.random_range(5 * MINUTE..20 * HOUR);
        for city in &mut self.cities {
            city.ran_at = self.scene.now;
        }
        self.timer().await;
    }

    /// Every city that has something to do.
    async fn live(&mut self) {
        let sql = "select c.id from cities c where battle is not null
                       or exists (select 1 from inbox i where i.kind = 0 and i.stage = c.id)";
        let rows = self.scene.client.query(sql, &[]).await.unwrap();
        let called: Vec<CityId> = rows.iter().map(|row| row.get(0)).collect();
        for index in 0..self.cities.len() {
            let city = &self.cities[index];
            let has_work = city.siege.is_some() || city.is_walking() || !city.journal.is_empty();
            if called.contains(&city.id) || has_work {
                self.simulate(index).await;
            }
            for _ in 0..self.random.random_range(0..12) {
                if self.cities[index].events.is_empty() {
                    break;
                }
                self.hear(index).await;
            }
        }
    }

    /// Things that the governors do inside of their cities.
    async fn govern(&mut self) {
        let index = self.any_city();
        let formation = self.random.random_range(1..=FORTS);
        let city = &mut self.cities[index];
        match self.random.random_range(0..10) {
            0 if city.siege.is_none() => {
                city.delete_fort(formation);
                // a new one, with the same number
                let fort = Fort { figure_type: 13, soldiers: 0, morale: 50, is_out: false };
                city.state.forts.insert(formation, fort);
            }
            1..5 => {
                for fort in city.state.forts.values_mut().filter(|fort| !fort.is_out && city.siege.is_none()) {
                    city.state.buried -= i64::from(16 - fort.soldiers);
                    fort.soldiers = 16;
                }
            }
            5..7 => city.asleep = !city.asleep,
            7 => {
                city.siege.iter_mut().for_each(|siege| siege.was_broken = true);
                city.broken_until = self.scene.now + self.random.random_range(1..5 * HOUR);
                let failure = self.random.random::<bool>().then_some("broken");
                let sql = "update stages set failure = $2 where kind = 0 and id = $1";
                self.scene.client.execute(sql, &[&city.id, &failure]).await.unwrap();
            }
            _ => {
                let id = city.id;
                let report = goals::Report {
                    population: self.random.random_range(200..3000),
                    culture: self.random.random_range(0..=100),
                    prosperity: self.random.random_range(0..=100),
                    food_months: 3,
                    legions: self.random.random_range(0..=FORTS),
                    taxed: 60,
                };
                let end = self.fate();
                self.unit(end, async |unit: &mut Unit| {
                    let sql = "update cities set population = $2 where id = $1";
                    unit.db().execute(sql, &[&id, &report.population]).await?;
                    goals::on_deed(unit, goals::Deed::Month { city: id, report }).await
                })
                .await;
            }
        }
    }

    /// Goods for another city, as after a siege. Most of them have to pass a fleet.
    async fn convoy(&mut self) {
        let from = self.any_city();
        let closed: Vec<CityId> =
            self.views.values().next().expect("a player").blockades.values().map(|b| b.port).collect();
        let to = match closed.len() {
            0 => self.any_city(),
            count => {
                let port = closed[self.random.random_range(0..count)];
                self.cities.iter().position(|city| city.id == port).expect("a city")
            }
        };
        let City { id: sender, siege, state, .. } = &self.cities[from];
        let (sender, receiver) = (*sender, self.cities[to].id);
        let loads = self.random.random_range(1..=40).min(state.goods[&1]);
        if from == to || siege.is_some() || loads == 0 {
            return;
        }
        let end = self.fate();
        let goods = [(1, loads as i32)];
        let send = async |unit: &mut Unit| economy::deliver_loot(unit, sender, receiver, &goods, 0).await;
        if self.unit(end, send).await.is_some() {
            *self.cities[from].state.goods.get_mut(&1).unwrap() -= loads;
        }
    }

    async fn step(&mut self) {
        let index = self.any_city();
        // the news of a siege make allies hurry
        let is_siege = self.cities.iter().any(|city| city.siege.is_some());
        if is_siege && self.random.random_ratio(1, 8) {
            self.hurry_to_help().await;
        }
        match self.random.random_range(0..155) {
            0..25 | 121..131 => self.request().await,
            25..35 => self.simulate(index).await,
            35..45 => {
                for _ in 0..self.random.random_range(1..4) {
                    self.hear(index).await;
                }
            }
            45..52 => {
                let time = self.random.random_range(0..4 * MINUTE);
                self.wait(time).await;
            }
            52..94 | 137.. => {
                self.skip(12 * HOUR).await;
                self.live().await;
            }
            94..99 => self.govern().await,
            99 if self.random.random_ratio(1, 3) => self.stop().await,
            100..105 | 131..137 => self.convoy().await,
            105..107 => self.talk().await,
            107..111 => self.change_friends().await,
            111..121 => self.hurry_to_help().await,
            _ => {}
        }
        self.listen();
        assert_eq!(self.begun, [], "only the timer begins something");
    }

    /// A player who connects now sees the same as those who have been here since the beginning, and nobody is stuck.
    async fn look(&mut self) {
        self.listen();
        self.scene.audit().await;
        let books = economy::audit(&mut self.scene.database.client().await).await.unwrap();
        assert_eq!(books.problems, [""; 0]);
        assert_eq!(self.protections, self.protections_now().await, "not everybody knows who is protected");
        assert_eq!(self.camps, self.camps_now().await, "not everybody knows who has help");
        for blockade in self.views.values().flat_map(|view| view.blockades.values()) {
            let (shield, ..) = self.protections[&blockade.port];
            assert!(shield.is_none_or(|until| until <= self.scene.now), "a fleet behind a shield: {blockade:?}");
        }
        // nobody closes a port for nothing
        let sql = "select count(*) from marches m where mission in (1, 2)
                       and exists (select 1 from legions where march = m.id and departed > 0)
                       and (state = 6 or exists (select 1 from blockades where march = m.id))
                       and not exists (select 1 from ledger_entries where operation = 'fleet ' || m.id
                           and amount = (select count(*) from legions where march = m.id)
                               * case mission when 1 then 250 else 100 end)";
        assert_eq!(self.scene.number(sql).await, 0, "fleets that did not pay");
        self.check_armies().await;
        let unit = self.scene.unit().await;
        for (&account, view) in &self.views {
            let mut fresh = View::default();
            for update in war::snapshot(&unit, account).await.unwrap() {
                fresh.apply(&update);
            }
            assert_eq!(&fresh, view, "player {account}");
        }
    }

    /// The simulations work again, everybody sees the end of what they began, and nobody begins anything.
    async fn settle(&mut self) {
        for city in &mut self.cities {
            city.asleep = false;
            // battles that never end are given up by the empire, without any help
            if city.siege.is_none() {
                city.broken_until = 0;
            }
            city.stuck_until = 0;
        }
        self.scene.execute("update stages set failure = null").await;
        // without an alliance nobody stays in the city of somebody else
        for account in self.cities.iter().map(|city| city.owner).collect::<BTreeSet<_>>() {
            let _ = self.scene.society(account, SocietyRequest::LeaveAlliance).await;
        }
        self.listen();
        let started = self.scene.now;
        loop {
            let sql =
                "select (select count(*) from marches where state <> 5) + (select count(*) from legions where state < 3)
                           + (select count(*) from cities where battle is not null) + (select count(*) from inbox)
                           + (select count(*) from orders) + (select count(*) from shipments)
                           + (select count(*) from crossings)";
            let left = self.scene.number(sql).await;
            // a legion that was given up may still be on its way to the fort
            if left == 0 && self.cities.iter().all(|city| city.events.is_empty() && !city.is_walking()) {
                break;
            }
            let days = (self.scene.now - started) / DAY;
            if days >= 6 {
                let sql = "select format('march %s: %s', id, m)::text from marches m where state <> 5
                           union all select format('legion %s: %s', ref, l) from legions l where state < 3
                           union all select format('city %s in %s', id, battle) from cities where battle is not null
                           union all select format('input %s of %s', id, stage) from inbox
                           union all select format('order %s: %s', id, o) from orders o
                           union all select format('shipment %s: %s', id, s) from shipments s";
                let rows = self.scene.client.query(sql, &[]).await.unwrap();
                rows.iter().for_each(|row| println!("{}", row.get::<_, String>(0)));
                for city in self.cities.iter().filter(|c| !c.events.is_empty() || c.siege.is_some() || c.is_walking()) {
                    println!(
                        "city {}: {:?}, {:?}, broken until {}",
                        city.id, city.state, city.events, city.broken_until
                    );
                }
                panic!("{left} things never end");
            }
            self.skip(HOUR).await;
            self.live().await;
        }
    }

    async fn check_conservation(&mut self) {
        self.look().await;
        self.scene.check_peace().await;
        let mut goods: BTreeMap<Resource, i64> = BTreeMap::new();
        for city in &mut self.cities {
            for (&resource, stored) in &city.state.goods {
                *goods.entry(resource).or_default() += stored;
            }
            let mut lost = 0;
            for (reference, walker) in &city.state.walkers {
                // the only soldiers that the empire may forget are those whose return always breaks the simulation
                let [low, high] = ref_args(*reference);
                let is_return = |bytes: &Vec<u8>| {
                    let input: SimInput = postcard::from_bytes(bytes).unwrap();
                    input.kind == SYS_LEGION_RETURN && input.args[..2] == [low, high]
                };
                assert!(self.cursed.iter().any(is_return), "{walker:?} of the city {} is still on the road", city.id);
                lost += i64::from(self.away[reference]);
            }
            let fallen = self.fallen.get(&city.id).copied().unwrap_or(0);
            assert_eq!(
                city.soldiers() + lost,
                city.soldiers_at_first - city.state.buried - fallen,
                "soldiers of the city {}: {fallen} fell far away, {lost} are lost",
                city.id
            );
        }
        // the denarii of the ships are in Rome, and so are the goods that burned
        let sql = "select commodity, sum(balance)::bigint from ledger_accounts where kind = 1 group by 1";
        for row in self.scene.client.query(sql, &[]).await.unwrap() {
            *goods.entry(row.get::<_, i16>(0) as Resource).or_default() += row.get::<_, i64>(1);
        }
        assert_eq!(goods, self.goods_at_first);
        self.count.captured = self.scene.number("select coalesce(sum(captured), 0)::bigint from blockades").await;
        self.count.rewards = self.scene.number("select coalesce(sum(paid), 0)::bigint from goal_requests").await;
        // the books of the empire tell of each legion what really happened, also if it heard it too late
        let sql = "select ref, departed, home from legions where departed > 0 order by ref";
        let rows = self.scene.client.query(sql, &[]).await.unwrap();
        let books: BTreeMap<i64, [i32; 2]> = rows.iter().map(|row| (row.get(0), [row.get(1), row.get(2)])).collect();
        let cities = self.cities.iter().flat_map(|city| city.state.legions.clone());
        let real: BTreeMap<i64, [i32; 2]> = cities.filter(|(_, [left, _])| *left > 0).collect();
        assert_eq!(books, real, "soldiers of each legion that left and that came home");
        // an army that never left has not cost its city any protection
        let rows = self.scene.client.query("select id from cities where has_attacked", &[]).await.unwrap();
        assert_eq!(rows.iter().map(|row| row.get(0)).collect::<BTreeSet<CityId>>(), self.attackers);
    }
}

async fn run(default_seed: u64) {
    let number = |name: &str| std::env::var(name).ok().map(|text| text.parse::<u64>().expect("a number"));
    let seed = number("CLAUDIUS_FUZZ_SEED").unwrap_or(default_seed);
    let steps = number("CLAUDIUS_FUZZ_STEPS").unwrap_or(10_000);
    println!("seed {seed}, {steps} steps");
    let started = std::time::Instant::now();
    let mut world = World::new(seed).await;
    for step in 0..steps {
        world.step().await;
        if step % 100 == 0 {
            world.look().await;
        }
    }
    world.look().await;
    world.settle().await;
    world.check_conservation().await;
    println!("{:?}, {} days, {:?}", world.count, (world.scene.now - NOON) / DAY, started.elapsed());
    // otherwise it proves nothing
    if steps >= 6000 {
        let count = &world.count;
        assert!(count.requests > 800 && count.refused < count.requests * 3 / 4, "nothing happened");
        assert!(count.battles > 40 && count.won > 15 && count.recalled > 20 && count.seen > 60, "not much of a war");
        assert!(count.small > 10 && count.freed > 0, "nobody was weak, or nobody became free");
        assert!(count.blockades > 3 && count.sea_battles > 0 && count.unpaid > 5, "not much happened at sea");
        assert!(count.peaces > 20 && count.called_off > 2 && count.rewards > 0, "nobody talks to anybody");
        assert!(count.camped > 20 && count.came_late > 0 && count.helped > 5, "nobody helped anybody");
        assert!(count.forsaken > 5 && count.sent_home > 0 && count.warned > 5, "all help was welcome");
        assert!(count.hidden > 0, "nobody hid anything in the market");
        assert!(count.held > 2 && count.captured > 0 && count.ends.len() > 2, "no fleet stopped anything");
        assert!(
            count.crashes > 100
                && count.repeated > 50
                && count.lost_inputs > 20
                && count.left_late > 5
                && count.home_late > 2,
            "everything went well"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_is_lost_1() {
    run(1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_is_lost_2() {
    run(2).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_is_lost_3() {
    run(3).await;
}
