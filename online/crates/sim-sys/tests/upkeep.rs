//! Legions use weapons or iron, and great monuments use marble: a little, late, and nobody loses anything for good.

mod common;

use claudius_sim_sys::script::Symbols;
use claudius_sim_sys::testkit::TICKS_PER_MONTH;
use claudius_sim_sys::{Sim, SimError};
use common::*;
use std::path::Path;

const SYS_SET_ABSENCE: u16 = 0x8200;
const TICKS_PER_DAY: u32 = 50;
/// A load of weapons per legion and year, and one of marble per monument.
const FAST: &str = "starting_treasury=1000000\nupkeep_grace_years=0\nlegion_upkeep=100\nmonument_upkeep=100\n";
const MONUMENT: &str = "PANTHEON";
const GOODS: [&str; 3] = ["RESOURCE_WEAPONS", "RESOURCE_IRON", "RESOURCE_MARBLE"];
const WEAPONS: usize = 0;
const IRON: usize = 1;
const MARBLE: usize = 2;

fn id(name: &str) -> i32 {
    Symbols::default().id(name)
}

/// A province with a warehouse and some legions, where nobody else uses anything.
fn camp(sim: &mut Sim, rules: &str, legions: usize) {
    sim.new_city(Path::new("land:plain"), rules, 1).expect("city");
    sim.build_anywhere(id("WAREHOUSE"));
    sim.build_anywhere(id("MESS_HALL"));
    (0..legions).for_each(|_| {
        sim.build_anywhere(id("FORT_LEGIONARIES"));
    });
    assert_eq!(sim.set_garrison(legions as i32, 16, true, 80), legions as i32);
}

/// With the pantheon at work. It has no road, so its workers are gone every day.
fn months(sim: &mut Sim, count: u32) {
    for _ in 0..count {
        run(sim, TICKS_PER_MONTH - 5);
        sim.give_monument(id(MONUMENT), 0);
        run(sim, 5);
    }
    run(sim, 0);
}

fn store(sim: &mut Sim, loads: [i32; 3]) {
    GOODS.iter().zip(loads).for_each(|(name, loads)| sim.set_stock(id(name), loads));
}

fn stored(sim: &mut Sim) -> [i32; 3] {
    GOODS.map(|name| sim.stock(id(name)))
}

fn absence(sim: &mut Sim, args: &[i32]) -> Result<(), SimError> {
    system(sim, SYS_SET_ABSENCE, args)
}

#[test]
fn legions_take_weapons_first_and_then_iron() {
    with_city(|sim| {
        camp(sim, FAST, 2);
        store(sim, [3, 10, 0]);
        months(sim, 11);
        assert_eq!(stored(sim), [3, 10, 0], "the first load lasts a year");
        months(sim, 2);
        assert_eq!(stored(sim), [1, 10, 0], "one for each legion");
        months(sim, 12);
        assert_eq!(stored(sim), [0, 8, 0], "the last weapon, and two of iron for the other legion");
        months(sim, 12);
        assert_eq!(stored(sim), [0, 4, 0]);
        let look = sim.upkeep();
        assert_eq!((look.worn_legions, look.bad_legions, look.messages), (0, 0, 1), "it was said that they run out");
    });
}

#[test]
fn a_legion_without_weapons_is_weaker_for_a_while() {
    with_city(|sim| {
        camp(sim, FAST, 1);
        months(sim, 12);
        let best = sim.upkeep().highest_morale;
        let supplies = sim.upkeep().legions;
        assert!(supplies.months_left <= 1 && supplies.months_per_load == 12, "{supplies:?}");
        let mut last = best;
        for _ in 0..30 {
            months(sim, 1);
            let morale = sim.upkeep().highest_morale;
            assert!(morale <= last && last - morale <= 5, "slowly: {last} {morale}");
            last = morale;
        }
        let look = sim.upkeep();
        assert_eq!((look.legions.is_missing, look.bad_legions), (1, 1));
        assert_eq!(best - last, 20, "the worst that can be");
        months(sim, 60);
        assert_eq!(sim.upkeep().highest_morale, last, "and it does not get worse");
        assert_eq!(sim.legions().iter().map(|l| l.alive).sum::<i32>(), 16, "nobody left");

        // Three loads: what is due after so long, and nothing of what would have been used meanwhile
        store(sim, [4, 0, 0]);
        run(sim, TICKS_PER_DAY);
        assert_eq!(stored(sim), [1, 0, 0]);
        assert_eq!((sim.upkeep().worn_legions, sim.upkeep().bad_legions), (0, 0), "the same day");
        months(sim, 5);
        assert_eq!(sim.upkeep().highest_morale, best, "the morale takes some months");
    });
}

#[test]
fn a_monument_without_marble_gives_less_until_it_arrives() {
    with_city(|sim| {
        camp(sim, FAST, 0);
        months(sim, 14);
        let look = sim.upkeep();
        assert_eq!((look.monuments.is_missing, look.neglected_monuments, look.messages), (1, 0, 1), "first a warning");
        months(sim, 8);
        assert_eq!(sim.upkeep().neglected_monuments, 0, "a whole year of it");
        months(sim, 6);
        assert_eq!(sim.upkeep().neglected_monuments, 1);
        for _ in 0..60 {
            months(sim, 1);
            assert!(sim.upkeep().messages <= 1, "it is said once");
        }
        let pantheons = sim.buildings_of(id(MONUMENT));
        assert_eq!((pantheons.len(), pantheons[0].state), (1, 1), "it stands for ever");

        store(sim, [0, 0, 5]);
        run(sim, TICKS_PER_DAY);
        assert_eq!(sim.upkeep().neglected_monuments, 0, "the same day");
        assert_eq!(stored(sim), [0, 0, 3], "never more than two loads");
    });
}

#[test]
fn neglected_monuments_take_no_level_from_a_house() {
    with_city(|sim| {
        camp(sim, FAST, 0);
        let venues = [("COLOSSEUM", 0), ("HIPPODROME", 0), ("GRAND_TEMPLE_VENUS", 2)];
        let look = |sim: &mut Sim| {
            venues.iter().for_each(|&(name, module)| {
                sim.give_monument(id(name), module);
            });
            (0..20)
                .flat_map(|level| [sim.entertainment(level, false), sim.entertainment(level, true)])
                .collect::<Vec<_>>()
        };
        let supplied = look(sim);
        for _ in 0..30 {
            run(sim, TICKS_PER_MONTH - 5);
            look(sim);
            run(sim, 5);
        }
        assert_eq!(sim.upkeep().neglected_monuments, 3);
        let neglected = look(sim);
        for (&(before, needed), &(after, _)) in supplied.iter().zip(&neglected) {
            assert!(before - after <= 5, "{before} {after}");
            assert!(before < needed || after >= needed, "{before} {after}, needed {needed}");
        }
        assert!(supplied.iter().zip(&neglected).any(|(a, b)| a.0 - b.0 == 5), "but they are missed");
        assert!(supplied.iter().any(|&(points, needed)| points == needed), "a house at the limit was tried");
    });
}

#[test]
fn what_the_governor_keeps_is_not_taken() {
    with_city(|sim| {
        camp(sim, FAST, 1);
        store(sim, [5, 5, 5]);
        GOODS.iter().for_each(|name| sim.set_stockpiled(id(name), true));
        months(sim, 20);
        assert_eq!(stored(sim), [5, 5, 5]);
        let look = sim.upkeep();
        assert_eq!((look.legions.is_missing, look.legions.is_stockpiled), (1, 1), "and the screens say why");
        sim.set_stockpiled(id(GOODS[IRON]), false);
        run(sim, TICKS_PER_DAY);
        assert_eq!(stored(sim), [5, 3, 5]);
        GOODS.iter().for_each(|name| sim.set_stockpiled(id(name), false));
        run(sim, TICKS_PER_DAY);
        assert_eq!(stored(sim)[MARBLE], 4);
        assert_eq!(stored(sim)[WEAPONS], 5);
    });
}

#[test]
fn nothing_is_used_in_a_new_city_or_without_the_rules() {
    with_city(|sim| {
        let new_city = FAST.replace("grace_years=0", "grace_years=3");
        camp(sim, &new_city, 2);
        store(sim, [5, 5, 5]);
        months(sim, 35);
        assert_eq!(sim.upkeep().legions.grace_months, 1);
        assert_eq!(stored(sim), [5, 5, 5]);
        months(sim, 11);
        assert_eq!(stored(sim), [5, 5, 5], "and then a year until the first load");
        months(sim, 3);
        assert_eq!(stored(sim), [3, 5, 4]);

        camp(sim, "starting_treasury=1000000\nupkeep_grace_years=0\nlegion_upkeep=0\nmonument_upkeep=0", 2);
        months(sim, 40);
        let look = sim.upkeep();
        assert_eq!((look.has_legions, look.has_monuments, look.messages, look.neglected_monuments), (0, 0, 0, 0));

        camp(sim, FAST, 0);
        store(sim, [5, 5, 0]);
        months(sim, 30);
        assert_eq!(stored(sim), [5, 5, 0], "no legions");
        assert_eq!(sim.upkeep().has_legions, 0);
    });
}

#[test]
fn nothing_happens_while_the_governor_is_away() {
    with_city(|sim| {
        camp(sim, FAST, 2);
        store(sim, [5, 5, 5]);
        months(sim, 10);
        absence(sim, &[1]).expect("away");
        months(sim, 60);
        assert_eq!(stored(sim), [5, 5, 5]);
        store(sim, [0, 0, 0]);
        months(sim, 60);
        let look = sim.upkeep();
        assert_eq!((look.worn_legions, look.bad_legions, look.neglected_monuments, look.messages), (0, 0, 0, 0));
        absence(sim, &[0]).expect("back");
        store(sim, [5, 5, 5]);
        months(sim, 3);
        assert_eq!(stored(sim), [3, 5, 4], "it goes on where it was");
    });
}

#[test]
fn a_siege_uses_nothing_and_the_fallen_take_little_with_them() {
    with_city(|sim| {
        // the big city, as it is, with rules of its own
        let rules = FAST.replace("upkeep=100", "upkeep=25");
        sim.new_populated_city(&map(SMALL), &rules, 1, 1).expect("city");
        assert_eq!(sim.set_garrison(3, 16, true, 80), 3);
        run(sim, TICKS_PER_DAY);
        begin(sim, LONG, 30, AI, AI, &army(1));
        store(sim, [9, 0, 0]);
        let result = fight(sim);
        assert!(result.alive(1) < 48, "somebody fell: {result:?}");
        assert_eq!(sim.stock(id(GOODS[WEAPONS])), 9);
        finish(sim, 0, 0);
        run(sim, 3 * TICKS_PER_DAY);
        let used = 9 - sim.stock(id(GOODS[WEAPONS]));
        assert!((0..=3).contains(&used), "at most a load for each legion: {used}");
        assert_eq!(sim.upkeep().worn_legions + sim.upkeep().bad_legions, 0);
    });
}

#[test]
fn a_fort_that_is_gone_is_forgotten() {
    with_city(|sim| {
        camp(sim, FAST, 2);
        months(sim, 30);
        assert_eq!(sim.upkeep().bad_legions, 2);
        let fort = sim.legions()[0].formation_id;
        assert!(sim.delete_fort(fort));
        run(sim, TICKS_PER_DAY);
        let snapshot = sim.save().expect("save");
        sim.load(&snapshot).expect("no trace of it");
        assert_eq!(sim.upkeep().bad_legions, 1);
        sim.build_anywhere(id("FORT_LEGIONARIES"));
        assert_eq!(sim.set_garrison(2, 16, true, 80), 2);
        run(sim, TICKS_PER_DAY);
        assert_eq!(sim.upkeep().bad_legions, 1, "the new one has new equipment");
    });
}

#[test]
fn it_goes_on_the_same_way_after_every_load() {
    with_city(|sim| {
        camp(sim, FAST, 3);
        store(sim, [2, 3, 1]);
        months(sim, 11);
        // so that the first loads are due, and then missing
        let start = sim.save().expect("save");
        let ticks = 4 * TICKS_PER_MONTH;
        run(sim, ticks);
        let expected = (sim.hash(), stored(sim), sim.upkeep());
        for every in [97, 1601] {
            sim.load(&start).expect("load");
            for tick in 1..=ticks {
                run(sim, 1);
                if tick % every == 0 {
                    let snapshot = sim.save().expect("save");
                    let hash = sim.hash();
                    sim.load(&snapshot).expect("load");
                    assert_eq!(sim.hash(), hash, "tick {tick}");
                }
            }
            assert_eq!((sim.hash(), stored(sim), sim.upkeep()), expected);
        }
        assert!(sim.hash_report().contains("upkeep"), "{}", sim.hash_report());
    });
}

#[test]
fn cities_of_before_begin_with_everything() {
    with_city(|sim| {
        // no rule is in its snapshot, so it takes those of new cities, and it is older than the years of grace
        sim.new_populated_city(&map(SMALL), "", 1, 1).expect("city");
        run(sim, 3 * 12 * TICKS_PER_MONTH);
        assert_eq!(sim.set_garrison(3, 16, true, 80), 3);
        let old = sim.save_without_war();
        sim.load(&old).expect("an old city");
        run(sim, TICKS_PER_DAY);
        let look = sim.upkeep();
        assert_eq!((look.has_legions, look.legions.grace_months, look.legions.is_missing), (1, 0, 0));
        assert!(look.legions.months_left >= 40, "{:?}", look.legions);
        assert_eq!((look.worn_legions, look.bad_legions, look.neglected_monuments), (0, 0, 0));
    });
}

/// The city of the tests lacks nothing else, and has all the monuments that a city can have at once, and two more temples.
#[test]
fn a_city_that_never_pays_goes_on() {
    with_city(|sim| {
        let mut ends = Vec::new();
        for rules in ["legion_upkeep=0\nmonument_upkeep=0", FAST] {
            sim.new_populated_city(&map(SMALL), &format!("{rules}\nupkeep_grace_years=0"), 1, 6).expect("city");
            assert_eq!(sim.set_garrison(5, 16, true, 80), 5);
            for tick in 0..6 * 12 * TICKS_PER_MONTH {
                sim.before_test_tick(false);
                if tick % 10 == 0 {
                    store(sim, [0, 0, 0]);
                    let modules = [("GRAND_TEMPLE_CERES", 1), ("GRAND_TEMPLE_VENUS", 2), ("GRAND_TEMPLE_MERCURY", 1)];
                    for (name, module) in
                        modules.into_iter().chain([(MONUMENT, 1), ("COLOSSEUM", 0), ("HIPPODROME", 0)])
                    {
                        sim.give_monument(id(name), module);
                    }
                }
                run(sim, 1);
            }
            ends.push((sim.upkeep(), sim.stats()));
        }
        let [(with, good), (without, bad)] = ends[..] else { unreachable!() };
        assert_eq!((with.neglected_monuments, with.bad_legions), (0, 0));
        assert_eq!((without.neglected_monuments, without.bad_legions), (6, 5));
        assert!(bad.houses >= good.houses * 95 / 100, "{good:?} {bad:?}");
        assert!(bad.population >= good.population * 95 / 100, "{good:?} {bad:?}");
        assert_eq!(good.monuments, bad.monuments, "nothing fell down");
        assert!(with.treasury - without.treasury < with.treasury / 20, "{with:?} {without:?}");
    });
}
