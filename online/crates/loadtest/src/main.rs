//! Players without a screen: they use the network library of the game against a real server.
//!
//! Every player founds a city, enters it and follows it as the game does. Some of them, the mirrors, also run the real
//! simulation and compare its hashes with those of the server; the others only follow the turns, because one computer
//! cannot simulate a hundred cities twice. It ends with an error if somebody could not play.

mod builder;
mod governor;
mod merchant;
mod player;
mod simulation;
mod warrior;

use anyhow::{bail, ensure, Context, Result};
use builder::Gifts;
use merchant::Trades;
use player::{Player, Report};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use warrior::Wars;

const USAGE: &str = "usage: claudius-bots --server ADDRESS --worker PROGRAM [options]

  --server ADDRESS    host:port, or an invitation (claudius://...)
  --worker PROGRAM    claudius-sim-worker, the same version as the server's
  --players N         how many (default 10)
  --mirrors N         how many of them run the simulation (default 1)
  --seconds N         how long they play once all are in their cities (default 60)
  --commands N        what each of them does to the city per second (default 0)
  --orders N          what each of them asks to the market or to Rome per second (default 0)
  --marches N         armies that each of them sends per minute, against anybody (default 0)
  --gifts N           what each of them gives to the great work per minute (default 0)
  --ramp N            milliseconds between one player and the next (default 100)
  --data DIRECTORY    keys of the players; with the same directory the same players come back (default: bots)
  --name TEXT         beginning of their names (default: Bot)";

pub struct Options {
    pub server: String,
    pub worker: PathBuf,
    pub players: usize,
    pub mirrors: usize,
    pub time: Duration,
    pub commands: f64,
    pub orders: f64,
    pub marches: f64,
    pub gifts: f64,
    pub ramp: Duration,
    pub data: PathBuf,
    pub name: String,
}

fn options() -> Result<Options> {
    let mut options = Options {
        server: String::new(),
        worker: PathBuf::new(),
        players: 10,
        mirrors: 1,
        time: Duration::from_secs(60),
        commands: 0.0,
        orders: 0.0,
        marches: 0.0,
        gifts: 0.0,
        ramp: Duration::from_millis(100),
        data: "bots".into(),
        name: "Bot".into(),
    };
    let mut args = std::env::args().skip(1);
    while let Some(option) = args.next() {
        let value = args.next().with_context(|| format!("{option} needs a value"))?;
        match option.as_str() {
            "--server" => options.server = value,
            "--worker" => options.worker = std::path::absolute(value)?,
            "--players" => options.players = value.parse()?,
            "--mirrors" => options.mirrors = value.parse()?,
            "--seconds" => options.time = Duration::from_secs(value.parse()?),
            "--commands" => options.commands = value.parse()?,
            "--orders" => options.orders = value.parse()?,
            "--marches" => options.marches = value.parse()?,
            "--gifts" => options.gifts = value.parse()?,
            "--ramp" => options.ramp = Duration::from_millis(value.parse()?),
            "--data" => options.data = value.into(),
            "--name" => options.name = value,
            _ => bail!("unknown option {option}"),
        }
    }
    ensure!(!options.server.is_empty() && options.worker.is_file(), "--server and --worker are needed");
    ensure!(options.players > 0, "at least one player");
    Ok(options)
}

fn main() -> ExitCode {
    let options = match options() {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error:#}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(options) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(options: Options) -> Result<bool> {
    let sim_build = simulation::identify(&options.worker)?;
    println!("simulation {sim_build}");
    let options = Arc::new(options);
    let stop = Arc::new(AtomicBool::new(false));
    let (entered, entries) = std::sync::mpsc::channel();
    let started = Instant::now();
    let mut threads = Vec::new();
    for number in 0..options.players {
        let (settings, stop, entered, sim_build) = (options.clone(), stop.clone(), entered.clone(), sim_build.clone());
        let play = move || Player::new(number, &settings, sim_build)?.play(&stop, entered);
        threads.push(std::thread::Builder::new().name(format!("player {number}")).spawn(play)?);
        std::thread::sleep(options.ramp);
    }
    // it ends early if a player gives up
    drop(entered);
    let inside = entries.iter().take(options.players).count();
    println!("{inside} of {} players in their cities after {:.1?}", options.players, started.elapsed());
    std::thread::sleep(options.time);
    stop.store(true, Ordering::Relaxed);

    let mut reports = Vec::new();
    let mut failures = 0;
    for (number, thread) in threads.into_iter().enumerate() {
        match thread.join().expect("no panic") {
            Ok(report) => reports.push(report),
            Err(error) => {
                failures += 1;
                println!("player {number}: {error:#}");
            }
        }
    }
    Ok(show(&reports) && failures == 0)
}

/// Whether everything went well.
fn show(reports: &[Report]) -> bool {
    let row = |name: &str, unit: &str, value: fn(&Report) -> f64| {
        let mut values: Vec<f64> = reports.iter().map(value).collect();
        values.sort_by(f64::total_cmp);
        let at =
            |part: f64| values.get(((values.len().max(1) - 1) as f64 * part).round() as usize).unwrap_or(&f64::NAN);
        println!("{name:<28} median {:>9.1}  95% {:>9.1}  worst {:>9.1} {unit}", at(0.5), at(0.95), at(1.0));
    };
    row("connect", "ms", |r| r.connected_in.as_secs_f64() * 1e3);
    row("found the city", "ms", |r| r.founded_in.as_secs_f64() * 1e3);
    row("enter the city", "ms", |r| r.entered_in.as_secs_f64() * 1e3);
    row("round trip", "ms", |r| r.round_trip as f64);
    row("longest wait for a turn", "ms", |r| r.longest_wait.as_secs_f64() * 1e3);
    row("speed", "ticks/s", |r| r.ticks as f64 / r.followed_for.as_secs_f64().max(1e-3));
    let sum = |value: fn(&Report) -> u64| reports.iter().map(value).sum::<u64>();
    let (compared, desyncs) = (sum(|r| r.compared), sum(|r| r.desyncs));
    let mirrors = reports.iter().filter(|r| r.is_mirror).count();
    println!(
        "{} players with QUIC of {}, {} snapshots, {} connections lost",
        sum(|r| r.is_quic.into()),
        reports.len(),
        sum(|r| r.snapshots),
        sum(|r| r.lost),
    );
    println!("{mirrors} mirrors: {compared} hashes compared, {desyncs} different");
    println!(
        "{} commands sent, {} in the turns, {} refused",
        sum(|r| r.commands),
        sum(|r| r.inputs),
        sum(|r| r.refused)
    );
    show_trades(reports);
    show_wars(reports);
    show_gifts(reports);
    let is_compared = reports.iter().all(|r| !r.is_mirror || r.compared > 0);
    if !is_compared {
        println!("a mirror compared nothing: play for longer");
    }
    desyncs == 0 && is_compared
}

fn show_trades(reports: &[Report]) {
    let sum = |value: fn(&Trades) -> u64| reports.iter().map(|report| value(&report.trades)).sum::<u64>();
    let asked = sum(|t| t.asked);
    if asked == 0 {
        return;
    }
    let mut waits: Vec<Duration> = reports.iter().flat_map(|report| report.trades.waits.iter().copied()).collect();
    waits.sort();
    let at =
        |part: f64| waits.get(((waits.len().max(1) - 1) as f64 * part) as usize).map_or(0.0, |w| w.as_secs_f64() * 1e3);
    println!(
        "{:<28} median {:>9.1}  95% {:>9.1}  worst {:>9.1} ms",
        "answer of the market",
        at(0.5),
        at(0.95),
        at(1.0)
    );
    let mut refused: BTreeMap<i32, u64> = BTreeMap::new();
    for (reason, times) in reports.iter().flat_map(|report| &report.trades.refused) {
        *refused.entry(*reason).or_default() += times;
    }
    println!(
        "{asked} requests to the market, {} answered, {} accepted, refused by ReplyCode {refused:?}",
        waits.len(),
        sum(|t| t.accepted)
    );
    println!("{} notices of trades done, {} of trades that failed", sum(|t| t.done), sum(|t| t.failed));
}

fn show_wars(reports: &[Report]) {
    let sum = |value: fn(&Wars) -> u64| reports.iter().map(|report| value(&report.wars)).sum::<u64>();
    if sum(|w| w.asked + w.sieges + w.approaching) == 0 {
        return;
    }
    let mut refused: BTreeMap<i32, u64> = BTreeMap::new();
    for (reason, times) in reports.iter().flat_map(|report| &report.wars.refused) {
        *refused.entry(*reason).or_default() += times;
    }
    println!(
        "{} marches asked, {} sent, refused by ReplyCode {refused:?}, {} armies seen by scouts",
        sum(|w| w.asked),
        sum(|w| w.sent),
        sum(|w| w.approaching)
    );
    println!(
        "{} notices of sieges and {} of their ends, {} of victories, {} sieges played",
        sum(|w| w.sieges),
        sum(|w| w.over),
        sum(|w| w.won),
        sum(|w| w.played)
    );
    println!("{} notices of closed ports, {} of battles at sea", sum(|w| w.blockades), sum(|w| w.sea_battles));
}

fn show_gifts(reports: &[Report]) {
    let sum = |value: fn(&Gifts) -> u64| reports.iter().map(|report| value(&report.gifts)).sum::<u64>();
    if sum(|g| g.asked) == 0 {
        return;
    }
    let mut refused: BTreeMap<i32, u64> = BTreeMap::new();
    for (reason, times) in reports.iter().flat_map(|report| &report.gifts.refused) {
        *refused.entry(*reason).or_default() += times;
    }
    println!(
        "{} gifts for the great work, {} accepted, refused by ReplyCode {refused:?}",
        sum(|g| g.asked),
        sum(|g| g.accepted)
    );
    println!(
        "{} notices of gifts that arrived, {} of cities without it, {} of stages that are ready",
        sum(|g| g.given),
        sum(|g| g.missing),
        sum(|g| g.stages)
    );
}
