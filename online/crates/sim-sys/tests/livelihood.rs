//! Whether a city can live from what the cities of the server buy, with the numbers of `online/config/world.toml`.

mod common;

use claudius_sim_sys::{map_path, Sim};
use common::*;

const CREDIT: u16 = 0x8000;
const EXPORT: u16 = 0x8002;
const IMPORT: u16 = 0x8003;
const SET_ABSENCE: u16 = 0x8200;
const EXPORTED: u16 = 0x101;
const IMPORTED: u16 = 0x102;
/// An hour of the player.
const MONTHS: i32 = 90;
/// A raw material and what the workshops make from it, with the prices of the original game.
const TRADES: [[(&str, usize, i32); 2]; 2] =
    [[("clay", 6, 40), ("pottery", 15, 180)], [("timber", 7, 50), ("furniture", 16, 200)]];

/// A number of the section of the neighbours.
fn setting(name: &str, side: Option<&str>) -> i32 {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../config/world.toml");
    let text = std::fs::read_to_string(path).unwrap();
    let section = text.split_once("\n[neighbours]\n").unwrap().1;
    let line = section.lines().find_map(|line| line.strip_prefix(&format!("{name} = "))).unwrap();
    let value = side.map_or(line, |side| line.split_once(&format!("{side} = ")).unwrap().1);
    value.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap()
}

/// What the next load costs, in percent: a third of all the loads has each price.
fn percent(name: &str, steps: &str, done: i32, all: i32) -> i32 {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../config/world.toml");
    let text = std::fs::read_to_string(path).unwrap();
    let line = text.lines().find_map(|line| line.strip_prefix(&format!("{steps} = ["))).unwrap();
    let list = line.split_once(']').unwrap().0;
    let steps: Vec<i32> = list.split(", ").map(|step| step.parse().unwrap()).collect();
    let step = steps[(done * 3 / all).min(2) as usize];
    setting(name, None) + if name == "buys_at_percent" { -step } else { step }
}

fn stored(sim: &mut Sim, resource: usize) -> i32 {
    sim.summary().unwrap().stored[resource]
}

/// Takes loads from the city, or brings them. Returns how many changed hands.
fn trade(sim: &mut Sim, reference: i32, kind: u16, resource: usize, loads: i32) -> i32 {
    if loads <= 0 {
        return 0;
    }
    system(sim, kind, &[reference, 0, resource as i32, loads, 0]).unwrap();
    let answer = if kind == EXPORT { EXPORTED } else { IMPORTED };
    of_kind(&poll(sim), answer)[0][4]
}

/// A town of 800 people with four workshops, and without any help from Rome or from other players.
#[test]
fn two_goods_pay_the_wages() {
    with_city(|sim| {
        sim.new_city(&map_path("land:coast").unwrap(), "", 15).unwrap();
        system(sim, RAISE_TOWN, &[800, 0, 1, 0, 0]).unwrap();
        system(sim, CREDIT, &[1, 0, 5000]).unwrap();
        // no fires nor curses, and somebody else cares for food and health: this is only about denarii
        system(sim, SET_ABSENCE, &[1]).unwrap();
        assert_eq!([114, 113].map(|workshop| sim.buildings_of(workshop).len()), [2, 2]);
        let (mut income, mut spent, mut wages) = (0, 0, 0);
        let (mut bought, mut sold) = ([0; 32], [0; 32]);
        for month in 0..MONTHS {
            let reference = |number: usize| 100 * (month + 1) + number as i32;
            for [(raw, raw_id, raw_price), (good, good_id, good_price)] in TRADES {
                let all = setting(raw, Some("sells"));
                let left = all - bought[raw_id];
                let sells_at = percent("sells_at_percent", "sells_steps", bought[raw_id], all);
                let wanted = (8 - stored(sim, raw_id)).min(left);
                let loads = trade(sim, reference(raw_id), IMPORT, raw_id, wanted);
                bought[raw_id] += loads;
                spent += loads * raw_price * sells_at / 100;
                let all = setting(good, Some("buys"));
                let buys_at = percent("buys_at_percent", "buys_steps", sold[good_id], all);
                let offered = stored(sim, good_id).min(all - sold[good_id]);
                let loads = trade(sim, reference(good_id), EXPORT, good_id, offered);
                sold[good_id] += loads;
                income += loads * good_price * buys_at / 100;
            }
            // all the rest would fill the warehouses. It is worth something too, but nobody counts it here
            for resource in 1..=21 {
                let is_needed = TRADES.iter().flatten().any(|(_, id, _)| *id == resource);
                let rest = stored(sim, resource) - if is_needed { 12 } else { 0 };
                trade(sim, reference(30 + resource), EXPORT, resource, rest);
            }
            for _ in 0..800 {
                sim.before_test_tick(false);
                sim.step();
                poll(sim);
            }
            // as the engine does it at the end of the month
            wages += sim.value("wages") * sim.value("employed") / 10 / 12;
        }
        let people = sim.stats().population;
        println!("{people} people, wages {wages}, income {income}, raw materials {spent}, sold {:?}", &sold[15..17]);
        assert!((700..900).contains(&people));
        assert!((5000..9000).contains(&wages), "{wages}");
        assert!(income - spent > 2 * wages, "{income} - {spent} is little for {wages}");
    });
}
