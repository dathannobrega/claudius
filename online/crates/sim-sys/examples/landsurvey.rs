//! Measures how much room a land leaves for a city, and draws it.
//!
//! landsurvey <map or land>... [--first SEED] [--seeds N] [--uses] [--pictures DIR]
//!
//! A map is a file, and a land is a name such as `land:valley`. In the picture, light green is the main piece of land,
//! orange the pieces that cannot be reached without a bridge or that rocks cut off, grey rock, brown elevations, blue
//! water, and red the road from the entry to the exit.

use claudius_sim_sys::inspect::{terrain, PIECE_MAIN, PIECE_OTHER};
use claudius_sim_sys::{map_path, Sim};
use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let option = |name: &str| args.iter().position(|a| a == name).map(|i| args[i + 1].clone());
    let seeds: u32 = option("--seeds").map_or(1, |v| v.parse().expect("seeds"));
    let first: u32 = option("--first").map_or(1, |v| v.parse().expect("seed"));
    let pictures = option("--pictures");
    let lands = args.iter().take_while(|a| !a.starts_with("--"));

    let work_dir = std::env::temp_dir().join(format!("landsurvey-{}", std::process::id()));
    std::fs::create_dir_all(&work_dir).expect("work dir");
    let lands: Vec<_> = lands.map(|land| map_path(land).unwrap_or_else(|error| panic!("{land}: {error}"))).collect();
    let pictures = pictures.map(|dir| std::path::absolute(dir).expect("directory"));
    let mut sim = Sim::init(&work_dir).expect("engine");
    println!(
        "{:<42} {:>5} {:>6} {:>6} {:>6} {:>6} {:>7} {:>6} {:>6} {:>6}  exit coast denarii produces",
        "land", "tiles", "free%", "main%", "room%", "other%", "pockets", "rock%", "water%", "raised"
    );
    for land in &lands {
        for seed in first..first + seeds {
            if let Err(error) = sim.new_city(land, "", seed) {
                println!("{} {seed}: {error}", land.display());
                continue;
            }
            let summary = sim.summary().expect("summary");
            let (survey, pieces) = sim.land_survey();
            let percent = |tiles: i32| format!("{:.1}", 100.0 * f64::from(tiles) / f64::from(survey.size));
            let name = land.file_stem().map_or(String::new(), |name| name.to_string_lossy().into_owned());
            let produces: Vec<String> = (0..64).filter(|&r| summary.produces[r] != 0).map(|r| r.to_string()).collect();
            println!(
                "{:<42} {:>5} {:>6} {:>6} {:>6} {:>6} {:>7} {:>6} {:>6} {:>6}  {:>4} {:>5} {:>7} {}",
                format!("{name} {seed}"),
                survey.size,
                percent(survey.free),
                percent(survey.main_piece),
                percent(survey.main_room),
                percent(survey.pocket_tiles),
                survey.pockets,
                percent(survey.rock),
                percent(survey.water),
                percent(survey.raised),
                survey.is_exit_reached,
                summary.is_coastal,
                summary.treasury,
                produces.join(",")
            );
            if args.iter().any(|a| a == "--uses") {
                println!("    {:?} attempts={}", sim.land_uses(), sim.land_attempts());
            }
            if let Some(dir) = &pictures {
                std::fs::create_dir_all(dir).expect("directory");
                let name: String = name.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
                draw(&mut sim, &pieces, &dir.join(format!("{name}-{seed}.bmp")));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&work_dir);
}

fn draw(sim: &mut Sim, pieces: &[u8], path: &Path) {
    const ZOOM: i32 = 3;
    let map = sim.map();
    let color = |sim: &mut Sim, x: i32, y: i32| -> [u8; 3] {
        let flags = sim.terrain(x, y);
        let has = |mask: u32| flags & mask != 0;
        if (x - map.entry_x).abs() + (y - map.entry_y).abs() < 3 || (x - map.exit_x).abs() + (y - map.exit_y).abs() < 3
        {
            return [255, 0, 255];
        }
        let shade = |color: [u8; 3]| -> [u8; 3] {
            if has(terrain::TREE) {
                color.map(|c| c / 2)
            } else if has(terrain::SHRUB) {
                color.map(|c| c / 4 * 3)
            } else {
                color
            }
        };
        match pieces[map.grid_offset(x, y) as usize] {
            _ if has(terrain::ROAD) => [200, 30, 30],
            _ if has(terrain::WATER) => [60, 90, 200],
            _ if has(terrain::ACCESS_RAMP) => [230, 200, 120],
            _ if has(terrain::ELEVATION) => [120, 80, 40],
            _ if has(terrain::ROCK) => [130, 130, 130],
            PIECE_MAIN if has(terrain::MEADOW) => shade([220, 220, 90]),
            PIECE_MAIN => shade([140, 210, 120]),
            PIECE_OTHER => shade([250, 160, 60]),
            _ => [0, 0, 0],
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
