//! Builds a populated city on a map and saves it, as material for tests.
//!
//! citygen <map> <out.clsn> [--seed N] [--months N] [--rules FILE] [--garrison LEGIONS]
//!
//! With a garrison, so many legions are complete and trained, and the other forts empty.

use claudius_sim_sys::Sim;
use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let option = |name: &str| args.iter().position(|a| a == name).map(|i| args[i + 1].clone());
    let seed = option("--seed").map_or(1, |v| v.parse().expect("seed"));
    let months = option("--months").map_or(8, |v| v.parse().expect("months"));
    let rules = option("--rules").map_or(String::new(), |v| std::fs::read_to_string(v).expect("rules"));

    let work_dir = std::env::temp_dir().join(format!("citygen-{}", std::process::id()));
    std::fs::create_dir_all(&work_dir).expect("work dir");
    let map = std::fs::canonicalize(&args[1]).expect("map");
    let mut sim = Sim::init(&work_dir).expect("engine");
    let stats = sim.new_populated_city(Path::new(&map), &rules, seed, months).expect("city");
    println!("{stats:?}");
    if let Some(legions) = option("--garrison") {
        sim.set_garrison(legions.parse().expect("legions"), 16, true, 100);
    }
    std::fs::write(&args[2], sim.save().expect("save")).expect("write");
    let _ = std::fs::remove_dir_all(work_dir);
}
