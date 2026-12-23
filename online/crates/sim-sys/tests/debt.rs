//! What a city in debt can still do: the interest has a limit, there is always a first forum, and Rome offers an agreement.
//! The forum is in `commands.rs`, `no_construction_without_money`.

mod common;

use claudius_sim_sys::script::Symbols;
use claudius_sim_sys::testkit::TICKS_PER_MONTH;
use claudius_sim_sys::{commands, Sim, SimError};
use common::*;
use std::path::Path;

const SET_ABSENCE: u16 = 0x8200;
const REPORT: u16 = 1;
const TICKS_PER_DAY: u32 = 50;
const YEAR: u32 = 12 * TICKS_PER_MONTH;

/// People who have all they want, and as many clay pits as asked for. With tents the taxes do not pay their wages, with
/// insulae they do.
fn town(sim: &mut Sim, level: i32, people: i32, pits: i32) {
    sim.reset_model(true);
    sim.new_city(Path::new("land:plain"), "upkeep_grace_years=1000", 1).expect("city");
    while sim.stats().population < people {
        assert!(sim.model_house(level), "no room");
    }
    (0..pits).for_each(|_| assert!(sim.model_workplace(Symbols::default().id("CLAY_PIT")), "no room"));
}

fn pass(sim: &mut Sim, ticks: u32) -> Vec<Vec<i32>> {
    let mut reports = Vec::new();
    for _ in 0..ticks {
        sim.before_model_tick();
        sim.step();
        reports.extend(of_kind(&poll(sim), REPORT));
    }
    reports
}

/// Rome gives something the first time that a city is in debt. This is about what comes afterwards.
fn owe(sim: &mut Sim, tax_rate: i32, debt: i32) {
    sim.set_finances(tax_rate, -1);
    pass(sim, TICKS_PER_DAY);
    sim.set_finances(tax_rate, -debt);
}

fn agree(sim: &mut Sim) -> Result<(), SimError> {
    city(sim, commands::DEBT_AGREEMENT, &[])
}

#[test]
fn only_the_first_denarii_cost_interest() {
    let interest = |debt| {
        with_city(move |sim| {
            town(sim, 0, 100, 0);
            owe(sim, 0, debt);
            pass(sim, YEAR);
            (sim.value("interest"), sim.value("treasury"))
        })
    };
    let (small, _) = interest(2400);
    assert!((240..=264).contains(&small), "ten percent: {small}");
    let (limit, _) = interest(5000);
    assert_eq!(limit, 12 * (500 / 12));
    assert_eq!(interest(30_000), (limit, -30_000 - limit), "not a denarius more");
}

#[test]
fn rome_offers_an_agreement_only_to_who_can_not_build() {
    with_city(|sim| {
        town(sim, 0, 100, 0);
        for debt in [-7000, 0, 4999] {
            owe(sim, 7, debt);
            let hash = sim.hash();
            assert_eq!(agree(sim), Err(SimError::Rejected), "{debt}");
            assert_eq!(sim.hash(), hash);
        }
        owe(sim, 7, 5000);
        assert_eq!(city(sim, commands::DEBT_AGREEMENT, &[1]), Err(SimError::BadArgs));
        agree(sim).expect("agreement");
        assert_eq!((sim.value("treasury"), sim.value("owed"), sim.value("balance")), (0, 5000, 0));

        // one at a time
        sim.set_finances(7, -9000);
        assert_eq!(agree(sim), Err(SimError::Rejected));
        assert_eq!((sim.value("treasury"), sim.value("owed")), (-9000, 5000));
    });
}

#[test]
fn a_part_of_the_profit_pays_it() {
    let run = |debt: i32| {
        with_city(move |sim| {
            town(sim, 9, 1000, 10);
            owe(sim, 8, if debt > 0 { debt } else { 5000 });
            agree(sim).expect("agreement");
            let mut years = Vec::new();
            let mut owed = sim.value("owed");
            pass(sim, YEAR - sim.tick() % YEAR - 1);
            for _ in 0..3 {
                let before = sim.value("treasury");
                pass(sim, 1);
                let (left, tribute) = (sim.value("owed"), sim.value("tribute"));
                assert!(sim.value("treasury") >= 0, "it never makes a new debt");
                years.push((owed - left, tribute, before));
                owed = left;
                pass(sim, YEAR - 1);
            }
            (years, owed)
        })
    };
    let (years, owed) = run(1_000_000);
    assert!(owed > 0);
    // what Rome gave is in the accounts of the first year, but not in the treasury any more
    for (paid, tribute, _) in &years[1..] {
        // as much as the tribute of every year, that is a quarter too
        assert!(*paid > 100 && *tribute == 2 * paid, "{years:?}");
    }
    let (years, owed) = run(5000);
    let paid: i32 = years.iter().map(|(paid, ..)| paid).sum();
    assert_eq!(paid + owed, 5000);
}

#[test]
fn it_ends_and_there_can_be_another_one() {
    with_city(|sim| {
        town(sim, 9, 2000, 0);
        owe(sim, 12, 5000);
        agree(sim).expect("agreement");
        for _ in 0..30 {
            pass(sim, YEAR);
        }
        assert_eq!(sim.value("owed"), 0);
        let taxes_only = sim.value("tribute");
        assert!(sim.value("treasury") > 0 && taxes_only > 0);
        owe(sim, 12, 6000);
        agree(sim).expect("another agreement");
        assert_eq!(sim.value("owed"), 6000);
    });
}

/// A year with a loss pays nothing, and the city is not taken for a rich one because its debt is gone.
#[test]
fn it_is_not_a_profit() {
    with_city(|sim| {
        town(sim, 0, 1000, 30);
        owe(sim, 7, 20_000);
        pass(sim, YEAR + YEAR / 2);
        let (prosperity, debt) = (sim.value("prosperity"), -sim.value("treasury"));
        agree(sim).expect("agreement");
        pass(sim, YEAR);
        assert_eq!(sim.value("owed"), debt, "nothing to pay it with");
        assert!(sim.value("prosperity") <= prosperity, "{} > {prosperity}", sim.value("prosperity"));
        assert!((-20_000..0).contains(&sim.value("treasury")));
    });
}

#[test]
fn the_governor_is_told_that_nobody_collects_the_taxes() {
    with_city(|sim| {
        let mut run = |people: i32, collectors: bool, tax_rate: i32, treasury: i32, is_away: bool, months: u32| {
            // with work, or they leave
            town(sim, 9, people, people / 40);
            if !collectors {
                sim.model_without_collectors();
            }
            owe(sim, tax_rate, -treasury);
            system(sim, SET_ABSENCE, &[is_away.into()]).expect("absence");
            for _ in 0..months {
                sim.set_sentiment(60);
                pass(sim, TICKS_PER_MONTH);
            }
            let left = sim.stats().population;
            assert_eq!(left >= 300, people >= 300, "{left} of {people} with {tax_rate} % and {treasury} Dn");
            sim.value("tax_messages")
        };
        assert_eq!(run(1000, false, 7, 50_000, false, 2), 1);
        assert_eq!(run(1000, false, 7, 50_000, false, 60), 1, "once is enough for who has money");
        assert_eq!(run(1000, false, 7, -3000, false, 30), 2, "and every two years for who has not");
        assert_eq!(run(1000, true, 7, -3000, false, 30), 0);
        assert_eq!(run(1000, false, 0, 50_000, false, 30), 0, "he does not want any");
        assert_eq!(run(200, false, 7, 50_000, false, 30), 0, "a new city");
        assert_eq!(run(1000, false, 7, 50_000, true, 30), 0, "he is not there");
    });
}

#[test]
fn the_governor_is_told_about_the_agreement() {
    with_city(|sim| {
        town(sim, 0, 100, 0);
        owe(sim, 7, 4000);
        pass(sim, TICKS_PER_MONTH);
        assert_eq!(sim.value("agreement_messages"), 0);
        sim.set_finances(7, -8000);
        pass(sim, 3 * TICKS_PER_MONTH);
        assert_eq!(sim.value("agreement_messages"), 1);
        agree(sim).expect("agreement");
        pass(sim, 30 * TICKS_PER_MONTH);
        assert_eq!(sim.value("agreement_messages"), 1);
    });
}

#[test]
fn the_report_of_the_month_says_how_the_taxes_go() {
    with_city(|sim| {
        town(sim, 0, 400, 0);
        owe(sim, 9, 7000);
        agree(sim).expect("agreement");
        pass(sim, 2 * TICKS_PER_MONTH - sim.tick() - 1);
        let happiness = sim.value("happiness");
        let reports = pass(sim, 1);
        assert_eq!((reports.len(), reports[0].len()), (1, 16));
        assert_eq!(reports[0][12..], [9, 100, happiness, 7000]);
        assert_eq!(reports[0][3], sim.value("treasury"));

        sim.model_without_collectors();
        assert_eq!(pass(sim, 2 * TICKS_PER_MONTH).last().expect("a report")[13], 0);
    });
}

#[test]
fn it_goes_on_the_same_way_after_a_load() {
    with_city(|sim| {
        town(sim, 9, 1000, 10);
        owe(sim, 8, 9000);
        pass(sim, TICKS_PER_MONTH);
        agree(sim).expect("agreement");
        let snapshot = sim.save().expect("save");
        let ends = [false, true].map(|is_loaded| {
            if is_loaded {
                sim.load(&snapshot).expect("load");
            }
            pass(sim, 2 * YEAR);
            (sim.hash(), sim.value("owed"))
        });
        assert_eq!(ends[0], ends[1]);
        assert!(ends[0].1 < 9100);

        // a city of before has never heard of this
        let old = sim.save_without_war();
        sim.load(&old).expect("an old city");
        assert_eq!(sim.value("owed"), 0);
    });
}
