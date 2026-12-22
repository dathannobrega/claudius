//! `cargo test --release -p claudius-world --lib economy::tests::speed -- --ignored --nocapture`

use super::scene::IRON;
use super::Scene;
use crate::economy::ledger::{post, Account, Posting};
use crate::economy::{self, deliver_loot, goods};
use claudius_protocol::kinds::*;
use claudius_protocol::{AccountId, CityId, ClientMessage, Resource, Side, SimEvent};
use std::time::{Duration, Instant};

const CITIES: i32 = 500;
const ORDERS_OF_A_CITY: i64 = 18;
const TIMES: usize = 200;

struct Speed {
    scene: Scene,
    tick: u32,
    results: Vec<(String, Duration, Duration)>,
}

impl Speed {
    fn report(&mut self, what: &str, mut times: Vec<Duration>) {
        times.sort();
        let at = |part: usize| times[(times.len() - 1) * part / 100];
        println!("{what}: median {:.2?}, p99 {:.2?}, {} times", at(50), at(99), times.len());
        self.results.push((what.into(), at(50), at(99)));
    }

    /// One unit from its beginning to its commit.
    async fn timer(&mut self) -> Duration {
        let started = Instant::now();
        let mut unit = self.scene.unit().await;
        economy::on_timer(&mut unit).await.unwrap();
        unit.commit().await.unwrap();
        started.elapsed()
    }

    async fn place(&mut self, (account, city): (AccountId, CityId), side: Side, quantity: i32, price: i32) -> Duration {
        let request = ClientMessage::PlaceOrder { request: 1, city, side, resource: IRON, quantity, unit_price: price };
        let started = Instant::now();
        let mut unit = self.scene.unit().await;
        economy::handle_request(&mut unit, account, &request).await.unwrap().unwrap();
        unit.commit().await.unwrap();
        started.elapsed()
    }

    /// The city answers everything with a yes. Returns the time of the last answer.
    async fn answer(&mut self, city: CityId) -> Duration {
        let mut last = Duration::ZERO;
        for input in self.scene.inbox(city).await {
            let kind = match input.kind {
                SYS_TREASURY_DEBIT => EVT_TREASURY_DEBITED,
                SYS_EXPORT => EVT_EXPORTED,
                SYS_IMPORT => EVT_IMPORTED,
                _ => continue,
            };
            let asked = if kind == EVT_TREASURY_DEBITED { 3 } else { 4 };
            let mut args = input.args[..asked].to_vec();
            args.push(args[asked - 1]);
            self.tick += 1;
            let event = SimEvent { tick: self.tick, seq: 0, kind, args };
            let started = Instant::now();
            let mut unit = self.scene.unit().await;
            economy::on_event(&mut unit, city, &event).await.unwrap();
            unit.commit().await.unwrap();
            last = started.elapsed();
        }
        last
    }
}

/// An empire with `CITIES` cities, whose market is full of orders that do not agree with each other.
async fn full_market(scene: &Scene) -> Vec<(AccountId, CityId)> {
    let unit = scene.unit().await;
    let sql = "with accounts as (
                   insert into accounts (public_key, name, name_key)
                   select sha256(n::text::bytea), 'Player ' || n, 'player ' || n from generate_series(1, $1) n
                   returning id),
               slots as (
                   insert into slots (id, name, x, y, map, seed, produces, coastal)
                   select n, 'Place ' || n, n * 37 % 1000, n * 91 % 1000, 'test.map', 1, '{1, 2, 6}', n % 2 = 0
                   from generate_series(1, $1) n returning id)
               select a.id, s.id from (select id, row_number() over (order by id) as n from accounts) a
               join (select id, row_number() over (order by id) as n from slots) s using (n) order by n";
    let mut cities = Vec::new();
    for row in unit.db().query(sql, &[&CITIES]).await.unwrap() {
        let owner: AccountId = row.get(0);
        let city = crate::testing::add_city_on(&unit, owner, "City", row.get(1)).await.unwrap();
        cities.push((owner, city));
    }
    let mut posting = Posting::new("the market of the test".into());
    for (index, (_, city)) in cities.iter().enumerate() {
        for number in 0..ORDERS_OF_A_CITY {
            // half of the orders are about iron, those that sell ask for more than those that buy offer
            let resource: Resource = if number % 2 == 0 { IRON } else { 1 + (number % 9) as Resource };
            let is_sell = (index as i64 + number / 2) % 2 == 0;
            let price = goods::find(resource).unwrap().price;
            let spread = 5 + (index as i32 * 7 + number as i32) % 20;
            let unit_price = if is_sell { price + spread } else { price - spread };
            let sql = "insert into orders (city, is_sell, resource, unit_price, remaining, is_open, placed, expires)
                       values ($1, $2, $3, $4, 2, true, $5::bigint, $5::bigint + 86400000)";
            let statement = unit.prepare(sql).await.unwrap();
            let args: [&(dyn tokio_postgres::types::ToSql + Sync); 5] =
                [city, &is_sell, &i16::from(resource), &unit_price, &unit.now()];
            unit.db().execute(&statement, &args).await.unwrap();
            if is_sell {
                posting.transfer(resource, 2, Account::City(*city), Account::Market(*city));
            } else {
                let denarii = i64::from(unit_price) * 2;
                posting.transfer(goods::DENARII, denarii, Account::City(*city), Account::Escrow(*city));
            }
        }
    }
    post(&unit, &[posting]).await.unwrap();
    unit.db().batch_execute("delete from inbox").await.unwrap();
    unit.commit().await.unwrap();
    scene.client.batch_execute("analyze").await.unwrap();
    cities
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement, it takes half a minute"]
async fn a_large_market() {
    let scene = Scene::new().await;
    let cities = full_market(&scene).await;
    let mut speed = Speed { scene, tick: 0, results: Vec::new() };
    let orders = speed.scene.market().await.len();
    println!("{CITIES} cities, {orders} open orders, half of them about iron");
    assert_eq!(speed.scene.audit().await.problems, [""; 0]);
    speed.timer().await;

    // everything else is a number of these, one after another
    let statement = speed.scene.client.prepare("select 1").await.unwrap();
    let mut times = Vec::new();
    for _ in 0..TIMES {
        let started = Instant::now();
        speed.scene.client.query(&statement, &[]).await.unwrap();
        times.push(started.elapsed());
    }
    speed.report("a trip to the database and back", times);
    let mut times = Vec::new();
    for _ in 0..TIMES {
        times.push(speed.timer().await);
    }
    speed.report("timer with nothing to do", times);

    let (mut placing, mut waiting) = (Vec::new(), Vec::new());
    for city in &cities[..TIMES] {
        placing.push(speed.place(*city, Side::Buy, 2, 20).await);
        waiting.push(speed.answer(city.1).await);
    }
    speed.report("placing an order", placing);
    speed.report("an order enters and waits", waiting);

    let mut times = Vec::new();
    for city in &cities[TIMES..2 * TIMES] {
        speed.place(*city, Side::Buy, 2, 100).await;
        times.push(speed.answer(city.1).await);
    }
    speed.report("an order trades with another one", times);
    let mut times = Vec::new();
    for city in &cities[2 * TIMES..2 * TIMES + 10] {
        speed.place(*city, Side::Buy, 200, 100).await;
        times.push(speed.answer(city.1).await);
    }
    speed.report("an order trades with 100 others", times);

    let started = Instant::now();
    let trades = 200;
    for index in 0..trades {
        let (seller, buyer) = (cities[index], cities[(index + 250) % 500]);
        speed.place(seller, Side::Sell, 5, 21).await;
        speed.answer(seller.1).await;
        speed.place(buyer, Side::Buy, 5, 600).await;
        speed.answer(buyer.1).await;
    }
    println!("{:.0} complete trades per second, of 4 units each", trades as f64 / started.elapsed().as_secs_f64());

    speed.scene.now += 2 * 3600 * 1000;
    let arriving: i64 = speed.scene.client.query_one("select count(*) from shipments", &[]).await.unwrap().get(0);
    let mut times = Vec::new();
    while times.len() < 100 {
        times.push(speed.timer().await);
    }
    times.sort();
    println!("{arriving} shipments arrive: longest unit {:.2?}", times.last().unwrap());

    let (from, to) = (cities[0].1, cities[1].1);
    let mut times = Vec::new();
    for _ in 0..TIMES {
        let started = Instant::now();
        let mut unit = speed.scene.unit().await;
        deliver_loot(&mut unit, from, to, &[(1, 10), (IRON, 3)], 100).await.unwrap();
        unit.commit().await.unwrap();
        times.push(started.elapsed());
    }
    speed.report("loot", times);

    let started = Instant::now();
    let problems = speed.scene.audit().await.problems;
    println!("audit in {:.2?}", started.elapsed());
    assert_eq!(problems, [""; 0]);
    // the limit is for a machine that does nothing else, this is only against something absurd
    let slow: Vec<_> = speed.results.iter().filter(|(_, median, _)| *median > Duration::from_millis(100)).collect();
    assert!(slow.is_empty(), "{slow:?}");
}
