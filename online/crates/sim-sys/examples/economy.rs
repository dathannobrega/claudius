//! What cities earn, pay, make and need, with the real engine. The tables of `docs/online/ECONOMY.md` come from here.
//!
//! economy houses|goods|stages|taxes|real [SNAPSHOT]|real-taxes SNAPSHOT|old SNAPSHOT...|savings DIRECTORY
//!
//! All but `real`, `real-taxes` and `old` are towns on paper, see `testkit/economy.c`: perfect streets, and nobody carries anything.

#[path = "../tests/common/mod.rs"]
mod common;

use claudius_sim_sys::economy::EconomyLook;
use claudius_sim_sys::script::Symbols;
use claudius_sim_sys::testkit::TICKS_PER_MONTH;
use claudius_sim_sys::Sim;
use common::*;
use std::path::{Path, PathBuf};

const YEAR: u32 = 12 * TICKS_PER_MONTH;
/// A year lasts 8 minutes.
const YEARS_PER_HOUR: f64 = 7.5;
const HOUSES: [&str; 20] = [
    "small tent",
    "large tent",
    "small shack",
    "large shack",
    "small hovel",
    "large hovel",
    "small casa",
    "large casa",
    "small insula",
    "medium insula",
    "large insula",
    "grand insula",
    "small villa",
    "medium villa",
    "large villa",
    "grand villa",
    "small palace",
    "medium palace",
    "large palace",
    "luxury palace",
];

/// Name, who makes it, price of the original game, and the loads and names of the raw materials of one load.
struct Good {
    id: usize,
    name: &'static str,
    maker: &'static str,
    price: i32,
    raw: &'static [(usize, f64)],
}

const fn good(id: usize, name: &'static str, maker: &'static str, price: i32, raw: &'static [(usize, f64)]) -> Good {
    Good { id, name, maker, price, raw }
}

const GOODS: [Good; 20] = [
    good(1, "wheat", "WHEAT_FARM", 28, &[]),
    good(2, "vegetables", "VEGETABLE_FARM", 38, &[]),
    good(3, "fruit", "FRUIT_FARM", 38, &[]),
    good(4, "meat", "PIG_FARM", 44, &[]),
    good(5, "fish", "WHARF", 44, &[]),
    good(6, "clay", "CLAY_PIT", 40, &[]),
    good(7, "timber", "TIMBER_YARD", 50, &[]),
    good(8, "olives", "OLIVE_FARM", 42, &[]),
    good(9, "vines", "VINES_FARM", 44, &[]),
    good(10, "iron", "IRON_MINE", 60, &[]),
    good(11, "marble", "MARBLE_QUARRY", 200, &[]),
    good(12, "gold", "GOLD_MINE", 350, &[]),
    good(13, "sand", "SAND_PIT", 30, &[]),
    good(14, "stone", "STONE_QUARRY", 40, &[]),
    good(15, "pottery", "POTTERY_WORKSHOP", 180, &[(6, 1.0)]),
    good(16, "furniture", "FURNITURE_WORKSHOP", 200, &[(7, 1.0)]),
    good(17, "oil", "OIL_WORKSHOP", 180, &[(8, 1.0)]),
    good(18, "wine", "WINE_WORKSHOP", 215, &[(9, 1.0)]),
    good(19, "weapons", "WEAPONS_WORKSHOP", 250, &[(10, 1.0)]),
    good(21, "bricks", "BRICKWORKS", 200, &[(6, 0.5), (13, 0.5)]),
];

fn id(name: &str) -> i32 {
    Symbols::default().id(name)
}

fn new_town(sim: &mut Sim) {
    sim.reset_model(true);
    sim.new_city(Path::new("land:plain"), "starting_treasury=1000000\nupkeep_grace_years=1000", 1).expect("city");
}

fn pass(sim: &mut Sim, ticks: u32) {
    for _ in 0..ticks {
        sim.before_model_tick();
        sim.step();
        poll(sim);
    }
}

/// Houses of this level until so many people live there. Fewer when the land is full.
fn settle(sim: &mut Sim, level: i32, people: i32) {
    let end = sim.stats().population + people;
    while sim.stats().population < end && sim.model_house(level) {}
}

fn open(sim: &mut Sim, kind: &str, count: i32) {
    for _ in 0..count {
        assert!(sim.model_workplace(id(kind)), "no room for {kind}");
    }
}

fn per_hour(units: i32, years: u32) -> f64 {
    f64::from(units) / 100.0 / f64::from(years) * YEARS_PER_HOUR
}

/// What 1000 people pay and use, by the house they live in.
fn houses() {
    println!(
        "per 1000 people and hour of the game at normal speed, with taxes of 8 %, wages of 30 and work for everybody"
    );
    println!("house          people tiles  taxes workers  wages   mood | loads: food pottery furniture    oil   wine");
    for level in 0..20 {
        with_city(move |sim| {
            new_town(sim);
            settle(sim, level, 1000);
            let houses = sim.stats().houses;
            let tiles: i32 = sim.buildings().iter().filter(|b| b.house_population > 0).map(|b| b.size * b.size).sum();
            // without temples the gods would spoil the mood
            ["CERES", "NEPTUNE", "MERCURY", "MARS", "VENUS"]
                .iter()
                .for_each(|god| open(sim, &format!("SMALL_TEMPLE_{god}"), 2));
            open(sim, "CLAY_PIT", 50);
            pass(sim, 2 * YEAR);
            sim.reset_model(false);
            pass(sim, 2 * YEAR);
            let look = sim.economy();
            let part = 1000.0 / f64::from(look.population);
            let food: i32 = look.used[1..=5].iter().sum();
            let loads = |units| per_hour(units, 2) * part;
            println!(
                "{:14} {:6} {:5.0} {:6.0} {:7.0} {:6.0} {:6} | {:11.0} {:7.0} {:9.0} {:6.0} {:6.0}",
                HOUSES[level as usize],
                look.population / houses,
                f64::from(tiles) * part,
                f64::from(look.taxes) * YEARS_PER_HOUR * part,
                f64::from(look.workforce) * part,
                f64::from(look.wages) * YEARS_PER_HOUR * part,
                look.happiness,
                loads(food),
                loads(look.used[15]),
                loads(look.used[16]),
                loads(look.used[17]),
                loads(look.used[18]),
            );
        });
    }
}

/// Loads per hour of one workplace of each good, with all its workers.
fn measure_yields() -> [f64; 32] {
    with_city(|sim| {
        new_town(sim);
        settle(sim, 11, 2500);
        for good in &GOODS {
            open(sim, good.maker, 2);
        }
        pass(sim, YEAR);
        sim.reset_model(false);
        pass(sim, 4 * YEAR);
        let look = sim.economy();
        assert_eq!(look.needed, 0, "not enough workers");
        look.made.map(|units| per_hour(units, 4) / 2.0)
    })
}

fn goods() {
    let yields = measure_yields();
    println!(
        "one workplace and one hour. Value: what it makes, less its raw materials, at the price of the original game"
    );
    println!("good        workers tiles  cost loads/h price  value/h | per worker  less wages | with its raw material: workers  value per worker  per tile");
    let mut table: Vec<(f64, String)> = Vec::new();
    for good in &GOODS {
        let facts = with_city(|sim| sim.building_facts(id(good.maker)));
        let loads = yields[good.id];
        let raw_cost: f64 = good
            .raw
            .iter()
            .map(|&(raw, part)| part * f64::from(GOODS.iter().find(|g| g.id == raw).unwrap().price))
            .sum();
        let value = loads * (f64::from(good.price) - raw_cost);
        // 30 denarii are the wages of ten workers in a year
        let wage = 3.0 * YEARS_PER_HOUR;
        let (mut workers, mut tiles) = (f64::from(facts.workers), f64::from(facts.tiles));
        for &(raw, part) in good.raw {
            let maker = GOODS.iter().find(|g| g.id == raw).unwrap().maker;
            let facts = with_city(move |sim| sim.building_facts(id(maker)));
            let share = loads * part / yields[raw];
            workers += share * f64::from(facts.workers);
            tiles += share * f64::from(facts.tiles);
        }
        let whole = loads * f64::from(good.price);
        let row = format!(
            "{:11} {:7} {:5} {:5} {loads:7.0} {:5} {value:8.0} | {:10.0} {:11.0} | {workers:30.0} {:17.0} {:9.0}",
            good.name,
            facts.workers,
            facts.tiles,
            facts.cost,
            good.price,
            value / f64::from(facts.workers),
            value / f64::from(facts.workers) - wage,
            whole / workers,
            whole / tiles
        );
        table.push((whole / workers, row));
    }
    table.sort_by(|a, b| b.0.total_cmp(&a.0));
    table.iter().for_each(|(_, row)| println!("{row}"));
}

struct Stage {
    name: &'static str,
    /// Level of the houses and how many people live in them.
    people: &'static [(i32, i32)],
    services: &'static [(&'static str, i32)],
}

/// Services as a careful governor has them: what `src/city/culture.c` covers with one, and one patrol for some 400 people.
const STAGES: [Stage; 3] = [
    Stage {
        name: "young",
        people: &[(1, 250), (3, 350)],
        services: &[
            ("PREFECTURE", 2),
            ("ENGINEERS_POST", 1),
            ("MARKET", 1),
            ("GRANARY", 1),
            ("WAREHOUSE", 1),
            ("FORUM", 1),
            ("SMALL_TEMPLE_CERES", 1),
        ],
    },
    Stage {
        name: "growing",
        people: &[(6, 600), (8, 1400)],
        services: &[
            ("PREFECTURE", 5),
            ("ENGINEERS_POST", 4),
            ("MARKET", 3),
            ("GRANARY", 2),
            ("WAREHOUSE", 3),
            ("FORUM", 2),
            ("SENATE", 1),
            ("SMALL_TEMPLE_CERES", 2),
            ("SMALL_TEMPLE_MARS", 2),
            ("SMALL_TEMPLE_VENUS", 2),
            ("THEATER", 3),
            ("ACTOR_COLONY", 1),
            ("BATHHOUSE", 3),
            ("DOCTOR", 2),
            ("BARBER", 2),
            ("SCHOOL", 3),
            ("FOUNTAIN", 6),
            ("BARRACKS", 1),
            ("FORT_JAVELIN", 1),
        ],
    },
    Stage {
        name: "grown",
        people: &[(8, 2400), (11, 3200), (13, 400)],
        services: &[
            ("PREFECTURE", 14),
            ("ENGINEERS_POST", 12),
            ("MARKET", 8),
            ("GRANARY", 4),
            ("WAREHOUSE", 7),
            ("FORUM", 4),
            ("SENATE", 1),
            ("SMALL_TEMPLE_CERES", 5),
            ("SMALL_TEMPLE_MARS", 5),
            ("SMALL_TEMPLE_VENUS", 5),
            ("SMALL_TEMPLE_MERCURY", 5),
            ("GRAND_TEMPLE_CERES", 1),
            ("THEATER", 10),
            ("AMPHITHEATER", 4),
            ("COLOSSEUM", 1),
            ("ACTOR_COLONY", 3),
            ("GLADIATOR_SCHOOL", 2),
            ("LION_HOUSE", 1),
            ("BATHHOUSE", 8),
            ("DOCTOR", 6),
            ("HOSPITAL", 4),
            ("BARBER", 6),
            ("SCHOOL", 8),
            ("LIBRARY", 6),
            ("ACADEMY", 4),
            ("FOUNTAIN", 16),
            ("BARRACKS", 1),
            ("MILITARY_ACADEMY", 1),
            ("FORT_LEGIONARIES", 3),
            ("FORT_JAVELIN", 1),
        ],
    },
];

fn found_stage(sim: &mut Sim, stage: &Stage) -> (i32, i32) {
    new_town(sim);
    for &(level, people) in stage.people {
        settle(sim, level, people);
    }
    let (mut cost, mut workers) = (0, 0);
    for &(kind, count) in stage.services {
        open(sim, kind, count);
        let facts = sim.building_facts(id(kind));
        cost += count * facts.cost;
        workers += count * facts.workers;
    }
    (cost, workers)
}

/// Loads per hour that the houses use of a good.
fn needs(look: &EconomyLook, years: u32) -> Vec<(usize, f64)> {
    let mut needs = vec![(1, per_hour(look.used[1..=5].iter().sum(), years))];
    needs.extend((15..=18).map(|good| (good, per_hour(look.used[good], years))));
    needs
}

/// Two years of each stage by lines, when everybody has work. Then what its houses use costs, if it makes it or buys it.
fn stages() {
    let yields = measure_yields();
    println!("denarii per hour, with taxes of 8 % and wages of 30");
    for stage in &STAGES {
        with_city(move |sim| {
            let (cost, service_workers) = found_stage(sim, stage);
            let jobs = (sim.stats().population * 45 / 100 - service_workers) / 10;
            open(sim, "CLAY_PIT", jobs);
            pass(sim, 2 * YEAR);
            sim.reset_model(false);
            pass(sim, 2 * YEAR);
            let look = sim.economy();
            let hour = |denarii: i32| f64::from(denarii) * YEARS_PER_HOUR;
            println!(
                "\n{}: {} people, {} can work, {service_workers} of them in services that cost {cost} to build, mood {}",
                stage.name, look.population, look.workforce, look.happiness
            );
            println!(
                "  in: taxes {:.0}, tourists {:.0} | out: wages {:.0} ({:.0} of the services), levies {:.0}",
                hour(look.taxes),
                hour(look.others),
                hour(look.wages),
                f64::from(service_workers) * 3.0 * YEARS_PER_HOUR,
                hour(look.levies),
            );
            let left = hour(look.taxes + look.others - look.wages - look.levies);
            println!("  left without any trade, before the tribute to Rome: {left:.0}");
            let (mut workers, mut raw_bought, mut all_bought) = (0.0, 0.0, 0.0);
            for (good, loads) in needs(&look, 2) {
                let good = GOODS.iter().find(|g| g.id == good).unwrap();
                let (mut own, mut raw_cost) = (loads / yields[good.id], 0.0);
                for &(raw, part) in good.raw {
                    own += loads * part / yields[raw];
                    raw_cost += loads * part * 1.25 * f64::from(GOODS.iter().find(|g| g.id == raw).unwrap().price);
                }
                let bought = loads * 1.25 * f64::from(good.price);
                println!(
                    "  {:10} {loads:5.0} loads: {own:4.1} workplaces of its own, or raw materials for {raw_cost:6.0}, or bought for {bought:6.0}",
                    if good.id == 1 { "food" } else { good.name }
                );
                workers += own * 10.0;
                raw_bought += raw_cost;
                all_bought += bought;
            }
            println!(
                "  all of it: {workers:.0} workers, or {raw_bought:.0} for raw materials, or {all_bought:.0} for everything. {:.0} workers are left for the market",
                f64::from(look.workforce - service_workers) - workers
            );
        });
    }
}

fn row(rate: i32, look: &EconomyLook, wages: i32) {
    println!(
        "{rate:4} {wages:5} {:7.0} {:6} {:9} {:6} {:6} {:8} {:7.0}",
        f64::from(look.taxes) * YEARS_PER_HOUR,
        look.happiness,
        look.migration,
        look.population,
        look.left,
        look.came,
        f64::from(look.stolen) * YEARS_PER_HOUR,
    );
}

/// The same town with other taxes, for some years.
fn taxes() {
    const YEARS: u32 = 8;
    for stage in &STAGES {
        println!("\n{}, after {YEARS} years. Taxes and thefts per hour", stage.name);
        println!("rate wages   taxes   mood migration people   left     came  stolen");
        for wages in [30, 24, 36] {
            for rate in [0, 4, 6, 8, 9, 10, 11, 12, 14, 16, 20, 25] {
                if wages != 30 && rate % 4 != 0 {
                    continue;
                }
                with_city(move |sim| {
                    let (_, workers) = found_stage(sim, stage);
                    let jobs = (sim.stats().population * 45 / 100 - workers) / 10;
                    open(sim, "CLAY_PIT", jobs.max(0));
                    sim.set_finances(rate, 100_000);
                    city(sim, claudius_sim_sys::commands::WAGES, &[wages, 0]).expect("wages");
                    pass(sim, YEARS * YEAR);
                    row(rate, &sim.economy(), wages);
                });
            }
        }
    }
}

/// The books of a city that exists, with its own streets, and of the towns that the tests raise.
fn real(snapshots: Vec<String>) {
    println!("city                         people houses  level    work  mood treasury |   taxes  exports others |   wages  levies imports  other  salary interest tribute");
    let show = |name: &str, sim: &mut Sim| {
        for year in 0..4 {
            for _ in 0..YEAR {
                sim.step();
                poll(sim);
            }
            let look = sim.economy();
            let hour = |denarii: i32| f64::from(denarii) * YEARS_PER_HOUR;
            let houses: Vec<_> = sim.buildings().into_iter().filter(|b| b.house_population > 0).collect();
            let level = houses.iter().map(|b| f64::from(b.house_level * b.house_population)).sum::<f64>()
                / f64::from(look.population.max(1));
            println!(
                "{name:22} year {year} {:6} {:6} {level:6.1} {:7} {:5} {:8} | {:7.0} {:8.0} {:6.0} | {:7.0} {:7.0} {:7.0} {:6.0} {:7.0} {:8.0} {:7.0}",
                look.population,
                houses.len(),
                look.employed,
                look.happiness,
                look.treasury,
                hour(look.taxes),
                hour(look.exports),
                hour(look.others + look.donated),
                hour(look.wages),
                hour(look.levies),
                hour(look.imports),
                hour(look.sundries + look.construction),
                hour(look.salary),
                hour(look.interest),
                hour(look.tribute),
            );
        }
    };
    for file in snapshots {
        let snapshot = std::fs::read(&file).expect("snapshot");
        with_city(move |sim| {
            sim.load(&snapshot).expect("a snapshot of this version");
            show(Path::new(&file).file_stem().unwrap().to_str().unwrap(), sim);
        });
    }
    for (people, land) in [(500, "land:coast"), (1000, "land:valley"), (2000, "land:plain")] {
        with_city(move |sim| {
            sim.new_city(Path::new(land), "", 15).expect("city");
            system(sim, RAISE_TOWN, &[people, 0, 1, 0, 0]).expect("town");
            show(&format!("raised, {people} people"), sim);
        });
    }
}

/// The same as `taxes`, in a city with its own streets, services and thieves.
fn real_taxes(snapshot: String) {
    const YEARS: u32 = 8;
    let snapshot = std::fs::read(snapshot).expect("snapshot");
    println!("after {YEARS} years. Taxes of the last one and thefts per hour");
    println!("rate wages   taxes   mood migration people   left     came  stolen");
    for rate in [0, 4, 8, 10, 12, 14, 16, 20, 25] {
        let snapshot = snapshot.clone();
        with_city(move |sim| {
            sim.load(&snapshot).expect("a snapshot of this version");
            sim.set_finances(rate, 100_000);
            for _ in 0..YEARS * YEAR {
                sim.step();
                poll(sim);
            }
            let look = sim.economy();
            let wages = sim.value("wages");
            row(rate, &look, wages);
        });
    }
}

/// Whether cities that were saved by the version of before open, and what becomes of the savings of their governors.
fn old(snapshots: Vec<String>) {
    for file in snapshots {
        let snapshot = std::fs::read(&file).expect("snapshot");
        with_city(move |sim| {
            sim.load(&snapshot).expect("a snapshot that this version can read");
            let before = sim.economy();
            let (treasury, savings) = (before.treasury, before.savings);
            let mut given = None;
            for tick in 0..YEAR {
                let last = sim.economy();
                sim.step();
                poll(sim);
                let now = sim.economy();
                if given.is_none() && now.savings != last.savings {
                    given = Some((tick, last.savings, now.treasury - last.treasury));
                }
            }
            let after = sim.economy();
            let saved = sim.save().expect("a snapshot");
            let hash = sim.hash();
            sim.load(&saved).expect("its own snapshot");
            assert_eq!(hash, sim.hash());
            println!(
                "{}: treasury {treasury}, savings {savings}. A year later {} and {}. {}",
                PathBuf::from(&file).file_name().unwrap().to_string_lossy(),
                after.treasury,
                after.savings,
                given.map_or("Nothing to give back".to_owned(), |(tick, savings, change)| format!(
                    "Given back after {tick} ticks: {savings}; the treasury changed by {change} in that tick"
                ))
            );
        });
    }
}

/// Cities whose governor still has a salary, savings and a bet, as they were before: to see what the game makes of them.
fn savings(dir: String) {
    let dir = PathBuf::from(dir);
    for (name, treasury) in [("savings-rich", 40_000), ("savings-poor", 300), ("savings-debt", -12_345)] {
        let file = dir.join(format!("{name}.clsn"));
        with_city(move |sim| {
            sim.new_populated_city(&map(BIG), "", 7, 14).expect("city");
            assert!(sim.model_workplace(id("CITY_MINT")), "no room");
            sim.give_monument(id("CITY_MINT"), 0);
            sim.employ();
            sim.set_finances(8, treasury);
            sim.set_savings(400, 10, 100);
            std::fs::write(&file, sim.save().expect("save")).expect("file");
            for kind in ["COLOSSEUM", "HIPPODROME", "CITY_MINT"] {
                let b = sim.buildings().into_iter().find(|b| b.kind == id(kind)).expect("building");
                println!("{name}: {kind} at {} {}", b.x, b.y);
            }
        });
    }
}

fn main() {
    let what = std::env::args().nth(1).unwrap_or_default();
    match what.as_str() {
        "houses" => houses(),
        "goods" => goods(),
        "stages" => stages(),
        "taxes" => taxes(),
        "real" => real(std::env::args().skip(2).collect()),
        "real-taxes" => real_taxes(std::env::args().nth(2).expect("a snapshot")),
        "old" => old(std::env::args().skip(2).collect()),
        "savings" => savings(std::env::args().nth(2).expect("a directory")),
        _ => panic!("houses, goods, stages, taxes, real, real-taxes, old or savings"),
    }
}
