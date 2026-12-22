use crate::Game;
use anyhow::Result;
use claudius_ipc::Engine;
use claudius_protocol::kinds::*;
use claudius_protocol::{ClientMessage, Notice, RequestError, SimInput, StreamKey};
use claudius_world::empire::Delivery;
use claudius_world::testing::{Player, RecordingRules};
use std::time::Duration;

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
    let pending = "select count(*) from journal j where tick >
                   (select max(tick) from snapshots n where n.kind = j.kind and n.stage = j.stage)";
    assert_eq!(game.count(pending).await, 0);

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
