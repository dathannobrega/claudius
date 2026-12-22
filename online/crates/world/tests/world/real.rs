//! The real engine. These tests need `claudius-sim-worker`, see [`real_worker`].

use crate::sieges::{besiege, check_end};
use crate::{kill, Game};
use anyhow::{bail, ensure, Result};
use claudius_ipc::{Request, Response};
use claudius_protocol::kinds::{SYS_TREASURY_CREDIT, SYS_TREASURY_DEBIT};
use claudius_protocol::{CloseReason, StreamKey};
use claudius_world::atlas;
use claudius_world::config::{Config, SimulationConfig};
use claudius_world::testing::{real_worker, Copy, Player, RecordingRules, TestClient};
use claudius_world::worker::Worker;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_secs(60);

pub fn repository() -> PathBuf {
    std::path::absolute(concat!(env!("CARGO_MANIFEST_DIR"), "/../../..")).unwrap()
}

async fn real_game(places: usize, change: impl FnOnce(&mut Config)) -> Game {
    real_game_as(false, places, change).await
}

/// With the real market and war, or with rules that write down what happens.
pub async fn real_game_as(has_empire_rules: bool, places: usize, change: impl FnOnce(&mut Config)) -> Game {
    let maps = repository().join("res/maps");
    let mut all = atlas::read(&repository().join("online/config/atlas.toml"), &maps).unwrap();
    all.truncate(places);
    Game::start_as(has_empire_rules, &real_worker(), all, |config| {
        config.simulation.maps = maps;
        config.simulation.ticks_per_second = 400.0;
        config.simulation.turn = Duration::from_millis(25);
        change(config);
    })
    .await
}

pub async fn join(game: &Game, player: &Player) -> Result<TestClient> {
    // not the program of the game, which is where `Game::workers` finds the workers of the server
    let copy = Copy::Process(Worker::spawn(&simulation(), "mirror")?);
    let connection = game.connect().await.expect("running");
    player.connect(connection, copy).await.map_err(|reason| anyhow::anyhow!("refused: {reason:?}"))
}

pub async fn a_player(game: &Game, name: &str) -> Player {
    Player { sim_build: game.world().await.sim_build.clone(), ..Player::new(name) }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_atlas_is_good() -> Result<()> {
    let started = Instant::now();
    let game = real_game(usize::MAX, |_| {}).await;
    println!("{} places looked at in {:?}", game.places.len(), started.elapsed());
    assert!(game.places.len() >= 100);
    assert_eq!(game.count("select count(*) from slots").await, game.places.len() as i64);
    assert_eq!(game.count("select count(*) from slots where cardinality(produces) < 3").await, 0);
    // iron, marble and gold are worth a war: they are only in a few regions, see online/scripts/atlas-deposits.py
    for resource in [10, 11, 12] {
        let count = game.count(&format!("select count(*) from slots where {resource} = any(produces)")).await;
        let share = count as f64 / game.places.len() as f64;
        println!("resource {resource}: {count} places");
        ensure!((0.03..0.15).contains(&share), "{count} places have resource {resource}");
    }
    let sql = "select map, coastal, count(*), count(distinct produces) from slots group by 1, 2 order by 1, 2";
    for row in game.db.query(sql, &[]).await? {
        let (map, coastal, places, lands): (&str, bool, i64, i64) = (row.get(0), row.get(1), row.get(2), row.get(3));
        println!("{map}: coastal {coastal}, {places} places, {lands} different lands");
    }
    // the second time it already knows
    game.stop().await;
    let started = Instant::now();
    game.start_again().await;
    println!("started again in {:?}", started.elapsed());
    assert_eq!(game.world().await.metrics().worker_starts_total.get(), 0);
    Ok(())
}

/// The empire got better lands when it already had players.
#[tokio::test(flavor = "multi_thread")]
async fn a_place_with_a_city_keeps_its_land() -> Result<()> {
    let mut game = real_game(3, |_| {}).await;
    game.stop().await;
    let lands = std::mem::take(&mut game.places);
    let old = |place: &atlas::Place| atlas::Place { map: "Trajans Bridge.svx".into(), seed: 5, ..place.clone() };
    game.places = lands.iter().map(old).collect();
    game.start_again().await;
    let player = a_player(&game, "Lucius").await;
    let mut client = join(&game, &player).await?;
    let city = client.found_city(1, "Florentia").await?;
    client.enter(StreamKey::City(city)).await?;
    client.follow(1000).await?;
    let reached = client.mirror.tick;
    game.stop().await;
    let sql = "select id, map, seed, produces from slots order by id";
    let before = game.db.query(sql, &[]).await?;

    game.places = lands.clone();
    game.start_again().await;
    let after = game.db.query(sql, &[]).await?;
    assert_eq!(after[0].get::<_, &str>(1), "Trajans Bridge.svx");
    assert_eq!(after[0].get::<_, i32>(2), 5);
    assert_eq!(after[0].get::<_, Vec<i16>>(3), before[0].get::<_, Vec<i16>>(3));
    for (row, place) in after.iter().zip(&lands).skip(1) {
        assert_eq!((row.get::<_, &str>(1), row.get::<_, i32>(2)), (&place.map[..], place.seed));
        assert!(place.map.starts_with("land:"), "{}", place.map);
    }

    let mut client = join(&game, &player).await?;
    client.enter(StreamKey::City(city)).await?;
    client.follow(1000).await?;
    assert!(client.mirror.tick > reached);
    report("on the old land", &client)?;
    let mut other = join(&game, &a_player(&game, "Livia").await).await?;
    let city = other.found_city(2, "Capua").await?;
    other.enter(StreamKey::City(city)).await?;
    other.follow(1000).await?;
    report("on a new land", &other)
}

/// Server and player load the same snapshots and stay together, through crashes of the worker and of the server.
#[tokio::test(flavor = "multi_thread")]
async fn a_real_city_lives() -> Result<()> {
    // everybody starts from the snapshot of the founding, see `loading_changes_nothing`
    live(|config| {
        config.simulation.snapshot_interval = Duration::from_secs(3600);
        config.simulation.join_snapshot_age = Duration::from_secs(3600);
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_real_city_lives_with_new_snapshots() -> Result<()> {
    live(|_| {}).await
}

async fn live(change: impl FnOnce(&mut Config)) -> Result<()> {
    let game = real_game(3, change).await;
    let player = a_player(&game, "Lucius").await;
    let mut client = join(&game, &player).await?;
    let started = Instant::now();
    let city = client.found_city(1, "Ostia").await?;
    println!("founded in {:?}", started.elapsed());
    let started = Instant::now();
    client.enter(StreamKey::City(city)).await?;
    println!("entered in {:?}", started.elapsed());

    let unit = game.world().await.empire.begin().await?;
    RecordingRules::push(&unit, city, SYS_TREASURY_CREDIT, 0, 1234).await?;
    RecordingRules::push(&unit, city, SYS_TREASURY_DEBIT, 0, 234).await?;
    unit.commit().await?;
    client.follow(4000).await?;
    game.eventually("select count(*) from test_events", 1).await?;
    report("one snapshot", &client)?;

    client.enter(StreamKey::City(city)).await?;
    client.follow(2000).await?;
    report("joined again", &client)?;

    let snapshots = client.mirror.snapshots;
    kill(game.workers()[0]);
    client.until("a new snapshot", |client| client.mirror.snapshots > snapshots).await?;
    client.follow(2000).await?;
    report("worker killed", &client)?;

    let reached = client.mirror.tick;
    game.crash().await;
    game.start_again().await;
    let mut client = join(&game, &player).await?;
    client.enter(StreamKey::City(city)).await?;
    client.follow(2000).await?;
    // only what was not confirmed is lost, far less than what was followed meanwhile
    assert!(client.mirror.tick > reached, "from {reached} back to {}", client.mirror.tick);
    report("server killed", &client)?;

    game.stop().await;
    assert_eq!(game.count("select count(*) from journal j where tick > (select max(tick) from snapshots)").await, 0);
    assert_eq!(game.count("select count(*) from test_events").await, 1);
    Ok(())
}

/// The server and both players simulate the same battle, and the replay too. A city that was just founded has no legions, so the
/// invaders, commanded by the computer as nobody gives orders, have to capture it.
#[tokio::test(flavor = "multi_thread")]
async fn a_real_siege() -> Result<()> {
    let game = real_game(3, |_| {}).await;
    let owner = a_player(&game, "Lucius").await;
    let mut defender = join(&game, &owner).await?;
    let city = defender.found_city(1, "Ostia").await?;
    defender.enter(StreamKey::City(city)).await?;
    defender.follow(500).await?;
    let mut attacker = join(&game, &a_player(&game, "Brennus").await).await?;

    let battle = besiege(&mut attacker, city).await?;
    defender.until("the siege", |client| !client.closed.is_empty()).await?;
    let key = StreamKey::Battle(battle);
    tokio::try_join!(defender.enter(key), attacker.enter(key))?;
    for client in [&mut defender, &mut attacker] {
        client.closed.clear();
        client.until("the end", |client| !client.closed.is_empty()).await?;
        assert_eq!(client.closed, [(key, CloseReason::BattleOver)]);
    }
    report("the defender", &defender)?;
    report("the attacker", &attacker)?;
    check_end(&game, battle, city).await?;

    defender.enter(StreamKey::City(city)).await?;
    defender.follow(2000).await?;
    report("after the siege", &defender)
}

fn report(what: &str, client: &TestClient) -> Result<()> {
    let mirror = &client.mirror;
    println!("{what}: tick {}, {} hashes the same, different at {:?}", mirror.tick, mirror.matched, mirror.mismatched);
    ensure!(mirror.mismatched.is_empty() && mirror.matched > 0, "{what}: the copies are different");
    Ok(())
}

/// A city that is saved and loaded must go on like the one that was never interrupted. Otherwise whoever joins has another
/// city than the server, which goes on after saving.
#[tokio::test(flavor = "multi_thread")]
async fn loading_changes_nothing() -> Result<()> {
    let mut different = Vec::new();
    for map in maps()? {
        let (mut original, snapshot) = a_city_of_some_time(&map).await?;
        let mut loaded = Worker::spawn(&simulation(), "loaded")?;
        loaded.call(&Request::Load { snapshot }, PATIENCE).await?;
        let mut first = None;
        for tick in (1000..=6000).step_by(100) {
            if run(&mut original, tick, true).await? != run(&mut loaded, tick, true).await? {
                first = Some(tick);
                break;
            }
        }
        println!("{:?}: first difference {first:?}", map.file_name());
        different.extend(first.map(|tick| (map, tick)));
    }
    ensure!(different.is_empty(), "different after loading: {different:?}");
    Ok(())
}

/// Only the server saves in the middle of a game.
#[tokio::test(flavor = "multi_thread")]
async fn saving_changes_nothing() -> Result<()> {
    let mut different = Vec::new();
    for map in maps()? {
        let (_, snapshot) = a_city_of_some_time(&map).await?;
        let mut hashes = Vec::new();
        for saves in [false, true] {
            let mut worker = Worker::spawn(&simulation(), "copy")?;
            worker.call(&Request::Load { snapshot: snapshot.clone() }, PATIENCE).await?;
            for tick in (1050..=6000).step_by(50) {
                run(&mut worker, tick, false).await?;
                if saves {
                    worker.call(&Request::Save, PATIENCE).await?;
                }
            }
            hashes.push(run(&mut worker, 6000, true).await?);
        }
        println!("{:?}: {hashes:x?}", map.file_name());
        if hashes[0] != hashes[1] {
            different.push(map);
        }
    }
    ensure!(different.is_empty(), "different after saving: {different:?}");
    Ok(())
}

pub fn simulation() -> SimulationConfig {
    SimulationConfig { worker: real_worker(), ..Default::default() }
}

fn maps() -> Result<Vec<PathBuf>> {
    let mut maps = Vec::new();
    for entry in std::fs::read_dir(repository().join("res/maps"))? {
        maps.push(entry?.path());
    }
    // the other file is a text
    maps.retain(|path| path.extension().is_some());
    maps.sort();
    let kinds = ["valley", "coast", "plain", "hills", "forest", "desert"];
    maps.extend(kinds.map(|kind| format!("land:{kind}").into()));
    Ok(maps)
}

async fn a_city_of_some_time(map: &Path) -> Result<(Worker, Vec<u8>)> {
    let map_path = map.to_str().unwrap().into();
    let mut founder = Worker::spawn(&simulation(), "founder")?;
    founder.call(&Request::New { map_path, rules: String::new(), seed: 1 }, PATIENCE).await?;
    // as in the server, where every city was loaded at least once
    let mut worker = Worker::spawn(&simulation(), "original")?;
    worker.call(&Request::Load { snapshot: save(&mut founder).await? }, PATIENCE).await?;
    run(&mut worker, 1000, false).await?;
    let snapshot = save(&mut worker).await?;
    Ok((worker, snapshot))
}

async fn save(worker: &mut Worker) -> Result<Vec<u8>> {
    match worker.call(&Request::Save, PATIENCE).await? {
        Response::Saved { snapshot, .. } => Ok(snapshot),
        other => bail!("unexpected {other:?}"),
    }
}

async fn run(worker: &mut Worker, until: u32, want_hash: bool) -> Result<Option<u64>> {
    match worker.call(&Request::Run { until, inputs: Vec::new(), want_hash }, PATIENCE).await? {
        Response::Ran { hash, .. } => Ok(hash),
        other => bail!("unexpected {other:?}"),
    }
}
