use crate::real::{a_player, repository};
use crate::Game;
use anyhow::{Context, Result};
use claudius_protocol::StreamKey;
use claudius_world::atlas;
use claudius_world::config::Rate;
use claudius_world::stage::snapshot::Snapshot;
use claudius_world::testing::{real_worker, Copy, TestClient};
use claudius_world::worker::Worker;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::task::JoinSet;

const CITIES: usize = 100;
const PERIOD: Duration = Duration::from_secs(60);

/// Seconds of CPU and bytes of memory, together.
fn used_by(processes: &[i32]) -> Result<(f64, f64)> {
    let list: Vec<String> = processes.iter().map(i32::to_string).collect();
    let output = std::process::Command::new("ps").args(["-o", "rss=,time=", "-p", &list.join(",")]).output()?;
    let (mut cpu, mut memory) = (0.0, 0.0);
    for line in String::from_utf8(output.stdout)?.lines() {
        let (rss, time) = line.trim().split_once(' ').context("output of ps")?;
        memory += rss.parse::<f64>()? * 1024.0;
        cpu += time.trim().split(':').try_fold(0.0, |sum, part| part.parse::<f64>().map(|part| sum * 60.0 + part))?;
    }
    Ok((cpu, memory))
}

/// `cargo test --release -p claudius-world --test world measure -- --ignored --nocapture`
///
/// Everything as in production, except that the players are in the same process and do not simulate. With
/// `CLAUDIUS_MEASURE_SNAPSHOT` (what `simrun --out` writes) every city starts from there instead of an empty land.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement, it takes two minutes"]
async fn a_hundred_cities() -> Result<()> {
    let maps = repository().join("res/maps");
    let mut places = atlas::read(&repository().join("online/config/atlas.toml"), &maps)?;
    places.truncate(CITIES);
    let game = Game::start_with(&real_worker(), places, |config| {
        let fast = std::mem::take(config);
        config.simulation.worker = fast.simulation.worker;
        config.simulation.maps = maps;
        config.database.url = fast.database.url;
        config.server.http = None;
        config.limits.handshakes = Rate { per_second: 1000.0, burst: 1000.0 };
    })
    .await;

    let started = Instant::now();
    let mut players = Vec::new();
    for slot in 1..=CITIES as i32 {
        let player = a_player(&game, &format!("Player {slot}")).await;
        let mut client = join(&game, &player).await?;
        let city = client.found_city(slot, "A city").await?;
        players.push((player, city));
    }
    println!("{CITIES} cities founded one after another in {:.1?}", started.elapsed());
    game.stop().await;
    if let Some(path) = std::env::var_os("CLAUDIUS_MEASURE_SNAPSHOT") {
        let state = std::fs::read(path)?;
        println!("every city starts from a snapshot of {} KB", state.len() / 1024);
        replace_snapshots(&game, state).await?;
    }
    game.start_again().await;

    let started = Instant::now();
    let mut entering = JoinSet::new();
    let stop = Arc::new(AtomicBool::new(false));
    for (player, city) in players {
        let mut client = join(&game, &player).await?;
        let stop = stop.clone();
        let asked = Instant::now();
        entering.spawn(async move {
            client.enter(StreamKey::City(city)).await?;
            let entered = asked.elapsed();
            let task = tokio::spawn(async move {
                let mut said = Instant::now();
                while !stop.load(Ordering::Relaxed) && client.receive().await?.is_some() {
                    if said.elapsed() > Duration::from_secs(1) {
                        said = Instant::now();
                        client.command(0x3000, [1, 2, 3]);
                    }
                }
                anyhow::Ok(client)
            });
            anyhow::Ok((entered, task))
        });
    }
    let (mut times, mut tasks) = (Vec::new(), Vec::new());
    while let Some(entered) = entering.join_next().await {
        let (time, task) = entered??;
        times.push(time);
        tasks.push(task);
    }
    times.sort();
    println!(
        "all entered at once in {:.1?}: median {:.0?}, longest {:.0?}",
        started.elapsed(),
        times[CITIES / 2],
        times[CITIES - 1]
    );

    tokio::time::sleep(Duration::from_secs(5)).await;
    let world = game.world().await;
    let metrics = world.metrics();
    let histograms = [
        ("tick lag", &metrics.tick_lag_seconds),
        ("journal", &metrics.journal_seconds),
        ("snapshot", &metrics.snapshot_seconds),
        ("unit", &metrics.unit_seconds),
    ];
    histograms.iter().for_each(|(_, histogram)| histogram.clear());
    let ticks = metrics.ticks_total.get();
    let workers = game.workers();
    assert_eq!(workers.len(), CITIES);
    let server = [std::process::id() as i32];
    let before = (used_by(&workers)?, used_by(&server)?);
    let started = Instant::now();
    tokio::time::sleep(PERIOD).await;
    let seconds = started.elapsed().as_secs_f64();
    let after = (used_by(&workers)?, used_by(&server)?);

    println!(
        "{seconds:.0} s, {:.1} ticks/s per city",
        (metrics.ticks_total.get() - ticks) as f64 / seconds / CITIES as f64
    );
    for (name, (before, after)) in [("workers", (before.0, after.0)), ("server and players", (before.1, after.1))] {
        println!("{name}: {:.2} cores, {:.0} MB", (after.0 - before.0) / seconds, after.1 / 1048576.0);
    }
    for (name, histogram) in histograms {
        let at = |q| histogram.quantile(q).unwrap_or_default();
        println!(
            "{name}: {} times, p50 <= {:?}, p99 <= {:?}, all <= {:?}",
            histogram.count(),
            at(0.5),
            at(0.99),
            at(1.0)
        );
    }
    println!("ticks dropped {}, workers dead {}", metrics.ticks_dropped_total.get(), metrics.worker_deaths_total.get());
    let _ = std::process::Command::new("uptime").status();

    stop.store(true, Ordering::Relaxed);
    let mut clients = Vec::new();
    for task in tasks {
        clients.push(task.await??);
    }
    let started = Instant::now();
    game.stop().await;
    println!("stopped, with everything saved, in {:.1?}", started.elapsed());
    Ok(())
}

async fn join(game: &Game, player: &claudius_world::testing::Player) -> Result<TestClient> {
    let connection = game.connect().await.context("no server")?;
    player.connect(connection, Copy::Nothing).await.map_err(|reason| anyhow::anyhow!("refused: {reason:?}"))
}

async fn replace_snapshots(game: &Game, state: Vec<u8>) -> Result<()> {
    let mut worker = Worker::spawn(&game.config.simulation, "measure")?;
    let load = claudius_ipc::Request::Load { snapshot: state.clone() };
    let claudius_ipc::Response::Ready { tick, sim_build } = worker.call(&load, Duration::from_secs(60)).await? else {
        anyhow::bail!("the snapshot cannot be loaded");
    };
    let snapshot = Snapshot::compress(tick, sim_build.clone(), state).await?;
    let sql = "update snapshots set data = $1, tick = $2, sim_build = $3";
    game.db
        .execute("delete from snapshots n where tick < (select max(tick) from snapshots where stage = n.stage)", &[])
        .await?;
    game.db.execute(sql, &[&&snapshot.data[..], &i64::from(tick), &sim_build]).await?;
    game.db.execute("update stages set confirmed_tick = $1", &[&i64::from(tick)]).await?;
    Ok(())
}
