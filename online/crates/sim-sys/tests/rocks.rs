//! In an online city rocks can be cleared: it costs much more than clearing trees, and takes time.

mod engine;

use claudius_sim_sys::commands::{construct, CONSTRUCT_MINES};
use claudius_sim_sys::inspect::{terrain, write_checksum};
use claudius_sim_sys::script::Symbols;
use claudius_sim_sys::{RawInput, Sim, SimError};
use engine::with_engine;
use std::path::Path;

const TICKS_PER_DAY: u32 = 50;
const COST: i64 = 50;
const DAYS: u32 = 4;
const WORKERS: usize = 2;
const RULES: &str = "starting_treasury=1000000\nrock_clearing_cost=50\nrock_clearing_days=4\nrock_clearing_tiles=2\n";

type Tile = (i32, i32);

fn found(sim: &mut Sim, land: &str, rules: &str, seed: u32) {
    sim.new_city(Path::new(land), rules, seed).expect("new city");
}

fn tiles(sim: &mut Sim, wanted: impl Fn(u32) -> bool) -> Vec<Tile> {
    let map = sim.map();
    let all = (0..map.height).flat_map(|y| (0..map.width).map(move |x| (x, y)));
    all.filter(|&(x, y)| wanted(sim.terrain(x, y))).collect()
}

fn is_rock(sim: &mut Sim, (x, y): Tile) -> bool {
    sim.terrain(x, y) & terrain::ROCK != 0
}

fn clear(from: Tile, to: Tile, flags: i32) -> RawInput {
    construct(Symbols::default().id("CLEAR_LAND"), from, to, 0, flags)
}

/// Runs whole days. The work of a day is done some ticks after it starts.
fn days(sim: &mut Sim, count: u32) {
    for _ in 0..count * TICKS_PER_DAY {
        sim.step();
        while sim.poll_event().is_some() {}
    }
}

/// The corner of a square that is only rock.
fn square_of_rock(sim: &mut Sim, size: i32) -> Tile {
    let rocks = tiles(sim, |t| t & terrain::ROCK != 0 && t & (terrain::ELEVATION | terrain::ACCESS_RAMP) == 0);
    let is_whole = |&&(x, y): &&Tile| (0..size * size).all(|i| rocks.contains(&(x + i % size, y + i / size)));
    *rocks.iter().find(is_whole).expect("a land with rocks")
}

#[test]
fn rocks_cost_money_and_time() {
    with_engine(|sim| {
        found(sim, "land:plain", RULES, 1);
        let from = square_of_rock(sim, 3);
        let to = (from.0 + 2, from.1 + 2);
        let square: Vec<Tile> = (0..9).map(|i| (from.0 + i % 3, from.1 + i / 3)).collect();
        let denarii = sim.denarii();

        sim.show_preview(Symbols::default().id("CLEAR_LAND"), from, to, 0);
        sim.hide_preview();
        assert_eq!(sim.denarii(), denarii, "looking is free");

        sim.apply(&clear(from, to, 0)).expect("ordered");
        assert_eq!(denarii - sim.denarii(), 9 * COST);
        assert!(square.iter().all(|&tile| is_rock(sim, tile)), "it takes time");
        assert_eq!(sim.apply(&clear(from, to, 0)), Err(SimError::Rejected), "they are ordered already");
        assert_eq!(denarii - sim.denarii(), 9 * COST);

        let mut left = square.len();
        while left > 0 {
            days(sim, DAYS - 1);
            assert_eq!(square.iter().filter(|&&tile| is_rock(sim, tile)).count(), left, "too early");
            days(sim, 1);
            left -= left.min(WORKERS);
            assert_eq!(square.iter().filter(|&&tile| is_rock(sim, tile)).count(), left);
        }
        assert!(square.iter().all(|&(x, y)| sim.terrain(x, y) & terrain::NOT_CLEAR == 0), "there is room now");
        sim.apply(&construct(Symbols::default().id("GRANARY"), from, from, 0, 0)).expect("a granary there");
    });
}

#[test]
fn the_rules_say_whether_rocks_can_be_cleared() {
    with_engine(|sim| {
        found(sim, "land:plain", "rock_clearing_tiles=0", 1);
        let from = square_of_rock(sim, 3);
        assert_eq!(sim.apply(&clear(from, from, 0)), Err(SimError::Rejected));

        found(sim, "land:plain", "starting_treasury=0\nrock_clearing_cost=5001\n", 1);
        assert_eq!(sim.apply(&clear(from, from, 0)), Err(SimError::Rejected), "nobody lends so much");
        assert_eq!(sim.denarii(), 0);
    });
}

#[test]
fn slopes_and_flags_stay() {
    with_engine(|sim| {
        let rules = "starting_treasury=1000000\nrock_clearing_cost=1\nrock_clearing_days=1\nrock_clearing_tiles=100\n";
        found(sim, "land:hills", rules, 3);
        let slopes = |sim: &mut Sim| tiles(sim, |t| t & (terrain::ELEVATION | terrain::ACCESS_RAMP) != 0);
        let slopes_before = slopes(sim);
        assert!(!slopes_before.is_empty());
        let (survey_before, _) = sim.land_survey();
        let map = sim.map();
        let mut orders = 0;
        // no order takes all of them
        while sim.apply(&clear((0, 0), (map.width - 1, map.height - 1), 0)).is_ok() {
            orders += 1;
            assert!(orders < 100, "it never ends");
            days(sim, 3);
        }
        assert!(orders > 1);
        assert_eq!(slopes(sim), slopes_before);
        let rocks = tiles(sim, |t| t & terrain::ROCK != 0 && t & terrain::ELEVATION == 0);
        assert_eq!(rocks.len(), 2, "the flags of the entry and the exit: {rocks:?}");
        let (survey, _) = sim.land_survey();
        assert_eq!(survey.is_exit_reached, 1);
        assert_eq!(survey.free, survey_before.free + survey_before.rock - 2, "all the others are room");
        assert!(survey.main_piece > survey_before.main_piece);
    });
}

#[test]
fn the_last_rock_of_a_mine_is_asked_for() {
    with_engine(|sim| {
        let ids = Symbols::default();
        let mine = ids.id("IRON_MINE");
        // a mine in the first place of a land with iron where it fits
        let has_mine = |sim: &mut Sim, seed| {
            found(sim, "land:hills", RULES, seed);
            let iron = ids.id("RESOURCE_IRON") as usize;
            if sim.summary().expect("summary").produces[iron] == 0 {
                return None;
            }
            let rocks = tiles(sim, |t| t & terrain::ROCK != 0);
            rocks.iter().map(|&(x, y)| (x + 1, y)).find(|&at| sim.apply(&construct(mine, at, at, 0, 0)).is_ok())
        };
        let (x, y) = (1..50).find_map(|seed| has_mine(sim, seed)).expect("a land with iron");
        let beside = |sim: &mut Sim| -> Vec<Tile> {
            let around = (0..16).map(|i| (x - 1 + i % 4, y - 1 + i / 4));
            around.filter(|&tile| is_rock(sim, tile)).collect()
        };
        let rocks = beside(sim).len();
        assert!(rocks > 0);
        let area = ((x - 1, y - 1), (x + 2, y + 2));

        // the mine itself is in the area too: only the rocks, one by one
        let mut ordered = 0;
        for tile in beside(sim) {
            ordered += usize::from(sim.apply(&clear(tile, tile, 0)).is_ok());
        }
        assert_eq!(ordered, rocks - 1, "one has to stay");
        days(sim, DAYS * rocks as u32);
        assert_eq!(beside(sim).len(), 1);

        let last = beside(sim)[0];
        assert_eq!(sim.apply(&clear(last, last, 0)), Err(SimError::Rejected));
        sim.apply(&clear(last, last, CONSTRUCT_MINES)).expect("the player said yes");
        days(sim, DAYS);
        assert_eq!(beside(sim).len(), 0);
        assert!(sim.building_at(x, y).is_some_and(|b| b.kind == mine), "the mine stays in {area:?}");
    });
}

#[test]
fn the_work_goes_on_after_loading() {
    with_engine(|sim| {
        found(sim, "land:hills", RULES, 2);
        let from = square_of_rock(sim, 3);
        sim.apply(&clear(from, (from.0 + 9, from.1 + 9), 0)).expect("ordered");
        days(sim, 2);
        let snapshot = sim.save().expect("snapshot");
        let hash = sim.hash();
        let mut hashes = Vec::new();
        for _ in 0..40 {
            days(sim, 1);
            hashes.push(sim.hash());
        }
        sim.load(&snapshot).expect("load");
        assert_eq!(sim.hash(), hash, "loading changed the city");
        for (day, expected) in hashes.iter().enumerate() {
            let snapshot = sim.save().expect("snapshot");
            sim.load(&snapshot).expect("load");
            sim.rotate_camera(1);
            days(sim, 1);
            assert_eq!(sim.hash(), *expected, "day {day}");
        }
    });
}

/// Where the sections after the saved game start.
fn sections(snapshot: &[u8]) -> Vec<usize> {
    let number = |at: usize| u32::from_le_bytes(snapshot[at..at + 4].try_into().expect("4 bytes")) as usize;
    let state = 24 + number(20);
    let mut at = state + 4 + number(state);
    let mut starts = Vec::new();
    while at < snapshot.len() {
        starts.push(at);
        at += number(at);
    }
    assert_eq!(at, snapshot.len());
    starts
}

/// The cities that players founded before there was anything after the war.
#[test]
fn older_snapshots_are_loaded() {
    with_engine(|sim| {
        found(sim, "land:plain", "", 1);
        days(sim, 20);
        let mut old = sim.save().expect("snapshot");
        let hash = sim.hash();
        let starts = sections(&old);
        assert!(starts.len() > 3);
        old.truncate(starts[3]);
        write_checksum(&mut old);

        // what another city was doing does not matter
        found(sim, "land:plain", RULES, 1);
        let from = square_of_rock(sim, 3);
        sim.apply(&clear(from, from, 0)).expect("ordered");
        sim.load(&old).expect("an old snapshot");
        assert_eq!(sim.hash(), hash);

        old.truncate(starts[2]);
        write_checksum(&mut old);
        assert_eq!(sim.load(&old), Err(SimError::BadSnapshot), "this one never existed");
    });
}

#[test]
fn bad_orders_in_a_snapshot_are_refused() {
    with_engine(|sim| {
        found(sim, "land:plain", RULES, 1);
        let from = square_of_rock(sim, 3);
        sim.apply(&clear(from, (from.0 + 1, from.1), 0)).expect("ordered");
        let good = sim.save().expect("snapshot");
        // the section after the one of the absence: its size, how many, and two times the tile and the days
        let at = sections(&good)[4];
        assert_eq!(good[at..at + 8], [24, 0, 0, 0, 2, 0, 0, 0]);
        for (position, value) in [(4, 3), (4, -1), (4, 201), (8, -1), (8, 162 * 162), (8, 0), (12, 0), (12, 10001)] {
            let mut bad = good.clone();
            bad[at + position..at + position + 4].copy_from_slice(&i32::to_le_bytes(value));
            write_checksum(&mut bad);
            assert_eq!(sim.load(&bad), Err(SimError::BadSnapshot), "{value} at {position}");
        }
        let mut twice = good.clone();
        twice.copy_within(at + 8..at + 16, at + 16);
        write_checksum(&mut twice);
        assert_eq!(sim.load(&twice), Err(SimError::BadSnapshot), "the same rock twice");
        sim.load(&good).expect("the good one");
    });
}
