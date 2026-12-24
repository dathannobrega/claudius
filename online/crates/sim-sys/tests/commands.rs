//! The commands of the governor: a city built only with them, and what happens with those that nobody should send.

use claudius_sim_sys::commands::{self, command, construct};
use claudius_sim_sys::inspect::{terrain, Building, Map};
use claudius_sim_sys::script::{self, Symbols};
use claudius_sim_sys::{RawInput, Sim, SimError, MAX_ARGS};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

const SEED: u32 = 1;
const MONTH: u32 = 800;
const RICH: &str = "starting_treasury=1000000\n";
const RICH_WITH_TRADE: &str = "starting_treasury=1000000\nnpc_trade=1\n";
const SCRIPT: &str = include_str!("scripts/tripontium.txt");

struct Engine(Sim);

// SAFETY: the state of the engine are global variables, none of them of a thread, and the mutex gives it to one at a time
unsafe impl Send for Engine {}

/// The tests share the only engine of this process.
fn engine() -> MutexGuard<'static, Engine> {
    static ENGINE: OnceLock<Mutex<Engine>> = OnceLock::new();
    let engine = ENGINE.get_or_init(|| {
        let work_dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("commands-{}", std::process::id()));
        std::fs::create_dir_all(&work_dir).expect("work dir");
        Mutex::new(Engine(Sim::init(&work_dir).expect("engine")))
    });
    engine.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn new_city(sim: &mut Sim, map: &str, rules: &str) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../res/maps").join(map);
    sim.new_city(&path.canonicalize().expect("map"), rules, SEED).expect("new city");
}

fn step(sim: &mut Sim) {
    sim.step();
    while sim.poll_event().is_some() {}
}

/// Runs the script of the city of these tests. `each_tick` is called before the commands of every tick. As any governor,
/// it insists for some days when a herd rests where it wants to build.
fn run_script(sim: &mut Sim, rules: &str, ticks: u32, mut each_tick: impl FnMut(&mut Sim)) -> Vec<u64> {
    const PATIENCE: u32 = 500;
    new_city(sim, "Tripontium.map", rules);
    let mut commands = script::parse(SCRIPT, &sim.map()).expect("script").into_iter().peekable();
    let mut waiting: Vec<(u32, RawInput)> = Vec::new();
    let mut hashes = Vec::new();
    while sim.tick() < ticks {
        each_tick(sim);
        let is_retry = sim.tick().is_multiple_of(10);
        let mut now = if is_retry { std::mem::take(&mut waiting) } else { Vec::new() };
        now.extend(std::iter::from_fn(|| commands.next_if(|(tick, _)| *tick <= sim.tick() + 1)));
        for (tick, input) in now {
            if let Err(error) = sim.apply(&input) {
                let args = &input.args[..input.argc.into()];
                assert!(sim.tick() < tick + PATIENCE, "tick {tick}: {:#x} {args:?}: {error}", input.kind);
                waiting.push((tick, input));
            }
        }
        step(sim);
        if sim.tick().is_multiple_of(MONTH) {
            hashes.push(sim.hash());
        }
    }
    assert!(waiting.is_empty(), "never accepted: {waiting:?}");
    hashes
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mixed = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    /// From `min` to `max`, both included.
    fn range(&mut self, min: i32, max: i32) -> i32 {
        min + (self.next() % (max - min + 1) as u64) as i32
    }

    fn chance(&mut self, percent: i32) -> bool {
        self.range(1, 100) <= percent
    }

    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.next() as usize % items.len()]
    }
}

/// Everything that a construction changes, and nothing about how this player looks at it.
fn city_on_the_map(sim: &mut Sim) -> (Vec<u32>, Vec<Building>, i64) {
    let map = sim.map();
    let mut tiles = Vec::new();
    for y in 0..map.height {
        for x in 0..map.width {
            tiles.push(sim.terrain(x, y));
        }
    }
    (tiles, sim.buildings(), sim.denarii())
}

/// Runs this very test in another process, which finds `task` in the environment and only prints the hashes of the city.
fn hashes_of_another_process(test: &str, task: &str) -> String {
    let output = std::process::Command::new(std::env::current_exe().expect("this program"))
        .args(["--exact", test, "--nocapture"])
        .env(ONLY_HASHES, task)
        .output()
        .expect("another process");
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let line = text.lines().find_map(|line| line.split_once(ONLY_HASHES)).expect("hashes");
    line.1.trim().to_string()
}

const ONLY_HASHES: &str = "HASHES_OF_THE_CITY";

#[test]
fn a_city_built_with_commands_works_and_repeats_itself() {
    if std::env::var_os(ONLY_HASHES).is_some() {
        let hashes = run_script(&mut engine().0, "", 12 * MONTH, |_| {});
        println!("\n{ONLY_HASHES} {hashes:x?}");
        return;
    }
    let one = hashes_of_another_process("a_city_built_with_commands_works_and_repeats_itself", "");
    let other = hashes_of_another_process("a_city_built_with_commands_works_and_repeats_itself", "");
    assert_eq!(one.split(',').count(), 12, "{one}");
    assert_eq!(one, other);

    let mut engine = engine();
    let sim = &mut engine.0;
    let ids = Symbols::default();
    let (meat, fruit, oil) = (ids.id("MEAT") as usize, ids.id("FRUIT") as usize, ids.id("OIL") as usize);
    let (mut food_in_market, mut oil_in_warehouse, mut best_level) = (0, 0, 0);

    run_script(sim, "", 12 * MONTH, |sim| {
        if sim.tick() % 100 == 0 {
            for building in sim.buildings() {
                if building.kind == ids.id("MARKET") {
                    food_in_market = food_in_market.max(building.resources[meat] + building.resources[fruit]);
                } else if building.kind == ids.id("WAREHOUSE") {
                    oil_in_warehouse = oil_in_warehouse.max(building.resources[oil]);
                }
                best_level = best_level.max(building.house_level);
            }
        }
    });
    let summary = sim.summary().expect("summary");
    let workers: i32 = sim.buildings().iter().map(|b| b.num_workers).sum();
    println!(
        "population {}, {workers} at work, treasury {}, food in the market {food_in_market}, oil {oil_in_warehouse}, \
         best house {best_level}",
        summary.population, summary.treasury
    );
    assert!(summary.population >= 200, "population {}", summary.population);
    assert!(workers >= 60, "{workers} workers");
    assert!(food_in_market > 0, "the market never had food");
    assert!(oil_in_warehouse > 0, "the workshop never delivered oil");
    assert_eq!((sim.value("tax"), sim.value("wages")), (7, 34));
}

/// Orders one of each building in a copy of the city, always in the same place. What the city says and becomes, by type.
fn one_of_each(sim: &mut Sim, copy: &[u8]) -> Vec<(i32, i32, u64)> {
    const SPACE: i32 = 9;
    sim.load(copy).expect("city");
    let map = sim.map();
    let place = (0..(map.height - SPACE) * map.width)
        .map(|i| (i % map.width, i / map.width))
        .filter(|(x, _)| x + SPACE <= map.width)
        .find(|(x, y)| (0..SPACE * SPACE).all(|i| sim.terrain(x + i % SPACE, y + i / SPACE) == 0))
        .expect("free land");
    let kinds = Symbols::default().buildings().into_iter().map(|(_, kind)| kind);
    kinds
        .map(|kind| {
            sim.load(copy).expect("city");
            let answer = sim.apply(&construct(kind, place, place, 0, commands::CONSTRUCT_MONUMENTS));
            (kind, answer.err().map_or(0, SimError::code), sim.hash())
        })
        .collect()
}

/// The server and the game of the player load the city, and only one of them founded it or opens windows.
#[test]
fn who_only_loads_a_city_allows_the_same_buildings() {
    if let Some(copy) = std::env::var_os(ONLY_HASHES) {
        let answers = one_of_each(&mut engine().0, &std::fs::read(copy).expect("copy"));
        println!("\n{ONLY_HASHES} {answers:?}");
        return;
    }
    let mut engine = engine();
    let sim = &mut engine.0;
    sim.new_city(Path::new("land:plain"), RICH, SEED).expect("new city");
    let copy = sim.save().expect("copy");
    let here = one_of_each(sim, &copy);
    let ids = Symbols::default();
    for name in ["COLOSSEUM", "GRAND_TEMPLE_CERES", "PANTHEON", "LARGE_MAUSOLEUM", "CARAVANSERAI"] {
        assert!(here.iter().any(|(kind, code, _)| (*kind, *code) == (ids.id(name), 0)), "{name} was refused");
    }

    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("one-of-each-{}.clsn", std::process::id()));
    std::fs::write(&path, &copy).expect("copy");
    let there =
        hashes_of_another_process("who_only_loads_a_city_allows_the_same_buildings", path.to_str().expect("path"));
    std::fs::remove_file(&path).expect("copy");
    let here = format!("{here:?}");
    let different: Vec<_> = here.split("), (").zip(there.split("), (")).filter(|(here, there)| here != there).collect();
    assert!(different.is_empty() && here.len() == there.len(), "(type, answer, city): {different:?}");
}

#[test]
fn what_the_player_sees_does_not_change_the_city() {
    let mut engine = engine();
    let sim = &mut engine.0;
    let type_max = Symbols::default().id("BUILDING_TYPE_MAX");
    let alone = run_script(sim, RICH, 6 * MONTH, |_| {});

    let mut random = Random(7);
    let mut previews = 0;
    let watched = run_script(sim, RICH, 6 * MONTH, |sim| {
        // as the client: the preview is made again before each frame, and the player moves the mouse now and then
        sim.refresh_preview();
        if random.chance(20) {
            let from = (random.range(28, 70), random.range(36, 79));
            let to = (from.0 + random.range(-9, 9), (from.1 + random.range(-9, 9)).min(79));
            sim.show_preview(random.range(1, type_max - 1), from, to, random.range(0, 3));
            previews += 1;
        }
        if random.chance(3) {
            sim.show_roamers(random.range(1, type_max - 1));
        }
        if random.chance(3) {
            sim.hide_preview();
        }
    });
    println!("{previews} previews");
    assert_eq!(alone, watched);
}

#[test]
fn a_preview_leaves_no_trace() {
    let mut engine = engine();
    let sim = &mut engine.0;
    let ids = Symbols::default();
    run_script(sim, RICH, 4 * MONTH, |_| {});
    let hash = sim.hash();
    let before = city_on_the_map(sim);
    let mut visible = 0;
    for kind in 1..ids.id("BUILDING_TYPE_MAX") {
        for (from, to) in [((60, 72), (62, 76)), ((36, 42), (52, 58)), ((44, 54), (44, 50)), ((0, 0), (79, 79))] {
            for rotation in 0..4 {
                sim.show_preview(kind, from, to, rotation);
                visible += i32::from(city_on_the_map(sim).0 != before.0);
                assert_eq!(sim.hash(), hash, "type {kind} while it is shown");
                sim.refresh_preview();
                sim.hide_preview();
                assert_eq!(sim.hash(), hash, "type {kind} after hiding it");
            }
        }
    }
    println!("{visible} previews changed the map that is drawn");
    assert!(visible > 0, "the previews did not show anything");
    assert_eq!(city_on_the_map(sim), before);
}

#[test]
fn the_camera_does_not_change_what_is_built() {
    let mut engine = engine();
    let sim = &mut engine.0;
    let ids = Symbols::default();
    // name, size, first tile, last tile of a drag
    let constructions = [
        ("ROAD", 1, (59, 70), (61, 73)),
        ("HOUSE_VACANT_LOT", 1, (56, 73), (54, 70)),
        ("CLEAR_LAND", 1, (45, 47), (49, 40)),
        ("AQUEDUCT", 1, (52, 74), (57, 70)),
        ("GRANARY", 3, (54, 34), (54, 34)),
        ("WAREHOUSE", 3, (54, 34), (54, 34)),
        ("MARKET", 2, (54, 35), (54, 35)),
        ("PREFECTURE", 1, (59, 70), (59, 70)),
        ("SMALL_STATUE", 1, (60, 71), (60, 71)),
        ("ROADBLOCK", 1, (58, 60), (58, 60)),
        ("GATEHOUSE", 2, (55, 35), (55, 35)),
        ("BARRACKS", 3, (54, 34), (54, 34)),
        ("FORT_LEGIONARIES", 3, (56, 33), (56, 33)),
        ("DRAGGABLE_RESERVOIR", 1, (52, 71), (52, 71)),
    ];
    let mut built = 0;
    for (name, size, from, to) in constructions {
        for rotation in 0..4 {
            let mut results = Vec::new();
            for turns in 0..4 {
                new_city(sim, "Tripontium.map", RICH);
                sim.rotate_camera(turns);
                let (mouse_from, mouse_to) = if size == 1 {
                    (from, to)
                } else {
                    (sim.tile_under_mouse(size, from), sim.tile_under_mouse(size, to))
                };
                sim.show_preview(ids.id(name), mouse_from, mouse_to, rotation);
                let sent = sim.release_mouse().unwrap_or_else(|| panic!("{name}: nothing sent"));
                assert_eq!(sent.kind, commands::CONSTRUCT);
                assert_eq!(sent.args[..5], [ids.id(name), from.0, from.1, to.0, to.1], "{name}, {turns} turns");
                results.push((sim.apply(&sent), city_on_the_map(sim)));
            }
            built += i32::from(results[0].0.is_ok());
            for (turns, result) in results.iter().enumerate() {
                assert!(
                    *result == results[0],
                    "{name} with rotation {rotation} depends on {turns} turns of the camera"
                );
            }
        }
    }
    println!("{built} of {} constructions were possible", constructions.len() * 4);
    assert!(built as usize >= constructions.len() * 2);
}

/// What a well behaved client would send as an argument.
#[derive(Clone, Copy)]
enum Arg {
    BuildingType,
    /// x1, y1, x2, y2
    Tiles,
    /// building_id, grid_offset
    Building,
    /// The same, of one of these types
    BuildingOf(&'static [&'static str]),
    Storage,
    Rubble,
    Resource,
    Legion,
    Range(i32, i32),
}

const ON: Arg = Arg::Range(0, 1);
const SHOPS: &[&str] = &["MARKET", "TAVERN", "MESS_HALL", "CARAVANSERAI"];
const BARRIERS: &[&str] = &["ROADBLOCK", "GATEHOUSE", "GRANARY", "WAREHOUSE"];
const STORAGES: &[&str] = &["GRANARY", "WAREHOUSE"];
const TEMPLES: &[&str] = &[
    "GRAND_TEMPLE_CERES",
    "GRAND_TEMPLE_NEPTUNE",
    "GRAND_TEMPLE_MERCURY",
    "GRAND_TEMPLE_MARS",
    "GRAND_TEMPLE_VENUS",
    "PANTHEON",
];

fn arguments_of(kind: u16) -> &'static [Arg] {
    use commands::*;
    use Arg::*;
    match kind {
        CONSTRUCT => &[BuildingType, Tiles, Range(0, 3), Range(0, 63), Range(1, 2), Range(0, 15)],
        REPAIR => &[Rubble],
        BUILDING_MOTHBALL | MONUMENT_HALT => &[Building, ON],
        INDUSTRY_STOCKPILE => &[BuildingOf(&["OIL_WORKSHOP", "WINE_WORKSHOP", "WHEAT_FARM"]), ON],
        DISTRIBUTION_ALL => &[BuildingOf(SHOPS), ON],
        DISTRIBUTION_GOOD => &[BuildingOf(SHOPS), Resource, ON],
        DOCK_ROUTE => &[BuildingOf(&["DOCK"]), Range(0, 9), ON],
        BARRACKS_PRIORITY => &[BuildingOf(&["BARRACKS", "GRAND_TEMPLE_MARS"]), Range(0, 6)],
        BARRACKS_DELIVERY => &[BuildingOf(&["BARRACKS", "GRAND_TEMPLE_MARS"]), ON],
        ROADBLOCK_PERMISSION => &[BuildingOf(BARRIERS), Range(0, 11), ON],
        ROADBLOCK_ALL => &[BuildingOf(BARRIERS), ON],
        STORAGE_RESOURCE => &[BuildingOf(STORAGES), Resource, Range(-3, 3), Range(-3, 0)],
        STORAGE_ALL | STORAGE_EMPTY => &[BuildingOf(STORAGES), ON],
        STORAGE_PERMISSION => &[BuildingOf(STORAGES), Range(0, 11), ON],
        DEPOT_ORDER => &[BuildingOf(&["DEPOT"]), Resource, Storage, Storage, Range(-2, 3), Range(-3, 40)],
        DEPOT_RECALL => &[BuildingOf(&["DEPOT"]), Range(0, 0)],
        TEMPLE_MODULE => &[BuildingOf(TEMPLES), Range(1, 2)],
        MINT_OUTPUT => &[BuildingOf(&["CITY_MINT"]), Range(1, 25)],
        // the values only make sense together, see `random_paste`
        BUILDING_PASTE => &[Building, Range(0, 12), ON, Range(0, 40)],
        TAX_RATE => &[Range(-25, 25), ON],
        WAGES => &[Range(-20, 100), ON],
        LABOR_PRIORITY => &[Range(0, 8), Range(0, 9)],
        SALARY => &[Range(0, 10)],
        DONATE => &[Range(0, 500)],
        GIFT => &[Range(0, 2)],
        FESTIVAL => &[Range(0, 4), Range(1, 3)],
        GAMES => &[Range(1, 3)],
        RACE_BET => &[Range(1, 4), Range(0, 300)],
        REQUEST_DISPATCH => &[Range(0, 8), ON],
        DISTANT_BATTLE | DEBT_AGREEMENT => &[],
        EMPIRE_SERVICE => &[Legion, ON],
        RESOURCE_STOCKPILE | RESOURCE_MOTHBALL => &[Resource, ON],
        RESOURCE_TRADE => &[Resource, Range(1, 2), ON],
        RESOURCE_LIMIT => &[Resource, Range(1, 2), Range(-10, 100), ON],
        TRADE_ROUTE_OPEN => &[Range(0, 60)],
        TRADE_POLICY => &[Range(0, 1), Range(1, 3)],
        MESSAGE_READ | MESSAGE_DELETE => &[Range(0, 60)],
        MESSAGE_DELETE_ALL => &[ON],
        LEGION_MOVE => &[Legion, Range(0, 79), Range(0, 79)],
        LEGION_LAYOUT => &[Legion, Range(0, 9)],
        LEGION_RETURN => &[Legion],
        _ => panic!("command {kind:#x} without arguments in this test"),
    }
}

const HOSTILE: [i32; 16] =
    [i32::MIN, i32::MIN + 1, -65536, -163, -4, -1, 0, 127, 255, 256, 4095, 26243, 26244, 65536, 1 << 30, i32::MAX];

/// What a client knows of the city when it chooses a command.
struct Knowledge<'a> {
    ids: &'a Symbols,
    map: Map,
    /// By type, without the houses
    buildings: BTreeMap<i32, Vec<Building>>,
    storages: Vec<i32>,
    legions: Vec<i32>,
    rubble: Vec<i32>,
}

impl<'a> Knowledge<'a> {
    fn new(sim: &mut Sim, ids: &'a Symbols) -> Knowledge<'a> {
        let map = sim.map();
        let mut knowledge = Knowledge {
            ids,
            map,
            buildings: BTreeMap::new(),
            storages: vec![0, 1],
            legions: sim.legions().iter().map(|legion| legion.formation_id).chain([1]).collect(),
            rubble: vec![0],
        };
        for building in sim.buildings().into_iter().filter(|b| b.house_population == 0) {
            if [ids.id("GRANARY"), ids.id("WAREHOUSE")].contains(&building.kind) {
                knowledge.storages.push(building.id);
            }
            knowledge.buildings.entry(building.kind).or_default().push(building);
        }
        for y in 0..map.height {
            for x in 0..map.width {
                if sim.terrain(x, y) & terrain::RUBBLE != 0 {
                    knowledge.rubble.push(map.grid_offset(x, y));
                }
            }
        }
        knowledge
    }

    fn random_building(&self, random: &mut Random) -> Building {
        let kinds: Vec<_> = self.buildings.values().collect();
        match kinds.len() {
            0 => Building { id: 1, grid_offset: 9000, ..Building::default() },
            _ => {
                let kind = random.pick(&kinds);
                random.pick(kind)
            }
        }
    }

    fn building_of(&self, random: &mut Random, names: &[&str]) -> Building {
        let kinds: Vec<_> = names.iter().filter_map(|name| self.buildings.get(&self.ids.id(name))).collect();
        if kinds.is_empty() || random.chance(10) {
            return self.random_building(random);
        }
        let kind = random.pick(&kinds);
        random.pick(kind)
    }
}

fn random_arguments(random: &mut Random, city: &Knowledge, kind: u16) -> Vec<i32> {
    let mut args = Vec::new();
    for arg in arguments_of(kind) {
        match *arg {
            Arg::BuildingType => args.push(random.range(1, 230)),
            Arg::Tiles => {
                let from = (random.range(0, city.map.width - 1), random.range(0, city.map.height - 1));
                let reach = random.pick(&[0, 3, 12]);
                let to = (from.0 + random.range(-reach, reach), from.1 + random.range(-reach, reach));
                args.extend([from.0, from.1, to.0, to.1]);
            }
            Arg::Building | Arg::BuildingOf(_) => {
                let building = match *arg {
                    Arg::BuildingOf(names) => city.building_of(random, names),
                    _ => city.random_building(random),
                };
                let id = if random.chance(20) { 0 } else { building.id };
                args.extend([id, building.grid_offset]);
            }
            Arg::Storage => args.push(random.pick(&city.storages)),
            Arg::Legion => args.push(random.pick(&city.legions)),
            Arg::Rubble => args.push(random.pick(&city.rubble)),
            Arg::Resource => args.push(random.range(1, 21)),
            Arg::Range(min, max) => args.push(random.range(min, max)),
        }
    }
    args
}

/// Copies the settings of a building to another one of the same type, as the client does.
fn random_paste(sim: &mut Sim, random: &mut Random, city: &Knowledge) -> Option<RawInput> {
    let from = city.random_building(random);
    let to = random.pick(city.buildings.get(&from.kind)?);
    // they may be gone since
    let (from, to) = (sim.building(from.id)?, sim.building(to.id)?);
    sim.copy_settings(&from, &to)
}

fn random_command(sim: &mut Sim, random: &mut Random, city: &Knowledge) -> RawInput {
    let kind = if random.chance(30) { commands::CONSTRUCT } else { random.pick(commands::ALL).1 };
    let paste = if kind == commands::BUILDING_PASTE { random_paste(sim, random, city) } else { None };
    let mut input = paste.unwrap_or_else(|| command(kind, &random_arguments(random, city, kind)));
    if random.chance(12) && input.argc > 0 {
        let position = random.next() as usize % usize::from(input.argc);
        input.args[position] = if random.chance(80) { random.pick(&HOSTILE) } else { random.next() as i32 };
    }
    if random.chance(4) {
        input.argc = random.next() as u8;
    }
    if random.chance(1) {
        input.kind = random.next() as u16 & 0x7fff;
    }
    input
}

/// One building of every type that the map allows and the city has not, if possible next to a road. Returns what is missing.
fn build_missing(sim: &mut Sim, ids: &Symbols) -> Vec<String> {
    let map = sim.map();
    let mut missing = Vec::new();
    for (name, kind) in ids.buildings() {
        if !sim.buildings_of(kind).is_empty() {
            continue;
        }
        let place = |sim: &mut Sim, next_to_a_road: bool| {
            for (x, y) in (1..map.height - 1).flat_map(|y| (1..map.width - 1).map(move |x| (x, y))) {
                let here = sim.terrain(x, y);
                let is_possible = here & terrain::NOT_CLEAR == 0 || here & terrain::WATER != 0;
                let has_road = (sim.terrain(x - 1, y) | sim.terrain(x, y - 1)) & terrain::ROAD != 0;
                if is_possible && (has_road || !next_to_a_road) {
                    match sim.apply(&construct(kind, (x, y), (x, y), 0, 0)) {
                        Err(SimError::Rejected) => {}
                        _ => return true,
                    }
                }
            }
            false
        };
        if !place(sim, true) && !place(sim, false) {
            missing.push(name);
        }
    }
    missing
}

/// A city with everything, that has been there for some months and lost some buildings.
fn build_everything(sim: &mut Sim, ids: &Symbols) {
    build_missing(sim, ids);
    for month in 0..3 {
        sim.make_prosperous();
        let buildings = sim.buildings();
        for building in buildings.iter().skip(month).step_by(29).filter(|b| b.house_population == 0) {
            sim.collapse(building);
        }
        for _ in 0..MONTH {
            step(sim);
        }
    }
    println!("no place for {:?}", build_missing(sim, ids));
}

/// Orders to carry something from one storage to another, and waits until the carts leave, so there is one to call back.
fn keep_depots_busy(sim: &mut Sim, ids: &Symbols) {
    const ALWAYS: i32 = 1;
    let storages: Vec<_> = STORAGES.iter().flat_map(|name| sim.buildings_of(ids.id(name))).collect();
    let stored = sim.goods();
    let goods = (1..=21).filter(|resource| stored[*resource as usize] > 0).collect::<Vec<i32>>();
    for depot in sim.buildings_of(ids.id("DEPOT")) {
        let ways = storages.iter().flat_map(|from| storages.iter().map(move |to| (from.id, to.id)));
        let orders =
            ways.filter(|(from, to)| from != to).flat_map(|(from, to)| goods.iter().map(move |r| (*r, from, to)));
        for (resource, from, to) in orders {
            let args = [depot.id, depot.grid_offset, resource, from, to, ALWAYS, 0];
            if sim.apply(&command(commands::DEPOT_ORDER, &args)).is_ok() {
                break;
            }
        }
    }
    for _ in 0..MONTH / 2 {
        sim.employ();
        step(sim);
    }
    sim.make_prosperous();
}

struct Outcome {
    hash: u64,
    /// By type of command
    accepted: BTreeMap<u16, usize>,
    slowest: (Duration, RawInput),
}

/// Sends commands to the city that is loaded, and looks after its treasury and its goods.
/// Every thousand commands it goes back to the city of the beginning, because there is not much left of it by then.
fn send_anything(sim: &mut Sim, ids: &Symbols, city: &[u8], seed: u64, count: usize) -> Outcome {
    let mut random = Random(seed);
    let snapshot = city;
    let mut city = Knowledge::new(sim, ids);
    let mut hash = 0u64;
    let mut slowest = (Duration::ZERO, command(0, &[]));
    let mut accepted = BTreeMap::new();
    for number in 0..count {
        if number.is_multiple_of(1000) {
            hash = hash.rotate_left(1) ^ sim.hash();
            sim.load(snapshot).expect("load");
            keep_depots_busy(sim, ids);
            city = Knowledge::new(sim, ids);
        }
        let input = random_command(sim, &mut random, &city);
        let (denarii, goods) = (sim.denarii(), sim.goods());
        let start = Instant::now();
        let result = sim.apply(&input);
        let time = start.elapsed();
        if time > slowest.0 {
            slowest = (time, input);
        }
        let about = || format!("command {number}: {:#06x} {:?}: {result:?}", input.kind, &input.args);
        match result {
            Ok(()) => *accepted.entry(input.kind).or_default() += 1,
            Err(
                SimError::UnknownInput
                | SimError::BadArgs
                | SimError::NotAllowed
                | SimError::Rejected
                | SimError::DuplicateRef,
            ) => {}
            Err(_) => panic!("{}", about()),
        }
        assert!(sim.denarii() <= denarii, "{} made {} denarii", about(), sim.denarii() - denarii);
        for (resource, (after, before)) in sim.goods().iter().zip(goods).enumerate() {
            assert!(*after <= before, "{} made {} of resource {resource}", about(), after - before);
        }
        if number.is_multiple_of(4) {
            step(sim);
        }
        if number.is_multiple_of(64) {
            city = Knowledge::new(sim, ids);
        }
    }
    Outcome { hash: hash.rotate_left(1) ^ sim.hash(), accepted, slowest }
}

#[test]
fn hostile_commands_do_no_harm() {
    let mut engine = engine();
    let sim = &mut engine.0;
    let ids = Symbols::default();
    // fewer for the sanitizers, that are slow
    let count = std::env::var("HOSTILE_COMMANDS").map_or(20_000, |count| count.parse().expect("a number"));
    let mut accepted: BTreeMap<u16, usize> = BTreeMap::new();
    let mut try_city = |sim: &mut Sim, name: &str, seed: u64| {
        let snapshot = sim.save().expect("save");
        let outcomes: Vec<Outcome> = (0..2)
            .map(|_| {
                sim.load(&snapshot).expect("load");
                send_anything(sim, &ids, &snapshot, seed, count)
            })
            .collect();
        let [first, second] = &outcomes[..] else { unreachable!() };
        let total: usize = first.accepted.values().sum();
        println!(
            "{name}: {total} of {count} accepted, the slowest took {:?}: {:#x} {:?}",
            first.slowest.0, first.slowest.1.kind, first.slowest.1.args
        );
        assert_eq!(first.hash, second.hash, "{name}: the same commands gave another city");
        first.accepted.iter().for_each(|(kind, times)| *accepted.entry(*kind).or_default() += times);
    };
    run_script(sim, RICH, 5 * MONTH, |_| {});
    sim.apply(&construct(ids.id("CLEAR_LAND"), (0, 0), (79, 38), 0, 0)).expect("clear the woods of the north");
    build_everything(sim, &ids);
    try_city(sim, "rich city", 1);
    new_city(sim, "Godlike OasisV2.svx", RICH_WITH_TRADE);
    build_everything(sim, &ids);
    try_city(sim, "city with a dock", 2);
    new_city(sim, "Arabia_Petrea_Canyon_of_the_Gods.svx", RICH_WITH_TRADE);
    build_everything(sim, &ids);
    try_city(sim, "city with neighbors", 3);

    // what a governor did with a salary, that no city has online, and what is only for a city in debt, see debt.rs
    let refused = [commands::SALARY, commands::DONATE, commands::GIFT, commands::RACE_BET, commands::DEBT_AGREEMENT];
    let is_wrong = |kind| accepted.contains_key(kind) == refused.contains(kind);
    let wrong: Vec<_> = commands::ALL.iter().filter(|(_, kind)| is_wrong(kind)).map(|c| c.0).collect();
    let times: Vec<_> = commands::ALL.iter().map(|(name, kind)| (name, accepted.get(kind).unwrap_or(&0))).collect();
    println!("accepted: {times:?}");
    assert!(wrong.is_empty(), "accepted, or never accepted: {wrong:?}");
}

#[test]
fn wrong_number_of_arguments() {
    let mut engine = engine();
    let sim = &mut engine.0;
    run_script(sim, RICH, 4 * MONTH, |_| {});
    let hash = sim.hash();
    for (name, kind) in commands::ALL.iter().filter(|(_, kind)| *kind < 0x4000) {
        let expected = match *kind {
            commands::CONSTRUCT => 9,
            commands::DISTANT_BATTLE => 0,
            commands::BUILDING_PASTE => continue,
            kind => arguments_of(kind).iter().map(|arg| 1 + usize::from(matches!(arg, Arg::Building))).sum(),
        };
        for argc in (0..=MAX_ARGS).filter(|argc| *argc != expected) {
            let input = command(*kind, &[1; MAX_ARGS][..argc]);
            assert_eq!(sim.apply(&input), Err(SimError::BadArgs), "{name} with {argc} arguments");
        }
        let mut too_many = command(*kind, &[1; MAX_ARGS]);
        too_many.argc = 255;
        assert_eq!(sim.apply(&too_many), Err(SimError::BadArgs), "{name} with 255 arguments");
    }
    assert_eq!(sim.hash(), hash);
}

#[test]
fn rules_that_the_windows_used_to_enforce() {
    let mut engine = engine();
    let sim = &mut engine.0;
    let ids = Symbols::default();
    run_script(sim, RICH, 4 * MONTH, |_| {});
    let map = sim.map();
    let at = |x, y| map.grid_offset(x, y);

    // values out of range are never valid, and changes stay inside the range
    let bad = |sim: &mut Sim, kind, args: &[i32]| assert_eq!(sim.apply(&command(kind, args)), Err(SimError::BadArgs));
    bad(sim, commands::FESTIVAL, &[5, 1]);
    bad(sim, commands::FESTIVAL, &[0, 4]);
    bad(sim, commands::LABOR_PRIORITY, &[9, 1]);
    bad(sim, commands::STORAGE_RESOURCE, &[0, at(51, 54), ids.id("OIL"), 1, 32]);
    bad(sim, commands::STORAGE_RESOURCE, &[0, at(51, 54), ids.id("MEAT"), 1, 5]);
    bad(sim, commands::MINT_OUTPUT, &[0, at(51, 54), ids.id("GOLD")]);
    sim.apply(&command(commands::TAX_RATE, &[1000, 1])).expect("tax");
    assert_eq!(sim.value("tax"), 25);
    sim.apply(&command(commands::WAGES, &[-1000, 1])).expect("wages");
    assert_eq!(sim.value("wages"), 0);

    // a building is only reached by who knows which one it is
    let granary = sim.building_at(51, 54).expect("granary");
    bad(sim, commands::STORAGE_EMPTY, &[granary.id, granary.grid_offset + 1, 1]);
    bad(sim, commands::STORAGE_EMPTY, &[granary.id + 1, granary.grid_offset, 1]);
    sim.apply(&command(commands::STORAGE_EMPTY, &[granary.id, granary.grid_offset, 1])).expect("empty the granary");

    // one festival at a time, and it is paid
    let denarii = sim.denarii();
    sim.apply(&command(commands::FESTIVAL, &[0, 1])).expect("festival");
    assert!(sim.denarii() < denarii);
    assert!(sim.value("festival_months") > 0);
    assert_eq!(sim.apply(&command(commands::FESTIVAL, &[1, 1])), Err(SimError::Rejected));

    // nothing on top of anything else, and only where the terrain is right
    let place = |sim: &mut Sim, name: &str, tile| sim.apply(&construct(ids.id(name), tile, tile, 0, 0));
    assert_eq!(place(sim, "MARKET", (50, 53)), Err(SimError::Rejected));
    assert_eq!(place(sim, "WHEAT_FARM", (60, 74)), Err(SimError::NotAllowed));
    assert_eq!(place(sim, "FRUIT_FARM", (60, 74)), Err(SimError::Rejected));
    assert_eq!(place(sim, "PREFECTURE", (80, 10)), Err(SimError::BadArgs));
    assert_eq!(place(sim, "HOUSE_LARGE_CASA", (60, 74)), Err(SimError::NotAllowed));

    // rubble needs the consent of the player to be repaired
    let denarii = sim.denarii();
    let clear = construct(ids.id("CLEAR_LAND"), (51, 57), (51, 57), 0, 0);
    sim.apply(&clear).expect("clear the market");
    assert!(sim.denarii() < denarii);
    assert_eq!(sim.building_at(51, 57), None);
    assert_eq!(sim.terrain(51, 57) & terrain::BUILDING, 0);
}

#[test]
fn no_construction_without_money() {
    let mut engine = engine();
    let sim = &mut engine.0;
    let ids = Symbols::default();
    new_city(sim, "Tripontium.map", "starting_treasury=0\n");
    let place = |sim: &mut Sim, name: &str, x, y| sim.apply(&construct(ids.id(name), (x, y), (x, y), 0, 0));

    // spends the credit of the city, first quickly and then exactly
    while place(sim, "GRANARY", 54, 34).is_ok() {
        place(sim, "CLEAR_LAND", 54, 34).expect("clear the granary");
    }
    assert!((-5000..-4000).contains(&sim.value("treasury")), "treasury {}", sim.value("treasury"));
    while place(sim, "ROAD", 60, 71).is_ok() {
        if place(sim, "CLEAR_LAND", 60, 71).is_err() {
            break;
        }
    }
    let treasury = sim.value("treasury");
    assert!((-5000..=-4990).contains(&treasury), "treasury {treasury}");
    assert_eq!(place(sim, "GRANARY", 54, 34), Err(SimError::Rejected));
    assert_eq!(sim.apply(&command(commands::FESTIVAL, &[0, 3])), Err(SimError::Rejected));
    assert_eq!(sim.value("treasury"), treasury);

    // without collectors it would never get out of debt, so there is always a first forum
    assert_eq!(place(sim, "SENATE", 54, 34), Err(SimError::Rejected));
    place(sim, "FORUM", 54, 34).expect("the first forum");
    assert!(sim.value("treasury") < treasury);
    assert_eq!(place(sim, "FORUM", 54, 37), Err(SimError::Rejected));

    // the original game always lets a thirsty city have some wells
    let wells = (0..8).filter(|x| place(sim, "WELL", 53 + x, 35).is_ok()).count();
    assert_eq!(wells, 5);
}
