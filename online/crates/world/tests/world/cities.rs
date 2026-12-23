use crate::crashes::verify;
use crate::{Game, UNSAVED};
use anyhow::Result;
use claudius_ipc::Engine;
use claudius_protocol::kinds::*;
use claudius_protocol::{
    ClientMessage, CloseReason, GoalRequest, Missed, MissedKind, Mission, Notice, RequestError, Side, SimInput,
    StreamKey,
};
use claudius_world::empire::Delivery;
use claudius_world::testing::{Player, RecordingRules};
use std::time::Duration;

const IRON: u8 = 10;

const ASLEEP: &str = "select count(*) from stages s where kind = 0 and not exists
                      (select 1 from snapshots n where n.kind = 0 and n.stage = s.id and n.tick >= s.confirmed_tick)";

async fn wait_for_sleep(game: &Game) -> Result<()> {
    for _ in 0..500 {
        if game.world().await.metrics().cities_active.get() == 0 {
            return game.eventually(ASLEEP, 0).await;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    anyhow::bail!("the city does not sleep")
}

#[tokio::test(flavor = "multi_thread")]
async fn cities_sleep_and_wake_up() -> Result<()> {
    let game = Game::start(|config| config.simulation.idle_grace = Duration::from_millis(300)).await;
    let (_, mut client, city) = game.settle("Lucius", 1).await?;
    client.command(5, [100]);
    client.follow(300).await?;
    client.send(&ClientMessage::LeaveCity);
    client.until("the end of the stream", |client| !client.closed.is_empty()).await?;
    let left_at = client.mirror.tick;
    wait_for_sleep(&game).await?;
    assert!(game.workers().is_empty());
    let asleep = game.saved(StreamKey::City(city)).await?;
    assert!(asleep.tick() >= left_at);

    // time does not go by for a city that sleeps, and this can wait
    let world = game.world().await;
    let unit = world.empire.begin().await?;
    let credit = SimInput::new(SYS_TREASURY_CREDIT, FACTION_CITY, [77, 0, 500]);
    unit.push_input(StreamKey::City(city), &credit, Delivery::WhenAwake).await?;
    unit.commit().await?;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(world.metrics().cities_active.get(), 0);
    assert_eq!(game.saved(StreamKey::City(city)).await?, asleep);

    // this cannot
    let unit = world.empire.begin().await?;
    let debit = RecordingRules::push(&unit, city, SYS_TREASURY_DEBIT, 0, 300).await?;
    unit.commit().await?;
    game.eventually("select count(*) from test_events", 1).await?;
    wait_for_sleep(&game).await?;
    let after = game.saved(StreamKey::City(city)).await?;
    assert_eq!(after.refs(), [77, debit]);

    client.enter(StreamKey::City(city)).await?;
    client.follow(500).await?;
    assert!(client.mirror.mismatched.is_empty() && client.mirror.matched > 0);
    assert_eq!(client.mirror.fake().refs(), [77, debit]);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn idle_cities_make_room() -> Result<()> {
    let game = Game::start(|config| config.simulation.max_active_cities = 1).await;
    let (_, mut lucius, first) = game.settle("Lucius", 1).await?;
    let mut marcus = game.join(&Player::new("Marcus")).await;
    let second = marcus.found_city(2, "Capua").await?;
    let enter = |request| ClientMessage::EnterCity { request, city: second };
    assert_eq!(marcus.request(enter).await?, Err(RequestError::LimitReached));
    lucius.send(&ClientMessage::LeaveCity);
    lucius.until("the end of the stream", |client| !client.closed.is_empty()).await?;
    marcus.enter(StreamKey::City(second)).await?;
    marcus.follow(200).await?;
    assert_eq!(game.world().await.metrics().cities_active.get(), 1);

    // an errand waits for its turn
    let world = game.world().await;
    let unit = world.empire.begin().await?;
    RecordingRules::push(&unit, first, SYS_EXPORT, 1, 5).await?;
    unit.commit().await?;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(game.count("select count(*) from test_events").await, 0);
    marcus.close();
    marcus.end().await?;
    drop(marcus);
    // nobody asks for the place, so the other city goes to sleep on its own
    let world = game.world().await;
    assert_eq!(world.metrics().stages_waiting.get(), 1);
    Ok(())
}

async fn leave(client: &mut claudius_world::testing::TestClient) -> Result<()> {
    client.send(&ClientMessage::LeaveCity);
    client.until("the end of the stream", |client| !client.closed.is_empty()).await
}

const RESTING: &str = "select count(*) from cities where not governor_present and governor_left is not null";

#[tokio::test(flavor = "multi_thread")]
async fn a_city_goes_on_slowly_without_its_governor() -> Result<()> {
    let game = Game::start(|config| {
        config.simulation.idle_grace = Duration::from_millis(300);
        config.simulation.absence_time = Duration::from_secs(4);
    })
    .await;
    let (_, mut client, city) = game.settle("Lucius", 1).await?;
    client.follow(300).await?;
    assert!(!client.mirror.fake().is_away());
    let world = game.world().await;
    leave(&mut client).await?;
    assert_eq!(game.count(RESTING).await, 0);
    game.eventually(RESTING, 1).await?;

    // a tenth of 1000 ticks per second. Every 200 ms the database hears about them
    let tick = "select confirmed_tick from stages";
    tokio::time::sleep(Duration::from_millis(500)).await;
    let (before, started) = (game.count(tick).await, std::time::Instant::now());
    assert_eq!((world.metrics().cities_active.get(), world.metrics().cities_resting.get()), (1, 1));
    tokio::time::sleep(Duration::from_secs(2)).await;
    let rate = (game.count(tick).await - before) as f64 / started.elapsed().as_secs_f64();
    assert!((60.0..140.0).contains(&rate), "{rate} ticks per second");

    // and then it sleeps
    wait_for_sleep(&game).await?;
    assert_eq!(world.metrics().cities_resting.get(), 0);
    let asleep = game.saved(StreamKey::City(city)).await?;
    assert!(asleep.is_away());
    client.enter(StreamKey::City(city)).await?;
    client.follow(500).await?;
    assert!(!client.mirror.fake().is_away());
    assert!(client.mirror.mismatched.is_empty() && client.mirror.matched > 0);
    game.eventually("select count(*) from cities where governor_present", 1).await
}

/// A game that was left open earns no more than a city without its governor.
#[tokio::test(flavor = "multi_thread")]
async fn whoever_does_nothing_leaves_his_city() -> Result<()> {
    let game = Game::start(|config| {
        config.simulation.attention_time = Duration::from_millis(1500);
        config.simulation.idle_grace = Duration::from_millis(300);
        config.simulation.absence_time = Duration::from_secs(600);
    })
    .await;
    let (_, mut client, city) = game.settle("Lucius", 1).await?;
    let started = std::time::Instant::now();
    // orders keep him there, whatever they are
    for i in 0..6 {
        client.follow(400).await?;
        match i % 3 {
            0 => drop(client.command(5, [100])),
            1 => client.send(&ClientMessage::Chat { text: "ave".into() }),
            _ => {
                let request = |request| ClientMessage::CancelOrder { request, order: 1 };
                assert_eq!(client.request(request).await?, Err(RequestError::Refused));
            }
        }
    }
    assert!(started.elapsed() > Duration::from_millis(2000));
    assert!(client.closed.is_empty());

    // what his program says by itself does not
    let last_order = std::time::Instant::now();
    let mut nonce = 0;
    while client.closed.is_empty() {
        assert!(last_order.elapsed() < Duration::from_secs(10), "he is still there");
        nonce += 1;
        client.send(&ClientMessage::Ping { nonce });
        client.send(&ClientMessage::Goals { request: 1000 + nonce, what: GoalRequest::Rankings });
        client.until("a pong", |client| client.pongs.contains(&nonce)).await?;
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(last_order.elapsed() > Duration::from_millis(1400));
    assert_eq!(client.closed, [(StreamKey::City(city), CloseReason::Idle)]);
    game.eventually(RESTING, 1).await?;

    // on the map nothing happens to him, and his orders for the city are refused until he enters again
    let seq = client.command(5, [100]);
    client.until("the refusal", |client| !client.refused.is_empty()).await?;
    assert_eq!(client.refused, [(seq, RequestError::NotInCity)]);
    client.enter(StreamKey::City(city)).await?;
    client.follow(300).await?;
    assert!(client.mirror.mismatched.is_empty() && client.mirror.matched > 0);
    game.eventually("select count(*) from cities where governor_present", 1).await
}

#[tokio::test(flavor = "multi_thread")]
async fn cities_without_governor_go_on_after_a_crash() -> Result<()> {
    let game = Game::start(|config| {
        config.simulation.idle_grace = Duration::from_millis(300);
        config.simulation.absence_time = Duration::from_secs(600);
    })
    .await;
    let (_, mut first, _) = game.settle("Lucius", 1).await?;
    let (_, mut second, _) = game.settle("Marcus", 2).await?;
    first.follow(300).await?;
    second.follow(300).await?;
    leave(&mut first).await?;
    game.eventually(RESTING, 1).await?;
    // one of them was alone, and the governor of the other one does not come back
    game.crash().await;
    game.start_again().await;
    game.eventually(RESTING, 2).await?;
    let world = game.world().await;
    assert_eq!((world.metrics().cities_active.get(), world.metrics().stages_failed_total.get()), (2, 0));
    let tick = "select min(confirmed_tick) from stages";
    let before = game.count(tick).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(game.count(tick).await > before + 40);
    Ok(())
}

/// Things that a player is told about, some of them more than once.
async fn news(game: &Game, account: i64, city: i64) -> Result<()> {
    let world = game.world().await;
    let mut unit = world.empire.begin().await?;
    let trade = |quantity| Notice::TradeDone { city, side: Side::Sell, resource: IRON, quantity, unit_price: 100 };
    unit.notify(account, trade(3));
    unit.notify(account, trade(4));
    unit.notify(account, Notice::WarehousesFull { city, resource: IRON, waiting: 9 });
    unit.notify(account, Notice::WarehousesFull { city, resource: IRON, waiting: 2 });
    unit.notify(account, Notice::ArmyApproaching { march: 1, city, arrives: 1, soldiers: 1, mission: Mission::Siege });
    let mark = unit.mark().await?;
    unit.notify(account, trade(1000));
    unit.undo_to(mark).await?;
    unit.commit().await
}

#[tokio::test(flavor = "multi_thread")]
async fn whoever_comes_back_hears_what_he_missed() -> Result<()> {
    let game = Game::start(|config| {
        config.simulation.idle_grace = Duration::from_millis(300);
        config.simulation.absence_time = Duration::from_secs(600);
    })
    .await;
    let (lucius, mut client, city) = game.settle("Lucius", 1).await?;
    client.follow(300).await?;
    let account = client.account;
    // he is there, and hears everything at once
    assert_eq!(client.away, []);
    news(&game, account, city).await?;
    client.until("the notices", |client| client.notices.len() == 5).await?;
    assert_eq!(game.count("select count(*) from missed").await, 0);
    client.close();
    client.end().await?;
    let left_at = client.mirror.tick;
    game.eventually(RESTING, 1).await?;
    news(&game, account, city).await?;
    news(&game, account, city).await?;

    let mut client = game.join(&lucius).await;
    // looking at the empire is not entering the city
    assert_eq!(client.away, []);
    client.enter(StreamKey::City(city)).await?;
    client.follow(200).await?;
    let [away] = &client.away[..] else { anyhow::bail!("{:?}", client.away) };
    let missed =
        |kind, times, quantity, denarii| Missed { kind, city, resource: IRON, battle: 0, times, quantity, denarii };
    let sold = missed(MissedKind::Sold, 4, 14, 1400);
    assert_eq!(away.missed, [sold, missed(MissedKind::WarehousesFull, 4, 2, 0)]);
    assert!(away.city == city && away.since.is_some() && away.tick >= left_at, "{away:?}");

    // only once
    client.away.clear();
    leave(&mut client).await?;
    client.enter(StreamKey::City(city)).await?;
    client.follow(200).await?;
    assert_eq!(client.away, []);
    assert_eq!(game.count("select count(*) from missed").await, 0);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_city_without_governor_makes_room_for_an_errand() -> Result<()> {
    let game = Game::start(|config| {
        config.simulation.max_active_cities = 1;
        config.simulation.idle_grace = Duration::from_millis(300);
        config.simulation.absence_time = Duration::from_secs(600);
    })
    .await;
    let (_, mut lucius, first) = game.settle("Lucius", 1).await?;
    let mut marcus = game.join(&Player::new("Marcus")).await;
    let second = marcus.found_city(2, "Capua").await?;
    let world = game.world().await;
    let unit = world.empire.begin().await?;
    RecordingRules::push(&unit, second, SYS_EXPORT, 1, 5).await?;
    unit.commit().await?;
    // not while the governor is there
    lucius.follow(500).await?;
    assert_eq!(game.count("select count(*) from test_events").await, 0);
    leave(&mut lucius).await?;
    game.eventually(RESTING, 1).await?;
    let unit = world.empire.begin().await?;
    RecordingRules::push(&unit, second, SYS_EXPORT, 1, 5).await?;
    unit.commit().await?;
    game.eventually("select count(*) from test_events", 2).await?;
    // and then it goes on
    let tick = format!("select confirmed_tick from stages where id = {first}");
    let before = game.count(&tick).await;
    for _ in 0..500 {
        if game.count(&tick).await > before + 50 {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    anyhow::bail!("the city stopped for ever")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_clean_stop_leaves_nothing_pending() -> Result<()> {
    let game = Game::start(|config| config.simulation.snapshot_interval = Duration::from_secs(600)).await;
    let (lucius, mut a, first) = game.settle("Lucius", 1).await?;
    let (_, mut b, _) = game.settle("Marcus", 2).await?;
    a.command(3, [30]);
    b.command(3, [30]);
    a.follow(500).await?;
    let (stopped, a, b) = tokio::join!(game.stop(), listen(a), listen(b));
    let () = stopped;
    for client in [a?, b?] {
        assert!(matches!(client.notices[..], [Notice::ServerRestart { .. }]));
        assert_eq!(client.goodbye, Some(claudius_protocol::GoodbyeReason::ShuttingDown));
    }
    assert!(game.workers().is_empty());
    assert_eq!(game.count(ASLEEP).await, 0);
    assert_eq!(game.count(UNSAVED).await, 0);

    // the city goes on exactly where it was
    let saved = game.saved(StreamKey::City(first)).await?;
    game.start_again().await;
    let mut client = game.join(&lucius).await;
    client.enter(StreamKey::City(first)).await?;
    client.follow(1000).await?;
    assert!(client.mirror.mismatched.is_empty() && client.mirror.matched > 5);
    let mut expected = saved;
    while expected.tick() < client.mirror.tick {
        expected.step();
        while expected.poll_event().is_some() {}
    }
    assert_eq!(expected.hash(), client.mirror.fake().clone().hash());
    Ok(())
}

/// After a crash the last state of the cities is in their journals. If the next server stops before all of them had a
/// place, the others wait for the one after it, and nothing is lost nor happens twice.
#[tokio::test(flavor = "multi_thread")]
async fn a_city_that_had_no_place_after_a_crash_comes_back_later() -> Result<()> {
    let mut game = Game::start(|config| {
        config.simulation.snapshot_interval = Duration::from_secs(600);
        config.simulation.idle_grace = Duration::from_millis(300);
    })
    .await;
    let (_, lucius, first) = game.settle("Lucius", 1).await?;
    let (_, marcus, second) = game.settle("Marcus", 2).await?;
    let unit = game.world().await.empire.begin().await?;
    for city in [first, second] {
        RecordingRules::push(&unit, city, SYS_EXPORT, 1, 5).await?;
    }
    unit.commit().await?;
    game.eventually("select count(*) from test_events", 2).await?;
    game.crash().await;
    drop((lucius, marcus));
    assert_eq!(game.count(UNSAVED).await, 2);

    // the first one that starts keeps the only place
    let before = game.config.clone();
    game.config.simulation.idle_grace = Duration::from_secs(600);
    game.config.simulation.max_active_cities = 1;
    game.start_again().await;
    let world = game.world().await;
    while (world.metrics().cities_active.get(), world.metrics().stages_waiting.get()) != (1, 1) {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    game.stop().await;
    assert_eq!(game.count(UNSAVED).await, 1);

    game.config = before;
    game.start_again().await;
    game.eventually(UNSAVED, 0).await?;
    game.stop().await;
    assert_eq!(verify(&game, &[(first, 1), (second, 2)]).await?, 2);
    Ok(())
}

async fn listen(mut client: claudius_world::testing::TestClient) -> Result<claudius_world::testing::TestClient> {
    client.end().await?;
    Ok(client)
}

#[tokio::test(flavor = "multi_thread")]
async fn timers_run_every_second() -> Result<()> {
    let game = Game::start(|_| {}).await;
    tokio::time::sleep(Duration::from_millis(2500)).await;
    let count = game.count("select count from test_seconds").await;
    assert!((2..=4).contains(&count), "{count}");
    Ok(())
}
