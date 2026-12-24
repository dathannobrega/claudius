//! Legions that leave and come back, and sieges between two players.
//!
//! Every test begins with the same city, see `common::with_city`.

mod common;

use claudius_sim_sys::inspect::land_kinds;
use claudius_sim_sys::testkit::{describe_war_number, Whereabouts};
use claudius_sim_sys::{Legion, RawEvent, Sim, SimError, FACTION_ALLY, FACTION_ATTACKER, FACTION_CITY};
use common::*;
use std::collections::HashMap;
use std::path::Path;

/// The longest that the server may have to wait for the answer to a dispatch or a return.
const MAX_MARCH: u32 = 4_810;
const IMPORT: u16 = 0x8003;
const DEBIT: u16 = 0x8001;

fn legion(sim: &mut Sim, id: i32) -> Legion {
    sim.legions().into_iter().find(|l| l.formation_id == id).unwrap_or_else(|| panic!("no legion {id}"))
}

fn legions_of(sim: &mut Sim, faction: u8) -> Vec<Legion> {
    sim.legions().into_iter().filter(|l| l.faction == i32::from(faction)).collect()
}

/// First legion with soldiers of the city, which is all that most of the tests of marches need.
fn garrison(sim: &mut Sim, legions: i32, soldiers: i32) -> i32 {
    assert_eq!(sim.set_garrison(legions, soldiers, true, 80), legions);
    poll(sim);
    legions_of(sim, FACTION_CITY).iter().find(|l| l.alive > 0).expect("legion").formation_id
}

/// Sends a legion of the city to the closest place at some distance where it can go, and returns the place.
fn move_away(sim: &mut Sim, id: i32) -> (i32, i32) {
    let from = legion(sim, id);
    for distance in 8..40 {
        for i in -distance..=distance {
            for (x, y) in [(from.x + i, from.y - distance), (from.x + i, from.y + distance)] {
                if city(sim, MOVE, &[id, x, y]).is_ok() && (legion(sim, id).x, legion(sim, id).y) == (x, y) {
                    return (x, y);
                }
            }
        }
    }
    panic!("legion {id} cannot go anywhere");
}

/// Everything but the report of every month.
fn of_war(events: Vec<RawEvent>) -> Vec<RawEvent> {
    events.into_iter().filter(|e| e.kind >= DEPARTED).collect()
}

fn dispatch(sim: &mut Sim, march: i32, id: i32) -> Vec<i32> {
    system(sim, DISPATCH, &[march, 9, id]).expect("dispatch");
    let mut events = poll(sim);
    if events.is_empty() {
        events = run_until(sim, DEPARTED, MAX_MARCH);
    }
    let departed = of_kind(&events, DEPARTED);
    assert_eq!(departed.len(), 1);
    assert_eq!(departed[0][..3], [march, 9, id]);
    departed[0][3..].to_vec()
}

/// Tells how many got home.
fn come_back(sim: &mut Sim, march: i32, id: i32, alive: i32, morale: i32) -> i32 {
    system(sim, LEGION_RETURN, &[march, 9, id, alive, morale]).expect("return");
    let mut events = poll(sim);
    if events.is_empty() {
        events = run_until(sim, HOME, MAX_MARCH);
    }
    let home = of_kind(&events, HOME);
    assert_eq!(home.len(), 1);
    assert_eq!(home[0][..3], [march, 9, id]);
    home[0][3]
}

#[test]
fn a_legion_leaves_and_comes_back() {
    with_city(|sim| {
        let id = garrison(sim, 3, 16);
        let before = legion(sim, id);
        assert_eq!(dispatch(sim, 1, id), [before.figure_type, 16, before.max, before.morale, 1]);
        let away = legion(sim, id);
        assert_eq!((away.alive, away.in_city), (0, 0));
        assert_eq!(city(sim, MOVE, &[id, before.x, before.y]), Err(SimError::Rejected));
        assert_eq!(city(sim, LAYOUT, &[id, DOUBLE_LINE]), Err(SimError::Rejected));
        assert_eq!(city(sim, RETURN, &[id]), Err(SimError::Rejected));

        // the barracks have weapons and people for two years, but the place belongs to those who left
        for _ in 0..4_000 {
            sim.before_test_tick(false);
            sim.step();
        }
        assert!(poll(sim).iter().all(|e| e.kind != DEPARTED && e.kind != HOME));
        assert_eq!(legion(sim, id).alive, 0);

        assert_eq!(come_back(sim, 1, id, 9, 37), 9);
        assert_eq!(sim.count_resting(id), 9);
        let home = legion(sim, id);
        assert_eq!((home.alive, home.in_city, home.figure_type), (9, 1, before.figure_type));
        assert!((37..=45).contains(&home.morale), "{home:?}");
        run(sim, 200);
        move_away(sim, id);
        city(sim, RETURN, &[id]).expect("return");
        run(sim, 1_000);
        // and can go again
        assert!(dispatch(sim, 2, id)[1] >= 9, "the barracks may have sent more");
        assert_eq!(come_back(sim, 2, id, 9, 80), 9);
    });
}

#[test]
fn every_dispatch_has_one_answer() {
    with_city(|sim| {
        let id = garrison(sim, 2, 16);
        let empty = legions_of(sim, FACTION_CITY).iter().find(|l| l.alive == 0).expect("empty legion").formation_id;
        let ids: Vec<i32> = sim.legions().iter().map(|l| l.formation_id).collect();
        let of_animals = (1..50).find(|id| !ids.contains(id)).expect("other formation");
        for (march, nobody) in
            [(1, 0), (2, -1), (3, of_animals), (4, 49), (5, 100_000), (6, i32::MIN), (7, i32::MAX), (8, empty)]
        {
            assert_eq!(dispatch(sim, march, nobody)[1], 0, "formation {nobody}");
        }
        assert_eq!(system(sim, DISPATCH, &[8, 9, id]), Err(SimError::DuplicateRef));
        assert_eq!(system(sim, DISPATCH, &[0, 0, id]), Err(SimError::BadArgs));
        assert_eq!(system(sim, DISPATCH, &[20, 9]), Err(SimError::BadArgs));
        assert!(poll(sim).is_empty());

        system(sim, DISPATCH, &[9, 9, id]).expect("dispatch");
        run(sim, 10);
        assert_eq!(dispatch(sim, 10, id)[1], 0, "it is already leaving");
        assert_eq!(system(sim, LEGION_RETURN, &[9, 9, id, 16, 80]), Err(SimError::NotAllowed), "it did not leave yet");
        assert_eq!(of_kind(&run_until(sim, DEPARTED, MAX_MARCH), DEPARTED)[0][4], 16);
        assert_eq!(dispatch(sim, 11, id)[1], 0, "it is away");
        assert_eq!(system(sim, DISPATCH, &[9, 9, id]), Err(SimError::DuplicateRef));
        let rest = of_war(run(sim, 1_000));
        assert!(rest.is_empty(), "{rest:?}");
    });
}

#[test]
fn a_legion_that_cannot_walk_out_stays() {
    with_city(|sim| {
        let id = garrison(sim, 1, 16);
        // the engine opens the way to Rome again after some days, so this is now or never
        assert!(sim.block_exit() > 0);
        let before = legion(sim, id);
        assert_eq!(dispatch(sim, 1, id)[1], 0);
        let after = legion(sim, id);
        assert_eq!((after.alive, after.in_city), (before.alive, 1));
        move_away(sim, id);
    });
}

#[test]
fn a_way_that_is_closed_later_does_not_keep_the_server_waiting() {
    with_city(|sim| {
        let id = garrison(sim, 1, 16);
        system(sim, DISPATCH, &[1, 9, id]).expect("dispatch");
        run(sim, 20);
        assert!(sim.block_exit() > 0);
        let departed = of_kind(&run_until(sim, DEPARTED, MAX_MARCH), DEPARTED);
        assert_eq!(departed.len(), 1);
        assert_eq!(legion(sim, id).alive, 0, "whoever departed is not in the city as well");
        let alive = departed[0][4];
        assert_eq!(come_back(sim, 1, id, alive, 50), alive);
        assert_eq!(legion(sim, id).alive, alive);
    });
}

#[test]
fn a_fort_may_be_destroyed_at_any_moment() {
    with_city(|sim| {
        let id = garrison(sim, 5, 16);
        let ids: Vec<i32> = legions_of(sim, FACTION_CITY).iter().map(|l| l.formation_id).collect();
        assert_eq!(ids[0], id);

        // while they walk to the exit
        system(sim, DISPATCH, &[1, 9, ids[0]]).expect("dispatch");
        run(sim, 30);
        assert!(sim.delete_fort(ids[0]));
        let departed = of_kind(&run_until(sim, DEPARTED, MAX_MARCH), DEPARTED);
        assert_eq!(departed.len(), 1);
        assert_eq!(departed[0][4], 0);

        // while they are away
        assert_eq!(dispatch(sim, 2, ids[1])[1], 16);
        assert!(sim.delete_fort(ids[1]));
        run(sim, 100);
        assert_eq!(come_back(sim, 2, ids[1], 12, 60), 0);

        // while they walk home
        assert_eq!(dispatch(sim, 3, ids[2])[1], 16);
        system(sim, LEGION_RETURN, &[3, 9, ids[2], 12, 60]).expect("return");
        run(sim, 30);
        assert_eq!(legion(sim, ids[2]).alive, 12);
        assert!(sim.delete_fort(ids[2]));
        let home = of_kind(&run_until(sim, HOME, MAX_MARCH), HOME);
        assert_eq!(home, [[3, 9, ids[2], 0]]);

        assert_eq!(legions_of(sim, FACTION_CITY).len(), 2);
        let events = run(sim, 5_000);
        assert!(events.iter().all(|e| e.kind != DEPARTED && e.kind != HOME), "{events:?}");
        assert_eq!(dispatch(sim, 4, ids[3])[1], 16);
    });
}

#[test]
fn soldiers_that_die_on_the_way_are_not_reported_alive() {
    with_city(|sim| {
        let id = garrison(sim, 1, 16);
        system(sim, DISPATCH, &[1, 9, id]).expect("dispatch");
        run(sim, 20);
        assert!(sim.kill_soldiers(false) >= 16);
        assert_eq!(of_kind(&run_until(sim, DEPARTED, MAX_MARCH), DEPARTED)[0][4], 0);
        // nobody left: the legion is at home, and may be filled again
        assert_eq!(legion(sim, id).in_city, 1);

        assert_eq!(sim.set_garrison(1, 16, true, 80), 1);
        assert_eq!(dispatch(sim, 2, id)[1], 16);
        system(sim, LEGION_RETURN, &[2, 9, id, 16, 80]).expect("return");
        run(sim, 20);
        assert!(sim.kill_soldiers(false) >= 16);
        assert_eq!(of_kind(&run_until(sim, HOME, MAX_MARCH), HOME), [[2, 9, id, 0]]);
        assert_eq!(legion(sim, id).in_city, 1);
    });
}

const STRIKER: i32 = 22;

/// A strike in all the mines and workshops, from beginning to end. Returns the strikers.
fn strike(sim: &mut Sim, old_striker: Option<i32>) -> Vec<i32> {
    // strikes end in tick 20 of a day, and strikers come in tick 45
    while sim.tick() % 50 != 30 {
        run(sim, 1);
    }
    assert!(sim.strike(4, old_striker) > 0);
    let mut strikers = Vec::new();
    for _ in 0..500 {
        run(sim, 1);
        strikers.extend(sim.figures_of(STRIKER));
        if sim.count_strikes() == 0 {
            strikers.sort();
            strikers.dedup();
            return strikers;
        }
    }
    panic!("{} buildings are still on strike", sim.count_strikes());
}

fn ids_of_soldiers(sim: &mut Sim) -> Vec<i32> {
    [LEGIONARY, JAVELIN, MOUNTED, INFANTRY, ARCHER].iter().flat_map(|kind| sim.figures_of(*kind)).collect()
}

/// The barracks may have sent more in the meantime.
fn missing(sim: &mut Sim, soldiers: &[i32]) -> usize {
    let now = ids_of_soldiers(sim);
    soldiers.iter().filter(|id| !now.contains(id)).count()
}

/// Those who come home get the ids of figures that are gone, and the industries remembered those of their strikers.
#[test]
fn the_end_of_a_strike_sends_only_the_strikers_away() {
    with_city(|sim| {
        garrison(sim, 4, 16);
        let legions = legions_of(sim, FACTION_CITY).into_iter().filter(|l| l.alive > 0);
        let ids: Vec<i32> = legions.map(|l| l.formation_id).collect();
        for &id in &ids {
            assert_eq!(dispatch(sim, id, id)[1], 16);
        }
        let strikers = strike(sim, None);
        for &id in &ids {
            assert_eq!(come_back(sim, id, id, 16, 80), 16);
        }
        let soldiers = ids_of_soldiers(sim);
        assert!(soldiers.iter().any(|id| strikers.contains(id)), "{strikers:?}, {soldiers:?}");

        let strikers = strike(sim, None);
        assert_eq!(missing(sim, &soldiers), 0, "soldiers are missing");
        assert_ne!(strikers, []);
        assert_eq!(sim.figures_of(STRIKER), [], "strikers that stay for ever");
    });
}

/// A legion takes more room than there is next to the border.
#[test]
fn nobody_flees_to_a_place_outside_of_the_map() {
    with_city(|sim| {
        let id = garrison(sim, 1, 16);
        assert_eq!(sim.flee_at_border(id), (16, 0));
    });
}

/// In a city that is neither angry nor happy four days pass at once, and what is left need not be a multiple of four.
#[test]
fn a_strike_ends_in_a_city_that_is_almost_content() {
    with_city(|sim| {
        for days in 4..8 {
            assert!(sim.strike(days, None) > 0);
            for _ in 0..3 * 50 {
                sim.set_sentiment(58);
                run(sim, 1);
            }
            assert_eq!(sim.count_strikes(), 0, "a strike of {days} days goes on");
        }
    });
}

/// Cities of before have those ids in their snapshots.
#[test]
fn a_strike_of_an_old_snapshot_takes_no_soldier() {
    with_city(|sim| {
        garrison(sim, 1, 16);
        let soldiers = ids_of_soldiers(sim);
        assert_eq!(strike(sim, Some(soldiers[7])), []);
        assert_eq!(missing(sim, &soldiers), 0, "soldiers are missing");
        // and the next strike is as any other
        assert_ne!(strike(sim, None), []);
        assert_eq!(missing(sim, &soldiers), 0, "soldiers are missing");
    });
}

/// The empire hears how many are home, and it knows how many it sent.
#[test]
fn a_strike_takes_nobody_who_is_walking_home() {
    with_city(|sim| {
        let id = garrison(sim, 1, 16);
        assert_eq!(dispatch(sim, 1, id)[1], 16);
        let others = ids_of_soldiers(sim);
        system(sim, LEGION_RETURN, &[1, 9, id, 16, 80]).expect("return");
        let mut events = run(sim, 1);
        let mut walking = ids_of_soldiers(sim);
        walking.retain(|id| !others.contains(id));
        assert_eq!(walking.len(), 16);
        assert!(sim.strike(1, Some(walking[7])) > 0);
        while sim.count_strikes() > 0 {
            events.extend(run(sim, 1));
        }
        assert_eq!(of_kind(&events, HOME), [[0; 0]; 0], "it was home too soon for this test");
        assert_eq!(of_kind(&run_until(sim, HOME, MAX_MARCH), HOME), [[1, 9, id, 16]]);
    });
}

/// They kill soldiers on the way to their forts, and the cities of the wars of the server count on this peace.
#[test]
fn natives_can_be_at_peace_for_a_whole_war() {
    with_city(|sim| {
        let mut at_war = 0;
        for _ in 0..200 {
            sim.step();
            at_war = at_war.max(sim.count_natives_at_war());
        }
        assert!(at_war > 0, "nobody minds this city");
        sim.pacify_natives();
        for tick in 0..10_000 {
            sim.step();
            assert_eq!(sim.count_natives_at_war(), 0, "after {tick} ticks");
        }
    });
}

#[test]
fn a_return_cannot_create_soldiers() {
    with_city(|sim| {
        let id = garrison(sim, 2, 10);
        let other = legions_of(sim, FACTION_CITY)[1].formation_id;
        assert_eq!(come_back(sim, 77, id, 16, 80), 0, "nobody is on that march");
        assert_eq!(legion(sim, id).alive, 10);
        assert_eq!(dispatch(sim, 1, id)[1], 10);
        for args in [[1, 9, other, 5, 50], [1, 9, id, -1, 50], [1, 9, id, 5, -1], [0, 0, id, 5, 5]] {
            assert_eq!(system(sim, LEGION_RETURN, &args), Err(SimError::BadArgs), "{args:?}");
        }
        assert_eq!(system(sim, LEGION_RETURN, &[1, 9, id]), Err(SimError::BadArgs));
        assert_eq!(come_back(sim, 1, id, 1_000_000, 1_000_000), 10);
        let home = legion(sim, id);
        assert_eq!(home.alive, 10);
        assert!(home.morale <= 100);
        assert_eq!(system(sim, LEGION_RETURN, &[1, 9, id, 10, 50]), Err(SimError::DuplicateRef));
        assert_eq!(legion(sim, id).alive, 10);
    });
}

#[test]
fn who_comes_back_to_a_siege_waits_outside() {
    with_city(|sim| {
        let id = garrison(sim, 3, 16);
        assert_eq!(dispatch(sim, 1, id)[1], 16);
        begin(sim, LONG, 30, AI, AI, &army(4));
        run(sim, 50);
        system(sim, LEGION_RETURN, &[1, 9, id, 11, 70]).expect("return");
        let result = fight(sim);
        assert!(result.legions.iter().all(|l| l.0 == 2 || l.1 != id), "it was not in the battle: {result:?}");
        assert_eq!(legion(sim, id).alive, 0);
        assert!(run(sim, 200).iter().all(|e| e.kind != HOME));
        finish(sim, 0, 0);
        assert_eq!(of_kind(&run_until(sim, HOME, MAX_MARCH), HOME), [[1, 9, id, 11]]);
        assert_eq!(legion(sim, id).alive, 11);
    });
}

/// Those who are inside already fight, and whoever is alive at the end is in the report of the battle and in his fort.
#[test]
fn a_legion_that_is_walking_home_when_the_siege_begins_defends_its_city() {
    with_city(|sim| {
        let id = garrison(sim, 3, 16);
        assert_eq!(dispatch(sim, 1, id)[1], 16);
        system(sim, LEGION_RETURN, &[1, 9, id, 16, 70]).expect("return");
        assert_eq!(of_kind(&run(sim, 30), HOME), [[0; 0]; 0], "it is home too soon for this test");
        begin(sim, LONG, 30, AI, AI, &army(3));
        let mut events = Vec::new();
        while !events.iter().any(|event: &RawEvent| event.kind == ENDED) {
            events.extend(run(sim, 1));
        }
        assert_eq!(of_kind(&events, HOME).len(), 1);
        let result = outcome(&events, 0);
        let report = result.legions.iter().find(|l| l.0 == 1 && l.1 == id).expect("it was in the battle");
        assert_eq!(report.3, 16, "{result:?}");
        assert!(result.alive(FACTION_CITY) < result.initial(FACTION_CITY), "nobody fell: {result:?}");
        let soldiers: i32 = legions_of(sim, FACTION_CITY).iter().map(|l| l.alive).sum();
        assert_eq!(soldiers, result.alive(FACTION_CITY));
        finish(sim, 0, 0);
        let survivors = ids_of_soldiers(sim);
        assert_eq!(survivors.len() as i32, soldiers);
        assert_eq!(of_kind(&run(sim, 200), HOME), [[0; 0]; 0]);
        assert_eq!(missing(sim, &survivors), 0);
    });
}

#[test]
fn a_legion_on_its_way_out_when_the_siege_begins_does_not_fight() {
    with_city(|sim| {
        let id = garrison(sim, 3, 16);
        system(sim, DISPATCH, &[1, 9, id]).expect("dispatch");
        run(sim, 10);
        begin(sim, LONG, 30, AI, AI, &army(4));
        let mut departed = Vec::new();
        let mut ended = Vec::new();
        for _ in 0..LONG {
            sim.step();
            for event in poll(sim) {
                match event.kind {
                    DEPARTED => departed.push(event.args),
                    _ => ended.push(event),
                }
            }
            if !departed.is_empty() && ended.iter().any(|e| e.kind == ENDED) {
                break;
            }
        }
        assert_eq!(departed.len(), 1);
        let result = outcome(&ended, 0);
        assert!(result.legions.iter().all(|l| l.0 == 2 || l.1 != id));
        finish(sim, 10, 10);
        assert_eq!(dispatch(sim, 5, 77)[1], 0);
    });
}

#[test]
fn a_city_under_siege_sends_nobody() {
    with_city(|sim| {
        let id = garrison(sim, 2, 16);
        begin(sim, LONG, 30, AI, AI, &army(1));
        assert_eq!(dispatch(sim, 1, id)[1], 0);
        fight(sim);
        assert_eq!(dispatch(sim, 2, id)[1], 0);
        finish(sim, 0, 0);
    });
}

#[test]
fn orders_in_peace() {
    with_city(|sim| {
        let id = garrison(sim, 2, 16);
        let home = legion(sim, id);
        let (x, y) = move_away(sim, id);
        run(sim, 600);
        assert_eq!(sim.count_resting(id), 0);
        let there = legion(sim, id);
        assert_eq!((there.x, there.y), (x, y));
        for layout in [DOUBLE_LINE, MOP_UP, COLUMN] {
            let can = home.figure_type == LEGIONARY || home.figure_type == INFANTRY || layout != COLUMN;
            assert_eq!(city(sim, LAYOUT, &[id, layout]).is_ok(), can, "layout {layout}");
        }
        assert_eq!(attacker(sim, MOVE, &[id, x, y]), Err(SimError::NotAllowed));
        assert_eq!(attacker(sim, RETREAT_ALL, &[]), Err(SimError::NotAllowed));
        assert_eq!(city(sim, RETREAT_ALL, &[]), Err(SimError::NotAllowed));
        assert_eq!(attacker(sim, DOCTRINE, &[1]), Err(SimError::NotAllowed));
        city(sim, RETURN, &[id]).expect("return");
        run(sim, 1_000);
        let back = legion(sim, id);
        assert_eq!((back.alive, sim.count_resting(id)), (16, 16));

        // only remembered
        let hash_of_figures = legion(sim, id);
        assert_eq!(sim.rally_point(id), None);
        city(sim, RALLY, &[id, x, y, DOUBLE_LINE]).expect("rally");
        city(sim, DOCTRINE, &[2]).expect("doctrine");
        let saved = sim.save().expect("save");
        sim.load(&saved).expect("load");
        assert_eq!(sim.rally_point(id), Some((x, y, DOUBLE_LINE)));
        assert_eq!(sim.defense_doctrine(), 2);
        run(sim, 300);
        assert_eq!(legion(sim, id), hash_of_figures, "nobody moved");
        city(sim, RALLY, &[id, -1, -1, 0]).expect("no rally");
        assert_eq!(sim.rally_point(id), None);
        for args in [[id, -1, 5, 1], [id, 400, 5, 1], [id, x, y, 99], [id, x, y, -1], [0, x, y, 1], [9_999, x, y, 1]] {
            assert_eq!(city(sim, RALLY, &args), Err(SimError::BadArgs), "{args:?}");
        }
        for doctrine in [-1, 3, i32::MAX] {
            assert_eq!(city(sim, DOCTRINE, &[doctrine]), Err(SimError::BadArgs));
        }
        assert!(sim.delete_fort(id));
        city(sim, RALLY, &[id, x, y, DOUBLE_LINE]).expect("rally");
        run(sim, 100);
        assert_eq!(sim.rally_point(id), None, "the rally point goes with the fort");
    });
}

/// Far more attackers than defenders.
#[test]
fn the_attacker_wins_by_defeating_the_garrison() {
    with_city(|sim| {
        garrison(sim, 2, 16);
        begin(sim, LONG, 30, AI, AI, &army(6));
        let result = fight(sim);
        assert_eq!((result.winner, result.reason), (2, GARRISON_DEFEATED));
        assert_eq!((result.initial(FACTION_ATTACKER), result.initial(FACTION_CITY)), (96, 32));
        assert!(result.alive(FACTION_ATTACKER) > 40);
        assert_eq!(result.legions.iter().filter(|l| l.0 == 2).map(|l| l.1).collect::<Vec<_>>(), [0, 1, 2, 3, 4, 5]);
        // the fight stops
        let alive = |sim: &mut Sim| sim.legions().iter().map(|l| l.alive).sum::<i32>();
        run(sim, 200);
        let left = alive(sim);
        let events = run(sim, 1_000);
        assert!(events.is_empty(), "{events:?}");
        assert_eq!(alive(sim), left);
        assert_eq!(attacker(sim, RETREAT_ALL, &[]), Err(SimError::NotAllowed));
        finish(sim, 25, 25);
        assert_eq!(legions_of(sim, FACTION_ATTACKER).len(), 0);
    });
}

#[test]
fn the_attacker_wins_by_capturing_the_objective() {
    with_city(|sim| {
        sim.set_garrison(0, 0, false, 0);
        begin(sim, LONG, 30, AI, AI, &army(2));
        let result = fight(sim);
        assert_eq!((result.winner, result.reason), (2, CAPTURED));
        assert!(result.ticks > 2_400, "the center has to be held for two minutes: {result:?}");
        assert_eq!(result.initial(FACTION_CITY), 0);
        assert!(result.alive(FACTION_ATTACKER) > 24, "there are only towers and watchmen: {result:?}");
        finish(sim, 10, 10);
    });
}

/// Whoever cuts the bridge before the siege would never lose the city.
#[test]
fn a_center_that_nobody_can_reach_is_not_the_objective() {
    with_city(|sim| {
        sim.set_garrison(0, 0, false, 0);
        let peace = sim.save().expect("save");
        begin(sim, LONG, 30, AI, AI, &army(2));
        let battle = info(sim);
        let center = (battle.objective_x, battle.objective_y);
        sim.load(&peace).expect("load");

        sim.dig_moat(center, 12);
        begin(sim, LONG, 30, AI, AI, &army(2));
        let battle = info(sim);
        let distance = (battle.objective_x - center.0).abs().max((battle.objective_y - center.1).abs());
        assert!(distance > 12, "{center:?} is behind the water: {battle:?}");
        let result = fight(sim);
        assert_eq!((result.winner, result.reason), (2, CAPTURED));
        finish(sim, 10, 10);
    });
}

#[test]
fn a_city_that_cuts_itself_off_loses_its_road() {
    with_city(|sim| {
        sim.set_garrison(0, 0, false, 0);
        let [entry, _] = sim.map_points();
        for distance in [10, 6, 2] {
            sim.dig_moat(entry, distance);
        }
        begin(sim, LONG, 30, AI, AI, &army(1));
        let battle = info(sim);
        assert_eq!((battle.objective_x, battle.objective_y), entry);
        let result = fight(sim);
        assert_eq!((result.winner, result.reason), (2, CAPTURED));
    });
}

/// The invaders come in by the road, get to the center, and can go back. CLAUDIUS_TEST_LANDS tries more seeds of each kind.
#[test]
fn every_kind_of_land_can_be_besieged() {
    let seeds: i32 = std::env::var("CLAUDIUS_TEST_LANDS").map_or(2, |n| n.parse().expect("a number"));
    with_city(move |sim| {
        for kind in land_kinds() {
            let (mut slowest, mut farthest) = (0, 0);
            for seed in 1..=seeds {
                let land = format!("land:{kind}");
                let what = format!("{land} {seed}");
                let stats = sim.new_populated_city(Path::new(&land), "", seed as u32, 5).expect("city");
                assert!(sim.summary().expect("summary").population > 300, "{what}: {stats:?}");
                assert_eq!(sim.set_garrison(5, 16, true, 80), 5);
                let peace = sim.save().expect("save");
                // this city closes some of its forts, and some of its bridges, with buildings
                let forts: Vec<i32> = legions_of(sim, FACTION_CITY).iter().map(|l| l.formation_id).collect();
                let leaves = |sim: &mut Sim, (march, &id): (usize, &i32)| dispatch(sim, march as i32 + 1, id)[1] >= 15;
                assert!(
                    forts.iter().enumerate().any(|fort| leaves(sim, fort)),
                    "{what}: no legion of the city goes away"
                );

                sim.load(&peace).expect("load");
                sim.set_garrison(0, 0, false, 0);
                let [entry, _] = sim.map_points();
                begin(sim, LONG, 30, AI, AI, &army(3));
                let battle = info(sim);
                let distance = (battle.objective_x - entry.0).abs().max((battle.objective_y - entry.1).abs());
                let result = fight(sim);
                assert_eq!((result.winner, result.reason), (2, CAPTURED), "{what}: {battle:?} {result:?}");
                finish(sim, 10, 10);

                sim.load(&peace).expect("load");
                sim.set_garrison(0, 0, false, 0);
                begin(sim, LONG, 30, HUMAN, HUMAN, &army(3));
                let ids: Vec<i32> = legions_of(sim, FACTION_ATTACKER).iter().map(|l| l.formation_id).collect();
                for id in ids {
                    // the exact place may have a building
                    let _ = attacker(
                        sim,
                        MOVE,
                        &[id, (entry.0 + battle.objective_x) / 2, (entry.1 + battle.objective_y) / 2],
                    );
                }
                run(sim, 600);
                attacker(sim, RETREAT_ALL, &[]).expect("all go back");
                let back = fight(sim);
                assert_eq!((back.winner, back.reason), (1, RETREATED), "{what}: {back:?}");
                assert!(back.alive(FACTION_ATTACKER) > 24, "{what}: they left alive: {back:?}");
                finish(sim, 100, 100);
                slowest = slowest.max(result.ticks);
                farthest = farthest.max(distance);
            }
            println!("land:{kind}: the center is up to {farthest} tiles away and taken in {} s", slowest / 20);
        }
    });
}

#[test]
fn the_city_wins_by_defeating_the_attackers() {
    with_city(|sim| {
        garrison(sim, 5, 16);
        // nobody orders them to go back
        begin(sim, LONG, 30, AI, HUMAN, &army(1));
        let result = fight(sim);
        // fewer than four do not come back after they broke: they may get away
        let alive = result.alive(FACTION_ATTACKER);
        assert_eq!((result.winner, result.reason), (1, if alive > 0 { RETREATED } else { DEFEATED }));
        assert!(alive < 4, "{result:?}");
        assert!(result.alive(FACTION_CITY) > 50);
        let events = finish(sim, 100, 100);
        assert_eq!(events.len(), 1, "the city won, so nothing is taken: {events:?}");
    });
}

#[test]
fn the_attacker_may_retreat() {
    with_city(|sim| {
        garrison(sim, 1, 4);
        begin(sim, LONG, 30, HUMAN, HUMAN, &army(3));
        run(sim, 60);
        let ids: Vec<i32> = legions_of(sim, FACTION_ATTACKER).iter().map(|l| l.formation_id).collect();
        attacker(sim, RETURN, &[ids[0]]).expect("one goes back");
        assert_eq!(attacker(sim, MOVE, &[ids[0], 40, 40]), Err(SimError::Rejected), "it is leaving");
        run(sim, 60);
        assert!(info(sim).is_fighting != 0);
        attacker(sim, RETREAT_ALL, &[]).expect("all go back");
        let result = fight(sim);
        assert_eq!((result.winner, result.reason), (1, RETREATED));
        assert!(result.alive(FACTION_ATTACKER) > 40, "they left alive: {result:?}");
        assert!(finish(sim, 100, 100).len() == 1);
    });
}

#[test]
fn time_runs_out() {
    with_city(|sim| {
        garrison(sim, 2, 16);
        begin(sim, 700, 30, HUMAN, HUMAN, &army(2));
        let result = fight(sim);
        assert_eq!((result.winner, result.reason, result.ticks), (1, TIMEOUT, 700));
        assert!(result.alive(FACTION_ATTACKER) > 4 && result.alive(FACTION_CITY) > 4, "{result:?}");
        assert_eq!(finish(sim, 100, 100).len(), 1);
    });
}

#[test]
fn everybody_dies_in_the_same_tick() {
    with_city(|sim| {
        garrison(sim, 2, 16);
        begin(sim, LONG, 30, AI, AI, &army(2));
        run(sim, 100);
        assert!(sim.kill_soldiers(true) > 0 && sim.kill_soldiers(false) > 0);
        let result = fight(sim);
        assert_eq!((result.winner, result.reason), (1, DEFEATED), "the city stands");
        assert_eq!((result.alive(FACTION_ATTACKER), result.alive(FACTION_CITY)), (0, 0));
        finish(sim, 100, 100);
        run(sim, 1_000);
    });
}

#[test]
fn a_battle_without_attackers_ends() {
    with_city(|sim| {
        garrison(sim, 2, 16);
        begin(sim, LONG, 30, AI, AI, &Vec::new());
        assert_eq!(info(sim).is_fighting, 0);
        let result = fight(sim);
        assert_eq!((result.winner, result.reason), (1, DEFEATED));
        assert_eq!(result.legions.len(), 2);
        finish(sim, 100, 100);

        // or the server gives up before
        system(sim, BEGIN, &[78, 0, LONG, 30, AI, AI]).expect("begin");
        assert_eq!(system(sim, FINISH, &[77, 1, 0, 0]), Err(SimError::NotAllowed), "another battle");
        system(sim, FINISH, &[78, 0, 50, 50]).expect("finish");
        assert_eq!(of_kind(&poll(sim), FINISHED), [[78, 0]]);
        assert!(sim.battle().is_none());

        // or it never knew of the battle
        system(sim, FINISH, &[79, 0, 50, 50]).expect("finish");
        let events = poll(sim);
        assert_eq!(events.len(), 1);
        assert_eq!(system(sim, FINISH, &[79, 0, 50, 50]), Err(SimError::DuplicateRef));
        assert!(poll(sim).is_empty());
    });
}

#[test]
fn battles_refuse_what_makes_no_sense() {
    with_city(|sim| {
        garrison(sim, 1, 16);
        for args in [
            [0, 0, LONG, 30, 1, 1],
            [5, 0, 0, 30, 1, 1],
            [5, 0, -1, 30, 1, 1],
            [5, 0, i32::MAX, 30, 1, 1],
            [5, 0, LONG, -1, 1, 1],
            [5, 0, LONG, 101, 1, 1],
            [5, 0, LONG, 30, 2, 1],
            [5, 0, LONG, 30, 1, -1],
        ] {
            assert_eq!(system(sim, BEGIN, &args), Err(SimError::BadArgs), "{args:?}");
        }
        assert_eq!(system(sim, ADD_LEGION, &[BATTLE, 0, 0, 13, 16, 16, 80, 1]), Err(SimError::BadArgs), "no battle");
        assert_eq!(system(sim, CONTROL, &[1, 1]), Err(SimError::NotAllowed));
        begin(sim, LONG, 30, HUMAN, HUMAN, &army(1));
        assert_eq!(system(sim, BEGIN, &[BATTLE, 0, LONG, 30, 1, 1]), Err(SimError::DuplicateRef));
        assert_eq!(system(sim, BEGIN, &[6, 0, LONG, 30, 1, 1]), Err(SimError::NotAllowed));
        for args in [
            [76, 0, 1, 13, 16, 16, 80, 1],
            [BATTLE, 0, -1, 13, 16, 16, 80, 1],
            [BATTLE, 0, 1, 0, 16, 16, 80, 1],
            [BATTLE, 0, 1, 43, 16, 16, 80, 1],
            [BATTLE, 0, 1, -5, 16, 16, 80, 1],
            [BATTLE, 0, 1, 13, 0, 16, 80, 1],
            [BATTLE, 0, 1, 13, 17, 17, 80, 1],
            [BATTLE, 0, 1, 13, 9, 8, 80, 1],
            [BATTLE, 0, 1, 13, 16, 16, 101, 1],
            [BATTLE, 0, 1, 13, 16, 16, -1, 1],
            [BATTLE, 0, 1, 13, 16, 16, 80, 2],
        ] {
            assert_eq!(system(sim, ADD_LEGION, &args), Err(SimError::BadArgs), "{args:?}");
        }
        assert_eq!(system(sim, ADD_LEGION, &[BATTLE, 0, 0, 13, 16, 16, 80, 1]), Err(SimError::DuplicateRef));
        assert_eq!(system(sim, FINISH, &[BATTLE, 0, 10, 10]), Err(SimError::NotAllowed), "they are still fighting");
        for args in [[3, 1], [0, 1], [1, 2], [2, -1]] {
            assert_eq!(system(sim, CONTROL, &args), Err(SimError::BadArgs), "{args:?}");
        }
        assert_eq!(legions_of(sim, FACTION_ATTACKER).len(), 1);
        // up to twelve legions
        for slot in 1..12 {
            let kind = [LEGIONARY, JAVELIN, MOUNTED, INFANTRY, ARCHER][slot as usize % 5];
            system(sim, ADD_LEGION, &[BATTLE, 0, slot, kind, 16, 16, 80, 1]).expect("add legion");
        }
        assert_eq!(system(sim, ADD_LEGION, &[BATTLE, 0, 12, 13, 16, 16, 80, 1]), Err(SimError::Rejected));
        let invaders = legions_of(sim, FACTION_ATTACKER);
        assert_eq!(invaders.len(), 12);
        assert!(invaders.iter().all(|l| l.alive == 16));
        assert_eq!(sim.battle_legions(FACTION_ATTACKER).len(), 12);
        attacker(sim, RETREAT_ALL, &[]).expect("retreat");
        assert!(fight(sim).alive(FACTION_ATTACKER) > 11 * 16);
        assert_eq!(system(sim, ADD_LEGION, &[BATTLE, 0, 13, 13, 16, 16, 80, 1]), Err(SimError::Rejected));
        finish(sim, 0, 0);
    });
}

#[test]
fn everybody_commands_only_their_own() {
    with_city(|sim| {
        let ours = garrison(sim, 2, 16);
        begin(sim, LONG, 30, HUMAN, HUMAN, &army(2));
        let theirs = legions_of(sim, FACTION_ATTACKER)[0];
        let (x, y) = (theirs.x, theirs.y);
        for kind in [MOVE, LAYOUT, RETURN, RALLY] {
            let args = |id: i32| match kind {
                MOVE => vec![id, x, y],
                LAYOUT => vec![id, DOUBLE_LINE],
                RETURN => vec![id],
                _ => vec![id, x, y, DOUBLE_LINE],
            };
            assert_eq!(attacker(sim, kind, &args(ours)), Err(SimError::NotAllowed), "{kind:#x}");
            assert_eq!(city(sim, kind, &args(theirs.formation_id)), Err(SimError::NotAllowed), "{kind:#x}");
        }
        assert_eq!(attacker(sim, RALLY, &[theirs.formation_id, x, y, 1]), Err(SimError::NotAllowed));
        assert_eq!(city(sim, RETREAT_ALL, &[]), Err(SimError::NotAllowed));
        attacker(sim, LAYOUT, &[theirs.formation_id, COLUMN]).expect("layout");
        assert_eq!(legion(sim, theirs.formation_id).layout, COLUMN);
        for (x, y) in [(-1, 0), (0, -5), (10_000, 10), (i32::MIN, i32::MAX), (161, 161)] {
            assert_eq!(attacker(sim, MOVE, &[theirs.formation_id, x, y]), Err(SimError::BadArgs), "{x} {y}");
        }
        attacker(sim, RETREAT_ALL, &[]).expect("retreat");
        fight(sim);
        assert!(attacker(sim, MOVE, &[theirs.formation_id, x, y]).is_err(), "it is over");
        finish(sim, 0, 0);
    });
}

/// Standing where it was told to, by the first soldier.
fn is_near(l: &Legion, (x, y): (i32, i32), distance: i32) -> bool {
    (l.x - x).abs().max((l.y - y).abs()) <= distance
}

/// Legions of other governors are commanded by the one of the city, and reported apart.
#[test]
fn allies_fight_for_the_city() {
    with_city(|sim| {
        let ours = garrison(sim, 1, 16);
        begin(sim, LONG, 30, AI, AI, &army(2));
        let before = sim.summary().expect("summary").num_legions;
        add_allies(sim, 0, false, &army(2));
        assert_eq!(sim.summary().expect("summary").num_legions, before, "they are not of the city");
        let (battle, allies) = (info(sim), legions_of(sim, FACTION_ALLY));
        assert_eq!(allies.iter().map(|l| l.alive).collect::<Vec<_>>(), [16, 16]);
        for ally in &allies {
            assert!(is_near(ally, (battle.objective_x, battle.objective_y), 25), "{ally:?} {battle:?}");
            assert_eq!(ally.has_military_training, 1);
        }
        assert!(!is_near(&allies[0], (allies[1].x, allies[1].y), 3), "each one has its place: {allies:?}");
        assert_eq!(sim.battle_legions(FACTION_CITY).iter().map(|l| l.faction).collect::<Vec<_>>(), [1, 3, 3]);
        assert_eq!(sim.battle_legions(FACTION_ATTACKER).len(), 2);

        let result = fight(sim);
        assert_eq!(result.winner, 1, "three against two: {result:?}");
        let slots: Vec<_> = result.legions.iter().map(|l| (l.0, l.1)).collect();
        assert_eq!(slots, [(1, ours), (2, 0), (2, 1), (3, 0), (3, 1)]);
        assert_eq!((result.initial(FACTION_CITY), result.initial(FACTION_ALLY)), (16, 32));
        assert!(result.alive(FACTION_ALLY) > 0);
        finish(sim, 10, 10);
        assert_eq!(legions_of(sim, FACTION_ALLY).len(), 0);
        assert_eq!(legion(sim, ours).alive, result.alive(FACTION_CITY));
        run(sim, 2_000);
    });
}

/// How much a legion of an ally is worth is in the table of `battles --allies`.
#[test]
fn an_ally_can_save_a_city_without_soldiers() {
    let siege = |attackers: usize, allies: usize| {
        with_city(move |sim| {
            sim.set_garrison(0, 0, false, 0);
            begin(sim, LONG, 30, AI, AI, &army(attackers));
            add_allies(sim, 0, false, &army(allies));
            let result = fight(sim);
            finish(sim, 10, 10);
            result
        })
    };
    let saved = siege(1, 3);
    // some of a broken legion may get away
    assert!(saved.winner == 1 && saved.alive(FACTION_ATTACKER) < 8, "{saved:?}");
    let lost = siege(6, 1);
    assert_eq!((lost.winner, lost.reason), (2, CAPTURED), "help never makes a city fall earlier: {lost:?}");
}

#[test]
fn the_governor_commands_the_allies() {
    with_city(|sim| {
        garrison(sim, 1, 16);
        begin(sim, LONG, 30, HUMAN, HUMAN, &army(1));
        add_allies(sim, 0, false, &army(1));
        let ally = legions_of(sim, FACTION_ALLY)[0];
        let id = ally.formation_id;
        for faction in [FACTION_ATTACKER, FACTION_ALLY, 0] {
            for (kind, args) in [(MOVE, vec![id, ally.x, ally.y]), (LAYOUT, vec![id, COLUMN]), (RETURN, vec![id])] {
                assert_eq!(send(sim, faction, kind, &args), Err(SimError::NotAllowed), "{faction} {kind:#x}");
            }
        }
        // its place in a defence without the governor would be forgotten with the legion
        assert_eq!(city(sim, RALLY, &[id, ally.x, ally.y, DOUBLE_LINE]), Err(SimError::NotAllowed));
        city(sim, LAYOUT, &[id, COLUMN]).expect("layout");
        assert_eq!(legion(sim, id).layout, COLUMN);
        let place = move_away(sim, id);
        run(sim, 1_000);
        assert!(!is_near(&ally, place, 7));
        city(sim, RETURN, &[id]).expect("return");
        assert_eq!((legion(sim, id).x, legion(sim, id).y), (ally.x, ally.y), "back to its camp");
        run(sim, 1_000);
        assert_eq!(system(sim, DISPATCH, &[5, 9, id]), Ok(()));
        assert_eq!(of_kind(&poll(sim), DEPARTED)[0][4], 0, "it is not a legion that the city can send away");
        attacker(sim, RETREAT_ALL, &[]).expect("retreat");
        assert_eq!(fight(sim).alive(FACTION_ALLY), 16);
        finish(sim, 0, 0);
    });
}

/// They come by the road that does not lead to Rome, or they are in the city if there is no way in.
#[test]
fn allies_arrive_in_the_middle_of_a_siege() {
    for (map, is_closed) in [(SMALL, false), (BIG, false), (BIG, true)] {
        with_city_on(map, move |sim| {
            garrison(sim, 2, 16);
            begin(sim, LONG, 30, AI, AI, &army(4));
            run(sim, 3_000);
            let battle = info(sim);
            let heart = (battle.objective_x, battle.objective_y);
            if is_closed {
                sim.block_exit();
            }
            add_allies(sim, 7, true, &army(2));
            let [_, exit] = sim.map_points();
            for ally in legions_of(sim, FACTION_ALLY) {
                let (road, center) = (is_near(&ally, exit, 25), is_near(&ally, heart, 25));
                assert!(if is_closed { center } else { road || center }, "{map} {is_closed}: {ally:?}");
                assert!(road || is_closed || map == SMALL, "{map}: {ally:?} {exit:?}");
            }
            let result = fight(sim);
            assert_eq!(result.initial(FACTION_ALLY), 32);
            assert_eq!(system(sim, ADD_LEGION, &[BATTLE, 0, 9, 13, 16, 16, 80, 1, 3, 1]), Err(SimError::Rejected));
            finish(sim, 10, 10);
        });
    }
}

#[test]
fn allies_that_make_no_sense_are_refused() {
    with_city(|sim| {
        garrison(sim, 1, 16);
        let ally = |sim: &mut Sim, slot: i32| system(sim, ADD_LEGION, &[BATTLE, 0, slot, 13, 16, 16, 80, 1, 3, 0]);
        assert_eq!(ally(sim, 0), Err(SimError::BadArgs), "no battle");
        begin(sim, LONG, 30, HUMAN, HUMAN, &army(1));
        for (faction, by_road) in [(0, 0), (1, 0), (4, 0), (-1, 0), (i32::MAX, 0), (3, 2), (3, -1), (2, 5)] {
            let args = [BATTLE, 0, 5, 13, 16, 16, 80, 1, faction, by_road];
            assert_eq!(system(sim, ADD_LEGION, &args), Err(SimError::BadArgs), "{args:?}");
        }
        for slot in 0..12 {
            assert_eq!(ally(sim, slot), Ok(()), "the attacker has a slot {slot} as well");
        }
        assert_eq!(ally(sim, 3), Err(SimError::DuplicateRef));
        assert_eq!(ally(sim, 12), Err(SimError::Rejected), "up to twelve");
        assert_eq!(system(sim, ADD_LEGION, &[BATTLE, 0, 1, 13, 16, 16, 80, 1, 2, 0]), Ok(()), "another attacker");
        assert_eq!(sim.battle_legions(FACTION_CITY).len(), 13);
        attacker(sim, RETREAT_ALL, &[]).expect("retreat");
        assert_eq!(fight(sim).alive(FACTION_ALLY), 12 * 16);
        finish(sim, 0, 0);

        // the attackers never came
        system(sim, BEGIN, &[78, 0, LONG, 30, AI, AI]).expect("begin");
        assert_eq!(system(sim, ADD_LEGION, &[78, 0, 0, 13, 16, 16, 80, 1, 3, 0]), Ok(()));
        assert_eq!(info(sim).is_fighting, 0);
        assert_eq!(fight(sim).winner, 1);
        system(sim, FINISH, &[78, 0, 0, 0]).expect("finish");
        assert_eq!(sim.count_foreigners(), 0);
    });
}

/// Whoever gives the order is told that nobody can go there.
#[test]
fn an_order_to_a_place_without_a_way_is_refused() {
    with_city(|sim| {
        let id = garrison(sim, 1, 16);
        move_away(sim, id);
        run(sim, 1_500);
        let (before, hash) = (legion(sim, id), sim.hash());
        let [entry, _] = sim.map_points();
        let island = (entry.0, entry.1);
        for distance in [3, 1] {
            sim.dig_moat(island, distance);
        }
        assert_ne!(sim.hash(), hash);
        assert_eq!(city(sim, MOVE, &[id, island.0, island.1]), Err(SimError::Rejected));
        assert_eq!(legion(sim, id), before);
        move_away(sim, id);
    });
}

/// What a person would do: all together against the closest legion of the city, and then to the senate.
fn human_attack(sim: &mut Sim, tick: u32) {
    if !tick.is_multiple_of(40) {
        return;
    }
    let battle = info(sim);
    if battle.is_fighting == 0 {
        return;
    }
    let enemies: Vec<Legion> = legions_of(sim, FACTION_CITY).into_iter().filter(|l| l.alive > 0).collect();
    for l in legions_of(sim, FACTION_ATTACKER).iter().filter(|l| l.alive > 0) {
        let distance = |e: &&Legion| (e.x - l.x).abs().max((e.y - l.y).abs());
        let target = enemies.iter().min_by_key(distance).filter(|e| distance(e) < 25);
        let (x, y) = target.map_or((battle.objective_x + 3, battle.objective_y + 3), |e| (e.x, e.y));
        for i in 0..9 {
            if attacker(sim, MOVE, &[l.formation_id, x + i % 3, y + i / 3]).is_ok() {
                break;
            }
        }
    }
}

#[test]
fn a_human_against_the_computer() {
    with_city(|sim| {
        garrison(sim, 2, 16);
        begin(sim, LONG, 30, AI, HUMAN, &army(5));
        let result = fight_with(sim, human_attack);
        assert_eq!(result.winner, 2, "{result:?}");
        finish(sim, 10, 10);
    });
    // and nobody moves without an order when a human commands
    with_city(|sim| {
        garrison(sim, 2, 16);
        begin(sim, 1_000, 30, HUMAN, HUMAN, &army(2));
        run(sim, 300);
        let before: Vec<(i32, i32)> = sim.legions().iter().map(|l| (l.x, l.y)).collect();
        run(sim, 300);
        assert_eq!(before, sim.legions().iter().map(|l| (l.x, l.y)).collect::<Vec<_>>());
    });
}

/// An order of a human must not be changed by the computer that commanded before.
#[test]
fn the_command_changes_hands_in_the_middle() {
    with_city(|sim| {
        garrison(sim, 3, 16);
        begin(sim, LONG, 30, HUMAN, HUMAN, &army(4));
        let result = fight_with(sim, |sim, tick| {
            if tick > 0 && tick % 150 == 0 && info(sim).is_fighting != 0 {
                let is_ai = (tick / 150) as i32 % 2;
                system(sim, CONTROL, &[1, is_ai]).expect("control");
                system(sim, CONTROL, &[2, is_ai]).expect("control");
                assert_eq!((info(sim).city_control, info(sim).attacker_control), (is_ai, is_ai));
            }
            if (tick / 150) % 2 == 0 {
                human_attack(sim, tick);
            }
        });
        assert!(result.ticks < LONG as u32);
        finish(sim, 10, 10);
    });
}

/// Hashes of all the ticks of a whole battle and of the city after it, saving and loading every `reload` ticks.
/// With allies, another one comes in the middle.
fn hashes(sim: &mut Sim, reload: Option<u32>, human: bool, allies: i32) -> (Outcome, Vec<(u32, u64)>) {
    let mut list = Vec::new();
    let mut look = |sim: &mut Sim, tick: u32| {
        list.push((tick, sim.hash()));
        if reload.is_some_and(|n| tick % n == n - 1) {
            let hash = sim.hash();
            let saved = sim.save().expect("save");
            sim.load(&saved).expect("load");
            assert_eq!(sim.hash(), hash, "tick {tick}: the snapshot does not have everything");
        }
    };
    let result = fight_with(sim, |sim, tick| {
        look(sim, tick);
        if human {
            human_attack(sim, tick);
        }
        if allies > 0 && tick == 2_000 {
            add_allies(sim, allies, true, &army(1));
        }
    });
    for tick in 0..100 {
        look(sim, 100_000 + tick);
        sim.step();
    }
    finish(sim, 20, 20);
    for tick in 0..1_600 {
        look(sim, 200_000 + tick);
        sim.step();
        poll(sim);
    }
    (result, list)
}

fn assert_same_battle(expected: &(Outcome, Vec<(u32, u64)>), actual: &(Outcome, Vec<(u32, u64)>), what: &str) {
    for (a, b) in expected.1.iter().zip(&actual.1) {
        assert_eq!(a, b, "{what}: first difference (tick, hash)");
    }
    assert_eq!(expected, actual, "{what}");
}

/// The server and the clients that arrive later start from a snapshot: every tick must give the same city, whole.
fn check_reloading(
    map: &'static str,
    attackers: usize,
    defenders: i32,
    towers: Option<i32>,
    allies: usize,
    human: bool,
    reloads: &[u32],
) {
    let battle = |reload: Option<u32>| {
        with_city_on(map, move |sim| {
            garrison(sim, defenders, 16);
            if let Some(towers) = towers {
                sim.build_walls(14, towers, true).expect("walls");
            }
            begin(sim, LONG, 30, AI, if human { HUMAN } else { AI }, &army(attackers));
            if allies > 0 {
                add_allies(sim, 0, false, &army(allies));
            }
            hashes(sim, reload, human, allies as i32)
        })
    };
    let straight = battle(None);
    assert!(straight.0.ticks > 500, "too short to prove anything: {:?}", straight.0);
    assert_same_battle(&straight, &battle(None), "again");
    for &reload in reloads {
        assert_same_battle(&straight, &battle(Some(reload)), &format!("{map}, loading every {reload} ticks"));
    }
}

#[test]
fn a_battle_goes_on_the_same_after_saving_and_loading() {
    check_reloading(SMALL, 4, 3, None, 0, false, &[13, 333]);
}

#[test]
fn a_battle_with_walls_goes_on_the_same_after_saving_and_loading() {
    check_reloading(BIG, 4, 3, Some(8), 0, false, &[17, 333]);
}

#[test]
fn a_battle_with_allies_goes_on_the_same_after_saving_and_loading() {
    check_reloading(SMALL, 4, 2, None, 1, false, &[17, 333]);
    check_reloading(BIG, 4, 1, Some(4), 2, true, &[333]);
}

#[test]
fn a_battle_of_a_human_goes_on_the_same_after_saving_and_loading() {
    check_reloading(SMALL, 3, 4, None, 0, true, &[19, 50]);
}

/// Minutes. Run it when the state of the figures, the formations or the war changes: `cargo test --release -- --ignored`
#[test]
#[ignore = "takes minutes"]
fn a_battle_goes_on_the_same_loading_in_every_tick() {
    check_reloading(SMALL, 4, 3, None, 0, false, &[1]);
    check_reloading(BIG, 4, 3, Some(8), 0, false, &[1]);
    check_reloading(SMALL, 3, 4, None, 0, true, &[1]);
    check_reloading(SMALL, 4, 2, None, 1, false, &[1]);
}

#[test]
fn marches_go_on_the_same_after_saving_and_loading() {
    let marches = |reload: Option<u32>| {
        with_city(move |sim| {
            let id = garrison(sim, 3, 16);
            let mut hashes = Vec::new();
            let mut log = Vec::new();
            system(sim, DISPATCH, &[1, 9, id]).expect("dispatch");
            for tick in 0..3_000 {
                if tick == 1_200 {
                    system(sim, LEGION_RETURN, &[1, 9, id, 12, 55]).expect("return");
                }
                if reload.is_some_and(|n| tick % n == 0) {
                    let saved = sim.save().expect("save");
                    sim.load(&saved).expect("load");
                }
                sim.step();
                log.extend(poll(sim).iter().map(|e| (tick, e.kind, e.args)));
                hashes.push(sim.hash());
            }
            (hashes, log)
        })
    };
    let (hashes, log) = marches(None);
    assert_eq!(log.iter().map(|l| l.1).filter(|k| [DEPARTED, HOME].contains(k)).collect::<Vec<_>>(), [DEPARTED, HOME]);
    for reload in [5, 61] {
        let (other_hashes, other_log) = marches(Some(reload));
        assert_eq!(log, other_log);
        let first = hashes.iter().zip(&other_hashes).position(|(a, b)| a != b);
        assert_eq!(first, None, "first tick that differs, loading every {reload} ticks");
    }
}

#[test]
fn damage_has_a_limit() {
    for (cap, max_percent) in [(0, 0), (1, 1), (4, 4), (100, 100)] {
        with_city(move |sim| {
            garrison(sim, 3, 16);
            begin(sim, LONG, cap, AI, AI, &army(8));
            let result = fight(sim);
            assert!(result.before > 300, "{result:?}");
            assert!(result.destroyed * 100 <= result.before * max_percent, "limit {cap}: {result:?}");
            if cap == 100 {
                assert!(result.destroyed > result.before / 100, "this limit was not reached: {result:?}");
            }
            assert!(result.reason != TIMEOUT, "the limit does not protect the city from being conquered: {result:?}");
            finish(sim, 10, 10);
        });
    }
}

#[test]
fn loot_is_what_the_city_loses() {
    for (goods, money) in [(0, 0), (1, 1), (25, 25), (50, 10), (100, 100)] {
        with_city(move |sim| {
            garrison(sim, 1, 16);
            for resource in 1..22 {
                let _ = system(sim, IMPORT, &[resource, 5, resource, 3 + resource % 4, 0]);
            }
            begin(sim, LONG, 30, AI, AI, &army(4));
            assert_eq!(fight(sim).winner, 2);
            let before = sim.summary().expect("summary");
            let events = finish(sim, goods, money);
            let after = sim.summary().expect("summary");
            let loot = of_kind(&events, LOOT);
            for (i, taken) in loot.iter().enumerate() {
                assert_eq!(taken[..2], [BATTLE, 0]);
                assert!(taken[3] > 0, "{taken:?}");
                assert!(loot[..i].iter().all(|other| other[2] != taken[2]), "told twice: {taken:?}");
            }
            let taken = |resource: usize| loot.iter().find(|l| l[2] == resource as i32).map_or(0, |l| l[3]);
            assert_eq!(before.treasury - after.treasury, taken(0));
            assert!(before.treasury > 0);
            assert_eq!(taken(0), (i64::from(before.treasury) * i64::from(money) / 100) as i32);
            let mut kinds = 0;
            for resource in 1..before.resource_count as usize {
                assert_eq!(before.stored[resource] - after.stored[resource], taken(resource), "resource {resource}");
                assert!(after.stored[resource] >= 0);
                assert!(taken(resource) <= before.stored[resource] * goods / 100, "more than agreed of {resource}");
                kinds += i32::from(before.stored[resource] > 0);
            }
            assert!(kinds > 3, "an empty city proves nothing: {before:?}");
            assert_eq!(goods == 0 && money == 0, loot.is_empty());
        });
    }
}

#[test]
fn an_indebted_city_loses_no_money() {
    with_city(|sim| {
        sim.set_garrison(0, 0, false, 0);
        let treasury = sim.summary().expect("summary").treasury;
        system(sim, DEBIT, &[5, 5, 1_000_000]).expect("debit");
        system(sim, DEBIT, &[6, 5, treasury - 1_000_000]).expect("debit");
        begin(sim, LONG, 30, AI, AI, &army(2));
        assert_eq!(fight(sim).winner, 2);
        let before = sim.summary().expect("summary").treasury;
        let events = finish(sim, 0, 100);
        assert!(of_kind(&events, LOOT).iter().all(|l| l[3] > 0 && l[3] <= before.max(0)));
        assert_eq!(sim.summary().expect("summary").treasury, before.min(0));
    });
}

/// Three sieges in a row with everything that a city has, and then five years.
#[test]
fn the_city_lives_on_after_the_battle() {
    with_city(|sim| {
        for (i, attackers) in [2, 5, 8].into_iter().enumerate() {
            garrison(sim, 4, 16);
            let battle = 200 + i as i32;
            system(sim, BEGIN, &[battle, 3, LONG, 30, AI, AI]).expect("begin");
            for (slot, &(kind, alive, max, morale, training)) in army(attackers).iter().enumerate() {
                system(sim, ADD_LEGION, &[battle, 3, slot as i32, kind, alive, max, morale, training]).expect("add");
            }
            let year = sim.summary().expect("summary").year;
            fight(sim);
            assert_eq!(sim.summary().expect("summary").year, year);
            system(sim, FINISH, &[battle, 3, 20, 20]).expect("finish");
            assert_eq!(sim.count_foreigners(), 0);
            run(sim, 500);
        }
        let start = sim.stats();
        let first = sim.summary().expect("summary");
        for tick in 0..50_000 {
            sim.before_test_tick(false);
            sim.step();
            if tick % 5_000 == 0 {
                poll(sim);
                assert!(sim.stats().population > 100, "{:?}", sim.stats());
            }
        }
        let last = sim.summary().expect("summary");
        assert!(last.year >= first.year + 5);
        assert!(sim.stats().population > start.population / 2, "{start:?} {:?}", sim.stats());
        assert_eq!(sim.count_foreigners(), 0);
        // the barracks work again
        assert!(legions_of(sim, FACTION_CITY).iter().map(|l| l.alive).sum::<i32>() > 0);
        assert_eq!(system(sim, BEGIN, &[300, 3, LONG, 30, AI, AI]), Ok(()));
    });
}

/// Nothing of a siege is a matter of the calendar: no months, taxes, festivals, or invasions of the scenario.
#[test]
fn the_calendar_stops_during_a_siege() {
    with_city(|sim| {
        garrison(sim, 3, 16);
        let before = sim.summary().expect("summary");
        begin(sim, 3_000, 30, HUMAN, HUMAN, &army(2));
        run(sim, 2_900);
        let during = sim.summary().expect("summary");
        assert_eq!((before.year, before.month, before.day), (during.year, during.month, during.day));
        assert_eq!(before.treasury, during.treasury);
        // whoever was on the way to a house gets there
        assert!((during.population - before.population).abs() < 100, "{before:?} {during:?}");
        assert_eq!(during.in_battle, 1);
        assert_eq!(before.num_legions, during.num_legions, "the invaders are not of the city");
        assert_eq!(before.peace, during.peace);
        fight(sim);
        assert_eq!(sim.summary().expect("summary").in_battle, 1, "until it is finished");
        finish(sim, 0, 0);
        assert_eq!(sim.summary().expect("summary").in_battle, 0);
        run(sim, 800);
        let after = sim.summary().expect("summary");
        assert!((after.year, after.month) > (before.year, before.month));
    });
}

/// Cities founded before this version existed go on, also after another one that is under siege.
#[test]
fn cities_saved_before_there_were_wars_can_be_loaded() {
    with_city(|sim| {
        garrison(sim, 3, 16);
        // what debt.c has said about the taxes is of a later version: first without it
        let old = sim.save_without_war();
        sim.load(&old).expect("an old snapshot");
        let (hash, old) = (sim.hash(), sim.save_without_war());
        begin(sim, 3_000, 30, HUMAN, HUMAN, &army(2));
        run(sim, 200);
        sim.load(&old).expect("an old snapshot");
        assert_eq!(sim.hash(), hash);
        assert_eq!(sim.summary().expect("summary").in_battle, 0);
        begin(sim, 3_000, 30, AI, AI, &army(2));
        fight(sim);
        finish(sim, 0, 0);
    });
}

/// A siege may be going on when the server gets the version with the longer ones. It ends with the rules of now.
#[test]
fn a_siege_saved_by_an_older_version_goes_on() {
    let sieges = [
        (SMALL, None, 0, true),
        (SMALL, None, 1_500, true),
        (BIG, Some(8), 2_500, true),
        (SMALL, None, 0, false),
        (SMALL, None, 1_500, false),
    ];
    for (map, towers, ticks, without_siege) in sieges {
        with_city_on(map, move |sim| {
            garrison(sim, 3, 16);
            if let Some(towers) = towers {
                sim.build_walls(14, towers, true).expect("walls");
            }
            // nothing is lost in peace
            let old_save = if without_siege { Sim::save_without_siege } else { Sim::save_without_tactics };
            let (hash, old) = (sim.hash(), old_save(sim));
            assert!(old.len() < sim.save().expect("save").len());
            sim.load(&old).expect("an old snapshot");
            assert_eq!(sim.hash(), hash, "in peace the new part of the state is empty");

            begin(sim, 18_000, 30, AI, AI, &army(4));
            run(sim, ticks);
            let (before, legions, old) = (info(sim), sim.legions(), old_save(sim));
            let end = |sim: &mut Sim| {
                sim.load(&old).expect("an old snapshot");
                let after = info(sim);
                assert_eq!((after.is_fighting, after.ticks_left), (1, before.ticks_left), "the same siege");
                assert_eq!(sim.legions(), legions);
                // and those who help can still come to it
                add_allies(sim, 0, true, &army(1));
                let result = fight(sim);
                assert_eq!(result.initial(FACTION_ALLY), 16);
                let events = finish(sim, 10, 10);
                run(sim, 500);
                (result, events, sim.hash())
            };
            let first = end(sim);
            assert!(first == end(sim), "{map}: the same end every time");
            // what is saved now is whole
            let (hash, saved) = (sim.hash(), sim.save().expect("save"));
            sim.load(&saved).expect("load");
            assert_eq!(sim.hash(), hash);
        });
    }
}

/// What the players are told that the battle is about.
#[test]
fn a_siege_goes_through_its_stages() {
    const APPROACH: i32 = 0;
    const BREACH: i32 = 1;
    const STREETS: i32 = 2;
    const HEART: i32 = 3;
    let stages = |towers: Option<i32>| {
        with_city_on(BIG, move |sim| {
            sim.set_garrison(0, 0, false, 0);
            if let Some(towers) = towers {
                sim.build_walls(14, towers, false).expect("walls");
            }
            begin(sim, LONG, 30, AI, AI, &army(4));
            let mut first_ticks: Vec<(i32, u32)> = Vec::new();
            let mut is_wall_known = false;
            let result = fight_with(sim, |sim, tick| {
                let battle = info(sim);
                if battle.is_fighting != 0 && first_ticks.last().is_none_or(|last| last.0 != battle.stage) {
                    first_ticks.push((battle.stage, tick));
                }
                is_wall_known |= battle.stage == BREACH && battle.wall_x > 0;
            });
            assert_eq!((result.winner, result.reason), (2, CAPTURED), "{first_ticks:?}");
            finish(sim, 10, 10);
            (first_ticks, is_wall_known)
        })
    };
    let names = |list: &[(i32, u32)]| list.iter().map(|s| s.0).collect::<Vec<_>>();
    let (open, _) = stages(None);
    assert!(!names(&open).contains(&BREACH), "there are no walls: {open:?}");
    assert_eq!((open[0].0, open.last().expect("a stage").0), (APPROACH, HEART), "{open:?}");
    let (closed, is_wall_known) = stages(Some(4));
    assert!(is_wall_known, "the map shows where they dig");
    let start = |stage: i32| closed.iter().find(|s| s.0 == stage).unwrap_or_else(|| panic!("{stage}: {closed:?}")).1;
    assert!(start(APPROACH) < start(BREACH) && start(BREACH) < start(HEART), "{closed:?}");
    let inside = closed.iter().find(|s| s.0 == STREETS || s.0 == HEART).expect("inside").1;
    assert!(inside - start(BREACH) > 600, "a wall holds for more than half a minute: {closed:?}");
}

/// A fort may be beside the camp. Its legion fights when the siege begins to be fought, not before anybody knows of it.
#[test]
fn nobody_can_fight_in_the_first_minute() {
    with_city(|sim| {
        garrison(sim, 1, 16);
        begin(sim, LONG, 30, HUMAN, HUMAN, &army(4));
        let victim = legions_of(sim, FACTION_CITY).into_iter().find(|l| l.alive > 0).expect("legion");
        let closest =
            legions_of(sim, FACTION_ATTACKER).iter().map(|l| (l.x - victim.x).abs().max((l.y - victim.y).abs())).min();
        assert!(closest < Some(8), "the fort of this city is beside the camp: {closest:?}");
        assert_eq!(info(sim).truce_ticks_left, 1_200);
        for l in legions_of(sim, FACTION_ATTACKER) {
            let _ = attacker(sim, LAYOUT, &[l.formation_id, MOP_UP]);
        }
        run(sim, 1_199);
        assert_eq!((info(sim).truce_ticks_left, info(sim).stage), (1, 0));
        let is_intact = |sim: &mut Sim| sim.legions().iter().filter(|l| l.alive > 0).all(|l| l.alive == 16);
        assert!(is_intact(sim), "{:?}", sim.legions());
        run(sim, 1_200);
        assert_eq!(info(sim).truce_ticks_left, 0);
        assert!(!is_intact(sim), "now they do: {:?}", sim.legions());
    });
}

/// The first minute belongs to the players: time to look at the city and to give the first orders.
#[test]
fn the_computer_does_not_attack_in_the_first_minute() {
    with_city(|sim| {
        garrison(sim, 3, 16);
        begin(sim, LONG, 30, HUMAN, AI, &army(3));
        run(sim, 100);
        let camp = legions_of(sim, FACTION_ATTACKER);
        run(sim, 1_000);
        for (before, after) in camp.iter().zip(legions_of(sim, FACTION_ATTACKER)) {
            let distance = (before.x - after.x).abs().max((before.y - after.y).abs());
            assert!(distance <= 8, "{before:?} {after:?}");
        }
        let result = fight(sim);
        assert!(result.ticks > 3_000, "{result:?}");
    });
}

/// A legion that breaks is not lost: it runs, nobody can command it, and it comes back while there is a siege.
#[test]
fn broken_legions_rally() {
    with_city(|sim| {
        garrison(sim, 3, 16);
        begin(sim, LONG, 30, AI, AI, &army(4));
        let mut broken_since: HashMap<i32, u32> = HashMap::new();
        let (mut refused, mut rallied) = (0, 0);
        let result = fight_with(sim, |sim, tick| {
            if info(sim).is_fighting == 0 {
                return;
            }
            for faction in [FACTION_CITY, FACTION_ATTACKER] {
                for l in sim.battle_legions(faction).iter().filter(|l| l.alive > 0 && l.is_retreating == 0) {
                    if l.is_broken != 0 {
                        if let std::collections::hash_map::Entry::Vacant(entry) = broken_since.entry(l.formation_id) {
                            entry.insert(tick);
                            let at = legion(sim, l.formation_id);
                            // whose turn it is to command does not matter for this
                            let order = send(sim, faction, MOVE, &[l.formation_id, at.x, at.y]);
                            assert!(order.is_err(), "{l:?}: {order:?}");
                            refused += i32::from(order == Err(SimError::Rejected));
                        }
                    } else if let Some(since) = broken_since.remove(&l.formation_id) {
                        assert!(l.alive >= 4, "too few to come back: {l:?}");
                        assert!(tick - since >= 100, "not at once: {l:?}");
                        rallied += 1;
                    }
                }
            }
        });
        assert!(refused > 0 && rallied > 0, "{refused} {rallied} {result:?}");
        finish(sim, 10, 10);
    });
}

/// The numbers of the balance are measured by `examples/battles.rs`. This only says that a fair fight is not over at once.
#[test]
fn a_fair_fight_takes_minutes() {
    const MINUTE: u32 = 1_200;
    for (map, towers) in [(SMALL, None), (BIG, Some(8))] {
        with_city_on(map, move |sim| {
            garrison(sim, 3, 16);
            if let Some(towers) = towers {
                sim.build_walls(14, towers, true).expect("walls");
            }
            begin(sim, LONG, 30, AI, AI, &army(3));
            let result = fight(sim);
            assert!((4 * MINUTE..=20 * MINUTE).contains(&result.ticks), "{map}: {result:?}");
            let winner = result.winner as u8;
            assert!(result.alive(winner) * 4 >= result.initial(winner), "{map}: a victory is worth it: {result:?}");
        });
    }
}

/// The orders to defend the city are only in the state of the war, so this is what says if the hash covers it.
#[test]
fn the_hash_covers_the_war() {
    with_city(|sim| {
        let id = garrison(sim, 1, 16);
        let mut hashes = vec![sim.hash()];
        let point = legion(sim, id);
        city(sim, DOCTRINE, &[2]).expect("doctrine");
        hashes.push(sim.hash());
        city(sim, RALLY, &[id, point.x, point.y, DOUBLE_LINE]).expect("rally");
        hashes.push(sim.hash());
        assert!(sim.hash_report().lines().any(|line| line.starts_with("war ")), "{}", sim.hash_report());
        assert!(hashes[0] != hashes[1] && hashes[1] != hashes[2], "{hashes:x?}");
    });
}

/// Otherwise the calendar of a single player city opened after that would not move.
#[test]
fn whoever_leaves_a_siege_leaves_the_war() {
    with_city(|sim| {
        garrison(sim, 3, 16);
        begin(sim, 3_000, 30, HUMAN, HUMAN, &army(2));
        run(sim, 200);
        assert_eq!(sim.summary().expect("summary").in_battle, 1);
        assert_eq!(sim.leave_online_game_as_attacker(), (false, 1));
    });
}

fn next(random: &mut u64) -> u64 {
    *random ^= *random << 13;
    *random ^= *random >> 7;
    *random ^= *random << 17;
    *random >> 16
}

/// Any order from anybody at any moment. Whatever happens, battles end once, and FINISH leaves a clean city.
#[test]
fn the_server_knows_the_numbers_of_the_fights() {
    let config = include_str!("../../../config/world.toml");
    for (id, (name, min, max)) in (0..).zip(claudius_protocol::WAR_NUMBERS) {
        let (known, values) = describe_war_number(id).expect("a number of the engine");
        assert_eq!((&known[..], &values[1..]), (name, &[min, max][..]));
        let line = format!("#: {name} = {}", values[0]);
        assert!(
            config.lines().any(|l| l.split('#').nth(1).is_some_and(|l| format!("#{}", l.trim_end()) == line)),
            "{line}"
        );
    }
    assert_eq!(describe_war_number(claudius_protocol::WAR_NUMBERS.len() as i32), None);
}

#[test]
fn a_battle_has_the_numbers_that_the_server_tells() {
    const TRUCE: i32 = 0;
    const SPEED: i32 = 1;
    const TO_CITY: i32 = 3;
    let battle = |numbers: &'static [[i32; 2]]| {
        with_city(move |sim| {
            garrison(sim, 2, 16);
            begin_with(sim, [LONG, 20, AI, AI], numbers, &army(2));
            run(sim, 1);
            let ticks = info(sim).truce_ticks_left;
            // it goes on with them after loading, and everybody else sees the same
            let saved = sim.save().expect("save");
            let first = fight(sim);
            sim.load(&saved).expect("load");
            assert_eq!(fight(sim), first);
            (ticks, first)
        })
    };
    let usual = battle(&[]);
    assert_eq!(usual.0, 1_199);
    assert_eq!(battle(&[[TRUCE, 1_200], [SPEED, 55]]), usual, "to tell the usual ones changes nothing");
    let without_truce = battle(&[[TRUCE, 0]]);
    assert_eq!(without_truce.0, 0);
    let easy = battle(&[[TO_CITY, 1_000]]);
    assert!(easy.1.ticks < usual.1.ticks, "the city falls sooner: {easy:?} {usual:?}");

    with_city(|sim| {
        garrison(sim, 1, 16);
        assert_eq!(system(sim, NUMBERS, &[1, 7, TRUCE, 0]), Err(SimError::NotAllowed), "there is no battle");
        system(sim, BEGIN, &[1, 7, LONG, 20, AI, AI]).expect("begin");
        assert_eq!(system(sim, NUMBERS, &[2, 7, TRUCE, 0]), Err(SimError::NotAllowed), "of another battle");
        for wrong in
            [&[1, 7][..], &[1, 7, TRUCE], &[1, 7, TRUCE, -1], &[1, 7, SPEED, 101], &[1, 7, -1, 5], &[1, 7, 99, 5]]
        {
            assert_eq!(system(sim, NUMBERS, wrong), Err(SimError::BadArgs), "{wrong:?}");
        }
        assert_eq!(system(sim, NUMBERS, &[1, 7, TRUCE, 100, SPEED, 0]), Err(SimError::BadArgs));
        let hash = sim.hash();
        system(sim, NUMBERS, &[1, 7, SPEED, 60]).expect("one more");
        assert_ne!(sim.hash(), hash);
        system(sim, ADD_LEGION, &[1, 7, 0, LEGIONARY, 16, 16, 80, 1]).expect("a legion");
        assert_eq!(system(sim, NUMBERS, &[1, 7, SPEED, 70]), Err(SimError::NotAllowed), "it has begun");
        run(sim, 1);
        assert_eq!(info(sim).truce_ticks_left, 1_199, "all of an input or nothing");
    });
}

/// Three legions of the city stand in line in the middle of it. For each one that fights with some of its soldiers it calls
/// `test` with the legion, what it is doing and a place where it can go, and then everything goes on as if nothing had happened.
fn in_each_fight(sim: &mut Sim, mut test: impl FnMut(&mut Sim, i32, Whereabouts, [i32; 2])) {
    garrison(sim, 3, 16);
    let ids: Vec<i32> = legions_of(sim, FACTION_CITY).iter().filter(|l| l.alive > 0).map(|l| l.formation_id).collect();
    begin(sim, LONG, 20, HUMAN, AI, &army(4));
    run(sim, 1);
    let battle = info(sim);
    let find = |sim: &mut Sim, id: i32, x: i32, y: i32, size: i32| {
        let mut places = (0..size * size).map(|n| [x + n % size - size / 2, y + n / size - size / 2]);
        places.find(|&[x, y]| city(sim, MOVE, &[id, x, y]).is_ok())
    };
    for (i, &id) in (0..).zip(&ids) {
        find(sim, id, battle.objective_x + 5 + 4 * i, battle.objective_y + 5, 20).expect("a place in the city");
    }
    let mut cases = 0;
    while cases < 20 && info(sim).is_fighting != 0 {
        run(sim, 50);
        for &id in &ids {
            let at = sim.look_at_legion(id);
            if at.fighting < 2 || at.standing < 4 {
                continue;
            }
            let saved = sim.save().expect("save");
            // where most of the legion has a place
            let far = (0..400).map(|n| [at.x + n % 20 * 2 - 20, at.y + n / 20 * 2 - 20]);
            let far = far.filter(|[x, y]| (12..=16).contains(&(at.x - x).abs().max((at.y - y).abs())));
            let mut count = |[x, y]: [i32; 2]| {
                if city(sim, MOVE, &[id, x, y]).is_err() {
                    return 0;
                }
                (0..45).filter(|n| city(sim, MOVE, &[id, x + n % 9 - 4, y + n / 9 - 2]).is_ok()).count()
            };
            let best = far.map(|place| (count(place), place)).max().filter(|(free, _)| *free >= 24);
            if let Some((_, place)) = best {
                sim.load(&saved).expect("load");
                test(sim, id, at, place);
                cases += 1;
            }
            sim.load(&saved).expect("load");
        }
    }
    assert!(cases >= 10, "only {cases} fights in line");
}

/// At the speed of a siege there are ticks without a step, and in them whoever stood still had already arrived.
#[test]
fn whoever_stands_behind_a_fight_obeys() {
    with_city(|sim| {
        in_each_fight(sim, |sim, id, before, [x, y]| {
            city(sim, MOVE, &[id, x, y]).expect("move");
            run(sim, 10);
            let after = sim.look_at_legion(id);
            assert_eq!(after.standing, 0, "{before:?} {after:?}");
        });
    });
}

/// For some there may be no way for a while, so this counts them all.
#[test]
fn whoever_fights_obeys_afterwards() {
    with_city(|sim| {
        let (mut standing, mut alive) = (0, 0);
        in_each_fight(sim, |sim, id, _, [x, y]| {
            city(sim, MOVE, &[id, x, y]).expect("move");
            for _ in 0..25 {
                run(sim, 10);
                let at = sim.look_at_legion(id);
                if (at.x - x).abs().max((at.y - y).abs()) > 6 {
                    standing += at.standing;
                    alive += at.alive;
                }
            }
        });
        assert!(standing * 50 < alive, "{standing} of {alive} stood still");
    });
}

/// A screen may send it again and again to be sure.
#[test]
fn the_same_order_again_changes_nothing() {
    with_city(|sim| {
        in_each_fight(sim, |sim, id, _, [x, y]| {
            let saved = sim.save().expect("save");
            // a withdrawal takes 100 ticks, and after it the same order would be another one
            for (order, most) in [(MOVE, 15), (WITHDRAW, 5)] {
                let mut results = Vec::new();
                for times in [1, most] {
                    sim.load(&saved).expect("load");
                    for time in 0..15 {
                        if time < times {
                            city(sim, order, &[id, x, y]).expect("an order");
                        }
                        run(sim, 20);
                    }
                    results.push((legion(sim, id).morale, sim.hash()));
                }
                assert_eq!(results[0], results[1], "order {order:#x} to {x}, {y}");
            }
        });
    });
}

/// The first legion of the attacker with soldiers in a fight.
fn wait_for_fight(sim: &mut Sim) -> i32 {
    for _ in 0..LONG {
        run(sim, 1);
        let ids: Vec<i32> = sim.battle_legions(FACTION_ATTACKER).iter().map(|l| l.formation_id).collect();
        if let Some(&id) = ids.iter().find(|&&id| sim.look_at_legion(id).fighting >= 6) {
            return id;
        }
    }
    panic!("nobody fights");
}

#[test]
fn a_legion_leaves_its_fight() {
    const NO_FIGHT: i32 = 1;
    const READY: i32 = 2;
    const GOES_ON: i32 = 3;
    const TOO_SOON: i32 = 4;
    with_city(|sim| {
        let own = garrison(sim, 2, 16);
        assert_eq!(sim.withdrawal(own).state, 0, "there is no battle");
        begin(sim, LONG, 20, AI, AI, &army(2));
        let id = legions_of(sim, FACTION_ATTACKER)[0].formation_id;
        assert_eq!(sim.withdrawal(id).state, NO_FIGHT);
        let (morale, camp) = (legion(sim, id).morale, sim.look_at_legion(id));
        attacker(sim, WITHDRAW, &[id, camp.x + 2, camp.y]).expect("a move as any other");
        assert_eq!((legion(sim, id).morale, sim.withdrawal(id).state), (morale, NO_FIGHT), "it is free");
        assert_eq!(city(sim, WITHDRAW, &[id, camp.x, camp.y]), Err(SimError::NotAllowed), "of somebody else");
        assert_eq!(attacker(sim, WITHDRAW, &[id, -1, 5]), Err(SimError::BadArgs));
        assert_eq!(attacker(sim, WITHDRAW, &[id, camp.x]), Err(SimError::BadArgs));

        let id = wait_for_fight(sim);
        system(sim, CONTROL, &[FACTION_ATTACKER.into(), HUMAN]).expect("control");
        let snapshot = sim.save().expect("save");
        let place = legion(sim, id);
        let fighting = |sim: &mut Sim, order: u16| {
            sim.load(&snapshot).expect("load");
            attacker(sim, LAYOUT, &[id, DOUBLE_LINE]).expect("layout");
            attacker(sim, order, &[id, camp.x, camp.y]).expect("order");
            let now = sim.look_at_legion(id).fighting;
            run(sim, 90);
            [now, sim.look_at_legion(id).fighting]
        };
        let [now, later] = fighting(sim, MOVE);
        assert!(now >= 6 && later >= 3, "an order to move does not take anybody out of a fight: {now} {later}");
        assert_eq!(fighting(sim, WITHDRAW), [0, 0]);

        sim.load(&snapshot).expect("load");
        let before = sim.withdrawal(id);
        assert_eq!((before.state, before.ticks_left, before.morale_cost), (READY, 0, 5));
        attacker(sim, WITHDRAW, &[id, camp.x, camp.y]).expect("withdraw");
        let after = sim.withdrawal(id);
        assert_eq!((after.state, after.ticks_left), (GOES_ON, 300));
        assert_eq!(legion(sim, id).morale, place.morale - 5);
        attacker(sim, WITHDRAW, &[id, camp.x + 1, camp.y]).expect("somewhere else");
        assert_eq!(legion(sim, id).morale, place.morale - 5, "it is one withdrawal");

        // back into the fight: it has to stay there for a while
        run(sim, 110);
        for _ in 0..150 {
            attacker(sim, LAYOUT, &[id, MOP_UP]).expect("layout");
            run(sim, 1);
            if sim.look_at_legion(id).fighting > 0 {
                break;
            }
        }
        assert_eq!(sim.withdrawal(id).state, TOO_SOON, "{:?}", sim.look_at_legion(id));
        assert_eq!(attacker(sim, WITHDRAW, &[id, camp.x, camp.y]), Err(SimError::Rejected));
        let ticks = sim.withdrawal(id).ticks_left;
        run(sim, ticks as u32);
        assert_ne!(sim.withdrawal(id).state, TOO_SOON);
    });
}

const HOLD: i32 = 1;

fn reload(sim: &mut Sim) {
    let saved = sim.save().expect("save");
    sim.load(&saved).expect("load");
}

#[test]
fn the_governor_chooses_what_his_legions_do_without_him() {
    with_city(|sim| {
        let id = garrison(sim, 3, 16);
        let ids: Vec<i32> =
            legions_of(sim, FACTION_CITY).iter().filter(|l| l.alive > 0).map(|l| l.formation_id).collect();
        assert_eq!((sim.stance(id).can_choose, sim.stance(id).stance, sim.stance(id).front), (1, 0, -1));
        for args in [vec![id], vec![id, 2], vec![id, -1], vec![id, 1, 1], vec![9999, 1]] {
            assert_eq!(city(sim, STANCE, &args), Err(SimError::BadArgs), "{args:?}");
        }
        assert_eq!(attacker(sim, STANCE, &[id, HOLD]), Err(SimError::NotAllowed));
        for &id in &ids[..2] {
            city(sim, STANCE, &[id, HOLD]).expect("a stance");
        }
        reload(sim);
        assert_eq!(ids.iter().map(|&id| sim.stance(id).stance).collect::<Vec<_>>(), [HOLD, HOLD, 0]);

        // what is chosen in a siege is for that siege
        begin(sim, LONG, 20, AI, AI, &army(1));
        assert_eq!(ids.iter().map(|&id| sim.stance(id).stance).collect::<Vec<_>>(), [HOLD, HOLD, 0]);
        city(sim, STANCE, &[id, 0]).expect("a stance");
        let theirs = legions_of(sim, FACTION_ATTACKER)[0].formation_id;
        assert_eq!((sim.stance(theirs).can_choose, sim.stance(theirs).stance), (1, 0));
        attacker(sim, STANCE, &[theirs, HOLD]).expect("a stance");
        assert_eq!(city(sim, STANCE, &[theirs, HOLD]), Err(SimError::NotAllowed));
        reload(sim);
        assert_eq!((sim.stance(id).stance, sim.stance(theirs).stance), (0, HOLD));
        fight(sim);
        finish(sim, 0, 0);
        assert_eq!(sim.stance(id).stance, HOLD, "the plan is still there");
        assert_eq!(sim.stance(theirs).can_choose, 0);

        city(sim, STANCE, &[id, 0]).expect("none again");
        assert_eq!(sim.stance(id).stance, 0);
        assert!(sim.delete_fort(ids[1]));
        run(sim, 100);
        assert_eq!(sim.stance(ids[1]).stance, 0);
        reload(sim);
    });
}

/// A legion of the city stands near the camp of two legions, which is in the south. Returns it, them and the place.
fn stand_near_camp(sim: &mut Sim, defender: i32, numbers: &[[i32; 2]]) -> (i32, Vec<Legion>, (i32, i32)) {
    garrison(sim, 1, 16);
    // nobody among them throws: whoever holds a place would go for somebody who does it alone
    begin_with(sim, [LONG, 20, defender, HUMAN], numbers, &vec![(INFANTRY, 16, 16, 90, 1); 2]);
    run(sim, 1);
    let id = legions_of(sim, FACTION_CITY).iter().find(|l| l.alive > 0).expect("a legion").formation_id;
    let enemies = legions_of(sim, FACTION_ATTACKER);
    let distance = |(x, y): (i32, i32)| enemies.iter().map(|l| (l.x - x).abs().max((l.y - y).abs())).min();
    let mut places = (0..6_400).map(|n| (n % 80, n / 80)).filter(|&place| distance(place) == Some(9));
    let place = places.find(|&(x, y)| city(sim, MOVE, &[id, x, y]).is_ok()).expect("a place near the camp");
    assert!(enemies.iter().all(|l| l.y - place.1 >= 9), "{place:?} {enemies:?}");
    (id, enemies, place)
}

#[test]
fn who_holds_a_place_stands_in_line_in_it() {
    const SOUTH: i32 = 4;
    for control in [AI, HUMAN] {
        with_city(move |sim| {
            let (id, _, place) = stand_near_camp(sim, control, &[]);
            if control == AI {
                city(sim, RALLY, &[id, place.0, place.1, DOUBLE_LINE]).expect("rally");
            } else {
                city(sim, LAYOUT, &[id, DOUBLE_LINE]).expect("layout");
            }
            city(sim, STANCE, &[id, HOLD]).expect("a stance");
            run(sim, 1_100);
            for tick in 0..1_000 {
                let (at, stance) = (sim.look_at_legion(id), sim.stance(id));
                let distance = (at.x - place.0).abs().max((at.y - place.1).abs());
                assert!(distance <= 5 && at.fighting == 0, "{tick}: {at:?}");
                assert_eq!((stance.action, stance.damage_in_line, stance.damage_behind_line), (0, 85, 125));
                assert!((stance.front - SOUTH).abs() <= 1, "{tick}: {stance:?}");
                run(sim, 1);
            }
            reload(sim);
            assert!(sim.stance(id).front >= 0);
            city(sim, STANCE, &[id, 0]).expect("none");
            assert_eq!(sim.stance(id).front, -1);
        });
    }
}

/// The same attack against the same legion, which holds its place, with other numbers.
#[test]
fn a_line_is_strong_in_front_and_weak_behind() {
    const IN_LINE_OF_CITY: i32 = 13;
    const BEHIND: i32 = 14;
    let alive = |numbers: &'static [[i32; 2]]| {
        with_city(|sim| {
            let (id, enemies, _) = stand_near_camp(sim, HUMAN, numbers);
            city(sim, LAYOUT, &[id, DOUBLE_LINE]).expect("layout");
            city(sim, STANCE, &[id, HOLD]).expect("a stance");
            run(sim, 1_200);
            for enemy in &enemies {
                attacker(sim, LAYOUT, &[enemy.formation_id, MOP_UP]).expect("they attack");
            }
            run(sim, 3_000);
            legion(sim, id).alive
        })
    };
    let usual = alive(&[[IN_LINE_OF_CITY, 100], [BEHIND, 100]]);
    let strong = alive(&[[IN_LINE_OF_CITY, 10], [BEHIND, 100]]);
    let weak = alive(&[[IN_LINE_OF_CITY, 100], [BEHIND, 500]]);
    assert!(strong > usual && usual > weak, "{strong} {usual} {weak}");
}

#[test]
fn hostile_orders() {
    for seed in 1..=6_u64 {
        with_city(move |sim| {
            let mut random = seed * 0x9e37_79b9;
            garrison(sim, 4, 16);
            let kinds = [
                MOVE,
                MOVE,
                MOVE,
                LAYOUT,
                LAYOUT,
                RETURN,
                RETREAT_ALL,
                RALLY,
                DOCTRINE,
                DISPATCH,
                DISPATCH,
                LEGION_RETURN,
                LEGION_RETURN,
                BEGIN,
                ADD_LEGION,
                ADD_LEGION,
                CONTROL,
                FINISH,
                SHIELD,
                WITHDRAW,
                WITHDRAW,
                STANCE,
                0x4008,
                NUMBERS,
                0x8108,
            ];
            let (mut begun, mut ended, mut accepted) = (0, 0, 0);
            let (mut asked, mut answered) = (0, 0);
            for tick in 0..12_000 {
                for _ in 0..next(&mut random) % 3 {
                    let kind = kinds[next(&mut random) as usize % kinds.len()];
                    if kind == RETREAT_ALL && !next(&mut random).is_multiple_of(50) {
                        continue;
                    }
                    let ids: Vec<i32> = sim.legions().iter().map(|l| l.formation_id).collect();
                    let mut args = [0; 10];
                    for (i, arg) in args.iter_mut().enumerate() {
                        *arg = match next(&mut random) % 12 {
                            0 => i32::MIN,
                            1 => i32::MAX,
                            2 => -1,
                            3 => next(&mut random) as i32,
                            4 => 0,
                            5..=7 => next(&mut random) as i32 % 4,
                            _ => next(&mut random) as i32 % 100,
                        };
                        if i == 0 && kind < 0x8000 && !next(&mut random).is_multiple_of(4) {
                            *arg = ids[next(&mut random) as usize % ids.len()];
                        }
                    }
                    let mut argc = next(&mut random) as usize % 11;
                    let (lo, small) = (next(&mut random) as i32 % 3 + 1, next(&mut random) as i32);
                    if !next(&mut random).is_multiple_of(4) {
                        // almost right
                        match kind {
                            DISPATCH => {
                                args[..3].copy_from_slice(&[tick, 1, ids[small as usize % ids.len()]]);
                                argc = 3;
                            }
                            LEGION_RETURN => {
                                args[..2].copy_from_slice(&[tick - small % 3_000, 1]);
                                args[2] = ids[small as usize % ids.len()];
                                argc = 5;
                            }
                            BEGIN => {
                                args[..6].copy_from_slice(&[
                                    tick,
                                    7,
                                    200 + small % 2_000,
                                    small % 40,
                                    small % 2,
                                    lo % 2,
                                ]);
                                argc = 6;
                            }
                            ADD_LEGION | FINISH => {
                                let battle = sim.battle().map_or(1, |b| b.battle_lo as i32);
                                args[..4].copy_from_slice(&[battle, 7, small % 20, 20]);
                                if kind == ADD_LEGION {
                                    let kind = [LEGIONARY, JAVELIN, MOUNTED, INFANTRY, ARCHER][small as usize % 5];
                                    args[3..8].copy_from_slice(&[kind, 1 + small % 16, 16, small % 101, small % 2]);
                                    args[8..].copy_from_slice(&[2 + lo % 2, small % 2]);
                                    argc = [8, 10, 10][lo as usize % 3];
                                } else {
                                    argc = 4;
                                }
                            }
                            MOVE | WITHDRAW => argc = 3,
                            NUMBERS => {
                                let battle = sim.battle().map_or(1, |b| b.battle_lo as i32);
                                args[..4].copy_from_slice(&[battle, 7, small % 17, small % 100]);
                                argc = 4;
                            }
                            LAYOUT => argc = 2,
                            STANCE => {
                                args[1] = small % 3;
                                argc = 2;
                            }
                            RETURN => argc = 1,
                            RALLY => argc = 4,
                            _ => {}
                        }
                    }
                    let faction = if kind >= 0x8000 { 0 } else { (next(&mut random) % 4) as u8 };
                    let result = send(sim, faction, kind, &args[..argc]);
                    accepted += i32::from(result.is_ok());
                    begun += i32::from(result.is_ok() && kind == BEGIN);
                    asked += i32::from(result.is_ok() && [DISPATCH, LEGION_RETURN].contains(&kind));
                    if result.is_ok() && kind == FINISH && sim.battle().is_none() {
                        assert_eq!(sim.count_foreigners(), 0);
                    }
                }
                sim.step();
                for event in poll(sim) {
                    ended += i32::from(event.kind == ENDED);
                    answered += i32::from([DEPARTED, HOME].contains(&event.kind));
                }
                if tick % 500 == 499 {
                    let hash = sim.hash();
                    let saved = sim.save().expect("save");
                    sim.load(&saved).expect("load");
                    assert_eq!(sim.hash(), hash, "seed {seed}, tick {tick}");
                }
            }
            if let Some(battle) = sim.battle() {
                if battle.is_fighting != 0 || battle.has_ended == 0 {
                    ended += of_kind(&run_until(sim, ENDED, 1_000_000), ENDED).len() as i32;
                }
                system(sim, FINISH, &[battle.battle_lo as i32, battle.battle_hi as i32, 50, 50]).expect("finish");
            }
            answered += run(sim, 2 * MAX_MARCH).iter().filter(|e| [DEPARTED, HOME].contains(&e.kind)).count() as i32;
            assert!(accepted > 1_000 && begun > 2, "seed {seed}: accepted {accepted}, battles {begun}");
            assert!(ended <= begun, "battles end once");
            assert_eq!(asked, answered, "every dispatch and return has one answer");
            assert_eq!(sim.count_foreigners(), 0);
        });
    }
}

/// The doctrine changes what the computer does with the same legions.
#[test]
fn doctrines_and_rally_points() {
    let positions = |doctrine: i32, rally: bool| {
        with_city_on(BIG, move |sim| {
            garrison(sim, 3, 16);
            sim.build_walls(14, 8, true).expect("walls");
            city(sim, DOCTRINE, &[doctrine]).expect("doctrine");
            let ids: Vec<i32> = legions_of(sim, FACTION_CITY).iter().map(|l| l.formation_id).take(3).collect();
            system(sim, BEGIN, &[BATTLE, 0, LONG, 30, AI, HUMAN]).expect("begin");
            let battle = info(sim);
            let place = (battle.objective_x + 5, battle.objective_y + 5);
            if rally {
                for &id in &ids {
                    city(sim, RALLY, &[id, place.0, place.1, DOUBLE_LINE]).expect("rally");
                }
            }
            system(sim, ADD_LEGION, &[BATTLE, 0, 0, LEGIONARY, 16, 16, 90, 1]).expect("add legion");
            run(sim, 1_100);
            let distance = |x: i32, y: i32, to: (i32, i32)| (x - to.0).abs().max((y - to.1).abs());
            let enemy = legions_of(sim, FACTION_ATTACKER)[0];
            let legions: Vec<Legion> = ids.iter().map(|&id| legion(sim, id)).collect();
            (
                legions
                    .iter()
                    .map(|l| distance(l.x, l.y, (battle.objective_x, battle.objective_y)))
                    .collect::<Vec<_>>(),
                legions.iter().map(|l| distance(l.x, l.y, place)).collect::<Vec<_>>(),
                legions.iter().map(|l| distance(l.x, l.y, (enemy.x, enemy.y))).min().unwrap_or(0),
            )
        })
    };
    let (gates, _, _) = positions(0, false);
    let (center, _, _) = positions(1, false);
    let (_, rally, _) = positions(1, true);
    let (_, _, sally) = positions(2, false);
    let (_, _, hold) = positions(1, false);
    assert!(center.iter().all(|&d| d <= 14), "all of them inside the walls: {center:?}");
    assert!(gates.iter().max() > center.iter().max(), "someone at the gates: {gates:?} {center:?}");
    assert!(rally.iter().all(|&d| d <= 8), "where the governor said: {rally:?}");
    assert!(sally < hold, "they go to meet the enemy: {sally} {hold}");
}
