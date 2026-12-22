use crate::Game;
use anyhow::Result;
use claudius_protocol::kinds::{FACTION_CITY, SYS_TREASURY_CREDIT};
use claudius_protocol::{ClientMessage, GoodbyeReason, RequestError, SimInput, StreamKey};
use claudius_world::config::Rate;
use claudius_world::testing::Player;
use std::time::{Duration, Instant};

#[tokio::test(flavor = "multi_thread")]
async fn only_the_server_gives_money() -> Result<()> {
    let game = Game::start(|_| {}).await;
    let (_, mut client, _) = game.settle("Lucius", 1).await?;
    let gift = SimInput::new(SYS_TREASURY_CREDIT, FACTION_CITY, [1, 0, 1_000_000]);
    client.send(&ClientMessage::Command { seq: 1, input: gift });
    assert_eq!(client.end().await?, Some(GoodbyeReason::Misbehaving));
    assert_eq!(game.count("select count(*) from journal").await, 0);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn nonsense_ends_the_connection() -> Result<()> {
    let game = Game::start(|_| {}).await;
    let player = Player::new("Lucius");
    let mut client = game.join(&player).await;
    client.send_raw(vec![0xff; 50]);
    assert_eq!(client.end().await?, Some(GoodbyeReason::Misbehaving));
    let mut client = game.join(&player).await;
    client.send(&ClientMessage::Hello(player.hello()));
    assert_eq!(client.end().await?, Some(GoodbyeReason::Misbehaving));
    let mut client = game.join(&player).await;
    client.send_bulk(vec![0; 1000]);
    assert_eq!(client.end().await?, Some(GoodbyeReason::Misbehaving));
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn other_cities_are_private() -> Result<()> {
    let game = Game::start(|_| {}).await;
    let (_, _lucius, city) = game.settle("Lucius", 1).await?;
    let mut spy = game.join(&Player::new("Spy")).await;
    let enter = |city| move |request| ClientMessage::EnterCity { request, city };
    assert_eq!(spy.request(enter(city)).await?, Err(RequestError::NotYours));
    assert_eq!(spy.request(enter(city + 100)).await?, Err(RequestError::NotFound));
    let battle = |request| ClientMessage::EnterBattle { request, battle: 5 };
    assert_eq!(spy.request(battle).await?, Err(RequestError::NotYours));
    let seq = spy.command(1, [1]);
    spy.until("a refusal", |client| !client.refused.is_empty()).await?;
    assert_eq!(spy.refused, [(seq, RequestError::NotInCity)]);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn silence_ends_the_connection() -> Result<()> {
    let game = Game::start(|config| {
        config.limits.handshake_timeout = Duration::from_millis(500);
        config.limits.idle_timeout = Duration::from_millis(1500);
    })
    .await;
    let started = Instant::now();
    let mut silent = game.connect().await.unwrap();
    assert!(silent.receiver.recv().await.is_none());
    assert!(started.elapsed() >= Duration::from_millis(450));

    let mut client = game.join(&Player::new("Lucius")).await;
    let started = Instant::now();
    for nonce in 0..8 {
        client.send(&ClientMessage::Ping { nonce });
        client.until("a pong", |client| client.pongs.contains(&nonce)).await?;
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    assert!(started.elapsed() > Duration::from_millis(2000), "talking keeps the connection");
    assert_eq!(client.end().await?, None);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn too_much_of_everything() -> Result<()> {
    let little = |burst| Rate { per_second: 0.01, burst };
    let game = Game::start(|config| {
        config.limits.commands = little(5.0);
        config.limits.requests = little(4.0);
        config.limits.chat = little(3.0);
        config.limits.messages = little(100.0);
        config.limits.handshakes = little(3.0);
    })
    .await;
    // founding and entering are two requests
    let (_, mut client, city) = game.settle("Lucius", 1).await?;
    let numbers: Vec<u32> = (0..8).map(|_| client.command(1, [1])).collect();
    client.until("the refusals", |client| client.refused.len() == 3).await?;
    let refused: Vec<_> = numbers[5..].iter().map(|&seq| (seq, RequestError::RateLimited)).collect();
    assert_eq!(client.refused, refused);

    for _ in 0..2 {
        client.enter(StreamKey::City(city)).await?;
    }
    let again = client.request(|request| ClientMessage::EnterCity { request, city }).await?;
    assert_eq!(again, Err(RequestError::RateLimited));

    for i in 0..6 {
        client.send(&ClientMessage::Chat { text: format!("line {i}") });
    }
    client.send(&ClientMessage::Ping { nonce: 9 });
    client.until("a pong", |client| client.pongs.contains(&9)).await?;
    client.follow(200).await?;
    assert_eq!(client.chat.len(), 3);

    for nonce in 0..200 {
        client.send(&ClientMessage::Ping { nonce });
    }
    assert_eq!(client.end().await?, Some(GoodbyeReason::Misbehaving));

    // the third and last handshake that this address can do
    let mut connection = game.connect().await.unwrap();
    assert!(!connection.sender.is_closed());
    connection.sender.close();
    connection.receiver.recv().await;
    assert!(game.join(&Player::new("Marcus")).await.is_synced);
    let mut refused = game.connect().await.unwrap();
    assert!(refused.receiver.recv().await.is_none());
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn chat_reaches_everybody_and_is_clean() -> Result<()> {
    let game = Game::start(|_| {}).await;
    let lucius = game.join(&Player::new("Lucius")).await;
    let mut marcus = game.join(&Player::new("Marcus")).await;
    lucius.send(&ClientMessage::Chat { text: "\u{202e}ave\n  Marce\u{7}".into() });
    marcus.until("the chat", |client| !client.chat.is_empty()).await?;
    assert_eq!(marcus.chat, [("Lucius".into(), "ave   Marce".into())]);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn who_does_not_read_is_dropped() -> Result<()> {
    let game = Game::start(|config| {
        // a lot of data in little time
        config.simulation.turn = Duration::from_millis(1);
        config.limits.idle_timeout = Duration::from_secs(600);
        config.limits.commands = Rate { per_second: 1e9, burst: 1e9 };
        config.limits.messages = config.limits.commands;
    })
    .await;
    let (_, client, city) = game.settle("Lucius", 1).await?;
    // each of its own commands comes back in a turn
    let started = Instant::now();
    let input = SimInput::new(7, 0, vec![i32::MIN; claudius_protocol::MAX_ARGS]);
    let mut seq = 0;
    while !client.is_closed() {
        for _ in 0..200 {
            seq += 1;
            client.send(&ClientMessage::Command { seq, input: input.clone() });
        }
        assert!(started.elapsed() < Duration::from_secs(60), "still connected after {seq} commands");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(game.server(|server| server.world.metrics().peers_too_slow_total.get()).await, 1);
    // the city is fine
    game.eventually("select count(*) from stages where failure is not null", 0).await?;
    assert!(game.saved(StreamKey::City(city)).await.is_ok());
    Ok(())
}
