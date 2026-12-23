//! The great work and a city of the real engine: what it gives leaves its warehouses and its treasury. Needs the same
//! programs as `economy.rs`.

use crate::economy::{grown_city, keep_the_journal, Replay, Town};
use crate::real::real_game_as;
use crate::war::check_books;
use crate::Game;
use anyhow::{ensure, Context, Result};
use claudius_protocol::kinds::{SYS_EXPORT, SYS_TREASURY_DEBIT};
use claudius_protocol::{
    ClientMessage, Notice, ReplyValue, RequestError, Resource, Side, Work, WorkNotice, WorkRequest, WorkUpdate,
    WorldUpdate,
};
use claudius_world::testing::TestClient;

const DENARII: Resource = 0;
const TIMBER: Resource = 7;
const STONE: Resource = 14;

fn updates(client: &TestClient) -> impl DoubleEndedIterator<Item = &WorkUpdate> {
    client.other_updates.iter().filter_map(|update| match update {
        WorldUpdate::Works(update) => Some(update),
        _ => None,
    })
}

/// As the player was told the last time.
fn work(client: &TestClient) -> Option<&Work> {
    updates(client).rev().find_map(|update| match update {
        WorkUpdate::Work(work) => Some(work),
        _ => None,
    })
}

fn given(client: &TestClient, resource: Resource) -> i32 {
    let need = work(client).and_then(|work| work.needs.iter().find(|need| need.resource == resource));
    need.map_or(0, |need| need.given)
}

async fn give(town: &mut Town, resource: Resource, quantity: i32) -> Result<Result<ReplyValue, RequestError>> {
    let what = WorkRequest::Give { city: town.city, resource, quantity };
    town.client.request(|request| ClientMessage::Works { request, what }).await
}

async fn buy(town: &mut Town, resource: Resource, loads: i32) -> Result<()> {
    town.trade_with_rome(Side::Buy, resource, loads).await?;
    town.receive("from Rome", |shipment| shipment.resource == resource && shipment.quantity == loads).await
}

/// What the city got and gave, from the point of view of the city, has to be what the books say.
async fn check_city(game: &Game, town: &Town) -> Result<Replay> {
    let replay = Replay::of(game, town).await?;
    for resource in [DENARII, TIMBER, STONE] {
        let sql = "select coalesce(sum(balance), 0)::bigint from ledger_accounts
                   where kind = 0 and city = $1 and commodity = $2";
        let books: i64 = game.db.query_one(sql, &[&town.city, &i16::from(resource)]).await?.get(0);
        let city = match resource {
            DENARII => replay.denarii + replay.waiting,
            _ => replay.stored.get(&i16::from(resource)).copied().unwrap_or(0),
        };
        ensure!(books == city, "resource {resource}: {books} in the books and {city} in the city");
    }
    Ok(replay)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_real_city_builds() -> Result<()> {
    let game = real_game_as(true, 2, |_| {}).await;
    let mut town = Town::found(&game, "Roma", 1, grown_city(3, &[])?).await?;
    // the season began without anybody, so the first stage is the smallest one
    game.eventually("select count(*) from works where is_open", 1).await?;
    game.stop().await;
    let summary = town.grow(&game).await?;
    let stored = |resource: Resource| summary.stored[usize::from(resource)];
    println!("{} denarii, {} timber, {} stone", summary.treasury, stored(TIMBER), stored(STONE));
    keep_the_journal(&game).await?;
    game.start_again().await;
    town.return_to(&game).await?;
    town.client.until("the work", |client| work(client).is_some()).await?;
    let asked: Vec<_> =
        work(&town.client).context("work")?.needs.iter().map(|need| (need.resource, need.asked)).collect();
    assert_eq!(asked, [(TIMBER, 10), (STONE, 15), (DENARII, 1500)]);

    // it has no stone, and is told so
    if stored(STONE) == 0 {
        assert_eq!(give(&mut town, STONE, 5).await?, Ok(ReplyValue::Done));
        let missing = Notice::Works(WorkNotice::Missing { city: town.city, resource: STONE });
        town.client.until("nothing", |client| client.notices.contains(&missing)).await?;
    }
    // Rome sells both
    buy(&mut town, STONE, 15).await?;
    assert_eq!(give(&mut town, STONE, 10).await?, Ok(ReplyValue::Done));
    town.client.until("ten stones", |client| given(client, STONE) == 10).await?;
    assert_eq!(give(&mut town, STONE, 100).await?, Ok(ReplyValue::Done));
    town.client.until("all of them", |client| given(client, STONE) == 15).await?;
    assert_eq!(give(&mut town, STONE, 1).await?, Err(RequestError::LimitReached));

    // the server dies after it asked. The city answers once, and the player is told how it is
    assert_eq!(give(&mut town, DENARII, 1500).await?, Ok(ReplyValue::Done));
    game.crash().await;
    game.start_again().await;
    town.return_to(&game).await?;
    town.client.until("the denarii", |client| given(client, DENARII) == 1500).await?;
    // only now, because the workshops of the city use timber too
    buy(&mut town, TIMBER, 10).await?;
    assert_eq!(give(&mut town, TIMBER, 10).await?, Ok(ReplyValue::Done));
    let is_done = |notice: &Notice| {
        matches!(notice, Notice::Works(WorkNotice::StageDone { stage: 1, stages: 3, percent: 10, .. }))
    };
    town.client.until("the stage", |client| client.notices.iter().any(is_done)).await?;
    town.client.until("the next one", |client| work(client).is_some_and(|work| work.stage == 2)).await?;
    let work = work(&town.client).context("work")?;
    assert!(work.needs.iter().all(|need| need.asked == 0) && work.builders[0].name == "Roma");
    let boon = updates(&town.client).rev().find_map(|update| match update {
        WorkUpdate::Mine { boons, .. } => boons.first(),
        _ => None,
    });
    assert_eq!(boon.context("nothing for it")?.percent, 10);

    town.client.follow(1000).await?;
    let mirror = &town.client.mirror;
    ensure!(mirror.mismatched.is_empty() && mirror.matched > 0, "the copies are different");
    game.stop().await;
    check_books(&game).await?;
    assert_eq!(game.count("select count(*) from test_journal where quarantined").await, 0);
    let replay = check_city(&game, &town).await?;
    println!("{replay:?}");
    assert!(replay.inputs[&SYS_EXPORT] >= 3 && replay.inputs[&SYS_TREASURY_DEBIT] >= 1);
    Ok(())
}
