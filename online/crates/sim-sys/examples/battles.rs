//! Battles between two computers, to see the balance: a bigger army tends to win, walls and towers help the city, and there is
//! time to think. The same sieges and the same results every time, whatever the number of processes.
//!
//! battles [-j PROCESSES] [--samples N] [--sizes 3v2,4v4] [--walls no,0,8] [--save FILE] [--against FILE]
//!   --samples    battles of each kind among similar armies, in other cities and with other soldiers (default 8). With 48 or
//!                more each city has the same part of them, and after 96 they are the same again
//!   --sizes      only these numbers of legions, attackers first, and all the samples of each one
//!   --walls      only without walls (`no`) or with walls and so many towers
//!   --allies     so many of the legions of the city were sent by other governors
//!   --late       and they come so many minutes after the beginning, instead of being there
//!   --numbers    march_speed=70,tower_strength=100: with these in `[war.fights]` of the configuration of a server
//!   --save       writes what the table is made of, for `--against`, which prints the summary of another version beside this one
//! battles --plans formation,reserve [--opponent computer] [-j PROCESSES] [--samples N] [--sizes 3v4,3v3] [--walls no]
//!   what a plan of tests/common/plans.rs is worth: 3v4 are three legions with the plan against four of the opponent, and in
//!   half of the battles they attack. What a governor leaves for when he is away (absent-...) always defends, and so does
//!   the computer when it is one of the plans. No plan and no size is chosen after seeing who won
//! battles --types infantry,archer [-j PROCESSES] [--samples N] [--sizes 3v3]
//!   an army with only one kind of soldiers against an army of each other kind. In half of the battles it attacks. The type can
//!   be `all`, and with a plan after a colon that army has it: infantry:column
//! battles --leave [--samples N]
//!   what happens to a legion that is told to leave its fight, with an order to move and with one to withdraw
//! battles --trace LAND SEED ATTACKERS DEFENDERS TOWERS [MIX] [TICKS] [PLAN OF THE ATTACKER] [PLAN OF THE CITY]
//!   tells one battle. LAND is a map of res/maps or a land such as land:valley, TOWERS is `no` without walls
//!
//! In brackets is where the true percentage is, with 95 of 100 chances: two versions differ when these do not touch.

#[path = "../tests/common/mod.rs"]
mod common;
#[path = "../tests/common/plans.rs"]
mod plans;

use claudius_protocol::WAR_NUMBERS;
use claudius_sim_sys::{Sim, FACTION_ALLY, FACTION_ATTACKER, FACTION_CITY};
use common::*;
use plans::{Commander, Plan, PLANS};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Instant;

/// In all of them the legions can walk from their forts to the center, also with the walls and their gates.
const CITIES: [(&str, u32); 16] = [
    ("Tripontium.map", 5),
    ("land:valley", 3),
    ("land:hills", 3),
    ("land:coast", 1),
    ("land:plain-desert", 2),
    ("land:valley", 5),
    ("land:forest", 3),
    ("land:desert", 3),
    ("land:plain", 2),
    ("land:coast", 3),
    ("land:hills", 5),
    ("land:valley", 6),
    ("land:forest", 4),
    ("land:plain", 3),
    ("land:coast", 4),
    ("land:hills", 6),
];
const WALLS: [Option<i32>; 5] = [None, Some(0), Some(4), Some(8), Some(16)];
/// Legions of the attacker and of the city.
type Size = (usize, usize);

/// The kinds of battles that matter the most.
const EQUAL: [Size; 4] = [(2, 2), (3, 3), (4, 4), (5, 5)];
const HALF_MORE: [Size; 2] = [(3, 2), (6, 4)];
const TWICE: [Size; 3] = [(2, 1), (4, 2), (6, 3)];
const HOPELESS: [Size; 4] = [(1, 3), (1, 4), (1, 5), (2, 5)];

/// Both sides have the same kinds of soldiers, from another place of this list in each sample.
const MIX: [i32; 6] = [LEGIONARY, JAVELIN, LEGIONARY, INFANTRY, MOUNTED, ARCHER];

/// For `--types`.
const KINDS: [(&str, i32); 5] =
    [("legionary", LEGIONARY), ("infantry", INFANTRY), ("mounted", MOUNTED), ("javelin", JAVELIN), ("archer", ARCHER)];
/// From this one on the mix of a job says that each army has only one kind.
const TYPES: usize = 10_000;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Job {
    city: usize,
    attackers: usize,
    defenders: usize,
    towers: Option<i32>,
    mix: usize,
    /// In `PLANS`, of the attacker and of the city.
    plans: [usize; 2],
}

/// The city and the soldiers of the n-th battle of a kind: 96 different ones.
fn choose_sample(sample: usize) -> (usize, usize) {
    (sample % CITIES.len(), sample * 5 + sample / 48)
}

impl Job {
    fn to_words(self) -> String {
        let towers = self.towers.unwrap_or(-1);
        let [attacker, city] = self.plans;
        format!("{} {} {} {towers} {} {attacker} {city}", self.city, self.attackers, self.defenders, self.mix)
    }

    fn from_numbers(n: &[f64]) -> Job {
        Job {
            city: n[0] as usize,
            attackers: n[1] as usize,
            defenders: n[2] as usize,
            towers: (n[3] >= 0.0).then_some(n[3] as i32),
            mix: n[4] as usize,
            plans: [n[5] as usize, n[6] as usize],
        }
    }

    /// An army of one kind of soldiers against an army of another one.
    fn of_types(self, attacker: usize, city: usize) -> Job {
        Job { mix: TYPES + attacker * KINDS.len() + city, ..self }
    }

    fn types(&self) -> Option<[usize; 2]> {
        self.mix.checked_sub(TYPES).map(|types| [types / KINDS.len(), types % KINDS.len()])
    }

    fn kinds(&self, side: u8) -> Vec<i32> {
        let is_attacker = side == FACTION_ATTACKER;
        let legions = if is_attacker { self.attackers } else { self.defenders };
        if let Some(types) = self.types() {
            return vec![KINDS[types[usize::from(!is_attacker)]].1; legions];
        }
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
    /// Of the commanders: attacker, city.
    orders: [u32; 2],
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
        format!(
            "{} {} {} {} {} {} {} {} {} {} {} {} {} {}",
            self.job.to_words(),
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
            self.load[2],
            self.orders[0],
            self.orders[1]
        )
    }

    fn from_line(line: &str) -> Battle {
        let n: Vec<f64> = line.split_whitespace().map(|word| word.parse().expect("a number")).collect();
        assert_eq!(n.len(), 20, "{line}");
        Battle {
            job: Job::from_numbers(&n),
            has_attacker_won: n[7] != 0.0,
            reason: n[8] as i32,
            ticks: n[9] as u32,
            attackers: (n[10] as i32, n[11] as i32),
            defenders: (n[12] as i32, n[13] as i32),
            destroyed_percent: n[14],
            load: [n[15], n[16], n[17]],
            orders: [n[18] as u32, n[19] as u32],
        }
    }
}

fn found_city(sim: &mut Sim, (land, seed): (&str, u32)) -> Vec<u8> {
    let path = if land.starts_with("land:") { PathBuf::from(land) } else { map(land) };
    sim.new_populated_city(&path, "", seed, 8).expect("city");
    sim.save().expect("save")
}

/// What is the same in all the battles.
#[derive(Clone, Default)]
struct Conditions {
    /// The part of the legions of the city that others sent, and when they come.
    help: usize,
    minutes: f64,
    /// Of the fights: pairs of `sim_war_number` and value.
    numbers: Vec<[i32; 2]>,
}

impl Conditions {
    fn from_words(words: &[String]) -> Conditions {
        let number = |pair: &str| {
            let (name, value) = pair.split_once('=').expect("name=value");
            let id = WAR_NUMBERS.iter().position(|(known, ..)| *known == name);
            [id.unwrap_or_else(|| panic!("no number is called {name}")) as i32, value.parse().expect("a number")]
        };
        Conditions {
            help: words[0].parse().expect("a number"),
            minutes: words[1].parse().expect("minutes"),
            numbers: words[2].split(',').filter(|pair| !pair.is_empty()).map(number).collect(),
        }
    }

    fn army(&self, job: &Job) -> Army {
        let kinds = job.kinds(FACTION_CITY);
        kinds[job.defenders - self.help..].iter().map(|&kind| (kind, 16, 16, 100, 1)).collect()
    }
}

fn prepare(sim: &mut Sim, job: &Job, conditions: &Conditions) {
    let kinds = &job.kinds(FACTION_CITY)[..job.defenders - conditions.help];
    assert_eq!(sim.set_garrison_of(kinds, 16, true, 90), kinds.len() as i32, "a fort for each legion");
    if let Some(towers) = job.towers {
        // some cities have no space for all of the 16
        assert!(sim.build_walls(14, towers, true) >= Some(towers.min(8)), "{job:?}: towers");
    }
    let army: Army = job.kinds(FACTION_ATTACKER).iter().map(|&kind| (kind, 16, 16, 90, 1)).collect();
    let [attacker, city] = job.plans.map(|plan| PLANS[plan]);
    begin_with(sim, [LONG, 20, city.control(), attacker.control()], &conditions.numbers, &army);
    if conditions.minutes == 0.0 {
        add_allies(sim, 0, false, &conditions.army(job));
    }
}

fn commanders(job: &Job) -> [Commander; 2] {
    let [attacker, city] = job.plans.map(|plan| PLANS[plan]);
    [Commander::new(FACTION_ATTACKER, attacker), Commander::new(FACTION_CITY, city)]
}

fn run_job(sim: &mut Sim, job: Job, conditions: &Conditions) -> Battle {
    prepare(sim, &job, conditions);
    let mut times = Vec::new();
    let mut last = Instant::now();
    let arrival = (conditions.minutes * 1200.0) as u32;
    let mut commanders = commanders(&job);
    let outcome = fight_with(sim, |sim, tick| {
        commanders.iter_mut().for_each(|commander| commander.act(sim, tick));
        if arrival > 0 && tick == arrival && info(sim).is_fighting != 0 {
            add_allies(sim, 0, true, &conditions.army(&job));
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
        orders: commanders.map(|commander| commander.given),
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
fn work(cities: &Path, conditions: &Conditions) {
    let mut sim = engine();
    let mut snapshots: HashMap<usize, Vec<u8>> = HashMap::new();
    for line in std::io::stdin().lock().lines() {
        let line = line.expect("stdin");
        let words: Vec<f64> = line.split_whitespace().map(|word| word.parse().expect("a number")).collect();
        let city = words[0] as usize;
        let file = cities.join(city.to_string());
        if words.len() == 1 {
            std::fs::write(&file, found_city(&mut sim, CITIES[city])).expect("city");
            println!("@");
            continue;
        }
        let snapshot = snapshots.entry(city).or_insert_with(|| std::fs::read(&file).expect("city"));
        sim.load(snapshot).expect("load");
        println!("@{}", run_job(&mut sim, Job::from_numbers(&words), conditions).to_line());
    }
}

/// Gives each line to the next process that has nothing to do. The answers are in the order of the lines.
fn share_out(processes: usize, cities: &Path, conditions: &[String], lines: Vec<String>) -> Vec<String> {
    let answers = Mutex::new(vec![String::new(); lines.len()]);
    let queue = Mutex::new(lines.into_iter().enumerate().collect::<VecDeque<_>>());
    let program = std::env::current_exe().expect("this program");
    std::thread::scope(|scope| {
        for _ in 0..processes {
            scope.spawn(|| {
                let mut child = Command::new(&program)
                    .arg("--work")
                    .arg(cities)
                    .args(conditions)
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

/// With `sizes` only these, each one with all the samples.
fn choose_jobs(samples: usize, sizes: Option<&[Size]>) -> Vec<Job> {
    let mut jobs = Vec::new();
    for defenders in 1..=5 {
        for attackers in 1..=6 {
            let size = (attackers, defenders);
            let count = if let Some(sizes) = sizes {
                if sizes.contains(&size) {
                    samples
                } else {
                    0
                }
            } else if EQUAL.contains(&size) || HALF_MORE.contains(&size) {
                samples
            } else if TWICE.contains(&size) {
                samples.div_ceil(2)
            } else {
                1
            };
            for sample in 0..count {
                // the same cities and soldiers with every kind of walls
                let (city, mix) = choose_sample(sample);
                let city = if count == 1 { (attackers + 2 * defenders) % 8 } else { city };
                let mix = (mix + attackers + defenders) % MIX.len();
                jobs.extend(WALLS.map(|towers| Job { city, attackers, defenders, towers, mix, plans: [0, 0] }));
            }
        }
    }
    jobs
}

/// In `sizes`, the legions with the plan come first.
fn choose_duels(plans: &[usize], opponent: usize, sizes: &[Size], walls: &[Option<i32>], samples: usize) -> Vec<Job> {
    let mut jobs = Vec::new();
    for &plan in plans {
        for &(own, others) in sizes {
            for &towers in walls {
                for sample in 0..samples {
                    if PLANS[plan].only_defends() {
                        let (city, mix) = choose_sample(sample);
                        jobs.push(Job {
                            city,
                            attackers: others,
                            defenders: own,
                            towers,
                            mix,
                            plans: [opponent, plan],
                        });
                        continue;
                    }
                    let (city, mix) = choose_sample(sample / 2);
                    let (attackers, defenders, plans) =
                        if sample % 2 == 0 { (own, others, [plan, opponent]) } else { (others, own, [opponent, plan]) };
                    jobs.push(Job { city, attackers, defenders, towers, mix, plans });
                }
            }
        }
    }
    jobs
}

/// Each type of `names` against all the other ones. The one of the row is the first one of the size.
fn choose_types(names: &str, sizes: &[Size], samples: usize) -> Vec<Job> {
    let (names, plan) = names.split_once(':').unwrap_or((names, "computer"));
    let plan = Plan::by_name(plan);
    let is_chosen = |name: &str| names == "all" || names.split(',').any(|other| other == name);
    let mut jobs = Vec::new();
    for &(own, others) in sizes {
        for (row, (name, _)) in KINDS.iter().enumerate() {
            let first = if names == "all" { row + 1 } else { 0 };
            for column in (first..KINDS.len()).filter(|&column| column != row && is_chosen(name)) {
                for sample in 0..samples {
                    let (city, mix) = choose_sample(sample / 2);
                    let job = Job { city, attackers: own, defenders: others, towers: None, mix, plans: [plan, 0] };
                    jobs.push(if sample % 2 == 0 {
                        job.of_types(row, column)
                    } else {
                        Job { attackers: others, defenders: own, plans: [0, plan], ..job }.of_types(column, row)
                    });
                }
            }
        }
    }
    jobs
}

fn print_types(results: &[Battle], samples: usize) {
    for cell in results.chunks(samples) {
        let [row, column] = cell[0].job.types().expect("types");
        let won = cell.iter().enumerate().filter(|(i, r)| r.has_attacker_won == (i % 2 == 0)).count();
        let minutes: Vec<f64> = cell.iter().map(|r| r.minutes()).collect();
        println!(
            "{}v{} {:10} against {:10} {}   {:4.1} min",
            cell[0].job.attackers,
            cell[0].job.defenders,
            KINDS[row].0,
            KINDS[column].0,
            victories(won, cell.len()),
            percentile(&minutes, 50)
        );
    }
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

/// Where the true percentage of victories is, with 95 of 100 chances (Wilson).
fn interval(won: usize, battles: usize) -> (f64, f64) {
    let (z, n) = (1.96f64, battles as f64);
    let share = won as f64 / n;
    let middle = share + z * z / (2.0 * n);
    let around = z * (share * (1.0 - share) / n + z * z / (4.0 * n * n)).sqrt();
    let scale = 100.0 / (1.0 + z * z / n);
    ((middle - around) * scale, (middle + around) * scale)
}

fn victories(won: usize, battles: usize) -> String {
    let (low, high) = interval(won, battles);
    let percent = won as f64 * 100.0 / battles as f64;
    format!("{won:3}/{battles:<3} {percent:3.0}% [{low:3.0},{high:3.0}]")
}

fn print_duels(results: &[Battle], samples: usize) {
    let title =
        "victories of the plan      attacking  defending  minutes: 50% 90%   soldiers left of the winner   orders";
    println!("{:32}{title}", "");
    for cell in results.chunks(samples) {
        let has_won = |r: &Battle, is_attacker: bool| r.has_attacker_won == is_attacker;
        // the first one of each pair attacks, see choose_duels()
        let job = &cell[0].job;
        let only_defends = PLANS[job.plans[1]].only_defends() && cell[cell.len() - 1].job.plans == job.plans;
        let attacks = |i: usize| i.is_multiple_of(2) && !only_defends;
        let (mut attacking, mut defending) = (0, 0);
        for (i, r) in cell.iter().enumerate() {
            attacking += usize::from(attacks(i) && has_won(r, true));
            defending += usize::from(!attacks(i) && has_won(r, false));
        }
        let num_attacks = (0..cell.len()).filter(|&i| attacks(i)).count();
        let (plan, own, others) = if only_defends {
            (job.plans[1], job.defenders, job.attackers)
        } else {
            (job.plans[0], job.attackers, job.defenders)
        };
        let name = format!("{} {own}v{others}, {}", PLANS[plan].name, name_of_walls(job.towers));
        let minutes: Vec<f64> = cell.iter().map(|r| r.minutes()).collect();
        let left: Vec<f64> = cell.iter().map(|r| r.winner_left()).collect();
        let orders: Vec<f64> =
            cell.iter().enumerate().map(|(i, r)| f64::from(r.orders[usize::from(!attacks(i))])).collect();
        println!(
            "{name:32}{}  {attacking:3}/{:<3}    {defending:3}/{:<3}    {:4.1} {:4.1}          {:3.0}% {:20.0}",
            victories(attacking + defending, cell.len()),
            num_attacks,
            cell.len() - num_attacks,
            percentile(&minutes, 50),
            percentile(&minutes, 90),
            percentile(&left, 50),
            percentile(&orders, 50)
        );
    }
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
                "{}  {:4.1} {:4.1} {:4.1} {:4.1} {:4.1}  {:3.0}%",
                victories(won, chosen.len()),
                percentile(&minutes, 0),
                percentile(&minutes, 10),
                percentile(&minutes, 50),
                percentile(&minutes, 90),
                percentile(&minutes, 100),
                left.iter().sum::<f64>() / left.len() as f64
            ),
        ));
    };
    let kinds: [(&str, &[Size]); 4] =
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
    let title = "attacker wins            minutes: min 10% 50% 90% max  winner left";
    println!("\n{:28}{title}{}", "", if before.is_some() { "   |  the other version" } else { "" });
    let before: HashMap<String, String> =
        before.map(|results| summary(results).into_iter().collect()).unwrap_or_default();
    for (name, line) in summary(results) {
        let other = before.get(&name).map_or(String::new(), |other| format!("  |  {other}"));
        println!("{name:28}{line:56}{other}");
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
        panic!("--trace LAND SEED ATTACKERS DEFENDERS TOWERS [MIX] [TICKS] [PLAN] [PLAN]")
    };
    let plan = |i: usize| rest.get(i).map_or(0, |name| Plan::by_name(name));
    let number = |text: &String| text.parse::<usize>().expect("a number");
    let job = Job {
        city: 0,
        attackers: number(attackers),
        defenders: number(defenders),
        towers: (towers != "no").then(|| number(towers) as i32),
        mix: rest.first().map_or(0, number),
        plans: [plan(2), plan(3)],
    };
    let every = rest.get(1).map_or(200, number) as u32;
    let mut sim = engine();
    found_city(&mut sim, (land, number(seed) as u32));
    prepare(&mut sim, &job, &Conditions::default());
    println!("{:?}", info(&mut sim));
    let mut commanders = commanders(&job);
    let result = fight_with(&mut sim, |sim, tick| {
        commanders.iter_mut().for_each(|commander| commander.act(sim, tick));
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
            let at = sim.look_at_legion(l.formation_id);
            println!(
                "  {} {:3} type {:2} alive {:2} morale {:3} standard {:3},{:3} layout {} away {} at {:3},{:3} fighting {:2}",
                if l.faction == i32::from(FACTION_CITY) { "city  " } else { "attack" },
                l.formation_id,
                l.figure_type,
                l.alive,
                l.morale,
                l.x,
                l.y,
                l.layout,
                1 - l.in_city,
                at.x,
                at.y,
                at.fighting
            );
        }
    });
    println!("{result:?}");
    finish(&mut sim, 10, 10);
}

const SECOND: u32 = 20;

/// One of two legions that have fought for ten seconds is told to go twelve tiles away. How many of its soldiers fight, are there
/// and are alive after some time?
fn leave(samples: usize) {
    const TIMES: [u32; 4] = [5, 10, 30, 60];
    let mut sim = engine();
    let mut cities: HashMap<usize, Vec<u8>> = HashMap::new();
    println!("{:10}{:12}   percentage of the soldiers that fight, are there, are alive, after the order", "", "");
    for (name, order) in [("move", MOVE), ("withdraw", WITHDRAW)] {
        let mut totals = [[0; 3]; TIMES.len()];
        let (mut soldiers, mut legions) = (0, 0);
        for sample in 0..samples {
            let (city, mix) = choose_sample(sample);
            let snapshot = cities.entry(city).or_insert_with(|| found_city(&mut sim, CITIES[city]));
            sim.load(snapshot).expect("load");
            let kinds = [[LEGIONARY, INFANTRY], [MOUNTED, LEGIONARY], [INFANTRY, MOUNTED]][mix % 3];
            assert_eq!(sim.set_garrison_of(&kinds, 16, true, 90), 2);
            begin(&mut sim, LONG, 20, AI, AI, &kinds.map(|kind| (kind, 16, 16, 90, 1)).to_vec());
            let Some((id, x, y)) = wait_for_fight(&mut sim) else { continue };
            system(&mut sim, CONTROL, &[FACTION_ATTACKER.into(), HUMAN]).expect("control");
            let _ = attacker(&mut sim, LAYOUT, &[id, DOUBLE_LINE]);
            let places = [(1, 0), (0, 1), (-1, 0), (0, -1), (1, 1), (-1, 1), (-1, -1), (1, -1)];
            let mut places = places.map(|(dx, dy)| (x + dx * 12, y + dy * 12));
            let enemies: Vec<_> =
                sim.battle_legions(FACTION_CITY).iter().map(|l| sim.look_at_legion(l.formation_id)).collect();
            places.sort_by_key(|&(x, y)| {
                let distance =
                    enemies.iter().filter(|e| e.alive > 0).map(|e| (e.x - x).abs().max((e.y - y).abs())).min();
                std::cmp::Reverse(distance)
            });
            let Some(&place) = places.iter().find(|&&(x, y)| attacker(&mut sim, order, &[id, x, y]).is_ok()) else {
                continue;
            };
            legions += 1;
            soldiers += sim.look_at_legion(id).alive;
            let mut seconds = 0;
            for (total, time) in totals.iter_mut().zip(TIMES) {
                run(&mut sim, (time - seconds) * SECOND);
                seconds = time;
                let at = sim.look_at_legion(id);
                let is_there = (at.x - place.0).abs().max((at.y - place.1).abs()) <= 4;
                total[0] += at.fighting;
                total[1] += if is_there { at.alive - at.fighting } else { 0 };
                total[2] += at.alive;
            }
        }
        print!("{name:10}{legions:3} legions");
        for (total, time) in totals.iter().zip(TIMES) {
            print!(
                "   {time:2} s: {}",
                total.map(|count| format!("{:3.0}%", f64::from(count) * 100.0 / f64::from(soldiers))).join(" ")
            );
        }
        println!();
    }
}

/// Until half of a legion of the attacker has been fighting for ten seconds. Returns it and where it is.
fn wait_for_fight(sim: &mut Sim) -> Option<(i32, i32, i32)> {
    let is_fighting = |sim: &mut Sim, id: i32| {
        let at = sim.look_at_legion(id);
        (at.fighting * 2 >= at.alive && at.alive > 0).then_some((id, at.x, at.y))
    };
    for _ in 0..LONG as u32 / SECOND {
        run(sim, SECOND);
        if info(sim).has_ended != 0 {
            return None;
        }
        let legions: Vec<_> = sim.battle_legions(FACTION_ATTACKER).iter().map(|l| l.formation_id).collect();
        if let Some(&id) = legions.iter().find(|&&id| is_fighting(sim, id).is_some()) {
            run(sim, 10 * SECOND);
            let is_broken =
                sim.battle_legions(FACTION_ATTACKER).iter().any(|l| l.formation_id == id && l.is_broken != 0);
            if let (Some(result), false) = (is_fighting(sim, id), is_broken) {
                return Some(result);
            }
        }
    }
    None
}

fn read_results(file: &str) -> Vec<Battle> {
    std::fs::read_to_string(file).unwrap_or_else(|e| panic!("{file}: {e}")).lines().map(Battle::from_line).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--work") => return work(Path::new(&args[1]), &Conditions::from_words(&args[2..])),
        Some("--trace") => return trace(&args[1..]),
        Some("--leave") => return leave(args.get(2).map_or(48, |samples| samples.parse().expect("a number"))),
        _ => {}
    }
    let mut options: HashMap<&str, &str> = HashMap::new();
    for pair in args.chunks(2) {
        let known = [
            "-j",
            "--samples",
            "--sizes",
            "--walls",
            "--allies",
            "--late",
            "--numbers",
            "--save",
            "--against",
            "--plans",
            "--opponent",
            "--types",
        ];
        let known = known.contains(&pair[0].as_str());
        assert!(known && pair.len() == 2, "I do not understand {pair:?}, see the top of battles.rs");
        options.insert(&pair[0], &pair[1]);
    }
    let number = |name: &str, default: usize| options.get(name).map_or(default, |n| n.parse().expect("a number"));
    let processes = number("-j", std::thread::available_parallelism().map_or(4, usize::from)).max(1);
    let samples = number("--samples", 8);
    let sizes: Option<Vec<Size>> = options.get("--sizes").map(|text| {
        let size =
            |text: &str| text.split_once('v').map(|(a, b)| (a.parse().expect("legions"), b.parse().expect("legions")));
        text.split(',').map(|text| size(text).expect("sizes such as 3v2")).collect()
    });
    let walls: Option<Vec<Option<i32>>> = options.get("--walls").map(|text| {
        text.split(',').map(|walls| (walls != "no").then(|| walls.parse().expect("a number of towers"))).collect()
    });
    let is_duel = options.contains_key("--plans");
    let has_types = options.contains_key("--types");
    let mut jobs = if let Some(names) = options.get("--types") {
        choose_types(names, &sizes.unwrap_or_else(|| vec![(3, 3)]), samples)
    } else if let Some(names) = options.get("--plans") {
        let plans: Vec<usize> = names.split(',').map(Plan::by_name).collect();
        let opponent = Plan::by_name(options.get("--opponent").unwrap_or(&"computer"));
        let sizes = sizes.unwrap_or_else(|| vec![(3, 3), (3, 4), (2, 3), (2, 4)]);
        choose_duels(&plans, opponent, &sizes, &walls.unwrap_or_else(|| vec![None]), samples)
    } else {
        let mut jobs = choose_jobs(samples, sizes.as_deref());
        jobs.retain(|job| walls.as_ref().is_none_or(|walls| walls.contains(&job.towers)));
        jobs
    };
    let conditions = [("--allies", "0"), ("--late", "0"), ("--numbers", "")]
        .map(|(name, usual)| options.get(name).unwrap_or(&usual).to_string());
    let help = Conditions::from_words(&conditions).help;
    jobs.retain(|job| job.defenders >= help);
    let before = options.get("--against").map(|file| read_results(file));

    let cities = std::env::temp_dir().join(format!("claudius-battles-cities-{}", std::process::id()));
    std::fs::create_dir_all(&cities).expect("folder for the cities");
    let needed = (0..CITIES.len()).filter(|&city| jobs.iter().any(|job| job.city == city));
    share_out(processes, &cities, &conditions, needed.map(|city| city.to_string()).collect());
    let answers = share_out(processes, &cities, &conditions, jobs.iter().map(|job| job.to_words()).collect());
    let _ = std::fs::remove_dir_all(&cities);
    if let Some(file) = options.get("--save") {
        std::fs::write(file, answers.join("\n") + "\n").expect("file");
    }
    let results: Vec<Battle> = answers.iter().map(|line| Battle::from_line(line)).collect();
    if has_types {
        print_types(&results, samples);
        return print_load(&results);
    }
    if is_duel {
        print_duels(&results, samples);
        return print_load(&results);
    }
    print_table(&results);
    print_summary(&results, before.as_deref());
    print_load(&results);
}
