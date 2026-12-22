//! The same city must go on in the same way in every process, and also when it was saved and loaded.
//!
//! The engine keeps one city per process, so each run is a new process of this same test program (`child`). Longer runs,
//! other compilers and systems, the desktop build and damaged snapshots of every kind: `online/scripts/determinism.sh`.

use claudius_sim_sys::{Sim, SimError};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const RUN: &str = "CLAUDIUS_TEST_RUN";
const MAP: &str = "CLAUDIUS_TEST_MAP";
const SNAPSHOT: &str = "CLAUDIUS_TEST_SNAPSHOT";
const TICKS: u32 = 2400;
const HASH_EVERY: u32 = 50;

fn map(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../res/maps").join(name);
    std::fs::canonicalize(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// A folder that is deleted at the end, also of a test that fails.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let path = std::env::temp_dir().join(format!("claudius-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&path).expect("temporary folder");
        TempDir(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Runs `child` in a new process and returns the lines it printed.
fn run(what: &str, map_name: &str, snapshot: &Path) -> Vec<String> {
    let output = Command::new(std::env::current_exe().expect("test program"))
        .args(["child", "--exact", "--nocapture", "--test-threads=1"])
        .env(RUN, what)
        .env(MAP, map(map_name))
        .env(SNAPSHOT, snapshot)
        .stderr(Stdio::inherit())
        .output()
        .expect("new process");
    assert!(output.status.success(), "{what} on {map_name}: {}", output.status);
    let text = String::from_utf8(output.stdout).expect("text");
    // the test program prints its own lines around
    let lines: Vec<String> =
        text.split('\n').filter_map(|line| line.split_once("result ").map(|r| r.1.into())).collect();
    assert!(!lines.is_empty(), "{what} on {map_name} printed nothing:\n{text}");
    lines
}

/// Not a test by itself: what a new process does, chosen by the variable `RUN`.
#[test]
fn child() {
    let Ok(what) = std::env::var(RUN) else { return };
    let map = PathBuf::from(std::env::var_os(MAP).expect(MAP));
    let snapshot = PathBuf::from(std::env::var_os(SNAPSHOT).expect(SNAPSHOT));
    let dir = TempDir::new("engine");
    let mut sim = Sim::init(&dir.0).expect("engine");
    println!();
    match what.as_str() {
        "found" => {
            let stats = sim.new_populated_city(&map, "", 7, 3).expect("city");
            assert!(stats.population > 500 && stats.figures > 100, "an empty city proves nothing: {stats:?}");
            println!("result {:016x}", sim.hash());
            std::fs::write(&snapshot, sim.save().expect("save")).expect("write");
        }
        "found after another" => {
            sim.new_populated_city(&self::map("Berenice.map"), "", 3, 1).expect("other city");
            sim.new_populated_city(&map, "", 7, 3).expect("city");
            println!("result {:016x}", sim.hash());
        }
        "straight" => follow(&mut sim, &snapshot, 0),
        "reloading" => follow(&mut sim, &snapshot, 77),
        "damaged" => refuse_damaged(&mut sim, &std::fs::read(&snapshot).expect("snapshot")),
        other => panic!("unknown run {other}"),
    }
}

fn follow(sim: &mut Sim, snapshot: &Path, reload_every: u32) {
    sim.load(&std::fs::read(snapshot).expect("snapshot")).expect("load");
    println!("result {:016x}", sim.hash());
    for i in 1..=TICKS {
        sim.before_test_tick(true);
        sim.step();
        while sim.poll_event().is_some() {}
        if reload_every != 0 && i % reload_every == 0 {
            let saved = sim.save().expect("save");
            sim.load(&saved).expect("reload");
        }
        if i % HASH_EVERY == 0 {
            println!("result {} {:016x}", sim.tick(), sim.hash());
        }
    }
}

fn refuse_damaged(sim: &mut Sim, good: &[u8]) {
    sim.load(good).expect("load");
    let hash = sim.hash();
    let mut random = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = || {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        random as usize
    };
    for case in 0..400 {
        let mut bad = good.to_vec();
        if case % 2 == 0 {
            bad.truncate(next() % good.len());
        } else {
            let position = if case % 4 == 1 { next() % 64 } else { next() % good.len() };
            bad[position] ^= 1 << (next() % 8);
        }
        assert!(sim.load(&bad).is_err(), "damaged snapshot {case} was accepted");
    }
    let mut longer = good.to_vec();
    longer.push(0);
    assert_eq!(sim.load(&longer), Err(SimError::BadSnapshot));
    assert_eq!(sim.load(&[]), Err(SimError::BadSnapshot));
    sim.load(good).expect("the good one after the bad ones");
    assert_eq!(sim.hash(), hash);
    println!("result ok");
}

/// Where two runs separate, instead of two long lists.
fn assert_same(name: &str, expected: &[String], actual: &[String]) {
    assert_eq!(expected.len(), actual.len(), "{name}");
    for (a, b) in expected.iter().zip(actual) {
        assert_eq!(a, b, "{name}: first difference");
    }
}

fn check_city(map_name: &str) {
    let dir = TempDir::new(map_name);
    let first = dir.0.join("first.clsn");
    let second = dir.0.join("second.clsn");
    let founded = run("found", map_name, &first);
    assert_same("founding again", &founded, &run("found", map_name, &second));
    assert_same("founding after another city", &founded, &run("found after another", map_name, &second));

    let straight = run("straight", map_name, &first);
    assert_eq!(straight[0], founded[0], "loading changed the city");
    assert_same("another process, from the snapshot of the other city", &straight, &run("straight", map_name, &second));
    assert_same("saving and loading", &straight, &run("reloading", map_name, &first));
}

#[test]
fn a_coastal_city_is_the_same_in_every_process() {
    check_city("Portus_Ostiensis.map");
}

#[test]
fn a_city_with_enemies_is_the_same_in_every_process() {
    check_city("Tripontium.map");
}

#[test]
fn damaged_snapshots_are_refused() {
    let dir = TempDir::new("damaged");
    let snapshot = dir.0.join("city.clsn");
    run("found", "Tripontium.map", &snapshot);
    run("damaged", "Tripontium.map", &snapshot);
}

/// A setting of the game that is not imposed would be the one of each player, and their city would not be the one of the
/// server. All the imposed ones are written in every snapshot, as text.
#[test]
fn no_setting_of_the_game_is_left_to_the_player() {
    let dir = TempDir::new("settings");
    let snapshot = dir.0.join("city.clsn");
    run("found", "Tripontium.map", &snapshot);
    let snapshot = std::fs::read(&snapshot).expect("snapshot");
    let snapshot = String::from_utf8_lossy(&snapshot);

    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../src/core");
    let config = std::fs::read_to_string(source.join("config.c")).expect("config.c");
    let names: Vec<&str> = config
        .lines()
        .filter(|line| line.trim_start().starts_with("[CONFIG_GP_"))
        .filter_map(|line| line.split('"').nth(1))
        .collect();
    let list = std::fs::read_to_string(source.join("config.h")).expect("config.h");
    let settings = list.lines().filter(|line| line.trim_start().starts_with("CONFIG_GP_")).count();
    assert!(settings > 0 && names.len() == settings, "{settings} settings, {} with a name in the file", names.len());
    let missing: Vec<&&str> = names.iter().filter(|name| !snapshot.contains(&format!("\n{name}="))).collect();
    assert!(missing.is_empty(), "not imposed: {missing:?}");
}
