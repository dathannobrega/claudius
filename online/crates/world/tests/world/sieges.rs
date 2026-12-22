use crate::crashes::verify;
use crate::{kill, signal, Game};
use anyhow::{ensure, Result};
use claudius_protocol::kinds::*;
use claudius_protocol::{AccountId, BattleId, CityId, ClientMessage, CloseReason, ReplyValue, RequestError, StreamKey};
use claudius_world::replay::replay;
use claudius_world::testing::{Player, RecordingRules, TestClient};
use rand::random_range;
use std::time::{Duration, Instant};

pub async fn besiege(client: &mut TestClient, to: CityId) -> Result<BattleId> {
    let march = |request| ClientMessage::SendMarch { request, from: 0, to, formations: vec![1, 2, 3], demand: None };
    match client.request(march).await? {
        Ok(ReplyValue::MarchSent(battle)) => Ok(battle),
        other => anyhow::bail!("{other:?}"),
    }
}

fn is_clean(client: &TestClient) {
    assert!(client.mirror.mismatched.is_empty(), "different at the ticks {:?}", client.mirror.mismatched);
}

/// Everything that a finished battle leaves behind.
pub async fn check_end(game: &Game, battle: BattleId, city: CityId) -> Result<()> {
    game.eventually(&format!("select count(*) from cities where id = {city} and battle is null"), 1).await?;
    assert_eq!(game.count("select count(*) from stages where kind = 1").await, 0);
    for table in ["inbox", "journal", "snapshots", "seen_events"] {
        let sql = format!("select count(*) from {table} where kind = 1 and stage = {battle}");
        assert_eq!(game.count(&sql).await, 0, "{table}");
    }
    let once = |event: u16| {
        format!("select count(*) from test_events where stage_kind = 1 and stage = {battle} and event = {event}")
    };
    assert_eq!(game.count(&once(EVT_BATTLE_ENDED)).await, 1);
    assert_eq!(game.count(&once(EVT_BATTLE_FINISHED)).await, 1);
    let replay = replay(&game.config, battle).await?;
    assert!(replay.matches(), "{replay:?}");
    assert!(replay.ticks > 0 && replay.inputs >= 5);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn both_sides_fight() -> Result<()> {
    let game = Game::start(|_| {}).await;
    let (_, mut defender, city) = game.settle("Lucius", 1).await?;
    let mut attacker = game.join(&Player::new("Brennus")).await;
    let mut stranger = game.join(&Player::new("Marcus")).await;
    defender.command(20, [30]);
    defender.follow(300).await?;

    let battle = besiege(&mut attacker, city).await?;
    defender.until("the siege", |client| !client.closed.is_empty()).await?;
    assert_eq!(defender.closed, [(StreamKey::City(city), CloseReason::Besieged(battle))]);
    let frozen_at = defender.mirror.tick;
    let enter_city = |request| ClientMessage::EnterCity { request, city };
    assert_eq!(defender.request(enter_city).await?, Err(RequestError::Besieged));
    let enter_battle = |request| ClientMessage::EnterBattle { request, battle };
    assert_eq!(stranger.request(enter_battle).await?, Err(RequestError::NotYours));

    // things for the city wait until the end
    let world = game.world().await;
    let unit = world.empire.begin().await?;
    RecordingRules::push(&unit, city, SYS_IMPORT, 2, 3).await?;
    unit.commit().await?;

    let key = StreamKey::Battle(battle);
    tokio::try_join!(defender.enter(key), attacker.enter(key))?;
    assert!(defender.mirror.tick >= frozen_at);
    for (client, control) in [(&mut defender, 0), (&mut attacker, 1)] {
        client.until("control", |c| c.mirror.fake().control().is_some_and(|c| c[control] == CONTROL_HUMAN)).await?;
        let legion = if control == 0 { 1 } else { 0 };
        client.command(CMD_LEGION_MOVE, [legion, 40, 40, 0]);
        let city_command = client.command(20, [1]);
        client.until("a refusal", |client| !client.refused.is_empty()).await?;
        assert_eq!(client.refused, [(city_command, RequestError::Besieged)]);
        client.follow(100).await?;
        assert_eq!(client.mirror.own.last().map(|own| own.1), Some(0));
    }
    // the AI takes over who leaves, after a moment
    defender.send(&ClientMessage::LeaveCity);
    attacker
        .until("the AI", |client| client.mirror.fake().control().is_some_and(|control| control[0] == CONTROL_AI))
        .await?;
    defender.enter(key).await?;
    let is_human = |c: &TestClient| c.mirror.fake().control().is_some_and(|control| control[0] == CONTROL_HUMAN);
    defender.until("control again", is_human).await?;

    attacker.command(CMD_BATTLE_RETREAT_ALL, []);
    for client in [&mut defender, &mut attacker] {
        client.closed.clear();
        client.until("the end", |client| !client.closed.is_empty()).await?;
        assert_eq!(client.closed, [(key, CloseReason::BattleOver)]);
        is_clean(client);
        assert!(client.mirror.matched > 0);
    }
    check_end(&game, battle, city).await?;
    assert_eq!(attacker.request(enter_battle).await?, Err(RequestError::NotYours));

    // the city goes on after the battle, not from before it
    let over_at = game.count(&format!("select final_tick from battle_replays where battle = {battle}")).await;
    defender.enter(StreamKey::City(city)).await?;
    assert!(i64::from(defender.mirror.tick) >= over_at);
    defender.follow(500).await?;
    is_clean(&defender);
    game.eventually("select count(*) from inbox", 0).await?;
    game.stop().await;
    verify(&game, &[(city, 1)]).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sleeping_city_is_besieged_without_anybody() -> Result<()> {
    let game = Game::start(|config| config.simulation.idle_grace = Duration::from_millis(100)).await;
    let (player, client, city) = game.settle("Lucius", 1).await?;
    drop(client);
    for _ in 0..500 {
        if game.world().await.metrics().cities_active.get() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let mut attacker = game.join(&Player::new("Brennus")).await;
    let battle = besiege(&mut attacker, city).await?;
    check_end(&game, battle, city).await?;
    let after = game.saved(StreamKey::City(city)).await?;
    assert!(after.soldiers() < 48 && after.control().is_none());
    let mut client = game.join(&player).await;
    client.enter(StreamKey::City(city)).await?;
    client.follow(300).await?;
    is_clean(&client);
    Ok(())
}

async fn siege(game: &Game, attacker: AccountId, city: CityId) -> Result<BattleId> {
    let world = game.world().await;
    let unit = world.empire.begin().await?;
    let battle = RecordingRules::besiege(&unit, attacker, city, 3, random_range(200..1500)).await?;
    unit.commit().await?;
    Ok(battle)
}

/// When the battle finishes, a slow worker still has turns to simulate, some of them with a hash. The replay must end
/// with the hash of the last one.
#[tokio::test(flavor = "multi_thread")]
async fn a_late_worker_ends_the_battle_well() -> Result<()> {
    let game = Game::start(|config| config.simulation.turn = Duration::from_millis(200)).await;
    let (_, client, city) = game.settle("Lucius", 1).await?;
    let attacker = client.account;
    drop(client);
    let mut was_late = 0;
    for _ in 0..10 {
        let battle = siege(&game, attacker, city).await?;
        let ended = format!("select count(*) from test_events where stage = {battle} and event = {EVT_BATTLE_ENDED}");
        game.eventually(&ended, 1).await?;
        // the input that finishes the battle waits for the next turn
        let workers = game.workers();
        workers.iter().for_each(|&worker| signal(worker, libc::SIGSTOP));
        was_late += game.count(&format!("select count(*) from inbox where kind = 1 and stage = {battle}")).await;
        tokio::time::sleep(Duration::from_millis(900)).await;
        workers.iter().for_each(|&worker| signal(worker, libc::SIGCONT));
        check_end(&game, battle, city).await?;
        if was_late >= 3 {
            return Ok(());
        }
    }
    anyhow::bail!("the worker was late only {was_late} times")
}

/// Whatever is happening when the server or a worker dies, the battle has one end.
#[tokio::test(flavor = "multi_thread")]
async fn sieges_survive_crashes() -> Result<()> {
    let game = Game::start(|config| {
        config.simulation.max_failures = 1000;
        config.simulation.idle_grace = Duration::from_millis(500);
    })
    .await;
    let (player, client, city) = game.settle("Lucius", 1).await?;
    let attacker = client.account;
    drop(client);
    let mut faults = [0, 0];
    for round in 0..12 {
        // the city may be awake, waking up, with work to do, or asleep
        let mut client = game.join(&player).await;
        if round % 3 != 0 {
            client.enter(StreamKey::City(city)).await?;
            client.command(8, [1]);
            client.follow(random_range(1..300)).await?;
        }
        let unit = game.world().await.empire.begin().await?;
        RecordingRules::push(&unit, city, SYS_EXPORT, 3, 1).await?;
        unit.commit().await?;
        let battle = siege(&game, attacker, city).await?;
        let over = format!("select count(*) from battle_replays where battle = {battle}");
        let started = Instant::now();
        while game.count(&over).await == 0 {
            ensure!(started.elapsed() < Duration::from_secs(60), "the battle {battle} does not end");
            tokio::time::sleep(Duration::from_millis(random_range(0..500))).await;
            if random_range(0..2) == 0 {
                faults[0] += 1;
                game.crash().await;
                game.start_again().await;
            } else if let Some(&worker) = game.workers().first() {
                faults[1] += 1;
                kill(worker);
            }
        }
        is_clean(&client);
        check_end(&game, battle, city).await?;
    }
    println!("12 sieges, {} servers and {} workers killed", faults[0], faults[1]);
    game.eventually("select count(*) from inbox", 0).await?;
    game.stop().await;
    verify(&game, &[(city, 1)]).await?;
    assert_eq!(game.saved(StreamKey::City(city)).await?.refs().len(), 12);
    Ok(())
}
