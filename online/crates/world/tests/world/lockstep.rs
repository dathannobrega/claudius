use crate::Game;
use anyhow::Result;
use claudius_protocol::{ClientMessage, RequestError, StreamKey};
use claudius_world::testing::{Mirror, TestClient};
use rand::random_range;

fn check(mirror: &Mirror, matched: u32) {
    assert!(mirror.mismatched.is_empty(), "different at the ticks {:?}", mirror.mismatched);
    assert!(mirror.matched >= matched, "only {} hashes were compared", mirror.matched);
}

/// Follows the city while giving orders, some of which it cannot pay.
async fn govern(client: &mut TestClient, ticks: u32) -> Result<Vec<u32>> {
    let mut sent = Vec::new();
    let mut left = ticks;
    while left > 0 {
        for _ in 0..random_range(0..4) {
            let price = if random_range(0..5) == 0 { 1_000_000 } else { random_range(0..5) };
            sent.push(client.command(random_range(1..100), [price, random_range(0..160), random_range(0..160)]));
        }
        let step = left.min(random_range(1..100));
        client.follow(step).await?;
        left -= step;
    }
    Ok(sent)
}

#[tokio::test(flavor = "multi_thread")]
async fn copies_stay_the_same_for_thousands_of_ticks() -> Result<()> {
    let game = Game::start(|_| {}).await;
    let (_, mut client, _) = game.settle("Lucius", 1).await?;
    let sent = govern(&mut client, 10_000).await?;
    client.follow(200).await?;
    check(&client.mirror, 80);
    assert_eq!(client.mirror.snapshots, 1);

    // every order came back once, in the same order, and both sides agree about which ones were refused
    let seen: Vec<u32> = client.mirror.own.iter().map(|(seq, _)| *seq).collect();
    assert_eq!(seen, sent);
    let refused: Vec<_> = client
        .mirror
        .own
        .iter()
        .filter(|(_, result)| *result != 0)
        .map(|(seq, _)| (*seq, RequestError::Refused))
        .collect();
    assert!(!refused.is_empty() && refused.len() < sent.len() / 2);
    assert_eq!(client.refused, refused);
    let world = game.world().await;
    assert_eq!(world.metrics().desyncs_total.get(), 0);
    assert!(world.metrics().hashes_matched_total.get() >= 80);
    // the server chose the faction, and said nothing but that the governor is there
    let (own, others): (Vec<_>, Vec<_>) = client
        .mirror
        .inputs
        .iter()
        .map(|(_, input)| input)
        .partition(|input| input.faction == claudius_protocol::kinds::FACTION_CITY);
    assert_eq!(own.len(), sent.len());
    assert!(others.iter().all(|input| input.kind == claudius_protocol::kinds::SYS_SET_ABSENCE), "{others:?}");
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn joining_in_the_middle() -> Result<()> {
    let game = Game::start(|_| {}).await;
    let (player, mut client, city) = game.settle("Lucius", 1).await?;
    for round in 0..15 {
        govern(&mut client, random_range(1..800)).await?;
        match round % 3 {
            // without leaving first
            0 => client.enter(StreamKey::City(city)).await?,
            1 => {
                client.send(&ClientMessage::LeaveCity);
                client.until("the end of the stream", |client| !client.closed.is_empty()).await?;
                client.closed.clear();
                client.enter(StreamKey::City(city)).await?;
            }
            _ => {
                check(&client.mirror, 0);
                client = game.join(&player).await;
                client.enter(StreamKey::City(city)).await?;
            }
        }
    }
    govern(&mut client, 1000).await?;
    check(&client.mirror, 5);
    let world = game.world().await;
    assert_eq!(world.metrics().desyncs_total.get(), 0);
    assert_eq!(world.metrics().worker_starts_total.get(), 2, "one for the founding, one for the city");
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_copy_gets_a_new_one() -> Result<()> {
    let game = Game::start(|_| {}).await;
    let (_, mut client, _) = game.settle("Lucius", 1).await?;
    client.follow(500).await?;
    let mut other = client.mirror.fake().clone();
    claudius_ipc::Engine::apply(&mut other, &claudius_protocol::SimInput::new(1, 1, [1]));
    *client.mirror.fake_mut() = other;
    client.until("a mismatch", |client| !client.mirror.mismatched.is_empty()).await?;
    client.mirror.mismatched.clear();
    client.send(&ClientMessage::Resync);
    client.until("a new snapshot", |client| client.mirror.snapshots == 2).await?;
    let matched = client.mirror.matched;
    client.mirror.mismatched.clear();
    client.follow(1000).await?;
    check(&client.mirror, matched + 5);
    assert!(game.world().await.metrics().desyncs_total.get() >= 1);
    Ok(())
}
