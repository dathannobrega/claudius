//! A city that nobody looks after: with its governor there it falls apart, while he is away it waits for him.

use claudius_sim_sys::commands::{command, TAX_RATE, WAGES};
use claudius_sim_sys::testkit::{Event, TICKS_PER_MONTH};
use claudius_sim_sys::{RawInput, Sim, SimError};
use std::collections::BTreeSet;
use std::path::Path;

const SYS_SET_ABSENCE: u16 = 0x8200;

fn absence(sim: &mut Sim, args: &[i32]) -> Result<(), SimError> {
    let mut input = RawInput { kind: SYS_SET_ABSENCE, argc: args.len() as u8, ..Default::default() };
    input.args[..args.len()].copy_from_slice(args);
    sim.apply(&input)
}

/// Without the help that the test cities get.
fn play(sim: &mut Sim, months: u32) {
    for _ in 0..months * TICKS_PER_MONTH {
        sim.step();
        while sim.poll_event().is_some() {}
    }
}

struct Look {
    /// Buildings that are not houses, which grow together.
    buildings: BTreeSet<(i32, i32, i32)>,
    population: i32,
    ruins_on_fire: i32,
    /// The best house is higher.
    best_house: i32,
    treasury: i32,
    happiness: i32,
    health: i32,
    wrath: i32,
    striking: i32,
    favor: i32,
}

/// Types of houses, from the small tent to the luxury palace.
const HOUSES: std::ops::RangeInclusive<i32> = 10..=29;

fn look(sim: &mut Sim) -> Look {
    let stats = sim.stats();
    let all = sim.buildings();
    Look {
        buildings: all
            .iter()
            .filter(|b| !HOUSES.contains(&b.kind) && b.kind != 0)
            .map(|b| (b.kind, b.x, b.y))
            .collect(),
        population: stats.population,
        ruins_on_fire: stats.ruins_on_fire,
        best_house: all.iter().map(|b| b.kind).filter(|kind| HOUSES.contains(kind)).max().unwrap_or(0),
        treasury: sim.value("treasury"),
        happiness: sim.value("happiness"),
        health: sim.value("health"),
        wrath: sim.value("wrath"),
        striking: sim.value("striking"),
        favor: sim.value("favor"),
    }
}

fn show(what: &str, look: &Look) {
    let Look { buildings, population, best_house, treasury, happiness, health, wrath, striking, favor, .. } = look;
    println!(
        "{what}: {} buildings, {population} people, best house {best_house}, {treasury} denarii, happiness {happiness}, \
         health {health}, wrath {wrath}, {striking} on strike, favor {favor}",
        buildings.len()
    );
}

/// One test, because there is one city per process.
#[test]
fn nothing_gets_worse_while_the_governor_is_away() {
    let work_dir = std::env::temp_dir().join(format!("absence-{}", std::process::id()));
    std::fs::create_dir_all(&work_dir).unwrap();
    let map = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../res/maps/Brigantium.map");
    let mut sim = Sim::init(&work_dir).unwrap();
    sim.new_populated_city(&map.canonicalize().unwrap(), "", 5, 8).unwrap();

    // a snapshot of the versions that did not know about this. What debt.c has said about the taxes is of a later one: first without it
    let old = sim.save_without_war();
    sim.load(&old).unwrap();
    let hash = sim.hash();
    let old = sim.save_without_war();
    sim.load(&old).unwrap();
    assert_eq!(sim.hash(), hash);

    for args in [&[][..], &[2], &[-1], &[1, 0]] {
        assert_eq!(absence(&mut sim, args), Err(SimError::BadArgs), "{args:?}");
    }
    assert_eq!(sim.hash(), hash);

    // a governor that everybody hates
    sim.apply(&command(TAX_RATE, &[25, 1])).unwrap();
    sim.apply(&command(WAGES, &[-1000, 1])).unwrap();
    sim.make_happen(Event::Unrest);
    let start = sim.save().unwrap();
    let before = look(&mut sim);
    show("before", &before);

    play(&mut sim, 36);
    let neglected = look(&mut sim);
    show("neglected", &neglected);
    assert!(!before.buildings.is_subset(&neglected.buildings), "the test needs a city that suffers");
    assert!(neglected.population < before.population, "the test needs a city that suffers");

    sim.load(&start).unwrap();
    absence(&mut sim, &[1]).unwrap();
    assert_ne!(sim.hash(), hash);
    play(&mut sim, 1);
    // the unrest came with a number that was not the mood of anybody
    let first_month = look(&mut sim);
    play(&mut sim, 17);
    // it is part of the city
    let (saved, hash) = (sim.save().unwrap(), sim.hash());
    sim.load(&saved).unwrap();
    assert_eq!(sim.hash(), hash);
    play(&mut sim, 18);
    let away = look(&mut sim);
    show("away", &away);
    let lost: Vec<_> = before.buildings.difference(&away.buildings).collect();
    assert!(lost.is_empty(), "lost {lost:?}");
    assert_eq!(away.ruins_on_fire, 0);
    assert!(away.best_house >= before.best_house);
    // people grow old and die, but nobody leaves
    assert!(away.population * 100 >= before.population * 90);
    assert!(away.treasury >= before.treasury);
    assert!(away.happiness >= first_month.happiness);
    assert!(away.health >= before.health);
    assert!(away.wrath <= before.wrath);
    assert!(away.favor >= before.favor);
    assert_eq!(away.striking, 0);

    // he is back: everything is as dangerous as before
    absence(&mut sim, &[0]).unwrap();
    play(&mut sim, 36);
    let after = look(&mut sim);
    show("after", &after);
    assert!(!away.buildings.is_subset(&after.buildings));
    std::fs::remove_dir_all(&work_dir).unwrap();
}
