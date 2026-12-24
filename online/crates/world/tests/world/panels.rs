//! The windows that the server describes: whoever connects has them, and their buttons do nothing that the game could not ask for.

use crate::economy::keep_the_journal;
use crate::war::check_books;
use crate::Game;
use anyhow::{ensure, Result};
use claudius_protocol::kinds::{SYS_IMPORT, SYS_SET_ABSENCE, SYS_TREASURY_CREDIT};
use claudius_protocol::{
    CityId, ClientMessage, Dialect, PanelNumber, PanelRequest, ReplyValue, RequestError, SealedPanel, Side, SimInput,
    StreamKey, WorldUpdate, PROTOCOL_VERSION,
};
use claudius_world::testing::{fake_places, Player, TestClient};

const WHEAT: u8 = 1;

async fn game(dialect: Dialect) -> Game {
    let worker = env!("CARGO_BIN_EXE_claudius-fake-worker").as_ref();
    Game::start_as(true, worker, fake_places(8), |config| config.dialect = dialect).await
}

fn panels(client: &TestClient) -> Vec<&SealedPanel> {
    client
        .other_updates
        .iter()
        .filter_map(|update| match update {
            WorldUpdate::Panel(panel) => Some(panel),
            _ => None,
        })
        .collect()
}

async fn press(
    client: &mut TestClient,
    panel: &str,
    button: &str,
    loads: &[i32],
) -> Result<Result<ReplyValue, RequestError>> {
    let numbers = loads.iter().map(|&value| PanelNumber { name: "loads".into(), value }).collect();
    let what = PanelRequest::Press { panel: panel.into(), button: button.into(), numbers };
    client.request(|request| ClientMessage::Panel { request, what }).await
}

/// What the empire asked of the city, without the references, which are others each time. Without what Rome pays for the first steps
/// too: that comes when it comes.
async fn asked(game: &Game, city: CityId) -> Result<Vec<(u16, Vec<i32>)>> {
    let sql = "select input from test_journal where kind = 0 and stage = $1 order by tick, idx";
    let rows = game.db.query(sql, &[&city]).await?;
    let inputs: Result<Vec<SimInput>, _> = rows.iter().map(|row| postcard::from_bytes(row.get(0))).collect();
    // what was bought comes when it comes
    let others = [SYS_SET_ABSENCE, SYS_TREASURY_CREDIT, SYS_IMPORT];
    let inputs = inputs?.into_iter().filter(|input| !others.contains(&input.kind));
    Ok(inputs.map(|input| (input.kind, input.args.iter().skip(2).copied().collect())).collect())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_button_does_what_the_player_could_ask_for() -> Result<()> {
    let game = game(Dialect::default()).await;
    keep_the_journal(&game).await?;
    let (player, mut lucius, roma) = game.settle("Lucius", 1).await?;
    let (_, mut livia, ostia) = game.settle("Livia", 2).await?;
    let all: Vec<_> = panels(&lucius).iter().map(|panel| panel.open().unwrap()).collect();
    assert_eq!(all.iter().map(|panel| &panel.name[..]).collect::<Vec<_>>(), ["fair", "notice"]);

    assert_eq!(press(&mut lucius, "fair", "buy", &[5]).await?, Ok(ReplyValue::Done));
    let trade =
        |request| ClientMessage::TradeWithRome { request, city: ostia, side: Side::Buy, resource: WHEAT, quantity: 5 };
    assert_eq!(livia.request(trade).await?, Ok(ReplyValue::Done));

    // whatever a game that is not ours sends
    let mut refused = async |panel, button, loads| press(&mut lucius, panel, button, loads).await;
    assert_eq!(refused("fair", "buy", &[4]).await?, Err(RequestError::Invalid));
    assert_eq!(refused("fair", "buy", &[11]).await?, Err(RequestError::Invalid));
    assert_eq!(refused("fair", "buy", &[]).await?, Err(RequestError::Invalid));
    assert_eq!(refused("fair", "buy", &[3, 3]).await?, Err(RequestError::Invalid));
    assert_eq!(refused("fair", "tomorrow", &[3]).await?, Err(RequestError::Refused));
    assert_eq!(refused("fair", "market", &[3]).await?, Err(RequestError::NotFound));
    assert_eq!(refused("feast", "buy", &[3]).await?, Err(RequestError::NotFound));
    // and the rules of the trade are those of the trade
    let mut guest = game.join(&Player::new("Gaius")).await;
    assert_eq!(press(&mut guest, "fair", "buy", &[5]).await?, Err(RequestError::Refused), "without a city");

    lucius.follow(400).await?;
    livia.follow(400).await?;
    game.stop().await;
    let (by_button, by_hand) = (asked(&game, roma).await?, asked(&game, ostia).await?);
    ensure!(!by_button.is_empty() && by_button == by_hand, "{by_button:?} and {by_hand:?}");
    check_books(&game).await?;

    // the panels are the same after the server started again, and nothing is bought twice
    game.start_again().await;
    let mut again = game.join(&player).await;
    again.enter(StreamKey::City(roma)).await?;
    assert_eq!(panels(&again), panels(&lucius));
    again.follow(200).await?;
    game.stop().await;
    assert_eq!(asked(&game, roma).await?, by_button);
    check_books(&game).await
}

/// A game that came before the panels does not hear of them, and one that did knows that its realm has none.
#[tokio::test(flavor = "multi_thread")]
async fn a_game_of_before_goes_on_without_them() -> Result<()> {
    let dialect = || Dialect::of_the_future(&[("WorldUpdate", "Panel"), ("ClientMessage", "Panel")]);
    let game = game(dialect()).await;
    let player = |name: &str, protocol| Player { protocol, dialect: dialect(), ..Player::new(name) };
    let mut old = game.join(&player("Lucius", PROTOCOL_VERSION)).await;
    let new = game.join(&player("Livia", PROTOCOL_VERSION + 1)).await;
    assert_eq!((panels(&old).len(), panels(&new).len()), (0, 2));
    let city = old.found_city(1, "Roma").await?;
    old.enter(StreamKey::City(city)).await?;
    old.follow(300).await?;
    assert!(old.mirror.matched > 0 && old.mirror.mismatched.is_empty());
    Ok(())
}
