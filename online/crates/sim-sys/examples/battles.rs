//! Battles between two computers, to see the balance: a bigger army tends to win, walls and towers help the city, and there is
//! time to think. The same sieges and the same results every time, whatever the number of processes.
//!
//! battles [-j PROCESSES] [--samples N] [--sizes 3v2,4v4] [--walls no,0,8] [--save FILE] [--against FILE]
//!   --samples    battles of each kind among similar armies, in other cities and with other soldiers (default 8)
//!   --sizes      only these numbers of legions, attackers first
//!   --walls      only without walls (`no`) or with walls and so many towers
//!   --allies     so many of the legions of the city were sent by other governors
//!   --late       and they come so many minutes after the beginning, instead of being there
//!   --save       writes what the table is made of, for `--against`, which prints the summary of another version beside this one
//! battles --trace LAND SEED ATTACKERS DEFENDERS TOWERS [MIX] [TICKS]
//!   tells one battle. LAND is a map of res/maps or a land such as land:valley, TOWERS is `no` without walls

#[path = "../tests/common/mod.rs"]
mod common;

use claudius_sim_sys::{Sim, FACTION_ALLY, FACTION_ATTACKER, FACTION_CITY};
use common::*;
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Instant;

/// In all of them the legions can walk from their forts to the center, also with the walls and their gates.
const CITIES: [(&str, u32); 8] = [
    ("Tripontium.map", 5),
    ("land:valley", 3),
    ("land:hills", 3),
    ("land:coast", 1),
    ("land:plain-desert", 2),
    ("land:valley", 5),
    ("land:forest", 3),
    ("land:desert", 3),
];
const WALLS: [Option<i32>; 5] = [None, Some(0), Some(4), Some(8), Some(16)];
/// Legions of the attacker and of the city in the kinds of battles that matter the most.
const EQUAL: [(usize, usize); 4] = [(2, 2), (3, 3), (4, 4), (5, 5)];
const HALF_MORE: [(usize, usize); 2] = [(3, 2), (6, 4)];
const TWICE: [(usize, usize); 3] = [(2, 1), (4, 2), (6, 3)];
const HOPELESS: [(usize, usize); 4] = [(1, 3), (1, 4), (1, 5), (2, 5)];

/// Both sides have the same kinds of soldiers, from another place of this list in each sample.
const MIX: [i32; 6] = [LEGIONARY, JAVELIN, LEGIONARY, INFANTRY, MOUNTED, ARCHER];

#[derive(Clone, Copy, Debug, PartialEq)]
struct Job {
    city: usize,
    attackers: usize,
    defenders: usize,
    towers: Option<i32>,
    mix: usize,
}

impl Job {
    fn kinds(&self, legions: usize) -> Vec<i32> {
        (0..legions).map(|i| MIX[(self.mix + i) % MIX.len()]).collect()
    }
}

#[derive(Clone, Debug)]
struct Battle {
    job: Job,
    has_attacker_won: bool,
    reason: i32,
    ticks: u32,
    /// Alive at the end and at the beginning.
    attackers: (i32, i32),
    defenders: (i32, i32),
    destroyed_percent: f64,
    /// Milliseconds of a tick: average, 99% and the worst.
    load: [f64; 3],
}

impl Battle {
    fn minutes(&self) -> f64 {
        f64::from(self.ticks) / 1200.0
    }

    /// Of the soldiers of the winner, how many are left.
    fn winner_left(&self) -> f64 {
        let (alive, initial) = if self.has_attacker_won { self.attackers } else { self.defenders };
        f64::from(alive) * 100.0 / f64::from(initial.max(1))
    }

    fn to_line(&self) -> String {
        let j = &self.job;
        let numbers = [j.city as i32, j.attackers as i32, j.defenders as i32, j.towers.unwrap_or(-1), j.mix as i32];
        let numbers = numbers.iter().map(i32::to_string).collect::<Vec<_>>().join(" ");
        format!(
            "{numbers} {} {} {} {} {} {} {} {} {} {} {}",
            i32::from(self.has_attacker_won),
            self.reason,
            self.ticks,
            self.attackers.0,
            self.attackers.1,
            self.defenders.0,
            self.defenders.1,
            self.destroyed_percent,
            self.load[0],
            self.load[1],
            self.load[2]
        )
    }

    fn from_line(line: &str) -> Battle {
        let n: Vec<f64> = line.split_whitespace().map(|word| word.parse().expect("a number")).collect();
        assert_eq!(n.len(), 16, "{line}");
        Battle {
            job: Job {
                city: n[0] as usize,
                attackers: n[1] as usize,
                defenders: n[2] as usize,
                towers: (n[3] >= 0.0).then_some(n[3] as i32),
                mix: n[4] as usize,
            },
            has_attacker_won: n[5] != 0.0,
            reason: n[6] as i32,
            ticks: n[7] as u32,
            attackers: (n[8] as i32, n[9] as i32),
            defenders: (n[10] as i32, n[11] as i32),
            destroyed_percent: n[12],
            load: [n[13], n[14], n[15]],
        }
    }
}

fn found_city(sim: &mut Sim, (land, seed): (&str, u32)) -> Vec<u8> {
    let path = if land.starts_with("land:") { PathBuf::from(land) } else { map(land) };
    sim.new_populated_city(&path, "", seed, 8).expect("city");
    sim.save().expect("save")
}

/// The part of the legions of the city that others sent, the same in all the battles.
#[derive(Clone, Copy, Default)]
struct Help {
    legions: usize,
    minutes: f64,
}

impl Help {
    fn from_words(legions: &str, minutes: &str) -> Help {
        Help { legions: legions.parse().expect("a number"), minutes: minutes.parse().expect("minutes") }
    }

    fn army(&self, job: &Job) -> Army {
        let kinds = job.kinds(job.defenders);
        kinds[job.defenders - self.legions..].iter().map(|&kind| (kind, 16, 16, 100, 1)).collect()
    }
}

fn prepare(sim: &mut Sim, job: &Job, help: Help) {
    let kinds = &job.kinds(job.defenders)[..job.defenders - help.legions];
    assert_eq!(sim.set_garrison_of(kinds, 16, true, 90), kinds.len() as i32, "a fort for each legion");
    if let Some(towers) = job.towers {
        // some cities have no space for all of the 16
        assert!(sim.build_walls(14, towers, true) >= Some(towers.min(8)), "{job:?}: towers");
    }
    let army: Army = job.kinds(job.attackers).iter().map(|&kind| (kind, 16, 16, 90, 1)).collect();
    begin(sim, LONG, 20, AI, AI, &army);
    if help.minutes == 0.0 {
        add_allies(sim, 0, false, &help.army(job));
    }
}

fn run_job(sim: &mut Sim, job: Job, help: Help) -> Battle {
    prepare(sim, &job, help);
    let mut times = Vec::new();
    let mut last = Instant::now();
    let arrival = (help.minutes * 1200.0) as u32;
    let outcome = fight_with(sim, |sim, tick| {
        if arrival > 0 && tick == arrival && info(sim).is_fighting != 0 {
            add_allies(sim, 0, true, &help.army(&job));
        }
        times.push(last.elapsed().as_secs_f64() * 1e3);
        last = Instant::now();
    });
    let average = times.iter().sum::<f64>() / times.len() as f64;
    times.sort_by(f64::total_cmp);
    Battle {
        job,
        has_attacker_won: outcome.winner == i32::from(FACTION_ATTACKER),
        reason: outcome.reason,
        ticks: outcome.ticks,
        attackers: (outcome.alive(FACTION_ATTACKER), outcome.initial(FACTION_ATTACKER)),
        defenders: (
            outcome.alive(FACTION_CITY) + outcome.alive(FACTION_ALLY),
            outcome.initial(FACTION_CITY) + outcome.initial(FACTION_ALLY),
        ),
        destroyed_percent: f64::from(outcome.destroyed) * 100.0 / f64::from(outcome.before.max(1)),
        load: [average, times[times.len() * 99 / 100], times[times.len() - 1]],
    }
}

fn engine() -> Sim {
    let dir = std::env::temp_dir().join(format!("claudius-battles-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("work dir");
    let sim = Sim::init(&dir).expect("engine");
    let _ = std::fs::remove_dir_all(&dir);
    sim
}

/// Another process of this program: founds cities and fights battles, one for each line that it reads.
fn work(cities: &Path, help: Help) {
    let mut sim = engine();
    let mut snapshots: HashMap<usize, Vec<u8>> = HashMap::new();
    for line in std::io::stdin().lock().lines() {
        let line = line.expect("stdin");
        let words: Vec<i32> = line.split_whitespace().map(|word| word.parse().expect("a number")).collect();
        let city = words[0] as usize;
        let file = cities.join(city.to_string());
        if words.len() == 1 {
            std::fs::write(&file, found_city(&mut sim, CITIES[city])).expect("city");
            println!("@");
            continue;
        }
        let snapshot = snapshots.entry(city).or_insert_with(|| std::fs::read(&file).expect("city"));
        sim.load(snapshot).expect("load");
        let job = Job {
            city,
            attackers: words[1] as usize,
            defenders: words[2] as usize,
            towers: (words[3] >= 0).then_some(words[3]),
            mix: words[4] as usize,
        };
        println!("@{}", run_job(&mut sim, job, help).to_line());
    }
}

/// Gives each line to the next process that has nothing to do. The answers are in the order of the lines.
fn share_out(processes: usize, cities: &Path, help: Help, lines: Vec<String>) -> Vec<String> {
    let answers = Mutex::new(vec![String::new(); lines.len()]);
    let queue = Mutex::new(lines.into_iter().enumerate().collect::<VecDeque<_>>());
    let program = std::env::current_exe().expect("this program");
    std::thread::scope(|scope| {
        for _ in 0..processes {
            scope.spawn(|| {
                let mut child = Command::new(&program)
                    .arg("--work")
                    .arg(cities)
                    .args([help.legions.to_string(), help.minutes.to_string()])
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn()
                    .expect("another process");
                let mut input = child.stdin.take().expect("stdin");
                let mut output = BufReader::new(child.stdout.take().expect("stdout")).lines();
                loop {
                    let Some((index, line)) = queue.lock().expect("queue").pop_front() else { break };
                    writeln!(input, "{line}").expect("a process that listens");
                    // the engine may write something as well
                    let answer = output.by_ref().map(|line| line.expect("stdout")).find(|line| line.starts_with('@'));
                    let answer = answer.unwrap_or_else(|| panic!("a process died with: {line}"));
                    answers.lock().expect("answers")[index] = answer[1..].to_string();
                }
                drop(input);
                child.wait().expect("end of a process");
            });
        }
    });
    answers.into_inner().expect("answers")
}

fn choose_jobs(samples: usize) -> Vec<Job> {
    let mut jobs = Vec::new();
    for defenders in 1..=5 {
        for attackers in 1..=6 {
            let size = (attackers, defenders);
            let count = if EQUAL.contains(&size) || HALF_MORE.contains(&size) {
                samples
            } else if TWICE.contains(&size) {
                samples.div_ceil(2)
            } else {
                1
            };
            for sample in 0..count {
                // the same cities and soldiers with every kind of walls
                let city = (sample + if count == 1 { attackers + 2 * defenders } else { 0 }) % CITIES.len();
                let mix = (sample * 5 + attackers + defenders) % MIX.len();
                jobs.extend(WALLS.map(|towers| Job { city, attackers, defenders, towers, mix }));
            }
        }
    }
    jobs
}

fn name_of_walls(towers: Option<i32>) -> String {
    towers.map_or("no walls".into(), |towers| format!("{towers} towers"))
}

fn percentile(values: &[f64], percent: usize) -> f64 {
    let mut values = values.to_vec();
    values.sort_by(f64::total_cmp);
    if values.is_empty() {
        return f64::NAN;
    }
    values[(values.len() - 1) * percent / 100]
}

fn print_table(results: &[Battle]) {
    println!("Victories of the attacker / battles, minutes (median), and soldiers that the winner has left\n");
    print!("legions ");
    WALLS.iter().for_each(|&walls| print!("  {:^21}", name_of_walls(walls)));
    println!();
    for defenders in 1..=5 {
        for attackers in 1..=6 {
            let mut row = String::new();
            let mut has_battles = false;
            for walls in WALLS {
                let cell: Vec<&Battle> = results
                    .iter()
                    .filter(|r| (r.job.attackers, r.job.defenders, r.job.towers) == (attackers, defenders, walls))
                    .collect();
                if cell.is_empty() {
                    row += &" ".repeat(23);
                    continue;
                }
                has_battles = true;
                let won = cell.iter().filter(|r| r.has_attacker_won).count();
                let minutes: Vec<f64> = cell.iter().map(|r| r.minutes()).collect();
                let left: Vec<f64> = cell.iter().map(|r| r.winner_left()).collect();
                let text = format!(
                    "{won}/{:<2} {:5.1} min {:3.0}%",
                    cell.len(),
                    percentile(&minutes, 50),
                    percentile(&left, 50)
                );
                row += &format!("  {text:<21}");
            }
            if has_battles {
                println!("{attackers} v {defenders}   {}", row.trim_end());
            }
        }
    }
}

fn summary(results: &[Battle]) -> Vec<(String, String)> {
    let mut lines = Vec::new();
    let mut add = |name: String, chosen: Vec<&Battle>| {
        if chosen.is_empty() {
            return;
        }
        let won = chosen.iter().filter(|r| r.has_attacker_won).count();
        let minutes: Vec<f64> = chosen.iter().map(|r| r.minutes()).collect();
        let left: Vec<f64> = chosen.iter().map(|r| r.winner_left()).collect();
        lines.push((
            name,
            format!(
                "{won:3}/{:<3} {:3.0}%  {:4.1} {:4.1} {:4.1} {:4.1} {:4.1}  {:3.0}%",
                chosen.len(),
                won as f64 * 100.0 / chosen.len() as f64,
                percentile(&minutes, 0),
                percentile(&minutes, 10),
                percentile(&minutes, 50),
                percentile(&minutes, 90),
                percentile(&minutes, 100),
                left.iter().sum::<f64>() / left.len() as f64
            ),
        ));
    };
    let kinds: [(&str, &[(usize, usize)]); 4] =
        [("equal", &EQUAL), ("half more", &HALF_MORE), ("twice", &TWICE), ("hopeless", &HOPELESS)];
    for (kind, sizes) in kinds {
        for walls in WALLS {
            let is_chosen = |r: &&Battle| sizes.contains(&(r.job.attackers, r.job.defenders)) && r.job.towers == walls;
            add(format!("{kind}, {}", name_of_walls(walls)), results.iter().filter(is_chosen).collect());
        }
    }
    let is_similar = |r: &&Battle| {
        EQUAL.contains(&(r.job.attackers, r.job.defenders)) || HALF_MORE.contains(&(r.job.attackers, r.job.defenders))
    };
    add("similar armies".into(), results.iter().filter(is_similar).collect());
    for (city, (land, seed)) in CITIES.iter().enumerate() {
        let name = land.trim_start_matches("land:").trim_end_matches(".map");
        add(format!("  in {name} {seed}"), results.iter().filter(is_similar).filter(|r| r.job.city == city).collect());
    }
    add("all".into(), results.iter().collect());
    let names = ["attackers defeated", "attackers retreat", "time is over", "center taken", "garrison defeated"];
    for (reason, name) in names.iter().enumerate() {
        let count = results.iter().filter(|r| r.reason == reason as i32).count();
        let percent = count as f64 * 100.0 / results.len() as f64;
        lines.push((format!("end: {name}"), format!("{count:3} {percent:3.0}%")));
    }
    lines
}

fn print_summary(results: &[Battle], before: Option<&[Battle]>) {
    let title = "attacker wins  minutes: min 10% 50% 90% max  winner left";
    println!("\n{:28}{title}{}", "", if before.is_some() { "   |  the other version" } else { "" });
    let before: HashMap<String, String> =
        before.map(|results| summary(results).into_iter().collect()).unwrap_or_default();
    for (name, line) in summary(results) {
        let other = before.get(&name).map_or(String::new(), |other| format!("  |  {other}"));
        println!("{name:28}{line:46}{other}");
    }
}

fn print_load(results: &[Battle]) {
    let ticks: f64 = results.iter().map(|r| f64::from(r.ticks)).sum();
    let average = results.iter().map(|r| r.load[0] * f64::from(r.ticks)).sum::<f64>() / ticks;
    let worst = |i: usize| results.iter().map(|r| r.load[i]).fold(0.0, f64::max);
    let slow: Vec<f64> = results.iter().map(|r| r.load[1]).collect();
    // not in the output, because it is never the same
    eprintln!(
        "milliseconds of a tick: {average:.2} on average, 99% {:.1} (median of the battles) {:.1} (worst), longest {:.0}",
        percentile(&slow, 50),
        worst(1),
        worst(2)
    );
}

fn trace(args: &[String]) {
    let [land, seed, attackers, defenders, towers, rest @ ..] = args else {
        panic!("--trace LAND SEED ATTACKERS DEFENDERS TOWERS [MIX] [TICKS]")
    };
    let number = |text: &String| text.parse::<usize>().expect("a number");
    let job = Job {
        city: 0,
        attackers: number(attackers),
        defenders: number(defenders),
        towers: (towers != "no").then(|| number(towers) as i32),
        mix: rest.first().map_or(0, number),
    };
    let every = rest.get(1).map_or(200, number) as u32;
    let mut sim = engine();
    found_city(&mut sim, (land, number(seed) as u32));
    prepare(&mut sim, &job, Help::default());
    println!("{:?}", info(&mut sim));
    let result = fight_with(&mut sim, |sim, tick| {
        if !tick.is_multiple_of(every) {
            return;
        }
        let battle = info(sim);
        println!(
            "{:.1} min (tick {tick}) {} capture {} wall {},{} destroyed {} towers {}",
            f64::from(tick) / 1200.0,
            ["approach", "breach", "streets", "heart"][battle.stage as usize],
            battle.capture_ticks,
            battle.wall_x,
            battle.wall_y,
            battle.buildings_destroyed,
            sim.count_manned_towers()
        );
        for l in sim.legions().iter().filter(|l| l.alive > 0) {
            println!(
                "  {} {:3} type {:2} alive {:2} morale {:3} standard {:3},{:3} layout {} away {}",
                if l.faction == i32::from(FACTION_CITY) { "city  " } else { "attack" },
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
    finish(&mut sim, 10, 10);
}

fn read_results(file: &str) -> Vec<Battle> {
    std::fs::read_to_string(file).unwrap_or_else(|e| panic!("{file}: {e}")).lines().map(Battle::from_line).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--work") => return work(Path::new(&args[1]), Help::from_words(&args[2], &args[3])),
        Some("--trace") => return trace(&args[1..]),
        _ => {}
    }
    let mut options: HashMap<&str, &str> = HashMap::new();
    for pair in args.chunks(2) {
        let known = ["-j", "--samples", "--sizes", "--walls", "--allies", "--late", "--save", "--against"];
        let known = known.contains(&pair[0].as_str());
        assert!(known && pair.len() == 2, "I do not understand {pair:?}, see the top of battles.rs");
        options.insert(&pair[0], &pair[1]);
    }
    let number = |name: &str, default: usize| options.get(name).map_or(default, |n| n.parse().expect("a number"));
    let processes = number("-j", std::thread::available_parallelism().map_or(4, usize::from)).max(1);
    let mut jobs = choose_jobs(number("--samples", 8));
    if let Some(sizes) = options.get("--sizes") {
        jobs.retain(|job| sizes.split(',').any(|size| size == format!("{}v{}", job.attackers, job.defenders)));
    }
    if let Some(walls) = options.get("--walls") {
        jobs.retain(|job| walls.split(',').any(|w| w == job.towers.map_or("no".into(), |towers| towers.to_string())));
    }
    let help = Help::from_words(options.get("--allies").unwrap_or(&"0"), options.get("--late").unwrap_or(&"0"));
    jobs.retain(|job| job.defenders >= help.legions);
    let before = options.get("--against").map(|file| read_results(file));

    let cities = std::env::temp_dir().join(format!("claudius-battles-cities-{}", std::process::id()));
    std::fs::create_dir_all(&cities).expect("folder for the cities");
    let needed = (0..CITIES.len()).filter(|&city| jobs.iter().any(|job| job.city == city));
    share_out(processes, &cities, help, needed.map(|city| city.to_string()).collect());
    let lines = jobs.iter().map(|job| {
        format!("{} {} {} {} {}", job.city, job.attackers, job.defenders, job.towers.unwrap_or(-1), job.mix)
    });
    let answers = share_out(processes, &cities, help, lines.collect());
    let _ = std::fs::remove_dir_all(&cities);
    if let Some(file) = options.get("--save") {
        std::fs::write(file, answers.join("\n") + "\n").expect("file");
    }
    let results: Vec<Battle> = answers.iter().map(|line| Battle::from_line(line)).collect();
    print_table(&results);
    print_summary(&results, before.as_deref());
    print_load(&results);
}
