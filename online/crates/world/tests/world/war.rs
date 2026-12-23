//! Wars between fake cities with the rules of the empire, from the button of one player to the last legion in its fort.

use crate::{decode, kill, Game, PLACES, UNSAVED};
use anyhow::{ensure, Context, Result};
use claudius_protocol::{
    BattleId, BattleOutcome, CityId, ClientMessage, CloseReason, MarchId, MarchState, Notice, ReplyValue, RequestError,
    SimInput, SocietyRequest, StreamKey, WorldUpdate,
};
use claudius_world::config::Config;
use claudius_world::testing::{fake_places, Player, TestClient};
use claudius_world::{economy, society, war};
use rand::random_range;
use std::time::{Duration, Instant};

pub const NOBODY_ON_THE_ROAD: &str = "select (select count(*) from marches where state <> 5)
    + (select count(*) from legions where state < 3) + (select count(*) from cities where battle is not null)";

pub async fn game(change: impl FnOnce(&mut Config)) -> Game {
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

/// All of them become members of the alliance of the first one.
pub async fn ally(game: &Game, clients: &mut [&mut TestClient]) -> Result<()> {
    async fn done(client: &mut TestClient, what: SocietyRequest) -> Result<()> {
        let reply = client.request(|request| ClientMessage::Society { request, what: what.clone() }).await?;
        ensure!(reply == Ok(ReplyValue::Done), "{what:?}: {reply:?}");
        Ok(())
    }
    let [founder, others @ ..] = clients else { return Ok(()) };
    done(founder, SocietyRequest::FoundAlliance { name: "Foedus".into() }).await?;
    for member in others {
        done(founder, SocietyRequest::Invite { to: member.account }).await?;
        let sql = format!("select max(id) from proposals where receiver = {} and not closed", member.account);
        done(member, SocietyRequest::Answer { proposal: game.count(&sql).await, accept: true }).await?;
    }
    Ok(())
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
    let (winner, mut attacker, home) = game.settle("Brennus", 2).await?;
    let mut stranger = game.join(&Player::new("Marcus")).await;
    attacker.send(&ClientMessage::LeaveCity);

    let demand = defender.slots[&1].produces[0];
    let elsewhere = attacker.slots[&2].produces[0];
    assert_ne!(demand, elsewhere);
    let refused = send(&mut attacker, home, city, &[1], Some(elsewhere)).await.unwrap_err();
    assert_eq!(refused.to_string(), "Err(Invalid)");
    let march = send(&mut attacker, home, city, &[1, 2, 3], Some(demand)).await?;
    defender.until("the siege", |client| !client.closed.is_empty()).await?;
    let battle = started(&defender).context("a battle")?;
    assert_eq!(defender.closed, [(StreamKey::City(city), CloseReason::Besieged(battle))]);
    let approaching = |notice: &Notice| matches!(notice, Notice::ArmyApproaching { soldiers: 48, .. });
    let first = defender.notices.iter().find(|notice| !matches!(notice, Notice::Goals(_) | Notice::Works(_)));
    assert!(first.is_some_and(approaching), "{:?}", defender.notices);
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
    collect(&game, &[(winner, home)]).await?;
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

/// Goods and money wait for a city that sleeps until its governor goes there, and he may have to wait for a place.
async fn collect(game: &Game, governors: &[(Player, CityId)]) -> Result<()> {
    let visits = async {
        loop {
            let mut waiting = game.count("select count(*) from shipments").await;
            for (player, city) in governors {
                let inputs = game.count(&format!("select count(*) from inbox where kind = 0 and stage = {city}")).await;
                if inputs > 0 {
                    let mut client = game.join(player).await;
                    let _ = client.request(|request| ClientMessage::EnterCity { request, city: *city }).await?;
                }
                waiting += inputs;
            }
            if waiting == 0 {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(60), visits).await.context("there are goods that no city takes")?
}

/// The legions that a city sent and the battles that it was in, for whoever has to find out where its soldiers are.
async fn history(game: &Game, city: CityId) -> Result<String> {
    let saved = game.saved(StreamKey::City(city)).await?;
    let mut lines = format!("\nThe city {city}: {saved:?}");
    let sql = "select tick, idx, input from journal j where kind = 0 and stage = $1
               and tick > (select max(tick) from snapshots s where s.kind = 0 and s.stage = $1) order by tick, idx";
    for row in game.db.query(sql, &[&city]).await? {
        let input: SimInput = postcard::from_bytes(row.get(2))?;
        lines += &format!("\n  and then, in tick {}: {input:?}", row.get::<_, i64>(0));
    }
    lines += "\nIts legions:";
    let sql =
        "select format('march %s, legion %s: formation %s, departed %s, alive %s, home %s, %s tries', m.id, l.ref,
                   l.formation, l.departed, l.alive, l.home, l.tries)
               from legions l join marches m on m.id = l.march where m.origin = $1 order by l.ref";
    for row in game.db.query(sql, &[&city]).await? {
        lines += &format!("\n  {}", row.get::<_, &str>(0));
    }
    let sql = "select format('battle %s: %s fell, looks %s, ticks %s to %s, legions (formation, before, after) %s', b.id,
                   b.defender_losses, b.looks, r.base_tick, r.final_tick,
                   array(select (slot, initial, alive) from battle_legions where battle = b.id and faction = 1 order by slot)),
                   r.base
               from battles b left join battle_replays r on r.battle = b.id where b.city = $1 order by b.id";
    for row in game.db.query(sql, &[&city]).await? {
        lines += &format!("\n{}", row.get::<_, &str>(0));
        if let Some(base) = row.get::<_, Option<&[u8]>>(1) {
            lines += &format!("\n  it began with {:?}", decode(base)?);
        }
    }
    Ok(lines)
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
    let (mut cities, mut governors) = (Vec::new(), Vec::new());
    for slot in 1..=PLACES {
        let (player, client, city) = game.settle(&format!("Player {slot}"), slot).await?;
        cities.push((client.account, city));
        governors.push((player, city));
    }
    // half of them help each other against the others
    let allies = cities.len() / 2;
    let mut friends = Vec::new();
    for (player, _) in &governors[..allies] {
        // without entering their cities: there is no place for all
        friends.push(game.join(player).await);
    }
    ally(&game, &mut friends.iter_mut().collect::<Vec<_>>()).await?;
    drop(friends);
    let started = Instant::now();
    let mut faults = [0, 0];
    let over = "select count(*) from battles where state = 2";
    let helped = "select count(*) from battle_helpers where has_fought";
    while started.elapsed() < Duration::from_secs(20)
        || ((game.count(over).await < 8 || game.count(helped).await < 2)
            && started.elapsed() < Duration::from_secs(120))
    {
        let empire = game.world().await.empire.clone();
        let is_help = random_range(0..5) < 2;
        let known = if is_help { allies } else { cities.len() };
        let (mut account, mut from) = cities[random_range(0..known)];
        let (_, mut to) = cities[random_range(0..known)];
        // half of the attacks are of those who have no allies, against a city with a camp
        let camp = game.count("select coalesce(min(target), 0) from marches where state = 7").await;
        if !is_help && camp > 0 && random_range(0..2) == 0 {
            (account, from) = cities[random_range(allies..cities.len())];
            to = camp;
        }
        let formations = vec![random_range(1..=3)];
        let request = if is_help {
            ClientMessage::Reinforce { request: 1, from, to, formations }
        } else {
            ClientMessage::SendMarch { request: 1, from, to, formations, demand: None }
        };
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
    // those who camp stay there as long as the alliance lasts
    game.eventually("select count(*) from marches where state in (0, 1)", 0).await?;
    let camped = game.count("select count(*) from marches where state = 7").await;
    for &(account, _) in &cities[..allies] {
        let mut unit = game.world().await.empire.begin().await?;
        let left = society::handle_request(&mut unit, account, &SocietyRequest::LeaveAlliance).await?;
        // the last one had nobody to leave
        match left {
            Ok(_) => unit.commit().await?,
            Err(_) => unit.rollback().await?,
        }
    }
    game.eventually(NOBODY_ON_THE_ROAD, 0).await?;
    collect(&game, &governors).await?;
    // the last server may stop before every city had a place, and then the snapshot is not the last that happened to it
    game.eventually(UNSAVED, 0).await?;
    check_books(&game).await?;
    let (battles, marches) = (game.count(over).await, game.count("select count(*) from marches").await);
    let sql = "select count(*) from marches where mission = 3 and exists (select 1 from legions where march = marches.id and departed > 0)";
    let (reinforcements, helped) = (game.count(sql).await, game.count(helped).await);
    println!(
        "{marches} marches, {battles} battles, {reinforcements} reinforcements that fought {helped} times, {camped} \
         camped at the end, {} servers and {} workers killed",
        faults[0], faults[1]
    );
    game.stop().await;
    for &(_, city) in &cities {
        let sql = format!(
            "select 48 - (select coalesce(sum(defender_losses), 0) from battles where city = {city})
                 - (select coalesce(sum(l.departed - l.home), 0) from legions l join marches m on m.id = l.march
                    where m.origin = {city})"
        );
        let expected = game.count(&sql).await;
        let soldiers = i64::from(game.saved(StreamKey::City(city)).await?.soldiers());
        ensure!(soldiers == expected, "{soldiers} soldiers instead of {expected}.{}", history(&game, city).await?);
    }
    assert!(battles >= 5 && helped > 0, "not much of a war");
    Ok(())
}
