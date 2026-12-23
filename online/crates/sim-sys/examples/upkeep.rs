//! What legions and monuments use, and what happens to a city that never gives it to them.
//!
//! upkeep costs|balance|battles|neglect|seeds|snapshots DIRECTORY

#[path = "../tests/common/mod.rs"]
mod common;

use claudius_sim_sys::script::Symbols;
use claudius_sim_sys::testkit::TICKS_PER_MONTH;
use claudius_sim_sys::{Sim, FACTION_ATTACKER, FACTION_CITY};
use common::*;
use std::path::Path;

const TICKS_PER_DAY: u32 = 50;
const YEAR: u32 = 12 * TICKS_PER_MONTH;
/// A year lasts 8 minutes.
const YEARS_PER_HOUR: f64 = 7.5;
const FORTS: [&str; 6] = ["LEGIONARIES", "JAVELIN", "MOUNTED", "AUXILIA_INFANTRY", "ARCHERS", "LEGIONARIES"];
const MONUMENTS: [&str; 8] = [
    "GRAND_TEMPLE_CERES",
    "GRAND_TEMPLE_NEPTUNE",
    "GRAND_TEMPLE_MERCURY",
    "GRAND_TEMPLE_MARS",
    "GRAND_TEMPLE_VENUS",
    "PANTHEON",
    "COLOSSEUM",
    "HIPPODROME",
];

fn id(name: &str) -> i32 {
    Symbols::default().id(name)
}

/// Loads per year of `resource` and of marble, in a province where nobody else uses anything.
fn measure_use(legions: usize, monuments: usize, resource: &'static str) -> (f64, f64) {
    const YEARS: u32 = 16;
    with_city(move |sim| {
        sim.new_city(Path::new("land:plain"), "starting_treasury=1000000\nupkeep_grace_years=0", 1).expect("city");
        sim.build_anywhere(id("WAREHOUSE"));
        sim.build_anywhere(id("MESS_HALL"));
        for fort in &FORTS[..legions] {
            sim.build_anywhere(id(&format!("FORT_{fort}")));
        }
        assert_eq!(sim.set_garrison(legions as i32, 16, true, 80), legions as i32);
        let goods = [id(resource), id("RESOURCE_MARBLE")];
        let mut used = [0; 2];
        // a load is due at the end of a month and leaves the day after, so the last one needs a month more
        for _ in 0..=YEARS * 12 {
            goods.iter().for_each(|&r| sim.set_stock(r, 12));
            // whoever works there is counted again every day, and these monuments have no road
            run(sim, TICKS_PER_MONTH - 5);
            MONUMENTS[8 - monuments..].iter().for_each(|name| {
                sim.give_monument(id(name), 1);
            });
            run(sim, 5);
            goods.iter().zip(&mut used).for_each(|(&r, used)| *used += 12 - sim.stock(r));
        }
        (f64::from(used[0]) / f64::from(YEARS), f64::from(used[1]) / f64::from(YEARS))
    })
}

/// People, and what a city with so many houses gets and pays per year.
fn measure_city(land: &'static str, houses: i32) -> (i32, i32, i32, i32) {
    with_city(move |sim| {
        sim.new_populated_city(&map(land), "upkeep_grace_years=1000", 1, 1).expect("city");
        sim.keep_houses(houses);
        for _ in 0..3 * YEAR {
            sim.before_test_tick(false);
            sim.step();
            poll(sim);
        }
        let look = sim.upkeep();
        (look.population, look.taxes, look.wages, look.levies)
    })
}

fn costs() {
    println!("people   taxes/h   wages/h  levies/h, of test cities with small houses");
    let cities = [(SMALL, 90), (SMALL, 245), (BIG, 325)].map(|(land, houses)| measure_city(land, houses));
    let per_hour = |n: i32| f64::from(n) * YEARS_PER_HOUR;
    for &(people, taxes, wages, levies) in &cities {
        println!("{people:6} {:9.0} {:9.0} {:9.0}", per_hour(taxes), per_hour(wages), per_hour(levies));
    }
    println!("\nlegions  weapons/h  denarii/h     iron/h  denarii/h, from Rome at twice the price");
    for legions in [0, 1, 2, 4, 6] {
        let (weapons, _) = measure_use(legions, 0, "RESOURCE_WEAPONS");
        let (iron, _) = measure_use(legions, 0, "RESOURCE_IRON");
        let [weapons, iron] = [weapons, iron].map(|loads| loads * YEARS_PER_HOUR);
        println!("{legions:7} {weapons:10.2} {:10.0} {iron:10.2} {:10.0}", weapons * 500.0, iron * 120.0);
    }
    println!("\nmonuments  marble/h  denarii/h, from Rome at twice the price");
    for monuments in [0, 1, 2, 5] {
        let marble = measure_use(0, monuments, "RESOURCE_IRON").1 * YEARS_PER_HOUR;
        println!("{monuments:9} {marble:9.2} {:10.0}", marble * 400.0);
    }
}

/// What a town with workshops pays in one hour of its governor, by its people and its legions.
fn balance() {
    println!("people legions   wages/h  levies/h  weapons/h  denarii/h, all of it with weapons from Rome");
    let legions = [0, 2, 6].map(|legions| (legions, measure_use(legions as usize, 0, "RESOURCE_WEAPONS").0));
    for people in [800, 1500, 2000] {
        for (legions, weapons) in legions {
            with_city(move |sim| {
                sim.new_city(Path::new("land:coast"), "starting_treasury=1000000\nupkeep_grace_years=0", 15)
                    .expect("city");
                system(sim, RAISE_TOWN, &[people, legions, 16, 0, 0]).expect("town");
                let (mut wages, mut levies) = (0, 0);
                for _ in 0..8 {
                    for _ in 0..YEAR {
                        sim.before_test_tick(false);
                        sim.step();
                        poll(sim);
                    }
                    let look = sim.upkeep();
                    wages += look.wages;
                    levies += look.levies;
                }
                let per_hour = |n: i32| f64::from(n) / 8.0 * YEARS_PER_HOUR;
                let (wages, levies, weapons) = (per_hour(wages), per_hour(levies), weapons * YEARS_PER_HOUR);
                println!(
                    "{:6} {legions:7} {wages:9.0} {levies:9.0} {weapons:10.2} {:10.0}",
                    sim.stats().population,
                    wages + levies + weapons * 500.0
                );
            });
        }
    }
}

/// How many soldiers each side kills, and how often the city wins, over some battles.
fn measure_battles(attackers: usize, defenders: i32, city: (i32, i32), invaders: (i32, i32)) -> (f64, f64, f64) {
    const BATTLES: u32 = 12;
    let mut sum = (0.0, 0.0, 0.0);
    for battle in 0..BATTLES {
        let result = with_city(move |sim| {
            run(sim, 37 * battle);
            assert_eq!(sim.set_garrison(defenders, city.0, true, city.1), defenders);
            let army: Army = army(attackers).iter().map(|&(kind, ..)| (kind, invaders.0, 16, invaders.1, 1)).collect();
            begin(sim, LONG, 30, AI, AI, &army);
            fight(sim)
        });
        let fallen = |faction| f64::from(result.initial(faction) - result.alive(faction));
        sum.0 += fallen(FACTION_ATTACKER);
        sum.1 += fallen(FACTION_CITY);
        sum.2 += if i32::from(FACTION_CITY) == result.winner { 100.0 } else { 0.0 };
    }
    let count = f64::from(BATTLES);
    (sum.0 / count, sum.1 / count, sum.2 / count)
}

/// A legion with bad equipment against others that lack nothing, compared with one that has fewer soldiers instead.
/// Legionaries can have a morale of 90, the auxiliaries one of 70.
fn battles() {
    println!("attackers defenders  who changes  soldiers morale   fallen attackers  fallen defenders  city wins");
    for best in [90, 70] {
        for (attackers, defenders) in [(1, 1), (2, 2), (3, 3), (3, 2), (4, 4)] {
            for is_city in [true, false] {
                for changed in [(16, best), (16, best - 15), (16, best - 20), (14, best), (12, best)] {
                    let (city, invaders) = if is_city { (changed, (16, best)) } else { ((16, best), changed) };
                    let (attack, defence, wins) = measure_battles(attackers, defenders, city, invaders);
                    println!(
                        "{attackers:9} {defenders:9}  {:11} {:9} {:6} {attack:18.1} {defence:17.1} {wins:9.0}%",
                        if is_city { "city" } else { "attacker" },
                        changed.0,
                        changed.1
                    );
                }
            }
        }
    }
}

/// A city that gets everything but iron, weapons and marble, with all its monuments and legions.
fn neglect_city(rules: &'static str, is_helped: bool) {
    println!(
        "\n{rules}, {}",
        if is_helped { "the city gets all that it needs otherwise" } else { "nobody helps the city" }
    );
    println!("year people houses  level treasury  taxes exports  wages imports levies others happiness  morale  worn bad  neglected  messages");
    with_city(move |sim| {
        sim.new_populated_city(&map(SMALL), &format!("upkeep_grace_years=0\n{rules}"), 1, 8).expect("city");
        let legions = sim.set_garrison(5, 16, true, 80);
        assert_eq!(legions, 5);
        for day in 0..=20 * YEAR / TICKS_PER_DAY {
            if day % (2 * YEAR / TICKS_PER_DAY) == 0 {
                let look = sim.upkeep();
                let houses: Vec<_> = sim.buildings().into_iter().filter(|b| b.house_population > 0).collect();
                let level = houses.iter().map(|b| f64::from(b.house_level)).sum::<f64>() / houses.len().max(1) as f64;
                println!(
                    "{:4} {:6} {:6} {level:6.2} {:8} {:6} {:7} {:6} {:7} {:6} {:6} {:9} {:3}-{:<3} {:4} {:3} {:10} {:9}",
                    day / (YEAR / TICKS_PER_DAY),
                    look.population,
                    houses.len(),
                    look.treasury,
                    look.taxes,
                    look.exports,
                    look.wages,
                    look.imports,
                    look.levies,
                    look.other_expenses,
                    sim.value("happiness"),
                    look.lowest_morale,
                    look.highest_morale,
                    look.worn_legions,
                    look.bad_legions,
                    look.neglected_monuments,
                    look.messages
                );
            }
            for tick in 0..TICKS_PER_DAY {
                if is_helped {
                    sim.before_test_tick(false);
                }
                if tick % 10 == 0 {
                    ["RESOURCE_WEAPONS", "RESOURCE_IRON", "RESOURCE_MARBLE"]
                        .iter()
                        .for_each(|r| sim.set_stock(id(r), 0));
                    MONUMENTS.iter().for_each(|name| {
                        sim.give_monument(id(name), 1);
                    });
                }
                sim.step();
                poll(sim);
            }
        }
    });
}

/// How cities that nobody helps are after some years with great monuments that get marble, or not. A small difference
/// at the beginning is a large one later, for better or worse, so only all the cities together tell something.
fn seeds() {
    const YEARS: u32 = 14;
    println!("seed  marble   people houses  level treasury happiness");
    for seed in 1..=12 {
        for is_neglected in [false, true] {
            with_city(move |sim| {
                let rules = format!("upkeep_grace_years=0\nmonument_upkeep={}", if is_neglected { 25 } else { 0 });
                sim.new_populated_city(&map(SMALL), &rules, seed, 8).expect("city");
                for tick in 0..YEARS * YEAR {
                    if tick % 10 == 0 {
                        sim.set_stock(id("RESOURCE_MARBLE"), 0);
                        MONUMENTS.iter().for_each(|name| {
                            sim.give_monument(id(name), 1);
                        });
                    }
                    sim.step();
                    poll(sim);
                }
                let look = sim.upkeep();
                let houses: Vec<_> = sim.buildings().into_iter().filter(|b| b.house_population > 0).collect();
                let level = houses.iter().map(|b| f64::from(b.house_level)).sum::<f64>() / houses.len().max(1) as f64;
                println!(
                    "{seed:4} {:>7} {:8} {:6} {level:6.2} {:8} {:9}",
                    if is_neglected { "never" } else { "enough" },
                    look.population,
                    houses.len(),
                    look.treasury,
                    sim.value("happiness")
                );
            });
        }
    }
}

/// Cities to look at with the game: a new one, one that lacks nothing, one that begins to lack, and one that never paid.
fn snapshots(dir: &'static Path) {
    let rules = "legion_upkeep=100\nmonument_upkeep=100";
    let write = |name: &str, sim: &mut Sim| {
        std::fs::write(dir.join(format!("{name}.clsn")), sim.save().expect("save")).expect("file");
    };
    let states = [("new", 3, 0, 14), ("supplied", 0, 4, 18), ("lacking", 0, 0, 20), ("neglected", 0, 0, 48)];
    for (name, grace, loads, months) in states {
        with_city(move |sim| {
            let rules = format!("{rules}\nupkeep_grace_years={grace}");
            sim.new_populated_city(&map(SMALL), &rules, 7, 6).expect("city");
            assert_eq!(sim.set_garrison(4, 16, true, 80), 4);
            for tick in 0..(months - 6) * TICKS_PER_MONTH {
                sim.before_test_tick(false);
                if tick % 10 == 0 {
                    for resource in ["RESOURCE_WEAPONS", "RESOURCE_IRON", "RESOURCE_MARBLE"] {
                        sim.set_stock(id(resource), loads);
                    }
                    sim.employ();
                }
                sim.step();
                poll(sim);
            }
            let look = sim.upkeep();
            println!(
                "{name}: {} worn, {} bad, {} neglected",
                look.worn_legions, look.bad_legions, look.neglected_monuments
            );
            sim.close_workplaces();
            write(name, sim);
        });
    }
    with_city(move |sim| {
        sim.new_city(Path::new("land:plain"), &format!("{rules}\nupkeep_grace_years=0"), 1).expect("city");
        sim.build_anywhere(id("WAREHOUSE"));
        for (temple, module) in [("GRAND_TEMPLE_MARS", 0), ("GRAND_TEMPLE_CERES", 1)] {
            ["RESOURCE_MARBLE", "RESOURCE_BRICKS", "RESOURCE_CONCRETE", "RESOURCE_TIMBER"]
                .iter()
                .for_each(|r| sim.set_stock(id(r), 8));
            sim.build_anywhere(id(temple));
            sim.give_monument(id(temple), module);
        }
        sim.set_stock(id("RESOURCE_MARBLE"), 0);
        for _ in 0..30 {
            run(sim, TICKS_PER_MONTH - 5);
            sim.employ();
            run(sim, 5);
        }
        sim.buildings().iter().for_each(|b| println!("temples: building of type {} at {} {}", b.kind, b.x, b.y));
        write("temples", sim);
    });
}

fn main() {
    let what = std::env::args().nth(1).unwrap_or_default();
    match what.as_str() {
        "costs" => costs(),
        "balance" => balance(),
        "battles" => battles(),
        "neglect" => {
            for is_helped in [true, false] {
                neglect_city("legion_upkeep=0\nmonument_upkeep=0", is_helped);
                neglect_city("legion_upkeep=25\nmonument_upkeep=25", is_helped);
            }
        }
        "seeds" => seeds(),
        "snapshots" => snapshots(Box::leak(Path::new(&std::env::args().nth(2).expect("a directory")).into())),
        _ => panic!("costs, battles, neglect, seeds or snapshots"),
    }
}
