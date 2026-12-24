use crate::Game;
use anyhow::Result;
use claudius_protocol::{ClientMessage, GoodbyeReason, RequestError, StreamKey, OLDEST_PROTOCOL};
use claudius_world::testing::{Copy, Player, TestClient};
use std::time::Duration;

async fn refusal(game: &Game, player: &Player) -> GoodbyeReason {
    let connection = game.connect().await.unwrap();
    let copy = Copy::Fake(Box::default());
    match player.connect(connection, copy).await {
        Ok(_) => panic!("{} got in", player.name),
        Err(reason) => reason.expect("a goodbye"),
    }
}

fn is_online(client: &TestClient, city: i64) -> Option<bool> {
    client.world_cities.get(&city).map(|city| city.online)
}

#[tokio::test(flavor = "multi_thread")]
async fn everybody_sees_the_same_empire() -> Result<()> {
    let game = Game::start(|_| {}).await;
    let mut early = game.join(&Player::new("Early")).await;
    assert_eq!(early.slots.len(), crate::PLACES as usize);
    assert!(early.slots.values().all(|slot| slot.city.is_none() && !slot.produces.is_empty()));

    let (player, mut client, city) = game.settle("Lucius", 3).await?;
    early.until("the new city", |c| is_online(c, city) == Some(true) && c.slots[&3].city == Some(city)).await?;
    // whoever comes later sees the same
    let late = game.join(&Player::new("Late")).await;
    assert_eq!(late.world_cities[&city], early.world_cities[&city]);
    assert_eq!(late.slots, early.slots);
    assert_eq!(late.world_cities[&city].owner_name, "Lucius");

    client.close();
    client.end().await?;
    early.until("the governor to leave", |c| is_online(c, city) == Some(false)).await?;

    // the name of an account does not change, whatever its key says later
    let again = Player { name: "Marcus".into(), ..player };
    let client = game.join(&again).await;
    assert_eq!(client.cities, [city]);
    early.until("the governor to come back", |c| is_online(c, city) == Some(true)).await?;
    assert_eq!(early.world_cities[&city].owner_name, "Lucius");
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn who_cannot_come_in() -> Result<()> {
    let game = Game::start(|_| {}).await;
    let _lucius = game.join(&Player::new("Lucius")).await;

    let wrong_build = Player { sim_build: "other".into(), ..Player::new("Marcus") };
    assert_eq!(refusal(&game, &wrong_build).await, GoodbyeReason::SimulationMismatch);
    let taken = Player::new("LUCIUS");
    assert_eq!(refusal(&game, &taken).await, GoodbyeReason::NameTaken);
    for name in ["ab", " Marcus", "Mar\u{202e}cus", "a\nb\nc"] {
        assert_eq!(refusal(&game, &Player::new(name)).await, GoodbyeReason::NameInvalid);
    }
    // signed for another server: somebody in the middle is passing the messages on
    let relayed = Player { identity: [8; 32], ..Player::new("Marcus") };
    assert_eq!(refusal(&game, &relayed).await, GoodbyeReason::BadSignature);
    assert_eq!(game.count("select count(*) from accounts where not banned").await, 1);

    let banned = Player::new("Nero");
    drop(game.join(&banned).await);
    game.db.execute("update accounts set banned = true where name = 'Nero'", &[]).await?;
    assert_eq!(refusal(&game, &banned).await, GoodbyeReason::Misbehaving);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_version_and_wrong_order() -> Result<()> {
    let game = Game::start(|_| {}).await;
    let player = Player::new("Lucius");
    let talk = |messages: Vec<Vec<u8>>| async {
        let mut connection = game.connect().await.unwrap();
        for message in messages {
            connection.sender.send(message)?;
        }
        let mut last = None;
        while let Some(incoming) = connection.receiver.recv().await {
            if let claudius_transport::Incoming::Control(bytes) = incoming {
                last = Some(claudius_protocol::decode(&bytes)?);
            }
        }
        match last {
            Some(claudius_protocol::ServerMessage::Goodbye { reason, .. }) => anyhow::Ok(Some(reason)),
            _ => Ok(None),
        }
    };
    let encode = |message: &ClientMessage| claudius_protocol::encode(message);
    let mut old = player.hello();
    old.protocol = OLDEST_PROTOCOL - 1;
    assert_eq!(talk(vec![encode(&ClientMessage::Hello(old))]).await?, Some(GoodbyeReason::ProtocolMismatch));
    let hello = encode(&ClientMessage::Hello(player.hello()));
    assert_eq!(talk(vec![encode(&player.sign(&[0; 32]))]).await?, Some(GoodbyeReason::Misbehaving));
    assert_eq!(talk(vec![hello.clone(), hello.clone()]).await?, Some(GoodbyeReason::Misbehaving));
    // an old signature is of no use
    assert_eq!(talk(vec![hello, encode(&player.sign(&[0; 32]))]).await?, Some(GoodbyeReason::BadSignature));
    assert_eq!(talk(vec![vec![0xff; 100]]).await?, Some(GoodbyeReason::Misbehaving));
    assert_eq!(talk(vec![Vec::new()]).await?, Some(GoodbyeReason::Misbehaving));
    assert_eq!(game.count("select count(*) from accounts where not banned").await, 0);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_last_login_wins() -> Result<()> {
    let game = Game::start(|config| config.server.max_players = 1).await;
    let (player, mut first, city) = game.settle("Lucius", 1).await?;
    // there is room for one, and it is the same one
    let mut second = game.join(&player).await;
    assert_eq!(first.end().await?, Some(GoodbyeReason::Replaced));
    second.enter(StreamKey::City(city)).await?;
    second.follow(500).await?;
    let marcus = Player::new("Marcus");
    assert_eq!(refusal(&game, &marcus).await, GoodbyeReason::ServerFull);
    second.close();
    second.end().await?;
    // the place is free as soon as the server notices
    for _ in 0..100 {
        if game.server(|server| server.world.metrics().players_online.get()).await == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    game.join(&marcus).await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn founding_has_rules() -> Result<()> {
    let game = Game::start(|_| {}).await;
    let mut lucius = game.join(&Player::new("Lucius")).await;
    let mut marcus = game.join(&Player::new("Marcus")).await;
    let found = |slot, name: &str| {
        let name = name.to_owned();
        move |request| ClientMessage::FoundCity { request, slot, name }
    };
    assert_eq!(lucius.request(found(1, "Ro\u{200b}ma")).await?, Err(RequestError::Invalid));
    assert_eq!(lucius.request(found(99, "Roma")).await?, Err(RequestError::NotFound));
    // both want the same place at once
    let (a, b) = tokio::join!(lucius.request(found(1, "Roma")), marcus.request(found(1, "Capua")));
    let (a, b) = (a?, b?);
    assert!(a.is_ok() != b.is_ok(), "{a:?} {b:?}");
    let (winner, loser) = if a.is_ok() { (&mut lucius, &mut marcus) } else { (&mut marcus, &mut lucius) };
    assert_eq!(if a.is_ok() { b } else { a }, Err(RequestError::Taken));
    assert_eq!(winner.request(found(2, "Ostia")).await?, Err(RequestError::LimitReached));
    loser.found_city(2, "Ostia").await?;
    Ok(())
}
