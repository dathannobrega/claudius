//! What Rome asks for, through the whole server.

use crate::war::{check_books, game};
use anyhow::{Context, Result};
use claudius_protocol::{
    ClientMessage, GoalNotice, GoalRequest, GoalUpdate, Notice, Ranking, ReplyValue, RequestError, RomanRequest,
    WorldUpdate,
};
use claudius_world::testing::{Player, TestClient};

fn updates(client: &TestClient) -> impl DoubleEndedIterator<Item = &GoalUpdate> {
    client.other_updates.iter().filter_map(|update| match update {
        WorldUpdate::Goals(update) => Some(update),
        _ => None,
    })
}

/// The last ones that the player was told.
fn requests(client: &TestClient) -> &[RomanRequest] {
    let requests = updates(client).rev().find_map(|update| match update {
        GoalUpdate::Requests { requests, .. } => Some(requests.as_slice()),
        _ => None,
    });
    requests.unwrap_or_default()
}

fn fulfilled(client: &TestClient) -> Vec<(u8, i32)> {
    let step = |notice: &Notice| match notice {
        Notice::Goals(GoalNotice::Fulfilled { request, paid, .. }) => Some((request.step, *paid)),
        _ => None,
    };
    client.notices.iter().filter_map(step).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn rome_guides_a_city_and_the_rankings_know_it() -> Result<()> {
    // the timer looks every second, and a city that has already had a month is not told to do what it has done
    let game = game(|config| config.simulation.ticks_per_second = 250.0).await;
    let (player, mut client, _) = game.settle("Lucius", 1).await?;
    let mut stranger = game.join(&Player::new("Marcus")).await;
    let ask = |what: GoalRequest| move |request| ClientMessage::Goals { request, what };

    // people and food come to the fake cities by themselves, and what comes next has to be done
    client.until("the first steps", |client| fulfilled(client).len() >= 2).await?;
    assert_eq!(fulfilled(&client)[..2], [(1, 150), (2, 150)]);
    client.until("the next steps", |client| requests(client).iter().any(|request| request.step == 3)).await?;
    assert_eq!(requests(&client).len(), 3);
    check_books(&game).await?;

    // nobody can touch those of somebody else, and one of the own ones can be exchanged once
    let sale = *requests(&client).iter().find(|request| request.step == 3).context("a sale")?;
    let exchange = GoalRequest::Exchange { id: sale.id };
    assert_eq!(stranger.request(ask(exchange)).await?, Err(RequestError::NotYours));
    assert_eq!(client.request(ask(exchange)).await?, Ok(ReplyValue::Done));
    client.until("another one", |client| requests(client).iter().all(|request| request.id != sale.id)).await?;
    assert_eq!(client.request(ask(exchange)).await?, Err(RequestError::NotFound));
    let other = GoalRequest::Exchange { id: requests(&client)[0].id };
    assert_eq!(client.request(ask(other)).await?, Err(RequestError::Cooldown));

    let ranking = |client: &TestClient, wanted: Ranking| {
        updates(client).rev().find_map(|update| match update {
            GoalUpdate::Ranking { ranking, top, place, value } if *ranking == wanted => {
                Some((top.iter().map(|standing| standing.name.clone()).collect::<Vec<_>>(), *place, *value))
            }
            _ => None,
        })
    };
    assert_eq!(client.request(ask(GoalRequest::Rankings)).await?, Ok(ReplyValue::Done));
    client.until("the rankings", |client| ranking(client, Ranking::Glory).is_some()).await?;
    let (top, place, glory) = ranking(&client, Ranking::Glory).context("glory")?;
    assert_eq!((top, place), (vec!["Lucius".to_string()], 1));
    assert!(glory >= 10, "{glory}");
    assert_eq!(stranger.request(ask(GoalRequest::Rankings)).await?, Ok(ReplyValue::Done));
    stranger.until("the rankings", |client| ranking(client, Ranking::Glory).is_some()).await?;
    let (_, place, value) = ranking(&stranger, Ranking::People).context("people")?;
    assert_eq!((place, value), (0, 0), "without a city");
    assert_eq!(stranger.request(ask(GoalRequest::HallOfFame)).await?, Ok(ReplyValue::Done));
    let is_empty_hall = |update: &GoalUpdate| matches!(update, GoalUpdate::HallOfFame(titles) if titles.is_empty());
    stranger.until("the hall of fame", |client| updates(client).any(is_empty_hall)).await?;

    // whoever comes back is told the same again, also after a crash
    let before: Vec<_> = requests(&client).iter().map(|request| request.id).collect();
    drop(client);
    drop(stranger);
    game.crash().await;
    game.start_again().await;
    let mut client = game.join(&player).await;
    client.until("the requests", |client| !requests(client).is_empty()).await?;
    let after: Vec<_> = requests(&client).iter().map(|request| request.id).collect();
    assert!(before.iter().any(|id| after.contains(id)), "{before:?} {after:?}");
    check_books(&game).await
}
