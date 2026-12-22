//! Every land that is made for a new city must have room for it, whatever its seed.
//!
//! CLAUDIUS_TEST_LANDS=2000 tries more seeds of each kind than the usual ones.

use claudius_sim_sys::inspect::{land_kinds, terrain};
use claudius_sim_sys::Sim;
use std::collections::HashSet;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};

/// `LAND_MIN_MAIN_PERCENT` in `src/online/land.h`.
const MIN_MAIN_PERCENT: i32 = 50;
const MIN_ROOM_PERCENT: i32 = 40;

type Job = Box<dyn FnOnce(&mut Sim) + Send>;

/// The engine has one city per process and stays in one thread: the tests take turns.
fn with_engine(test: impl FnOnce(&mut Sim) + Send + 'static) {
    static ENGINE: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
    let engine = ENGINE.get_or_init(|| {
        let (sender, jobs) = channel::<Job>();
        std::thread::spawn(move || {
            let dir = std::env::temp_dir().join(format!("claudius-lands-{}", std::process::id()));
            std::fs::create_dir_all(&dir).expect("temporary folder");
            let mut sim = Sim::init(&dir).expect("engine");
            jobs.into_iter().for_each(|job| job(&mut sim));
        });
        Mutex::new(sender)
    });
    let (sender, result) = channel();
    let job: Job = Box::new(move |sim| {
        let _ = sender.send(catch_unwind(AssertUnwindSafe(|| test(sim))));
    });
    engine.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).send(job).expect("engine");
    if let Err(panic) = result.recv().expect("engine") {
        resume_unwind(panic);
    }
}

fn found(sim: &mut Sim, land: &str, seed: u32) {
    sim.new_city(Path::new(land), "", seed).unwrap_or_else(|error| panic!("{land} {seed}: {error}"));
}

fn num_seeds() -> u32 {
    std::env::var("CLAUDIUS_TEST_LANDS").map_or(60, |n| n.parse().expect("a number"))
}

#[test]
fn every_land_has_room_and_resources() {
    with_engine(|sim| {
        assert_eq!(land_kinds(), ["valley", "coast", "plain", "hills", "forest", "desert"]);
        for kind in land_kinds() {
            let land = format!("land:{kind}");
            let (mut least_main, mut least_room, mut repaired) = (100, 100, 0);
            for seed in 1..=num_seeds() {
                found(sim, &land, seed);
                let (survey, _) = sim.land_survey();
                let uses = sim.land_uses();
                let summary = sim.summary().expect("summary");
                let what = format!("{land} {seed}: {survey:?} {uses:?}");
                let percent = |tiles: i32| 100 * tiles / survey.size;

                assert_eq!(survey.is_exit_reached, 1, "{what}");
                assert!(percent(survey.main_piece) >= MIN_MAIN_PERCENT, "{what}");
                assert!(percent(survey.main_room) >= MIN_ROOM_PERCENT, "{what}");
                assert!(
                    uses.farms >= 300 && uses.mines >= 60 && uses.clay_pits >= 100 && uses.lumber_yards >= 300,
                    "{what}"
                );
                assert!(survey.rock >= 200, "not a rock left: {what}");

                let is_coastal = ["valley", "coast"].contains(&&kind[..]);
                assert_eq!(summary.is_coastal != 0, is_coastal, "{what}");
                if is_coastal {
                    assert!(uses.docks >= 5 && uses.is_river_open == 1, "{what}");
                }
                let has_fish = is_coastal || kind == "forest";
                assert_eq!(uses.fishing_points > 0, has_fish, "{what}");
                assert!(!has_fish || uses.wharves >= 5, "{what}");
                if kind == "valley" {
                    assert!(percent(survey.second_piece) >= 10, "a bank without room: {what}");
                    assert!(uses.bridges >= 3 && uses.shortest_bridge <= 10, "{what}");
                }
                least_main = least_main.min(percent(survey.main_piece));
                least_room = least_room.min(percent(survey.main_room));
                repaired += i32::from(sim.land_attempts() > 1);
            }
            println!(
                "{land}: at least {least_main}% in one piece, {least_room}% for large buildings, {repaired} repaired"
            );
        }
    });
}

#[test]
fn a_land_only_depends_on_its_name_and_seed() {
    with_engine(|sim| {
        let mut hashes = HashSet::new();
        let mut lands = Vec::new();
        for kind in land_kinds() {
            for climate in ["", "-central", "-northern", "-desert"] {
                for seed in [1, 2, 0xffff_ffff] {
                    lands.push((format!("land:{kind}{climate}"), seed));
                }
            }
        }
        let first: Vec<u64> = lands
            .iter()
            .map(|(land, seed)| {
                found(sim, land, *seed);
                sim.hash()
            })
            .collect();
        for ((land, seed), hash) in lands.iter().zip(&first).rev() {
            found(sim, land, *seed);
            // what the city did before must not matter
            assert_eq!(sim.hash(), *hash, "{land} {seed}");
            hashes.insert(*hash);
            for _ in 0..50 {
                sim.step();
            }
        }
        // the usual climate has two names
        assert_eq!(hashes.len(), lands.len() / 4 * 3);
    });
}

#[test]
fn a_city_on_a_land_is_saved_and_loaded() {
    with_engine(|sim| {
        for kind in land_kinds() {
            found(sim, &format!("land:{kind}"), 7);
            for _ in 0..200 {
                sim.step();
            }
            let snapshot = sim.save().expect("snapshot");
            for _ in 0..800 {
                sim.step();
            }
            let hash = sim.hash();
            sim.load(&snapshot).expect("the snapshot of a land");
            for _ in 0..800 {
                sim.step();
            }
            assert_eq!(sim.hash(), hash, "{kind}");
        }
    });
}

#[test]
fn slopes_can_be_climbed() {
    with_engine(|sim| {
        for seed in 1..=10 {
            found(sim, "land:hills", seed);
            let map = sim.map();
            let ramps = (0..map.height)
                .flat_map(|y| (0..map.width).map(move |x| (x, y)))
                .filter(|&(x, y)| sim.terrain(x, y) & terrain::ACCESS_RAMP != 0)
                .count();
            // the engine removes the ramps that lead nowhere, and each one has 4 tiles
            assert!(ramps >= 8 && ramps % 4 == 0, "{seed}: {ramps}");
        }
    });
}

#[test]
fn unknown_lands_are_refused() {
    with_engine(|sim| {
        for land in
            ["land:", "land:moon", "land:valley-", "land:valley-wet", "land:valleys", "land:valley/..", "Land:valley"]
        {
            assert!(sim.new_city(Path::new(land), "", 1).is_err(), "{land}");
        }
    });
}
