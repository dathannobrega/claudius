//! Runs a city from the command line. Prints the hash, for comparing machines and code paths.
//!
//! simtool <map or snapshot> <ticks> [--seed N] [--reload-at N] [--out FILE] [--report]

use claudius_sim_sys::Sim;
use std::path::Path;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let option = |name: &str| args.iter().position(|a| a == name).map(|i| args[i + 1].clone());
    let ticks: u32 = args[2].parse().expect("ticks");
    let reload_at: Option<u32> = option("--reload-at").map(|v| v.parse().expect("tick"));

    let work_dir = std::env::temp_dir().join(format!("simtool-{}", std::process::id()));
    std::fs::create_dir_all(&work_dir).expect("work dir");
    let input = std::fs::canonicalize(&args[1]).expect("input file");
    let mut sim = Sim::init(&work_dir).expect("engine");
    if input.extension().is_some_and(|e| e == "clsn") {
        sim.load(&std::fs::read(&input).expect("snapshot")).expect("load");
    } else {
        let seed = option("--seed").map_or(1, |v| v.parse().expect("seed"));
        sim.new_city(Path::new(&input), "", seed).expect("new city");
    }

    let start = Instant::now();
    for i in 0..ticks {
        if reload_at == Some(i) {
            let snapshot = sim.save().expect("save");
            sim.load(&snapshot).expect("reload");
        }
        sim.step();
    }
    let elapsed = start.elapsed();
    let summary = sim.summary().expect("summary");
    println!(
        "tick={} hash={:016x} population={} treasury={}",
        sim.tick(),
        sim.hash(),
        summary.population,
        summary.treasury
    );
    eprintln!(
        "{:.4} ms per tick, build {}",
        elapsed.as_secs_f64() * 1e3 / f64::from(ticks.max(1)),
        claudius_sim_sys::build_id()
    );
    let produces: Vec<usize> = (0..summary.produces.len()).filter(|&r| summary.produces[r] != 0).collect();
    println!("coastal={} produces={produces:?}", summary.is_coastal);
    if args.iter().any(|a| a == "--report") {
        print!("{}", sim.hash_report());
    }
    if let Some(out) = option("--out") {
        std::fs::write(out, sim.save().expect("save")).expect("write");
    }
    let _ = std::fs::remove_dir_all(work_dir);
}
