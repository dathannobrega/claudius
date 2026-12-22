//! What a city that lost a war gives to the winner: a part of what its land produces.

use claudius_sim_sys::testkit::TICKS_PER_MONTH;
use claudius_sim_sys::{RawInput, Sim, SimError, FACTION_CITY};
use std::collections::BTreeMap;
use std::ffi::c_int;
use std::path::Path;

const SYS_TRIBUTE: u16 = 0x8004;
const EVT_TRIBUTE: u16 = 0x103;

const WINE: i32 = 18;
const DENARII: i32 = 22;

extern "C" {
    fn city_finance_trade_ledger_get_produced(resource: c_int, years_ago: c_int) -> c_int;
}

fn produced_this_year(resource: i32) -> i32 {
    // SAFETY: only called while a city is loaded, by the only thread that uses it
    unsafe { city_finance_trade_ledger_get_produced(resource, 0) }
}

fn set_tribute(sim: &mut Sim, args: &[i32]) -> Result<(), SimError> {
    let mut input = RawInput { kind: SYS_TRIBUTE, faction: FACTION_CITY, argc: args.len() as u8, ..Default::default() };
    input.args[..args.len()].copy_from_slice(args);
    sim.apply(&input)
}

/// Loads by resource.
type Loads = BTreeMap<i32, i32>;

struct Run {
    produced: Loads,
    /// `(resource, percent)`
    taken: BTreeMap<(i32, i32), i32>,
    months_with_tribute: usize,
}

fn take_events(sim: &mut Sim, run: &mut Run) {
    while let Some(event) = sim.poll_event() {
        if event.kind == EVT_TRIBUTE {
            assert!(event.argc == 3 && event.args[1] > 0, "{event:?}");
            *run.taken.entry((event.args[0], event.args[2])).or_default() += event.args[1];
            run.months_with_tribute += 1;
        }
    }
}

fn play(sim: &mut Sim, months: u32, resources: &[i32]) -> Run {
    let mut run = Run { produced: Loads::new(), taken: BTreeMap::new(), months_with_tribute: 0 };
    let mut before: Loads = resources.iter().map(|&r| (r, produced_this_year(r))).collect();
    for _ in 0..months * TICKS_PER_MONTH {
        sim.before_test_tick(false);
        sim.step();
        for (&resource, before) in &mut before {
            let now = produced_this_year(resource);
            // the count starts again every year
            *run.produced.entry(resource).or_default() += if now < *before { now } else { now - *before };
            *before = now;
        }
        take_events(sim, &mut run);
    }
    run
}

/// One test, because there is one city per process.
#[test]
fn a_part_of_the_production_leaves_at_its_source() {
    let work_dir = std::env::temp_dir().join(format!("tribute-{}", std::process::id()));
    std::fs::create_dir_all(&work_dir).unwrap();
    let map = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../res/maps/Brigantium.map");
    let mut sim = Sim::init(&work_dir).unwrap();
    sim.new_populated_city(&map.canonicalize().unwrap(), "", 3, 8).unwrap();
    let land = sim.summary().unwrap().produces;
    let resources: Vec<i32> = (1..64).filter(|&r| land[r as usize] != 0).collect();
    let start = sim.save().unwrap();

    // without a tribute nobody takes anything
    let peace = play(&mut sim, 6, &resources);
    println!("produced in half a year of peace: {:?}", peace.produced);
    assert!(peace.taken.is_empty());
    let resources: Vec<i32> = resources.into_iter().filter(|r| peace.produced[r] >= 2).collect();
    assert!(resources.len() >= 3, "the test needs a city that produces more");

    // bad requests change nothing
    sim.load(&start).unwrap();
    let hash = sim.hash();
    let good = resources[0];
    for args in [
        &[][..],
        &[good],
        &[good, 51],
        &[good, -1],
        &[0, 20],
        &[-1, 20],
        &[i32::MIN, 20],
        &[i32::MAX, 20],
        &[WINE, 20],
        &[DENARII, 20],
        &[24, 20],
    ] {
        assert_eq!(set_tribute(&mut sim, args), Err(SimError::BadArgs), "{args:?}");
    }
    assert_eq!(sim.hash(), hash);

    // the exact part, for every resource and several percentages
    for percent in [33, 50] {
        sim.load(&start).unwrap();
        for &resource in &resources {
            set_tribute(&mut sim, &[resource, percent]).unwrap();
        }
        let mut run = play(&mut sim, 8, &resources);
        for &resource in &resources {
            set_tribute(&mut sim, &[resource, 0]).unwrap();
        }
        take_events(&mut sim, &mut run);
        assert!(run.taken.values().sum::<i32>() > 0);
        for resource in &resources {
            let taken = run.taken.get(&(*resource, percent)).copied().unwrap_or(0);
            assert_eq!(taken, run.produced[resource] * percent / 100, "{percent}% of resource {resource}");
        }
        println!("{percent}%: produced {:?}, taken {:?}, {} reports", run.produced, run.taken, run.months_with_tribute);
        // and once it is over, no more
        assert!(play(&mut sim, 1, &resources).taken.is_empty());
    }

    // it is part of the city: a reload in the middle changes nothing, and the hash sees it
    let mut ends = Vec::new();
    for reload in [false, true] {
        sim.load(&start).unwrap();
        for &resource in &resources {
            set_tribute(&mut sim, &[resource, 33]).unwrap();
        }
        assert_ne!(sim.hash(), hash);
        let mut taken = Vec::new();
        for _ in 0..4 {
            let mut run = play(&mut sim, 1, &resources);
            for _ in 0..TICKS_PER_MONTH / 3 {
                sim.before_test_tick(false);
                sim.step();
            }
            // a snapshot does not keep the events that nobody has read, the server reads them all before asking for one
            take_events(&mut sim, &mut run);
            taken.push(run.taken);
            if reload {
                let snapshot = sim.save().unwrap();
                sim.load(&snapshot).unwrap();
            }
        }
        ends.push((taken, sim.hash()));
    }
    assert!(ends[0].0.iter().any(|month| !month.is_empty()));
    assert_eq!(ends[0], ends[1]);

    let _ = std::fs::remove_dir_all(work_dir);
}
