//! Battles between two computers, to see the balance: a bigger army tends to win, walls and towers help the city.
//!
//! battles [--trace small|big ATTACKERS DEFENDERS TOWERS]

#[path = "../tests/common/mod.rs"]
mod common;

use claudius_sim_sys::{Sim, FACTION_ATTACKER, FACTION_CITY};
use common::*;
use std::time::Instant;

fn prepare(sim: &mut Sim, attackers: usize, defenders: i32, towers: Option<i32>, gates: bool) {
    let garrison = sim.set_garrison(defenders, 16, true, 90);
    assert_eq!(garrison, defenders);
    if let Some(towers) = towers {
        assert_eq!(sim.build_walls(14, towers, gates), Some(towers), "towers");
    }
    begin(sim, LONG, 30, AI, AI, &army(attackers));
}

fn name(reason: i32) -> &'static str {
    ["attackers defeated", "attackers retreated", "timeout", "objective captured", "garrison defeated"][reason as usize]
}

/// Attackers, defenders and towers: `None` without walls.
type Setup = (usize, i32, Option<i32>);

fn trace(map: &'static str, (attackers, defenders, towers): Setup) {
    with_city_on(map, move |sim| {
        prepare(sim, attackers, defenders, towers, true);
        println!("{:?}", info(sim));
        let result = fight_with(sim, |sim, tick| {
            if tick % 200 != 0 {
                return;
            }
            let battle = info(sim);
            println!(
                "tick {tick} capture {} destroyed {} towers {}",
                battle.capture_ticks,
                battle.buildings_destroyed,
                sim.count_manned_towers()
            );
            for l in sim.legions().iter().filter(|l| l.alive > 0) {
                println!(
                    "  {} {:3} type {:2} alive {:2} morale {:3} standard {:3},{:3} layout {} away {}",
                    if l.faction == 1 { "city  " } else { "attack" },
                    l.formation_id,
                    l.figure_type,
                    l.alive,
                    l.morale,
                    l.x,
                    l.y,
                    l.layout,
                    1 - l.in_city
                );
            }
        });
        println!("{result:?}");
        finish(sim, 10, 10);
    });
}

fn print_table(map: &'static str, setups: &[Setup], gates: bool) {
    println!("\n{map}");
    println!("attackers defenders walls     winner    reason               minutes  attackers   defenders  damage   ms/tick   p99   max");
    for &(attackers, defenders, towers) in setups {
        let (result, average, slow, worst) = with_city_on(map, move |sim| {
            prepare(sim, attackers, defenders, towers, gates);
            let mut times = Vec::new();
            let mut last = Instant::now();
            let result = fight_with(sim, |_, _| {
                times.push(last.elapsed().as_secs_f64() * 1e3);
                last = Instant::now();
            });
            finish(sim, 10, 10);
            let average = times.iter().sum::<f64>() / times.len() as f64;
            times.sort_by(f64::total_cmp);
            (result, average, times[times.len() * 99 / 100], times[times.len() - 1])
        });
        println!(
            "{attackers:9} {defenders:9} {:9} {:9} {:20} {:7.1} {:6}/{:<4} {:6}/{:<4} {:3}/{:<4} {average:6.2} {slow:5.1} {worst:5.1}",
            towers.map_or("no".into(), |t| format!("{t} towers")),
            if result.winner == 1 { "city" } else { "attacker" },
            name(result.reason),
            f64::from(result.ticks) / 1200.0,
            result.alive(FACTION_ATTACKER),
            result.initial(FACTION_ATTACKER),
            result.alive(FACTION_CITY),
            result.initial(FACTION_CITY),
            result.destroyed,
            result.before
        );
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [option, map, attackers, defenders, towers] = &args[..] {
        assert_eq!(option, "--trace");
        let map = if map == "small" { SMALL } else { BIG };
        let towers: i32 = towers.parse().expect("towers, or -1 without walls");
        let setup = (attackers.parse().expect("number"), defenders.parse().expect("number"));
        return trace(map, (setup.0, setup.1, (towers >= 0).then_some(towers)));
    }
    let mut setups: Vec<Setup> = Vec::new();
    for defenders in 1..=5 {
        setups.extend((1..=6).map(|attackers| (attackers, defenders, None)));
    }
    print_table(SMALL, &setups, true);
    setups.clear();
    for (attackers, defenders) in [(2, 1), (3, 2), (4, 3), (6, 4), (3, 3), (4, 4), (5, 5)] {
        setups.extend([None, Some(0), Some(4), Some(8), Some(16)].map(|towers| (attackers, defenders, towers)));
    }
    print_table(BIG, &setups, true);
    println!("\nWalls closed all around, without any gate");
    print_table(BIG, &[(3, 2, Some(8)), (6, 4, Some(8)), (12, 5, Some(8)), (12, 0, Some(16))], false);
}
