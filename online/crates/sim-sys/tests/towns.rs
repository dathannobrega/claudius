//! The towns that the server raises when somebody attacks one of its cities.

mod common;

use claudius_sim_sys::{map_path, Sim, SimError, FACTION_ATTACKER, FACTION_CITY};
use common::*;

/// Population, legions, soldiers of each, walls and towers, as in `online/config/world.toml`.
const PLANS: [[i32; 5]; 3] = [[300, 1, 10, 0, 0], [500, 2, 14, 1, 2], [800, 4, 16, 1, 6]];
const LANDS: [&str; 6] =
    ["land:coast", "land:valley-northern", "land:hills", "land:forest", "land:desert", "land:plain-northern"];
const MONTHLY_REPORT: u16 = 1;
const CLAY: usize = 6;
const IRON: usize = 10;
const WORKSHOPS: std::ops::RangeInclusive<i32> = 110..=114;
const SENATE: i32 = 85;
const FORUM: i32 = 86;

fn found(sim: &mut Sim, land: &str, seed: u32) {
    sim.new_city(&map_path(land).expect("land"), "", seed).expect("city");
}

fn raise(sim: &mut Sim, land: &str, seed: u32, plan: &[i32]) {
    found(sim, land, seed);
    system(sim, RAISE_TOWN, plan).expect("town");
}

#[test]
fn a_town_is_a_real_city() {
    with_city(|sim| {
        for (index, land) in LANDS.iter().enumerate() {
            for plan in &PLANS {
                raise(sim, land, index as u32 + 3, plan);
                run(sim, 200);
                let context = format!("{land} {plan:?}");
                let check = |sim: &mut Sim| {
                    let stats = sim.stats();
                    assert_eq!([stats.legions, stats.soldiers], [plan[1], plan[1] * plan[2]], "{context}");
                    assert_eq!([stats.towers, sim.count_manned_towers()], [plan[4]; 2], "{context}");
                    assert_eq!(stats.gatehouses, plan[3] * 4, "{context}");
                };
                check(sim);
                assert_eq!(sim.stats().population, plan[0], "{context}");
                assert_eq!((1..=plan[1]).map(|id| sim.count_resting(id)).sum::<i32>(), plan[1] * plan[2], "{context}");
                assert_eq!(sim.buildings_of(SENATE).len() as i32, plan[3], "{context}");
                assert!(!sim.buildings_of(FORUM).is_empty(), "{context}");
                let has_materials = sim.summary().unwrap().produces[CLAY..=IRON].iter().any(|&p| p != 0);
                let has_workshops = sim.buildings().iter().any(|b| WORKSHOPS.contains(&b.kind));
                assert_eq!(has_workshops, has_materials, "{context}");

                // it is saved, and lives on as any other
                let snapshot = sim.save().unwrap();
                let events = run(sim, 3000);
                let hash = sim.hash();
                assert!(events.iter().all(|event| event.kind == MONTHLY_REPORT), "{context}: {events:?}");
                check(sim);
                sim.load(&snapshot).unwrap();
                run(sim, 3000);
                assert_eq!(sim.hash(), hash, "{context}");
            }
        }
    });
}

#[test]
fn the_same_land_gives_the_same_town() {
    with_city(|sim| {
        let mut town = |seed, plan: &[i32]| {
            raise(sim, "land:coast", seed, plan);
            sim.hash()
        };
        let hash = town(5, &PLANS[1]);
        let others = [town(5, &PLANS[2]), town(6, &PLANS[1])];
        assert_eq!(town(5, &PLANS[1]), hash);
        assert!(!others.contains(&hash));
    });
}

#[test]
fn only_an_empty_land_gets_a_town() {
    with_city(|sim| {
        assert_eq!(system(sim, RAISE_TOWN, &PLANS[0]), Err(SimError::NotAllowed), "somebody lives here");
        found(sim, "land:hills", 1);
        for plan in [
            &[][..],
            &[300, 1, 10, 0],
            &[-1, 1, 10, 0, 0],
            &[2001, 1, 10, 0, 0],
            &[300, -1, 10, 0, 0],
            &[300, 7, 10, 0, 0],
            &[300, 1, 0, 0, 0],
            &[300, 1, 17, 0, 0],
            &[300, 1, 10, 2, 0],
            &[300, 1, 10, 0, 1],
            &[300, 1, 10, 1, 13],
        ] {
            assert_eq!(system(sim, RAISE_TOWN, plan), Err(SimError::BadArgs), "{plan:?}");
        }
        system(sim, RAISE_TOWN, &[2000, 6, 16, 1, 12]).unwrap();
        assert_eq!([sim.stats().legions, sim.stats().towers], [6, 12]);
        assert_eq!(system(sim, RAISE_TOWN, &PLANS[0]), Err(SimError::NotAllowed));
        found(sim, "land:hills", 1);
        run(sim, 1);
        assert_eq!(system(sim, RAISE_TOWN, &PLANS[0]), Err(SimError::NotAllowed), "too late");
    });
}

/// The computer leads both sides. Returns how many of the six towns fell.
fn victories(sim: &mut Sim, plan: &[i32], army: &Army) -> usize {
    let mut victories = 0;
    for (index, land) in LANDS.iter().enumerate() {
        raise(sim, land, index as u32 + 20, plan);
        run(sim, 200);
        begin(sim, LONG, 20, AI, AI, army);
        let result = fight(sim);
        assert_eq!(result.initial(FACTION_CITY), plan[1] * plan[2]);
        victories += usize::from(result.winner == i32::from(FACTION_ATTACKER));
        finish(sim, 0, 0);
    }
    victories
}

#[test]
fn each_strength_needs_a_bigger_army() {
    with_city(|sim| {
        // recruits without an academy, who come from the first fort of their city
        for kind in [LEGIONARY, INFANTRY] {
            assert_eq!(victories(sim, &PLANS[0], &vec![(kind, 16, 16, 70, 0)]), 6, "{kind}");
        }
        // `examples/towns.rs` says how many of the 150 places fall: a battle has some luck
        let few = 0..=2;
        let some = 1..=4; // one good legion may dare to attack the second strength, but should not count on it
        let most = 5..=6;
        for (plan, legions, expected) in [(1, 1, &some), (1, 3, &most), (2, 2, &few), (2, 5, &most)] {
            let victories = victories(sim, &PLANS[plan], &army(legions));
            assert!(expected.contains(&victories), "{legions} legions beat {victories} of strength {}", plan + 1);
        }
    });
}
