use crate::{kill, Game};
use anyhow::{ensure, Context, Result};
use claudius_ipc::Engine;
use claudius_protocol::kinds::*;
use claudius_protocol::{ref_from_args, CityId, ClientMessage, RequestError, StreamKey};
use claudius_world::testing::{poison, Copy, FakeCity, Gone, Player, RecordingRules, TestClient};
use rand::random_range;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// Compares what the empire knows with what happened in the cities. The server must be stopped.
pub async fn verify(game: &Game, cities: &[(CityId, i32)]) -> Result<usize> {
    let mut pushed_count = 0;
    ensure!(game.count("select count(*) from inbox").await == 0, "inputs were left in the inbox");
    ensure!(game.count("select count(*) from failed_events").await == 0, "some rules failed");
    ensure!(game.count("select count(*) from stages where failure is not null").await == 0, "some stage failed");
    for &(city, seed) in cities {
        let end = game.saved(StreamKey::City(city)).await?;
        let sql = "select ref, input, resource, amount from test_pushed where stage = $1 order by ref";
        let pushed = game.db.query(sql, &[&city]).await?;
        let refs: Vec<i64> = pushed.iter().map(|row| row.get(0)).collect();
        ensure!(end.refs() == refs, "city {city}: not everything arrived once and in order");
        pushed_count += refs.len();

        let mut start = FakeCity::default();
        start.new_city("", "", seed as u32).expect("a fake city");
        let mut goods: Vec<i32> = (0..22).map(|resource| start.stored(resource)).collect();
        let sql = "select event, args from test_events where city = $1 order by tick, seq";
        let mut answers: HashMap<i64, (i32, Vec<i32>)> = HashMap::new();
        for row in game.db.query(sql, &[&city]).await? {
            let (event, args): (i32, Vec<i32>) = (row.get(0), row.get(1));
            match event as u16 {
                EVT_IMPORTED => goods[args[2] as usize] += args[4],
                EVT_EXPORTED => goods[args[2] as usize] -= args[4],
                EVT_BATTLE_LOOT if args[2] != 0 => goods[args[2] as usize] -= args[3],
                _ => {}
            }
            if matches!(event as u16, EVT_TREASURY_DEBITED | EVT_EXPORTED | EVT_IMPORTED) {
                let reference = ref_from_args(args[0], args[1]);
                ensure!(answers.insert(reference, (event, args)).is_none(), "{reference} was answered twice");
            }
        }
        for row in &pushed {
            let (reference, input, amount) = (row.get::<_, i64>(0), row.get::<_, i32>(1) as u16, row.get::<_, i32>(3));
            let answer = answers.remove(&reference);
            if input == SYS_TREASURY_CREDIT {
                ensure!(answer.is_none());
                continue;
            }
            let (_, args) = answer.with_context(|| format!("{reference} was never answered"))?;
            ensure!(args[args.len() - 2] == amount, "{reference}: {args:?} for {amount}");
        }
        ensure!(answers.is_empty(), "answers to nothing: {answers:?}");
        let stored: Vec<i32> = (0..22).map(|resource| end.stored(resource)).collect();
        ensure!(goods == stored, "city {city} has {stored:?}, but its events say {goods:?}");
    }
    Ok(pushed_count)
}

/// Plays until told to stop, connecting again whenever the connection ends.
async fn insist_on_playing(
    game: &Game,
    player: &Player,
    city: CityId,
    stop: &AtomicBool,
    matched: &AtomicU32,
) -> Result<()> {
    while !stop.load(Ordering::Relaxed) {
        let Some(connection) = game.connect().await else {
            tokio::time::sleep(Duration::from_millis(20)).await;
            continue;
        };
        let Ok(mut client) = player.connect(connection, Copy::Fake(Box::default())).await else {
            tokio::time::sleep(Duration::from_millis(20)).await;
            continue;
        };
        let result = play(&mut client, city, stop, matched).await;
        ensure!(client.mirror.mismatched.is_empty(), "different at the ticks {:?}", client.mirror.mismatched);
        match result {
            Err(error) if !error.is::<Gone>() => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

async fn play(client: &mut TestClient, city: CityId, stop: &AtomicBool, matched: &AtomicU32) -> Result<()> {
    let enter = |request| ClientMessage::EnterCity { request, city };
    while client.request(enter).await?.is_err() {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    while !stop.load(Ordering::Relaxed) {
        client.command(random_range(1..100), [random_range(0..3), random_range(0..160)]);
        let before = client.mirror.matched;
        client.receive().await?.context(Gone(None))?;
        matched.fetch_add(client.mirror.matched - before, Ordering::Relaxed);
        if random_range(0..2000) == 0 {
            client.send(&ClientMessage::LeaveCity);
            return Ok(());
        }
    }
    Ok(())
}

/// Sends things to the cities all the time. When a commit fails nobody knows whether it happened: the table does.
async fn trade(game: &Game, cities: &[(CityId, i32)], stop: &AtomicBool) {
    while !stop.load(Ordering::Relaxed) {
        tokio::time::sleep(Duration::from_millis(random_range(0..20))).await;
        let empire = match &*game.server.read().await {
            Some(server) => server.server.world.empire.clone(),
            None => continue,
        };
        let work = async {
            let unit = empire.begin().await?;
            for _ in 0..random_range(1..4) {
                let (city, _) = cities[random_range(0..cities.len())];
                let input = [SYS_TREASURY_CREDIT, SYS_TREASURY_DEBIT, SYS_EXPORT, SYS_IMPORT][random_range(0..4)];
                RecordingRules::push(&unit, city, input, random_range(1..22), random_range(1..30)).await?;
            }
            if random_range(0..10) == 0 {
                return unit.rollback().await;
            }
            unit.commit().await
        };
        // a server that dies leaves its units without an answer
        let _ = tokio::time::timeout(Duration::from_secs(5), work).await;
    }
}

const PUSHED: &str = "select count(*) from test_pushed";

fn enough(pushed: i64, matched: &AtomicU32) -> bool {
    pushed > 100 && matched.load(Ordering::Relaxed) > 20
}

struct Chaos {
    seconds: u64,
    /// Out of 10 faults, how many are of the whole server and how many of the database.
    servers: u32,
    databases: u32,
}

async fn survive(chaos: Chaos) -> Result<()> {
    let game = Game::start(|config| {
        config.simulation.idle_grace = Duration::from_millis(500);
        config.simulation.max_failures = 1000;
    })
    .await;
    let mut players = Vec::new();
    let mut cities = Vec::new();
    for (slot, name) in [(1, "Lucius"), (2, "Marcus"), (3, "Gaius"), (4, "Titus")] {
        let (player, _, city) = game.settle(name, slot).await?;
        players.push((player, city));
        cities.push((city, slot));
    }
    let (stop, matched) = (AtomicBool::new(false), AtomicU32::new(0));
    // the last city has nobody inside, and sleeps between errands
    let playing = futures_util::future::try_join_all(
        players[..3].iter().map(|(player, city)| insist_on_playing(&game, player, *city, &stop, &matched)),
    );
    let faults = async {
        let mut counts = [0; 3];
        let started = Instant::now();
        // on a busy machine it takes longer until enough happened
        while started.elapsed() < Duration::from_secs(chaos.seconds)
            || (!enough(game.count(PUSHED).await, &matched) && started.elapsed() < Duration::from_secs(120))
        {
            tokio::time::sleep(Duration::from_millis(random_range(0..700))).await;
            let die = random_range(0..10);
            if die < chaos.servers {
                counts[0] += 1;
                game.crash().await;
                game.start_again().await;
            } else if die < chaos.servers + chaos.databases {
                counts[1] += 1;
                let sql = "select count(pg_terminate_backend(pid)) from pg_stat_activity
                           where datname = current_database() and pid <> pg_backend_pid()";
                game.count(sql).await;
            } else {
                let workers = game.workers();
                if !workers.is_empty() {
                    counts[2] += 1;
                    kill(workers[random_range(0..workers.len())]);
                }
            }
        }
        stop.store(true, Ordering::Relaxed);
        counts
    };
    let (played, (), counts) = tokio::join!(playing, trade(&game, &cities, &stop), faults);
    played?;
    game.eventually("select count(*) from inbox", 0).await?;
    game.stop().await;
    let pushed = verify(&game, &cities).await?;
    let [servers, databases, workers] = counts;
    println!(
        "{servers} servers, {databases} databases and {workers} workers killed: {pushed} inputs, {matched:?} hashes"
    );
    ensure!(enough(pushed as i64, &matched), "too little happened");
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_lost_when_workers_die() -> Result<()> {
    survive(Chaos { seconds: 10, servers: 0, databases: 0 }).await
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_lost_when_the_server_dies() -> Result<()> {
    survive(Chaos { seconds: 15, servers: 6, databases: 0 }).await
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_lost_when_the_database_hangs_up() -> Result<()> {
    survive(Chaos { seconds: 10, servers: 1, databases: 7 }).await
}

/// The player notices only a new snapshot.
#[tokio::test(flavor = "multi_thread")]
async fn a_dead_worker_is_replaced_without_disconnecting() -> Result<()> {
    let game = Game::start(|_| {}).await;
    let (_, mut client, _) = game.settle("Lucius", 1).await?;
    for round in 1..=5 {
        client.command(4, [10]);
        client.follow(300).await?;
        let workers = game.workers();
        assert_eq!(workers.len(), 1);
        kill(workers[0]);
        client.until("a new snapshot", |client| client.mirror.snapshots == 1 + round).await?;
    }
    let matched = client.mirror.matched;
    client.follow(1000).await?;
    assert!(client.mirror.mismatched.is_empty() && client.mirror.matched > matched + 5);
    assert_eq!(client.mirror.own.iter().filter(|(_, result)| *result != 0).count(), 0);
    Ok(())
}

async fn poisoned_by(kind: u16) -> Result<()> {
    let game = Game::start(|config| config.simulation.worker_timeout = Duration::from_millis(1500)).await;
    let (_, mut client, city) = game.settle("Lucius", 1).await?;
    client.command(10, [100]);
    client.follow(100).await?;
    // in the same turn as others that are innocent
    client.command(11, [1]);
    let culprit = client.command(kind, [2]);
    client.command(12, [3]);
    client.until("the verdict", |client| client.refused.contains(&(culprit, RequestError::Internal))).await?;
    client.command(13, [4]);
    let (snapshots, matched) = (client.mirror.snapshots, client.mirror.matched);
    // several snapshots later the culprit is still there to be looked at
    client.follow(3500).await?;
    assert!(client.mirror.mismatched.is_empty() && client.mirror.matched > matched);
    assert!(snapshots <= 2 && client.mirror.snapshots <= 2, "one new snapshot is enough");
    assert_eq!(client.refused, [(culprit, RequestError::Internal)]);
    assert_eq!(game.count("select count(*) from journal where quarantined").await, 1);
    game.stop().await;
    assert_eq!(game.count("select count(*) from stages where failure is not null").await, 0);
    assert!(!game.saved(StreamKey::City(city)).await?.is_doomed());
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_poisonous_command_is_skipped() -> Result<()> {
    poisoned_by(poison::CRASH).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_that_hangs_is_skipped() -> Result<()> {
    poisoned_by(poison::HANG).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_that_kills_the_next_tick_is_skipped() -> Result<()> {
    poisoned_by(poison::CRASH_IN_STEP).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_half_founded_city_leaves_nothing() -> Result<()> {
    let game = Game::start(|_| {}).await;
    for round in 0..12 {
        let name = format!("Player {round}");
        let player = Player::new(&name);
        let client = game.join(&player).await;
        let before = game.count("select count(*) from cities").await;
        client.send(&ClientMessage::FoundCity { request: 1, slot: 1 + before as i32, name: "Roma".into() });
        tokio::time::sleep(Duration::from_millis(random_range(0..60))).await;
        game.crash().await;
        game.start_again().await;
        let broken = "select count(*) from cities c where not exists
                      (select 1 from snapshots n join stages s on s.kind = n.kind and s.id = n.stage
                       where n.kind = 0 and n.stage = c.id)";
        assert_eq!(game.count(broken).await, 0);
        // either it exists and works, or the place is still free
        let mut client = game.join(&player).await;
        let city = match client.cities.first() {
            Some(&city) => city,
            None if before as i32 == crate::PLACES => return Ok(()),
            None => client.found_city(1 + before as i32, "Roma").await?,
        };
        client.enter(StreamKey::City(city)).await?;
        if before as i32 + 1 == crate::PLACES {
            break;
        }
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_city_that_cannot_run_is_given_up() -> Result<()> {
    let game = Game::start(|config| {
        config.simulation.max_failures = 3;
        config.simulation.failed_retry = Duration::from_secs(3);
    })
    .await;
    let (player, mut client, city) = game.settle("Lucius", 1).await?;
    client.follow(100).await?;
    // nobody can start a worker any more
    let program = game.config.simulation.worker.clone();
    let hidden = program.with_extension("hidden");
    std::fs::rename(&program, &hidden)?;
    kill(game.workers()[0]);
    client.until("the end of the stream", |client| !client.closed.is_empty()).await?;
    game.eventually("select count(*) from stages where failure is not null", 1).await?;
    let enter = |request| ClientMessage::EnterCity { request, city };
    assert_eq!(client.request(enter).await?, Err(RequestError::Internal));
    // the operator repairs it, and it is tried again after a while
    std::fs::rename(&hidden, &program)?;
    let started = Instant::now();
    while client.request(enter).await?.is_err() {
        ensure!(started.elapsed() < Duration::from_secs(20), "never tried again");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    client.follow(500).await?;
    assert_eq!(game.count("select count(*) from stages where failure is not null").await, 0);
    drop(player);
    Ok(())
}
