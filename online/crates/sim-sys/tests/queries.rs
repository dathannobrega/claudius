//! What is in `src/online/query` is no part of the identity of the simulation: a game may ask it while the server, and the game of
//! somebody else, do not. So the city has to go on in the same way for all of them.

mod common;

use claudius_sim_sys::{map_path, Sim};
use common::*;

/// Asks a question in all the ways that there are.
type Ask = fn(&mut Sim) -> i64;

/// Everything that the headers of the directory declare.
const QUESTIONS: [(&str, Ask); 1] =
    [("sim_get_room", |sim| (-1..70).map(|resource| i64::from(sim.room(resource))).sum::<i64>())];

fn declared() -> Vec<String> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../src/online/query");
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|extension| extension == "h") {
            let text = std::fs::read_to_string(&path).unwrap();
            // what begins in the first column and is no comment or directive
            for line in text.lines().filter(|line| line.starts_with(|c: char| c.is_ascii_alphabetic())) {
                let (before, _) = line.split_once('(').unwrap_or_else(|| panic!("only questions belong here: {line}"));
                names.push(before.rsplit([' ', '*']).next().unwrap_or(before).to_owned());
            }
        }
    }
    names.sort();
    names
}

#[test]
fn a_question_changes_nothing() {
    let mut known = QUESTIONS.map(|(name, _)| name.to_owned());
    known.sort();
    assert_eq!(declared(), known, "every question of src/online/query has to be asked here");

    with_city(|sim| {
        for place in ["a city", "a town"] {
            if place == "a town" {
                sim.new_city(&map_path("land:coast").unwrap(), "", 15).unwrap();
                system(sim, RAISE_TOWN, &[800, 0, 1, 0, 0]).unwrap();
            }
            run(sim, 100);
            let start = sim.save().unwrap();
            for (name, ask) in QUESTIONS {
                sim.load(&start).unwrap();
                let mut answers = 0;
                for _ in 0..1700 {
                    let before = sim.hash();
                    answers += ask(sim);
                    assert_eq!(sim.hash(), before, "{name} changed {place}");
                    run(sim, 1);
                }
                assert!(answers > 0, "{name} has nothing to say about {place}");
                let (asked, saved) = (sim.hash_report(), sim.save().unwrap());
                sim.load(&start).unwrap();
                run(sim, 1700);
                assert_eq!(sim.hash_report(), asked, "{place} went on in another way after {name}");
                assert!(sim.save().unwrap() == saved, "{name} left something in {place}");
            }
        }
    });
}
