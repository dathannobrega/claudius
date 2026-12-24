//! Driver of battles and marches for the tests of the war and for the example that measures the balance.
#![allow(dead_code)]

use claudius_sim_sys::testkit::BattleInfo;
use claudius_sim_sys::{RawEvent, RawInput, Sim, SimError, FACTION_ALLY, FACTION_ATTACKER, FACTION_CITY, MAX_ARGS};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};

pub const MOVE: u16 = 0x4000;
pub const LAYOUT: u16 = 0x4001;
pub const RETURN: u16 = 0x4002;
pub const RETREAT_ALL: u16 = 0x4003;
pub const RALLY: u16 = 0x4004;
pub const DOCTRINE: u16 = 0x4005;
pub const WITHDRAW: u16 = 0x4006;
pub const STANCE: u16 = 0x4007;
pub const NUMBERS: u16 = 0x8107;
pub const DISPATCH: u16 = 0x8100;
pub const LEGION_RETURN: u16 = 0x8101;
pub const BEGIN: u16 = 0x8102;
pub const ADD_LEGION: u16 = 0x8103;
pub const CONTROL: u16 = 0x8104;
pub const FINISH: u16 = 0x8105;
pub const SHIELD: u16 = 0x8106;
pub const RAISE_TOWN: u16 = 0x8300;

pub const DEPARTED: u16 = 0x200;
pub const HOME: u16 = 0x201;
pub const BATTLE_LEGION: u16 = 0x202;
pub const ENDED: u16 = 0x203;
pub const LOOT: u16 = 0x204;
pub const FINISHED: u16 = 0x205;

pub const JAVELIN: i32 = 11;
pub const MOUNTED: i32 = 12;
pub const LEGIONARY: i32 = 13;
pub const INFANTRY: i32 = 92;
pub const ARCHER: i32 = 94;

pub const DEFEATED: i32 = 0;
pub const RETREATED: i32 = 1;
pub const TIMEOUT: i32 = 2;
pub const CAPTURED: i32 = 3;
pub const GARRISON_DEFEATED: i32 = 4;

pub const COLUMN: i32 = 0;
pub const DOUBLE_LINE: i32 = 1;
pub const SINGLE_LINE: i32 = 3;
pub const MOP_UP: i32 = 6;

pub const HUMAN: i32 = 0;
pub const AI: i32 = 1;
pub const BATTLE: i32 = 77;
/// 20 minutes, what the server uses.
pub const LONG: i32 = 24_000;

pub fn send(sim: &mut Sim, faction: u8, kind: u16, args: &[i32]) -> Result<(), SimError> {
    let mut input = RawInput { kind, faction, argc: args.len() as u8, args: [0; MAX_ARGS] };
    input.args[..args.len()].copy_from_slice(args);
    sim.apply(&input)
}

pub fn system(sim: &mut Sim, kind: u16, args: &[i32]) -> Result<(), SimError> {
    send(sim, 0, kind, args)
}

pub fn city(sim: &mut Sim, kind: u16, args: &[i32]) -> Result<(), SimError> {
    send(sim, FACTION_CITY, kind, args)
}

pub fn attacker(sim: &mut Sim, kind: u16, args: &[i32]) -> Result<(), SimError> {
    send(sim, FACTION_ATTACKER, kind, args)
}

pub fn poll(sim: &mut Sim) -> Vec<RawEvent> {
    std::iter::from_fn(|| sim.poll_event()).collect()
}

/// Events of one kind, with only the arguments they have.
pub fn of_kind(events: &[RawEvent], kind: u16) -> Vec<Vec<i32>> {
    events.iter().filter(|e| e.kind == kind).map(|e| e.args[..e.argc as usize].to_vec()).collect()
}

pub fn run(sim: &mut Sim, ticks: u32) -> Vec<RawEvent> {
    let mut events = Vec::new();
    for _ in 0..ticks {
        sim.step();
        events.extend(poll(sim));
    }
    events
}

/// Runs until something of this kind happens. Panics after `max` ticks.
pub fn run_until(sim: &mut Sim, kind: u16, max: u32) -> Vec<RawEvent> {
    let mut events = Vec::new();
    for _ in 0..max {
        sim.step();
        events.extend(poll(sim));
        if events.iter().any(|e| e.kind == kind) {
            return events;
        }
    }
    panic!("no event {kind:#x} in {max} ticks, legions: {:#?}, battle: {:?}", sim.legions(), sim.battle());
}

/// (figure type, alive, max, morale, training)
pub type Army = Vec<(i32, i32, i32, i32, i32)>;

/// Legions with everything, of these types in turns.
pub fn army(legions: usize) -> Army {
    [LEGIONARY, JAVELIN, LEGIONARY, INFANTRY, MOUNTED, ARCHER, LEGIONARY, INFANTRY, LEGIONARY, JAVELIN, MOUNTED, ARCHER]
        .iter()
        .take(legions)
        .map(|&kind| (kind, 16, 16, 90, 1))
        .collect()
}

pub fn begin(sim: &mut Sim, duration: i32, damage_cap: i32, defender: i32, attacker: i32, army: &Army) {
    begin_with(sim, [duration, damage_cap, defender, attacker], &[], army);
}

/// With some numbers of the fights that are not the usual ones: pairs of `sim_war_number` and value.
pub fn begin_with(sim: &mut Sim, rules: [i32; 4], numbers: &[[i32; 2]], army: &Army) {
    system(sim, BEGIN, &[&[BATTLE, 0], &rules[..]].concat()).expect("begin");
    for pairs in numbers.chunks(claudius_protocol::WAR_NUMBERS_IN_INPUT) {
        system(sim, NUMBERS, &[&[BATTLE, 0], pairs.as_flattened()].concat()).expect("numbers");
    }
    for (slot, &(kind, alive, max, morale, training)) in army.iter().enumerate() {
        system(sim, ADD_LEGION, &[BATTLE, 0, slot as i32, kind, alive, max, morale, training]).expect("add legion");
    }
}

/// Legions of other governors who help the city, camped there or on their way in.
pub fn add_allies(sim: &mut Sim, first_slot: i32, by_road: bool, army: &Army) {
    for (slot, &(kind, alive, max, morale, training)) in (first_slot..).zip(army) {
        let faction = FACTION_ALLY.into();
        let args = [BATTLE, 0, slot, kind, alive, max, morale, training, faction, by_road.into()];
        system(sim, ADD_LEGION, &args).expect("add ally");
    }
}

pub fn finish(sim: &mut Sim, goods: i32, money: i32) -> Vec<RawEvent> {
    system(sim, FINISH, &[BATTLE, 0, goods, money]).expect("finish");
    let events = poll(sim);
    assert_eq!(events.last().map(|e| e.kind), Some(FINISHED), "FINISHED is always the last event");
    assert_eq!(of_kind(&events, FINISHED), [[BATTLE, 0]]);
    assert_eq!(sim.count_foreigners(), 0, "traces of the other players");
    assert!(sim.battle().is_none());
    events
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub winner: i32,
    pub reason: i32,
    pub destroyed: i32,
    pub before: i32,
    pub ticks: u32,
    /// (faction, slot or formation, type, initial, alive, morale)
    pub legions: Vec<(i32, i32, i32, i32, i32, i32)>,
}

impl Outcome {
    pub fn initial(&self, faction: u8) -> i32 {
        self.legions.iter().filter(|l| l.0 == i32::from(faction)).map(|l| l.3).sum()
    }

    pub fn alive(&self, faction: u8) -> i32 {
        self.legions.iter().filter(|l| l.0 == i32::from(faction)).map(|l| l.4).sum()
    }
}

/// Checks that the end was reported once and in order, and returns it.
pub fn outcome(events: &[RawEvent], ticks: u32) -> Outcome {
    let ended = of_kind(events, ENDED);
    assert_eq!(ended.len(), 1, "one end: {events:?}");
    let last = events.iter().rposition(|e| e.kind == BATTLE_LEGION);
    let end = events.iter().position(|e| e.kind == ENDED);
    assert!(last.is_none() || last < end, "legions are reported before the end");
    let legions: Vec<_> = of_kind(events, BATTLE_LEGION).iter().map(|a| (a[2], a[3], a[4], a[5], a[6], a[7])).collect();
    for (i, legion) in legions.iter().enumerate() {
        assert!(legion.3 > 0 && (0..=legion.3).contains(&legion.4), "impossible numbers: {legion:?}");
        assert!((0..=100).contains(&legion.5));
        assert!(legions[..i].iter().all(|l| (l.0, l.1) != (legion.0, legion.1)), "reported twice");
    }
    let e = &ended[0];
    Outcome { winner: e[2], reason: e[3], destroyed: e[4], before: e[5], ticks, legions }
}

/// Runs the battle to its end.
pub fn fight(sim: &mut Sim) -> Outcome {
    fight_with(sim, |_, _| {})
}

/// Runs the battle to its end, with `before_tick` before every tick. It receives the number of ticks since the call.
pub fn fight_with(sim: &mut Sim, mut before_tick: impl FnMut(&mut Sim, u32)) -> Outcome {
    let info = sim.battle().expect("battle");
    let mut events = Vec::new();
    for tick in 0..info.ticks_left as u32 + 200 {
        before_tick(sim, tick);
        sim.step();
        events.extend(poll(sim));
        if events.iter().any(|e| e.kind == ENDED) {
            return outcome(&events, tick + 1);
        }
    }
    panic!("the battle does not end: {:?}", sim.battle());
}

pub fn info(sim: &mut Sim) -> BattleInfo {
    sim.battle().expect("battle")
}

pub fn map(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../res/maps").join(name);
    path.canonicalize().unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

type Job = Box<dyn FnOnce(&mut Sim) + Send>;

/// A small city between hills and water, where the forts are close to the entry.
pub const SMALL: &str = "Tripontium.map";
/// The biggest map. The invaders have to walk to the city.
pub const BIG: &str = "Brigantium.map";

pub fn with_city<R: Send + 'static>(test: impl FnOnce(&mut Sim) -> R + Send + 'static) -> R {
    with_city_on(SMALL, test)
}

/// The engine keeps its state in globals, so all the tests of a process share one thread that owns it. They start with a
/// city of eight months: five forts, a senate, warehouses, and hundreds of houses.
pub fn with_city_on<R: Send + 'static>(map_name: &'static str, test: impl FnOnce(&mut Sim) -> R + Send + 'static) -> R {
    static WORKER: OnceLock<Mutex<Sender<(&'static str, Job)>>> = OnceLock::new();
    let worker = WORKER.get_or_init(|| {
        let (sender, receiver) = channel::<(&'static str, Job)>();
        std::thread::spawn(move || {
            let work_dir = std::env::temp_dir().join(format!("claudius-war-{}", std::process::id()));
            std::fs::create_dir_all(&work_dir).expect("work dir");
            let mut sim = Sim::init(&work_dir).expect("engine");
            let mut cities: HashMap<&'static str, Vec<u8>> = HashMap::new();
            for (map_name, job) in receiver {
                let snapshot = cities.entry(map_name).or_insert_with(|| {
                    sim.new_populated_city(&map(map_name), "", 1, 8).expect("city");
                    sim.save().expect("save")
                });
                sim.load(snapshot).expect("load");
                job(&mut sim);
            }
        });
        Mutex::new(sender)
    });
    let (sender, receiver) = channel();
    let job: Job = Box::new(move |sim| {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| test(sim)));
        let _ = sender.send(result);
    });
    worker.lock().unwrap_or_else(|e| e.into_inner()).send((map_name, job)).expect("engine thread");
    match receiver.recv().expect("engine thread") {
        Ok(result) => result,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}
