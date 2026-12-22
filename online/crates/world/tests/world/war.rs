//! Wars between fake cities with the rules of the empire, from the button of one player to the last legion in its fort.

use crate::{kill, Game, PLACES};
use anyhow::{ensure, Context, Result};
use claudius_protocol::kinds::FACTION_ATTACKER;
use claudius_protocol::{
    BattleId, BattleOutcome, CityId, ClientMessage, CloseReason, MarchId, MarchState, Notice, ReplyValue, RequestError,
    StreamKey, WorldUpdate,
};
use claudius_world::config::Config;
use claudius_world::testing::{fake_places, Player, TestClient};
use claudius_world::{economy, war};
use rand::random_range;
use std::time::{Duration, Instant};

const NOBODY_ON_THE_ROAD: &str = "select (select count(*) from marches where state < 5)
    + (select count(*) from legions where state < 3) + (select count(*) from cities where battle is not null)";

async fn game(change: impl FnOnce(&mut Config)) -> Game {
    Game::start_as(true, env!("CARGO_BIN_EXE_claudius-fake-worker").as_ref(), fake_places(PLACES), change).await
}

pub async fn check_books(game: &Game) -> Result<()> {
    let problems = war::audit(&mut game.database.client().await).await?;
    ensure!(problems.is_empty(), "{problems:#?}");
    let problems = economy::audit(&mut game.database.client().await).await?.problems;
    ensure!(problems.is_empty(), "{problems:#?}");
    ensure!(game.count("select count(*) from failed_events").await == 0, "some rules failed");
    Ok(())
}

pub async fn send(
    client: &mut TestClient,
    from: CityId,
    to: CityId,
    formations: &[i32],
    demand: Option<u8>,
) -> Result<MarchId> {
    let formations = formations.to_vec();
    let march = |request| ClientMessage::SendMarch { request, from, to, formations: formations.clone(), demand };
    match client.request(march).await? {
        Ok(ReplyValue::MarchSent(march)) => Ok(march),
        other => anyhow::bail!("{other:?}"),
    }
}

pub fn started(client: &TestClient) -> Option<BattleId> {
    client.notices.iter().find_map(|notice| match notice {
        Notice::SiegeStarted { battle, .. } => Some(*battle),
        _ => None,
    })
}

pub fn outcome(client: &TestClient) -> Option<BattleOutcome> {
    client.notices.iter().find_map(|notice| match notice {
        Notice::BattleOver { outcome, .. } => Some(outcome.clone()),
        _ => None,
    })
}

/// The states of a march that this player has seen, without repetitions.
pub fn states(client: &TestClient, march: MarchId) -> Vec<MarchState> {
    let state = |update: &WorldUpdate| match update {
        WorldUpdate::March(seen) if seen.id == march => Some(seen.state),
        _ => None,
    };
    let mut states: Vec<_> = client.other_updates.iter().filter_map(state).collect();
    states.dedup();
    states
}

#[tokio::test(flavor = "multi_thread")]
async fn a_war_from_beginning_to_end() -> Result<()> {
    // a city without its governor sleeps as soon as it has nothing to do, but not before
    let game = game(|config| config.simulation.errand_grace = Duration::from_millis(1)).await;
    let (_, mut defender, city) = game.settle("Lucius", 1).await?;
    let (_, mut attacker, home) = game.settle("Brennus", 2).await?;
    let mut stranger = game.join(&Player::new("Marcus")).await;
    attacker.send(&ClientMessage::LeaveCity);

    let demand = defender.slots[&1].produces[0];
    let wrong = |request| ClientMessage::SendMarch {
        request,
        from: home,
        to: city,
        formations: vec![1],
        demand: Some(attacker.slots[&2].produces[0]),
    };
    let wrong = wrong(1000);
    assert_eq!(attacker.request(|_| wrong.clone()).await?, Err(RequestError::Invalid));
    let march = send(&mut attacker, home, city, &[1, 2, 3], Some(demand)).await?;
    defender.until("the siege", |client| !client.closed.is_empty()).await?;
    let battle = started(&defender).context("a battle")?;
    assert_eq!(defender.closed, [(StreamKey::City(city), CloseReason::Besieged(battle))]);
    let approaching = |notice: &Notice| matches!(notice, Notice::ArmyApproaching { soldiers: 48, .. });
    assert!(approaching(&defender.notices[0]), "{:?}", defender.notices);
    let enter = |request| ClientMessage::EnterBattle { request, battle };
    assert_eq!(stranger.request(enter).await?, Err(RequestError::NotYours));
    // soldiers with a human fight better, in the fake world
    attacker.enter(StreamKey::Battle(battle)).await?;
    attacker.until("the end", |client| outcome(client).is_some()).await?;
    defender.until("the end", |client| outcome(client).is_some()).await?;
    let result = outcome(&attacker).unwrap();
    assert_eq!(outcome(&defender), Some(result.clone()));
    assert!(result.attacker_won && result.defender_losses == 48 && !result.loot.is_empty(), "{result:?}");
    let shield = |client: &TestClient| client.world_cities[&city].shield_until;
    defender.until("the shield", |client| shield(client).is_some()).await?;
    assert!(stranger.request(enter).await?.is_err());

    attacker.until("the way back", |client| client.other_updates.contains(&WorldUpdate::MarchGone(march))).await?;
    let journey = [MarchState::Mobilizing, MarchState::Marching, MarchState::Fighting(battle), MarchState::Returning];
    assert_eq!(states(&attacker, march), journey);
    assert!(journey[1..3].starts_with(&states(&defender, march)[..1]), "{:?}", states(&defender, march));
    assert_eq!(states(&stranger, march), []);
    let has_tribute = |update: &WorldUpdate| matches!(update, WorldUpdate::Tribute(t) if (t.from, t.to, t.resource) == (city, home, demand));
    assert!(attacker.other_updates.iter().any(has_tribute));

    game.eventually(NOBODY_ON_THE_ROAD, 0).await?;
    game.eventually("select count(*) from shipments", 0).await?;
    check_books(&game).await?;
    assert_eq!(game.count("select max(tries)::bigint from legions").await, 0, "a city slept before it had finished");
    game.stop().await;
    let (loser, winner) = (game.saved(StreamKey::City(city)).await?, game.saved(StreamKey::City(home)).await?);
    assert_eq!((loser.soldiers(), winner.soldiers()), (0, 48 - result.attacker_losses));
    for resource in 1..22 {
        let taken = result.loot.iter().find(|(id, _)| usize::from(*id) == resource).map_or(0, |(_, loads)| *loads);
        let at_first = if resource % 2 == 1 { 20 } else { 0 };
        assert_eq!((loser.stored(resource), winner.stored(resource)), (at_first - taken, at_first + taken));
    }
    Ok(())
}

/// Eight cities attack each other while the server and the workers die.
#[tokio::test(flavor = "multi_thread")]
async fn wars_survive_crashes() -> Result<()> {
    let game = game(|config| {
        config.simulation.max_failures = 1000;
        config.simulation.idle_grace = Duration::from_millis(500);
        config.simulation.max_active_cities = 4;
        config.server.cities_per_account = 1;
    })
    .await;
    let mut cities = Vec::new();
    for slot in 1..=PLACES {
        let (_, client, city) = game.settle(&format!("Player {slot}"), slot).await?;
        cities.push((client.account, city));
    }
    let started = Instant::now();
    let mut faults = [0, 0];
    let over = "select count(*) from battles where state = 2";
    while started.elapsed() < Duration::from_secs(20)
        || (game.count(over).await < 8 && started.elapsed() < Duration::from_secs(120))
    {
        let empire = game.world().await.empire.clone();
        let (account, from) = cities[random_range(0..cities.len())];
        let (_, to) = cities[random_range(0..cities.len())];
        let formations = vec![random_range(1..=3)];
        let request = ClientMessage::SendMarch { request: 1, from, to, formations, demand: None };
        let work = async {
            // the shields of the fast world are not faster than the others
            let mut unit = empire.begin().await?;
            unit.db().execute("update cities set shield_until = null", &[]).await?;
            match war::handle_request(&mut unit, account, &request).await? {
                Ok(_) => unit.commit().await,
                Err(_) => unit.rollback().await,
            }
        };
        let _ = tokio::time::timeout(Duration::from_secs(5), work).await;
        tokio::time::sleep(Duration::from_millis(random_range(0..150))).await;
        match random_range(0..12) {
            0 => {
                faults[0] += 1;
                game.crash().await;
                game.start_again().await;
            }
            1..3 => {
                let workers = game.workers();
                if !workers.is_empty() {
                    faults[1] += 1;
                    kill(workers[random_range(0..workers.len())]);
                }
            }
            _ => {}
        }
    }
    game.eventually(NOBODY_ON_THE_ROAD, 0).await?;
    game.eventually("select count(*) from shipments", 0).await?;
    game.eventually("select count(*) from inbox", 0).await?;
    check_books(&game).await?;
    let (battles, marches) = (game.count(over).await, game.count("select count(*) from marches").await);
    println!("{marches} marches, {battles} battles, {} servers and {} workers killed", faults[0], faults[1]);
    game.stop().await;
    for &(_, city) in &cities {
        let sql = format!(
            "select 48 - (select coalesce(sum(defender_losses), 0) from battles where city = {city})
                 - (select coalesce(sum(departed - home), 0) from legions l join marches m on m.id = l.march
                    where m.origin = {city})"
        );
        let expected = game.count(&sql).await;
        assert_eq!(i64::from(game.saved(StreamKey::City(city)).await?.soldiers()), expected, "soldiers of {city}");
    }
    assert!(battles >= 5, "not much of a war");
    let _ = FACTION_ATTACKER;
    Ok(())
}
