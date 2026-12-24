//! Trade between cities of the real engine, from the button of one player to the warehouses of the other.
//!
//! Needs `claudius-sim-worker` as the rest of the tests of the real engine, and `citygen`, which `cargo test` builds with
//! `claudius-sim-sys`.

use crate::real::{a_player, join, real_game_as, repository, simulation};
use crate::Game;
use anyhow::{bail, ensure, Context, Result};
use claudius_ipc::{Request, Response, Summary};
use claudius_protocol::kinds::*;
use claudius_protocol::{
    CityId, ClientMessage, Notice, OrderId, ReplyValue, Resource, RuleRequest, RuleState, RuleStatus, RuleUpdate,
    Shipment, Side, SimInput, StreamKey, TradeRule, WorldUpdate, TICKS_PER_MONTH,
};
use claudius_world::economy;
use claudius_world::stage::snapshot::Snapshot;
use claudius_world::testing::{Player, TestClient};
use claudius_world::worker::Worker;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(60);

fn citygen() -> PathBuf {
    let target = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    let built = |profile| {
        let path = target.join(profile).join("examples/citygen");
        Some((path.metadata().ok()?.modified().ok()?, path))
    };
    let newest = ["debug", "release"].into_iter().filter_map(built).max();
    newest.expect("this test needs citygen: cargo build --release -p claudius-sim-sys --example citygen").1
}

/// A city with people, farms, workshops, warehouses and denarii.
pub fn grown_city(seed: u32, more: &[&str]) -> Result<Vec<u8>> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("city.clsn");
    let output = std::process::Command::new(citygen())
        .arg(repository().join("res/maps/Brigantium.map"))
        .arg(&path)
        .args(["--seed", &seed.to_string(), "--months", "12"])
        .args(more)
        .output()?;
    ensure!(output.status.success(), "citygen: {}", String::from_utf8_lossy(&output.stderr));
    Ok(std::fs::read(path)?)
}

pub async fn load(state: Vec<u8>) -> Result<(Worker, u32, String)> {
    let mut worker = Worker::spawn(&simulation(), "replay")?;
    match worker.call(&Request::Load { snapshot: state }, PATIENCE).await? {
        Response::Ready { tick, sim_build } => Ok((worker, tick, sim_build)),
        other => bail!("unexpected {other:?}. Were citygen and the worker built from the same sources?"),
    }
}

async fn summary(worker: &mut Worker) -> Result<Summary> {
    match worker.call(&Request::Summary, PATIENCE).await? {
        Response::Summary(summary) => Ok(summary),
        other => bail!("unexpected {other:?}"),
    }
}

/// The land resource of which the city gives most in some months. Only the simulation knows who works and who does not.
pub async fn best_of_the_land(state: Vec<u8>) -> Result<Resource> {
    let (mut worker, tick, _) = load(state).await?;
    for resource in 1..=14 {
        let input = SimInput::new(SYS_TRIBUTE, FACTION_CITY, [resource, 0, resource, MAX_TRIBUTE_PERCENT]);
        let result = worker.call(&Request::Apply { input }, PATIENCE).await?;
        ensure!(result == Response::Applied { result: 0 }, "tribute of {resource}: {result:?}");
    }
    let mut taken = Replay::default();
    taken.run(&mut worker, tick + 12 * TICKS_PER_MONTH).await?;
    println!("half of what the land gives in a year: {:?}", taken.tribute);
    let (resource, _) = taken.tribute.into_iter().max_by_key(|(_, loads)| *loads).context("nobody works")?;
    Ok(resource as Resource)
}

pub struct Town {
    player: Player,
    pub client: TestClient,
    pub city: CityId,
    pub start: Vec<u8>,
}

impl Town {
    pub async fn found(game: &Game, name: &str, slot: i32, start: Vec<u8>) -> Result<Town> {
        let player = a_player(game, name).await;
        let mut client = join(game, &player).await?;
        let city = client.found_city(slot, name).await?;
        Ok(Town { player, client, city, start })
    }

    /// Comes back to the city after the server was started again.
    pub async fn return_to(&mut self, game: &Game) -> Result<()> {
        self.client = join(game, &self.player).await?;
        self.client.enter(StreamKey::City(self.city)).await
    }

    /// The city becomes the grown one. Only while the server is stopped.
    pub async fn grow(&self, game: &Game) -> Result<Summary> {
        let (mut worker, tick, sim_build) = load(self.start.clone()).await?;
        let snapshot = Snapshot::compress(tick, sim_build, self.start.clone()).await?;
        for table in ["journal", "seen_events", "snapshots"] {
            game.db.execute(&format!("delete from {table} where stage = $1"), &[&self.city]).await?;
        }
        let sql = "insert into snapshots (kind, stage, tick, sim_build, data) values (0, $1, $2, $3, $4)";
        let tick = i64::from(tick);
        game.db.execute(sql, &[&self.city, &tick, &snapshot.sim_build, &&snapshot.data[..]]).await?;
        game.db.execute("update stages set confirmed_tick = $2 where id = $1", &[&self.city, &tick]).await?;
        summary(&mut worker).await
    }

    pub async fn place(&mut self, side: Side, resource: Resource, quantity: i32, unit_price: i32) -> Result<OrderId> {
        let city = self.city;
        let place = |request| ClientMessage::PlaceOrder { request, city, side, resource, quantity, unit_price };
        match self.client.request(place).await? {
            Ok(ReplyValue::OrderPlaced(order)) => Ok(order),
            other => bail!("placing an order: {other:?}"),
        }
    }

    pub async fn trade_with_rome(&mut self, side: Side, resource: Resource, quantity: i32) -> Result<()> {
        let city = self.city;
        let trade = |request| ClientMessage::TradeWithRome { request, city, side, resource, quantity };
        let reply = self.client.request(trade).await?;
        ensure!(reply == Ok(ReplyValue::Done), "trade with Rome: {reply:?}");
        Ok(())
    }

    async fn follow_rule(&mut self, what: RuleRequest) -> Result<()> {
        let reply = self.client.request(|request| ClientMessage::TradeRules { request, what }).await?;
        ensure!(reply == Ok(ReplyValue::Done), "{what:?}: {reply:?}");
        Ok(())
    }

    /// The newest that the server said of its only rule.
    fn rule(&self) -> Option<RuleStatus> {
        let status = |update: &WorldUpdate| match update {
            WorldUpdate::TradeRules(RuleUpdate::Rule(status)) if status.city == self.city => Some(*status),
            _ => None,
        };
        self.client.other_updates.iter().rev().find_map(status)
    }

    fn arrived(&self, is_it: impl Fn(&Shipment) -> bool) -> Option<Shipment> {
        let updates = &self.client.other_updates;
        let sent = |update: &WorldUpdate| match update {
            WorldUpdate::Shipment(shipment) if is_it(shipment) => Some(shipment.clone()),
            _ => None,
        };
        let is_over = |shipment: &Shipment| updates.contains(&WorldUpdate::ShipmentGone(shipment.id));
        updates.iter().filter_map(sent).find(is_over)
    }

    /// Waits until everything of a shipment is in the warehouses.
    pub async fn receive(&mut self, what: &str, is_it: impl Fn(&Shipment) -> bool) -> Result<()> {
        loop {
            if let Some(shipment) = self.arrived(&is_it) {
                println!("{what}: {} loads of {}", shipment.quantity, shipment.resource);
                return Ok(());
            }
            let updates = self.client.other_updates.len();
            self.client.until(what, |client| client.other_updates.len() > updates).await?;
        }
    }
}

/// What the inputs of the empire did to a city.
#[derive(Debug, Default)]
pub struct Replay {
    pub denarii: i64,
    /// Denarii of the books that the city gets when it goes on: Rome may pay for a request while the server stops.
    pub waiting: i64,
    pub stored: BTreeMap<i16, i64>,
    /// Taken at their source, so they were never in the warehouses.
    pub tribute: BTreeMap<i16, i64>,
    pub inputs: BTreeMap<u16, u32>,
}

impl Replay {
    async fn run(&mut self, worker: &mut Worker, until: u32) -> Result<()> {
        let run = Request::Run { until, inputs: Vec::new(), want_hash: false };
        let Response::Ran { events, .. } = worker.call(&run, PATIENCE).await? else { bail!("it did not run") };
        for event in events.iter().filter(|event| event.kind == EVT_TRIBUTE) {
            *self.tribute.entry(event.args[2] as i16).or_default() += i64::from(event.args[3]);
        }
        Ok(())
    }

    /// Lives the whole history of a city again, and looks at it before and after everything that the empire did.
    pub async fn of(game: &Game, town: &Town) -> Result<Replay> {
        let mut replay = Replay::default();
        let (mut worker, mut tick, _) = load(town.start.clone()).await?;
        let sql = "select tick, input from test_journal where stage = $1 order by tick, idx";
        for row in game.db.query(sql, &[&town.city]).await? {
            let at = row.get::<_, i64>(0) as u32;
            let input: SimInput = postcard::from_bytes(row.get(1))?;
            if at - 1 > tick {
                replay.run(&mut worker, at - 1).await?;
                tick = at - 1;
            }
            let before = summary(&mut worker).await?;
            let result = worker.call(&Request::Apply { input: input.clone() }, PATIENCE).await?;
            ensure!(matches!(result, Response::Applied { result: 0 }), "{input:?} was refused: {result:?}");
            let after = summary(&mut worker).await?;
            replay.denarii += i64::from(after.treasury) - i64::from(before.treasury);
            for (resource, (after, before)) in after.stored.iter().zip(&before.stored).enumerate() {
                *replay.stored.entry(resource as i16).or_default() += i64::from(after - before);
            }
            *replay.inputs.entry(input.kind).or_default() += 1;
        }
        // it is the same city as the one that the server saved
        let sql = "select tick, data from snapshots where stage = $1 order by tick desc limit 1";
        let row = game.db.query_one(sql, &[&town.city]).await?;
        replay.run(&mut worker, row.get::<_, i64>(0) as u32).await?;
        let (mut saved, ..) = load(zstd::decode_all(row.get::<_, &[u8]>(1))?).await?;
        ensure!(summary(&mut saved).await? == summary(&mut worker).await?, "the replay is another city");
        for row in game.db.query("select input from inbox where kind = 0 and stage = $1", &[&town.city]).await? {
            let input: SimInput = postcard::from_bytes(row.get(0))?;
            replay.waiting += if input.kind == SYS_TREASURY_CREDIT { i64::from(input.args[2]) } else { 0 };
        }
        Ok(replay)
    }
}

/// The server forgets it when it saves.
pub async fn keep_the_journal(game: &Game) -> Result<()> {
    let sql = "create table test_journal as table journal with no data;
         create function keep() returns trigger language plpgsql as $$
         begin insert into test_journal select new.*; return null; end $$;
         create trigger keep after insert on journal for each row execute function keep();";
    Ok(game.db.batch_execute(sql).await?)
}

#[tokio::test(flavor = "multi_thread")]
async fn two_real_cities_trade() -> Result<()> {
    let game = real_game_as(true, 2, |_| {}).await;
    let mut seller = Town::found(&game, "Ferraria", 1, grown_city(3, &[])?).await?;
    let mut buyer = Town::found(&game, "Roma", 2, grown_city(4, &[])?).await?;
    game.stop().await;
    let has = seller.grow(&game).await?;
    let wants = buyer.grow(&game).await?;
    println!("seller: {} denarii, stored {:?}", has.treasury, has.stored);
    println!("buyer: {} denarii, stored {:?}", wants.treasury, wants.stored);
    keep_the_journal(&game).await?;
    game.start_again().await;
    seller.return_to(&game).await?;
    buyer.return_to(&game).await?;

    // one sells and the other buys
    let tradable = (1..=19u8).filter(|resource| has.stored[usize::from(*resource)] >= 12);
    let goods = tradable.max_by_key(|resource| has.stored[usize::from(*resource)]).context("nothing to sell")?;
    let (loads, price) = (8, 50);
    let sell = seller.place(Side::Sell, goods, loads + 4, price).await?;
    let is_public = |client: &TestClient| {
        client.other_updates.iter().any(|update| matches!(update, WorldUpdate::Order(order) if order.id == sell))
    };
    buyer.client.until("the offer", is_public).await?;
    buyer.place(Side::Buy, goods, loads, price + 10).await?;
    let done = |city, side| Notice::TradeDone { city, side, resource: goods, quantity: loads, unit_price: price };
    let (sold, bought) = (done(seller.city, Side::Sell), done(buyer.city, Side::Buy));
    buyer.client.until("the purchase", |client| client.notices.contains(&bought)).await?;
    seller.client.until("the sale", |client| client.notices.contains(&sold)).await?;
    let from = seller.city;
    buyer.receive("bought", |shipment| shipment.from == Some(from) && shipment.quantity == loads).await?;

    // what nobody wanted comes back
    let reply = seller.client.request(|request| ClientMessage::CancelOrder { request, order: sell }).await?;
    ensure!(reply == Ok(ReplyValue::Done), "cancel: {reply:?}");
    seller.receive("returned", |shipment| shipment.from == Some(from) && shipment.quantity == 4).await?;

    // Rome, and a crash of the server before the cities could answer
    seller.trade_with_rome(Side::Sell, goods, 2).await?;
    buyer.trade_with_rome(Side::Buy, goods, 2).await?;
    game.crash().await;
    game.start_again().await;
    seller.return_to(&game).await?;
    buyer.return_to(&game).await?;
    buyer.receive("from Rome", |shipment| shipment.from.is_none()).await?;

    // the seller loses a war, and a part of what its land gives goes to the buyer
    let mut unit = game.world().await.empire.begin().await?;
    economy::start_tribute(&mut unit, seller.city, buyer.city, best_of_the_land(seller.start.clone()).await?).await?;
    unit.commit().await?;
    buyer.receive("tribute", |shipment| shipment.from == Some(from)).await?;
    let mut unit = game.world().await.empire.begin().await?;
    economy::end_tributes(&mut unit, seller.city, buyer.city).await?;
    unit.commit().await?;

    // nothing is left on the way, except loads of the last month of the tribute
    let sql =
        "select (select count(*) from crossings) + (select count(*) from shipments) + (select count(*) from inbox)
                   + (select count(*) from tributes where loads > 0) + (select count(*) from orders)";
    let mut quiet = 0;
    while quiet < 3 {
        game.eventually(sql, 0).await?;
        // more than a month of the city
        seller.client.follow(1000).await?;
        quiet = if game.count(sql).await == 0 { quiet + 1 } else { 0 };
    }
    for town in [&seller, &buyer] {
        ensure!(town.client.mirror.mismatched.is_empty() && town.client.mirror.matched > 0, "the copies are different");
    }
    game.stop().await;
    assert_eq!(game.count("select count(*) from failed_events").await, 0);
    assert_eq!(game.count("select count(*) from test_journal where quarantined").await, 0);

    // the books of the empire say the same as the cities
    let audit = economy::audit(&mut game.database.client().await).await?;
    println!("{audit:?}");
    assert_eq!(audit.problems, [""; 0]);
    assert!(audit.held.values().all(|held| *held == 0));
    for (town, has_paid_tribute) in [(&seller, true), (&buyer, false)] {
        let replay = Replay::of(&game, town).await?;
        println!("{}: {replay:?}", town.player.name);
        let sql = "select commodity, balance from ledger_accounts where kind = 0 and city = $1";
        let rows = game.db.query(sql, &[&town.city]).await?;
        let mut books: BTreeMap<i16, i64> = rows.iter().map(|row| (row.get(0), row.get(1))).collect();
        assert_eq!(books.remove(&0).unwrap_or(0), replay.denarii + replay.waiting);
        for (resource, stored) in &replay.stored {
            let expected = stored - replay.tribute.get(resource).unwrap_or(&0);
            assert_eq!(books.remove(resource).unwrap_or(0), expected, "resource {resource}");
        }
        assert!(books.is_empty());
        assert_eq!(!replay.tribute.is_empty(), has_paid_tribute);
        assert!(replay.denarii != 0 && replay.inputs.contains_key(&SYS_IMPORT), "it did not trade");
    }
    Ok(())
}

/// Nobody gives an order after the rules are made, and the server crashes meanwhile.
#[tokio::test(flavor = "multi_thread")]
async fn two_real_cities_trade_by_their_rules() -> Result<()> {
    let game = real_game_as(true, 2, |_| {}).await;
    let mut seller = Town::found(&game, "Ferraria", 1, grown_city(3, &[])?).await?;
    let mut buyer = Town::found(&game, "Roma", 2, grown_city(4, &[])?).await?;
    game.stop().await;
    let has = seller.grow(&game).await?;
    let wants = buyer.grow(&game).await?;
    keep_the_journal(&game).await?;
    game.start_again().await;
    seller.return_to(&game).await?;
    buyer.return_to(&game).await?;

    let stored = |summary: &Summary, resource: Resource| summary.stored[usize::from(resource)];
    let goods = (1..=19u8).max_by_key(|resource| stored(&has, *resource)).context("nothing to sell")?;
    let (kept, wanted) = (stored(&has, goods) / 2, stored(&wants, goods) + 20);
    println!("goods {goods}: {} in one city and {} in the other", stored(&has, goods), stored(&wants, goods));
    ensure!(stored(&has, goods) >= 12, "too little to sell");
    let rule = |city, side, unit_price, amount| RuleRequest::Set {
        city,
        rule: TradeRule { resource: goods, side, unit_price, amount },
    };
    seller.follow_rule(rule(seller.city, Side::Sell, 50, kept)).await?;
    buyer.follow_rule(rule(buyer.city, Side::Buy, 60, wanted)).await?;
    ensure!(seller.rule().is_some_and(|status| status.state == RuleState::New), "{:?}", seller.rule());

    let from = seller.city;
    buyer.receive("bought by a rule", |shipment| shipment.from == Some(from)).await?;
    let has_sold = |client: &TestClient| {
        let sold = |update: &WorldUpdate| matches!(update, WorldUpdate::TradeRules(RuleUpdate::Rule(status)) if status.loads > 0);
        client.other_updates.iter().any(sold)
    };
    seller.client.until("what it sold", has_sold).await?;
    game.crash().await;
    game.start_again().await;
    seller.return_to(&game).await?;
    buyer.return_to(&game).await?;
    for town in [&mut seller, &mut buyer] {
        town.client.follow(4 * TICKS_PER_MONTH).await?;
        println!("{}: {:?}", town.player.name, town.rule());
        let made = town.rule().context("the rule is gone")?;
        ensure!(made.loads > 0 && made.denarii >= i64::from(made.loads) * 50, "{made:?}");
    }

    // everything that waits in the market comes home, and nothing more is sold
    for town in [&mut seller, &mut buyer] {
        town.follow_rule(RuleRequest::Limit { city: town.city, budget: 6000, is_paused: true }).await?;
    }
    let on_the_way = "select (select count(*) from crossings) + (select count(*) from shipments)
                           + (select count(*) from inbox) + (select count(*) from orders)";
    game.eventually(on_the_way, 0).await?;
    for town in [&mut seller, &mut buyer] {
        town.client.follow(TICKS_PER_MONTH).await?;
        ensure!(town.client.mirror.mismatched.is_empty() && town.client.mirror.matched > 0, "the copies are different");
        let is_trade = |notice: &&Notice| matches!(notice, Notice::TradeDone { .. });
        ensure!(town.client.notices.iter().find(is_trade).is_none(), "a rule makes noise: {:?}", town.client.notices);
    }
    game.stop().await;
    assert_eq!(game.count(on_the_way).await, 0);
    assert_eq!(game.count("select count(*) from failed_events").await, 0);
    assert_eq!(game.count("select count(*) from test_journal where quarantined").await, 0);

    let audit = economy::audit(&mut game.database.client().await).await?;
    assert_eq!(audit.problems, [""; 0]);
    assert!(audit.held.values().all(|held| *held == 0));
    for (town, sign) in [(&seller, -1), (&buyer, 1)] {
        let replay = Replay::of(&game, town).await?;
        println!("{}: {replay:?}", town.player.name);
        let sql = "select commodity, balance from ledger_accounts where kind = 0 and city = $1 and balance <> 0";
        let rows = game.db.query(sql, &[&town.city]).await?;
        let books: BTreeMap<i16, i64> = rows.iter().map(|row| (row.get(0), row.get(1))).collect();
        let traded = replay.stored.get(&i16::from(goods)).copied().unwrap_or(0);
        assert_eq!(books.get(&0), Some(&(replay.denarii + replay.waiting)));
        assert_eq!(books.get(&i16::from(goods)), Some(&traded));
        assert!(traded * sign > 0 && replay.denarii * sign < 0, "it did not trade");
    }
    Ok(())
}
