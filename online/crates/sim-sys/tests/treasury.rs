//! An online city has a single purse. Its governor has no salary, nor what it was for: savings, gifts to Caesar and bets.

mod common;

use claudius_sim_sys::script::Symbols;
use claudius_sim_sys::testkit::TICKS_PER_MONTH;
use claudius_sim_sys::{commands, Sim, SimError};
use common::*;
use std::path::Path;

const SET_ABSENCE: u16 = 0x8200;
const YEAR: u32 = 12 * TICKS_PER_MONTH;

fn id(name: &str) -> i32 {
    Symbols::default().id(name)
}

/// 1000 people who have all they want. With tents the taxes do not pay the wages, with insulae they do.
fn town(sim: &mut Sim, level: i32) {
    sim.reset_model(true);
    sim.new_city(Path::new("land:plain"), "starting_treasury=20000\nupkeep_grace_years=1000", 1).expect("city");
    while sim.stats().population < 1000 {
        assert!(sim.model_house(level), "no room");
    }
    (0..40).for_each(|_| assert!(sim.model_workplace(id("CLAY_PIT")), "no room"));
}

fn pass(sim: &mut Sim, ticks: u32) {
    for _ in 0..ticks {
        sim.before_model_tick();
        sim.step();
        poll(sim);
    }
}

#[test]
fn there_is_no_salary() {
    with_city(|sim| {
        sim.make_prosperous();
        sim.give_monument(id("HIPPODROME"), 0);
        for (kind, args) in [
            (commands::SALARY, vec![10]),
            (commands::DONATE, vec![1]),
            (commands::GIFT, vec![0]),
            (commands::RACE_BET, vec![1, 100]),
        ] {
            let (hash, denarii) = (sim.hash(), sim.denarii());
            assert_eq!(city(sim, kind, &args), Err(SimError::NotAllowed), "command {kind:#x}");
            assert_eq!((sim.hash(), sim.denarii()), (hash, denarii));
        }
    });
}

/// Whether he is there or not, and whether the city makes a profit or not: in the absence of a governor with a salary the
/// city got its losses back, and he kept what he was paid.
#[test]
fn a_salary_of_before_pays_nothing() {
    for level in [0, 9] {
        for is_away in [false, true] {
            let ends = [0, 10].map(|salary| {
                with_city(move |sim| {
                    town(sim, level);
                    sim.set_savings(0, salary, 0);
                    system(sim, SET_ABSENCE, &[is_away.into()]).expect("absence");
                    pass(sim, 3 * YEAR);
                    assert_eq!((sim.value("savings"), sim.value("salary")), (0, 0));
                    (sim.value("treasury"), sim.hash())
                })
            });
            assert_eq!(ends[0], ends[1], "houses of level {level}, away: {is_away}");
        }
    }
}

/// Nobody loses what he had: all of it goes to the treasury, once, and Rome takes no part of it.
#[test]
fn savings_of_before_go_to_the_treasury() {
    const SAVINGS: i32 = 12_345;
    let run = |savings: i32| {
        with_city(move |sim| {
            town(sim, 9);
            pass(sim, YEAR + 100);
            sim.set_savings(savings, if savings > 0 { 10 } else { 0 }, savings / 10);
            let snapshot = sim.save().expect("save");
            let denarii = sim.denarii();
            sim.load(&snapshot).expect("load");
            assert_eq!(sim.denarii(), denarii);
            let mut treasury = Vec::new();
            for month in 0..30 {
                pass(sim, TICKS_PER_MONTH);
                assert_eq!((sim.value("savings"), sim.value("bet"), sim.value("salary")), (0, 0, 0), "month {month}");
                treasury.push(sim.value("treasury"));
            }
            treasury
        })
    };
    let (without, with) = (run(0), run(SAVINGS));
    assert!(without.iter().zip(&with).all(|(without, with)| with - without == SAVINGS), "{without:?} {with:?}");
}

/// The games were paid from the savings.
#[test]
fn the_city_pays_its_games() {
    with_city(|sim| {
        const IMPERIAL: i32 = 2;
        sim.make_prosperous();
        sim.give_monument(id("COLOSSEUM"), 0);
        sim.set_savings(0, 0, 0);
        sim.set_finances(8, 500);
        assert_eq!(city(sim, commands::GAMES, &[IMPERIAL]), Err(SimError::Rejected), "too expensive");
        sim.set_finances(8, 5000);
        city(sim, commands::GAMES, &[IMPERIAL]).expect("games");
        let price = 5000 - sim.value("treasury");
        assert!((800..2000).contains(&price), "{price}");
        assert!(sim.value("games_months") > 0);
    });
}
