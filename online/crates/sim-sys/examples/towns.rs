//! The towns that the server raises for its cities: draws them, and shows how many legions they need to fall.
//!
//! towns (--atlas FILE | LAND SEED) [--plan POPULATION,LEGIONS,SOLDIERS,WALLS,TOWERS] [--fight LEGIONS] [--every N]
//!       [--pictures DIR]
//!
//! The attackers are led by the computer, which is about what somebody does who fights for the first time. In the
//! picture, red is a street, dark red a wall, yellow a house, orange a fort, black a tower, pink the senate or the forum,
//! and blue the other buildings.

#[path = "../tests/common/mod.rs"]
mod common;

use claudius_sim_sys::inspect::terrain;
use claudius_sim_sys::{map_path, Sim, FACTION_ATTACKER, FACTION_CITY};
use common::*;
use std::path::Path;

const WALL: i32 = 6;
const FORT_GROUND: i32 = 54;
const GATEHOUSE: i32 = 58;
const TOWER: i32 = 59;
const SENATE: i32 = 85;
const FORUM: i32 = 86;

fn places(atlas: &str) -> Vec<(String, u32)> {
    let text = std::fs::read_to_string(atlas).expect("atlas");
    let values = |key: &str| -> Vec<String> {
        let prefix = format!("{key} = ");
        text.lines().filter_map(|line| line.strip_prefix(&prefix)).map(|v| v.trim_matches('"').to_owned()).collect()
    };
    values("map").into_iter().zip(values("seed").iter().map(|seed| seed.parse().expect("seed"))).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let option = |name: &str| args.iter().position(|a| a == name).map(|i| args[i + 1].clone());
    let plan: Vec<i32> = option("--plan")
        .map_or(vec![600, 2, 14, 1, 2], |plan| plan.split(',').map(|v| v.parse().expect("number")).collect());
    let every: usize = option("--every").map_or(1, |v| v.parse().expect("number"));
    let attackers: usize = option("--fight").map_or(0, |v| v.parse().expect("number"));
    let pictures = option("--pictures").map(|dir| std::path::absolute(dir).expect("directory"));
    let places = match option("--atlas") {
        Some(atlas) => places(&atlas),
        None => vec![(args[0].clone(), args[1].parse().expect("seed"))],
    };
    let lands: Vec<_> = places.iter().map(|(land, _)| map_path(land).expect("land")).collect();
    let work_dir = std::env::temp_dir().join(format!("towns-{}", std::process::id()));
    std::fs::create_dir_all(&work_dir).expect("work dir");
    let mut sim = Sim::init(&work_dir).expect("engine");
    let mut victories = (0, 0);
    for (index, (land, seed)) in places.iter().enumerate().step_by(every) {
        sim.new_city(&lands[index], "", *seed).expect("city");
        system(&mut sim, RAISE_TOWN, &plan).expect("town");
        let is_reached = run(&mut sim, 200).is_empty();
        let stats = sim.stats();
        print!(
            "{land:<22} {seed:>4} people {:>4} houses {:>3} buildings {:>3} soldiers {:>2} towers {:>2} gates {} {}",
            stats.population,
            stats.houses,
            stats.buildings,
            stats.soldiers,
            sim.count_manned_towers(),
            stats.gatehouses,
            if is_reached { "" } else { "events" }
        );
        if let Some(dir) = &pictures {
            std::fs::create_dir_all(dir).expect("directory");
            draw(&mut sim, &dir.join(format!("{}-{seed}.bmp", land.replace(':', "-"))));
        }
        if attackers > 0 {
            begin(&mut sim, LONG, 20, AI, AI, &army(attackers));
            let result = fight(&mut sim);
            victories.0 += 1;
            victories.1 += i32::from(result.winner == i32::from(FACTION_ATTACKER));
            print!(
                " | winner {} reason {} after {:4.1} min, attackers {}/{}, garrison {}/{}, destroyed {}/{}, people {}",
                result.winner,
                result.reason,
                f64::from(result.ticks) / 1200.0,
                result.alive(FACTION_ATTACKER),
                result.initial(FACTION_ATTACKER),
                result.alive(FACTION_CITY),
                result.initial(FACTION_CITY),
                result.destroyed,
                result.before,
                sim.stats().population
            );
        }
        println!();
    }
    if attackers > 0 {
        println!("{attackers} legions won {} of {}", victories.1, victories.0);
    }
    let _ = std::fs::remove_dir_all(&work_dir);
}

fn draw(sim: &mut Sim, path: &Path) {
    const ZOOM: i32 = 5;
    let map = sim.map();
    let color = |sim: &mut Sim, x: i32, y: i32| -> [u8; 3] {
        let flags = sim.terrain(x, y);
        let has = |mask: u32| flags & mask != 0;
        if (x - map.entry_x).abs() + (y - map.entry_y).abs() < 2 {
            return [255, 0, 255];
        }
        if let Some(building) = sim.building_at(x, y) {
            return match building.kind {
                _ if building.house_population > 0 => [240, 220, 60],
                WALL => [120, 30, 30],
                TOWER => [0, 0, 0],
                GATEHOUSE => [90, 20, 20],
                SENATE | FORUM => [255, 130, 180],
                _ if building.formation_id > 0 || building.kind == FORT_GROUND => [240, 140, 40],
                _ => [70, 100, 220],
            };
        }
        match flags {
            _ if has(terrain::ROAD) => [220, 40, 40],
            _ if has(terrain::WATER) => [150, 180, 230],
            _ if has(terrain::ELEVATION | terrain::ACCESS_RAMP) => [150, 110, 70],
            _ if has(terrain::ROCK) => [130, 130, 130],
            _ if has(terrain::TREE | terrain::SHRUB) => [100, 160, 90],
            _ if has(terrain::MEADOW) => [220, 220, 150],
            _ => [170, 220, 150],
        }
    };
    let (width, height) = (map.width * ZOOM, map.height * ZOOM);
    let stride = (width * 3 + 3) / 4 * 4;
    let mut bytes = Vec::new();
    bytes.extend(b"BM");
    for value in [54 + stride * height, 0, 54, 40, width, height] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend([1, 0, 24, 0]);
    bytes.extend([0; 24]);
    for y in (0..height).rev() {
        let row = bytes.len();
        for x in 0..width {
            let [r, g, b] = color(sim, x / ZOOM, y / ZOOM);
            bytes.extend([b, g, r]);
        }
        bytes.resize(row + stride as usize, 0);
    }
    std::fs::write(path, bytes).expect("picture");
}
