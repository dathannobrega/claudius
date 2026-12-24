//! A game that nobody updated and a server that already is of the next version, and the other way round.

use crate::Game;
use anyhow::Result;
use claudius_protocol::{
    ClientMessage, Conversation, Dialect, Notice, ReplyValue, RequestError, Side, SocietyRequest, StreamKey,
    WorldUpdate, PROTOCOL_VERSION,
};
use claudius_world::testing::{fake_places, Player, TestClient};

const WHEAT: u8 = 1;

/// The next version brings the prices, the orders of the others, the pacts and some answers.
fn future() -> Dialect {
    Dialect::of_the_future(&[
        ("WorldUpdate", "Price"),
        ("WorldUpdate", "Order"),
        ("WorldUpdate", "OrderGone"),
        ("Notice", "Society"),
        ("ReplyValue", "OrderPlaced"),
        ("RequestError", "NotYours"),
    ])
}

async fn game() -> Game {
    let worker = env!("CARGO_BIN_EXE_claudius-fake-worker").as_ref();
    Game::start_as(true, worker, fake_places(8), |config| config.dialect = future()).await
}

/// The test client breaks, as the game would, if it hears something that came after its version.
fn player(name: &str, protocol: u16) -> Player {
    Player { protocol, dialect: future(), ..Player::new(name) }
}

fn sale(city: i64) -> impl FnOnce(u32) -> ClientMessage {
    move |request| ClientMessage::PlaceOrder {
        request,
        city,
        side: Side::Sell,
        resource: WHEAT,
        quantity: 2,
        unit_price: 30,
    }
}

fn sees_orders(client: &TestClient) -> bool {
    client.other_updates.iter().any(|update| matches!(update, WorldUpdate::Order(_)))
}

fn is_told_of_pacts(client: &TestClient) -> bool {
    client.notices.iter().any(|notice| matches!(notice, Notice::Society(_)))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_game_of_the_last_version_goes_on_when_something_new_happens() -> Result<()> {
    let game = game().await;
    let mut old = game.join(&player("Lucius", PROTOCOL_VERSION)).await;
    let mut new = game.join(&player("Marcus", PROTOCOL_VERSION + 1)).await;
    let is_price = |update: &WorldUpdate| matches!(update, WorldUpdate::Price(_));
    assert!(new.other_updates.iter().any(is_price) && !old.other_updates.iter().any(is_price));

    let roma = old.found_city(1, "Roma").await?;
    old.enter(StreamKey::City(roma)).await?;
    let ostia = new.found_city(2, "Ostia").await?;
    new.enter(StreamKey::City(ostia)).await?;

    // both of them do something that only the new one can hear about
    assert!(matches!(new.request(sale(ostia)).await?, Ok(ReplyValue::OrderPlaced(_))));
    new.until("its own order", sees_orders).await?;
    let pact = SocietyRequest::OfferPact { to: old.account };
    assert_eq!(new.request(|request| ClientMessage::Society { request, what: pact }).await?, Ok(ReplyValue::Done));
    let pact = SocietyRequest::OfferPact { to: new.account };
    let _ = old.request(|request| ClientMessage::Society { request, what: pact }).await?;
    new.until("the answer of the other one", is_told_of_pacts).await?;

    // whoever asks gets an answer that he understands
    assert_eq!(old.request(sale(roma)).await?, Ok(ReplyValue::Done), "instead of the number of the order");
    assert_eq!(old.request(sale(ostia)).await?, Err(RequestError::Refused), "instead of `NotYours`");
    assert_eq!(new.request(sale(roma)).await?, Err(RequestError::NotYours));

    // the city goes on, and so does what he does know
    let matched = old.mirror.matched;
    old.follow(1000).await?;
    assert!(old.mirror.matched > matched && old.mirror.mismatched.is_empty());
    assert!(old.world_cities.contains_key(&ostia));
    let text = "Is anybody there?".to_owned();
    new.send(&ClientMessage::Society {
        request: 900,
        what: SocietyRequest::SendMessage { to: Conversation::Player(old.account), text },
    });
    old.until("a letter", |client| {
        client.other_updates.iter().any(|update| format!("{update:?}").contains("Is anybody there?"))
    })
    .await?;
    assert!(!sees_orders(&old) && !is_told_of_pacts(&old));
    Ok(())
}

/// The packages of a release arrive before somebody installs the server.
#[tokio::test(flavor = "multi_thread")]
async fn a_game_of_the_next_version_can_enter_too() -> Result<()> {
    let game = Game::start(|_| {}).await;
    let mut new = game.join(&Player { protocol: PROTOCOL_VERSION + 1, ..Player::new("Marcus") }).await;
    let city = new.found_city(1, "Ostia").await?;
    new.enter(StreamKey::City(city)).await?;
    new.follow(500).await?;
    assert!(new.mirror.matched > 0 && new.mirror.mismatched.is_empty());
    Ok(())
}
