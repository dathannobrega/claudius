//! A realm of before the cities of the server, the goals and the society, with everything that comes with them: every timer
//! of the server, which may crash in any of them and may be stopped for a week. And how long everybody waits when somebody
//! connects: `cargo test --release -p claudius-world --lib rules -- --ignored --nocapture`

use super::{EmpireRules, Rules};
use crate::empire::{Empire, Outgoing, Unit};
use crate::testing::TestDatabase;
use crate::{db, economy, goals, neighbours, war};
use claudius_protocol::kinds::*;
use claudius_protocol::{
    ref_args, AccountId, CityId, ClientMessage, GoalNotice, GoalRequest, Millis, Notice, ReplyValue, RequestError,
    SimEvent, SocietyRequest, WorldUpdate,
};
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::broadcast;

const START: Millis = 1_699_963_200_000;
const MINUTE: Millis = 60_000;
const DAY: Millis = 1440 * MINUTE;

/// Two cities at war, as the server of before left them. Lucius is here, and Marcus sleeps far away. Goods are on the road
/// and at the gates, there are orders, one of them without an answer, a tribute with some loads for its next convoy, an
/// army on its way home and a siege of three days ago.
const OLD_REALM: &str = "
    insert into accounts (public_key, name, name_key)
        values ('\\x01', 'Lucius', 'lucius'), ('\\x02', 'Marcus', 'marcus'), ('\\x03', 'Nobody', 'nobody');
    insert into slots (id, name, x, y, map, seed, produces, coastal)
        select i, 'Place ' || i, i % 12 * 80, i / 12 * 80, 'a.map', i, array[1 + i % 14]::smallint[], i % 2 = 0
        from generate_series(1, 144) i;
    insert into cities (slot, owner, name, population, treasury, governor_present, left_population, has_attacked)
        values (40, 1, 'Roma', 820, 1300, true, 0, true), (43, 2, 'Capua', 700, 1200, false, 700, false);
    insert into stages (kind, id, city, confirmed_tick) values (0, 1, 1, 5000), (0, 2, 2, 4000);
    insert into orders (city, is_sell, resource, unit_price, remaining, is_open, placed, expires) values
        (1, true, 12, 200, 30, true, 1699900000000, 1700159200000),
        (2, false, 1, 20, 10, true, 1699900000000, 1699963500000),
        (2, true, 2, 60, 5, false, 1699900000000, null);
    insert into crossings (ref, city, purpose, subject, resource, amount, at) values
        (nextval('refs'), 2, 0, 3, 2, 5, 1699900000000), (nextval('refs'), 2, 2, 0, 1, 4, 1699900000000);
    insert into shipments (origin, destination, resource, quantity, by_sea, distance, departed, arrives, at_gates) values
        (1, 2, 1, 12, false, 240, 1699963100000, 1699963500000, false),
        (1, 2, 1, 4, false, 240, 1699890000000, 1699900000000, true);
    -- it heard about 9 loads that did not fit, and 5 of them went in later
    insert into gates (city, resource, told) values (2, 1, 9);
    insert into tributes (payer, collector, resource, percent, started, until, loads, convoy_at)
        values (2, 1, 2, 20, 1699704000000, 1799963200000, 3, 1699963400000);
    insert into rome_quotas (resource, renews, buys, sells, bought, sold) values (10, 1699963600000, 16, 16, 3, 16);
    insert into rome_used (city, resource, bought, sold) values (1, 10, 3, 16);
    insert into ledger_entries (operation, line, at, commodity, amount, from_kind, from_city, to_kind, to_city) values
        ('order 1', 0, 1699900000000, 12, 30, 0, 1, 3, 1), ('order 2', 0, 1699900000000, 0, 200, 0, 2, 2, 2),
        ('trade 1', 0, 1699890000000, 1, 16, 0, 1, 4, 2), ('month 1', 0, 1699900000000, 2, 3, 0, 2, 4, 1);
    insert into marches (owner, origin, target, state, journey, departed, arrives, due)
        values (1, 1, 2, 5, 600000, 1699700000000, 1699700600000, null),
               (1, 1, 2, 4, 600000, 1699963000000, 1699963600000, 1699963600000);
    insert into legions (ref, march, slot, formation, state, figure_type, departed, alive, max, morale, training)
        values (nextval('refs'), 2, 0, 1, 1, 11, 16, 16, 16, 80, 1);
    insert into battles (id, march, city, origin, attacker, defender, state, started, ends, attacker_won, reason,
                         finished)
        values (nextval('refs'), 1, 2, 1, 1, 2, 2, 1699700600000, 1699701500000, true, 0, 1699704000000);
    insert into missed (account, kind, city, resource, battle, times, quantity, denarii)
        values (2, 0, 2, 1, 0, 1, 4, 0);";

struct Realm {
    empire: Empire,
    database: TestDatabase,
    client: tokio_postgres::Client,
    updates: broadcast::Receiver<Arc<Vec<Outgoing>>>,
    random: StdRng,
    now: Millis,
    tick: u32,
    crashes: u32,
    notices: Vec<(AccountId, Notice)>,
}

impl Realm {
    async fn new() -> Realm {
        let database = TestDatabase::create().await;
        let mut client = database.client().await;
        db::migrate_until(&mut client, "0006_absence").await.unwrap();
        client.batch_execute(OLD_REALM).await.unwrap();
        // the new server comes
        let empire = database.empire().await;
        let updates = empire.subscribe();
        let random = StdRng::seed_from_u64(1);
        Realm { empire, database, client, updates, random, now: START, tick: 5000, crashes: 0, notices: Vec::new() }
    }

    async fn unit(&self) -> Unit {
        let mut unit = self.empire.begin().await.unwrap();
        unit.set_now(self.now);
        unit
    }

    async fn number(&self, sql: &str) -> i64 {
        self.client.query_one(sql, &[]).await.unwrap().get(0)
    }

    async fn text(&self, sql: &str) -> String {
        self.client.query_one(sql, &[]).await.unwrap().get(0)
    }

    fn listen(&mut self) -> usize {
        let mut count = 0;
        while let Ok(batch) = self.updates.try_recv() {
            count += batch.len();
            for outgoing in batch.iter() {
                if let Outgoing::Notice(account, notice) = outgoing {
                    self.notices.push((*account, notice.clone()));
                }
            }
        }
        count
    }

    /// What the server does each second. Now and then it crashes in the middle of a timer, and does it again.
    async fn second(&mut self, may_crash: bool) {
        for timer in EmpireRules.timers() {
            if may_crash && self.random.random_ratio(1, 6) {
                let mut unit = self.unit().await;
                let limit = Duration::from_micros(self.random.random_range(0..15_000));
                let _ = tokio::time::timeout(limit, (timer.run)(&mut unit)).await;
                drop(unit);
                assert_eq!(self.listen(), 0, "{} told something that did not happen", timer.name);
                self.crashes += 1;
            }
            let mut unit = self.unit().await;
            (timer.run)(&mut unit).await.unwrap_or_else(|error| panic!("{}: {error:#}", timer.name));
            unit.commit().await.unwrap();
            self.listen();
        }
    }

    /// The month of a city that somebody simulates, and its answers. One that is asleep says nothing.
    async fn live(&mut self, city: CityId, people: i32) {
        let sql = "select ref, purpose, resource, amount from crossings where city = $1 order by ref";
        for row in self.client.query(sql, &[&city]).await.unwrap() {
            let [low, high] = ref_args(row.get(0));
            let (resource, amount): (i16, i32) = (row.get(2), row.get(3));
            let is_import = row.get::<_, i16>(1) == 2;
            let (kind, args) = match resource {
                0 => (EVT_TREASURY_DEBITED, vec![low, high, amount, amount]),
                _ if is_import => (EVT_IMPORTED, vec![low, high, resource.into(), amount, amount]),
                _ => (EVT_EXPORTED, vec![low, high, resource.into(), amount, amount]),
            };
            self.tick += 1;
            let event = SimEvent { tick: self.tick, seq: 0, kind, args };
            let mut unit = self.unit().await;
            economy::on_event(&mut unit, city, &event).await.unwrap();
            unit.commit().await.unwrap();
        }
        let report =
            goals::Report { population: people, culture: 12, prosperity: 20, food_months: 4, legions: 1, taxed: 80 };
        let mut unit = self.unit().await;
        unit.db().execute("update cities set population = $2 where id = $1", &[&city, &people]).await.unwrap();
        economy::on_month(&mut unit, city).await.unwrap();
        goals::on_deed(&mut unit, goals::Deed::Month { city, report }).await.unwrap();
        unit.commit().await.unwrap();
        self.listen();
    }

    async fn request(&mut self, account: AccountId, request: ClientMessage) -> Result<ReplyValue, RequestError> {
        let mut unit = self.unit().await;
        let reply = EmpireRules.handle_request(&mut unit, account, &request).await.unwrap();
        if reply.is_ok() {
            unit.commit().await.unwrap();
        }
        self.listen();
        reply
    }

    async fn check(&self) {
        let books = economy::audit(&mut self.database.client().await).await.unwrap();
        assert_eq!(books.problems, [""; 0]);
        assert_eq!(war::audit(&mut self.database.client().await).await.unwrap(), [""; 0]);
        let unit = self.unit().await;
        for account in 1..=3 {
            let updates = EmpireRules.snapshot(&unit, account).await.unwrap();
            let orders = updates.iter().filter(|update| matches!(update, WorldUpdate::Order(_))).count() as i64;
            let sql = format!(
                "select count(*) from orders o join cities c on c.id = o.city where is_open or owner = {account}"
            );
            assert_eq!(orders, self.number(&sql).await, "orders that {account} sees");
        }
    }

    fn count(&self, account: AccountId, is_it: impl Fn(&Notice) -> bool) -> usize {
        self.notices.iter().filter(|(to, notice)| *to == account && is_it(notice)).count()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_old_realm_and_everything_new() {
    let mut realm = Realm::new().await;
    let cities = "select string_agg(concat_ws(' ', id, slot, owner, name, treasury, has_attacked), ', ' order by id)
                  from cities where neighbour = 0";
    let before = realm.text(cities).await;
    realm.check().await;

    // the first ten minutes, with one of them there
    for second in (2..=600).step_by(2) {
        realm.now += 2000;
        realm.second(true).await;
        if second % 40 == 0 {
            realm.live(1, 820 + second / 40).await;
        }
        if second % 60 == 0 {
            realm.check().await;
        }
    }
    assert!(realm.crashes > 150, "{} crashes", realm.crashes);
    assert_eq!(realm.text(cities).await, before);
    let wanted = i64::from(neighbours::config().count);
    assert_eq!(realm.number("select count(*) from neighbours").await, wanted);
    assert_eq!(realm.number("select count(*) from cities").await, wanted + 2);
    assert!(realm.number("select count(*) from orders o join neighbours n on n.city = o.city").await > 20);
    // goods arrived, and the sleeping city has them at its gates. Its old order to buy is over, and the question goes on
    let waiting = "select sum(quantity)::bigint from shipments where at_gates and destination = 2 and resource = 1";
    assert_eq!(realm.number(waiting).await, 16);
    assert_eq!(realm.number("select count(*) from orders where id = 2").await, 0);
    assert_eq!(realm.number("select count(*) from orders where id = 3 and not is_open").await, 1);
    assert_eq!(realm.number("select count(*) from marches where state = 4 or state = 5").await, 2);
    assert_eq!(realm.number("select count(*) from tributes where ended is null").await, 1);
    // Rome asks both of them, and knows what the city that is there has already done
    assert!(realm.number("select count(*) from goal_requests where city = 1 and state = 0").await > 0);
    let shown = realm.count(1, |notice| matches!(notice, Notice::Goals(GoalNotice::Fulfilled { .. })));
    assert_eq!(shown as i64, realm.number("select count(*) from goal_requests where city = 1 and state = 1").await);
    assert_eq!(realm.number("select count(*) from seasons").await, 1);

    // they make peace while the tribute goes on
    let ask = |what| ClientMessage::Society { request: 1, what };
    realm.request(1, ask(SocietyRequest::OfferPact { to: 2 })).await.unwrap();
    realm.request(2, ask(SocietyRequest::OfferPact { to: 1 })).await.unwrap();
    let siege = ClientMessage::SendMarch { request: 1, from: 1, to: 2, formations: vec![2], demand: None };
    assert_eq!(realm.request(1, siege).await, Err(RequestError::AtPeace));
    realm.request(2, ask(SocietyRequest::EndPact { with: 1 })).await.unwrap();

    // nothing happens twice when a timer does
    realm.second(false).await;
    for timer in EmpireRules.timers() {
        let mut unit = realm.unit().await;
        (timer.run)(&mut unit).await.unwrap();
        unit.commit().await.unwrap();
        assert_eq!(realm.listen(), 0, "{} has done the same again", timer.name);
    }

    // stopped for a week, and then for so long that a whole season went by
    for (days, seasons) in [(7, 1), (60, 2)] {
        realm.now += days * DAY;
        realm.notices.clear();
        for _ in 0..60 {
            realm.now += 2000;
            realm.second(true).await;
        }
        realm.live(1, 900).await;
        realm.live(2, 700).await;
        realm.live(2, 700).await;
        realm.check().await;
        assert_eq!(realm.text(cities).await, before);
        assert_eq!(realm.number("select count(*) from seasons").await, seasons);
        assert_eq!(realm.number("select count(*) from seasons where closed is null").await, 1);
        assert_eq!(realm.number("select count(*) from pacts").await, 0);
        assert_eq!(realm.number("select count(*) from neighbours").await, wanted);
        // whatever expired did it once
        for account in 1..=3 {
            assert!(realm.count(account, |_| true) < 12, "{account} hears {:?}", realm.notices);
        }
    }
    // both can still do everything
    assert_eq!(realm.number("select count(*) from crossings where at < 1699963200000").await, 0);
    assert_eq!(realm.number("select count(*) from shipments where destination = 2 and at_gates").await, 0);
}

/// Whoever connects reads everything in one unit, and nobody else can do anything meanwhile. Nor while a timer runs.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement, it needs a computer that does nothing else"]
async fn speed_of_a_full_realm() {
    let database = TestDatabase::create().await;
    let empire = database.empire().await;
    let client = database.client().await;
    let sql = "insert into accounts (public_key, name, name_key)
                   select sha256(n::text::bytea), 'P' || n, 'p' || n from generate_series(1, 1000) n;
               insert into slots (id, name, x, y, map, seed, produces, coastal)
                   select n, 'S' || n, n % 1000, n % 997, 'test.map', 1, '{1, 2, 6}', true from generate_series(1, 1000) n;
               insert into cities (slot, owner, name, population)
                   select n, (select id from accounts where name = 'P' || n), 'C' || n, 800 from generate_series(1, 1000) n;
               insert into orders (city, is_sell, resource, unit_price, remaining, is_open, placed, expires)
                   select id, true, 1 + n, 1000 + n, 10, true, 0, 9999999999999 from cities, generate_series(1, 9) n;
               insert into alliances (name, name_key, founder, founded)
                   select 'A' || n, 'a' || n, (select id from accounts where name = 'P' || n * 10), 0
                   from generate_series(1, 100) n;
               insert into alliance_members (account, alliance, heard_from)
                   select id, 1 + id % 100, 0 from accounts where public_key <> '';
               insert into standings (account, ranking, value, since)
                   select id, r, id, 0 from accounts, generate_series(0, 4) r where public_key <> '';
               insert into messages (one, other, author, text, at)
                   select 2 + n % 499, 501 + n % 499, 2 + n % 499, repeat('x', 200), n from generate_series(1, 100000) n;
               analyze";
    client.batch_execute(sql).await.unwrap();
    for _ in 0..60 {
        let mut unit = empire.begin().await.unwrap();
        goals::on_timer(&mut unit).await.unwrap();
        unit.commit().await.unwrap();
    }
    // what a year leaves behind
    let sql = "insert into goal_requests (city, step, kind, resource, target, denarii, glory, given, state, closed)
                   select c.id, 0, 0, 1, 10, 200, 10, n, 1, n from cities c, generate_series(1, 500) n;
               insert into trade_days (one, other, day, denarii)
                   select n % 1000, 1000 + n / 1000, 1, 100 from generate_series(1, 100000) n;
               insert into proposals (sender, receiver, at, closed)
                   select 1 + n % 999, 1000, n, true from generate_series(1, 20000) n;
               insert into gifts (sender, receiver, origin, destination, resource, quantity, is_allied, day, has_left)
                   select 1 + n % 999, 1000, 1, 2, 1, 5, false, 100000, true from generate_series(1, 20000) n;
               insert into missed (account, kind, city, resource, battle, times, quantity, denarii)
                   select 1 + n % 1000, 0, n, 1, 0, 1, 1, 1 from generate_series(1, 50000) n;
               analyze";
    client.batch_execute(sql).await.unwrap();
    client.batch_execute("select pg_stat_reset()").await.unwrap();
    let (mut times, mut seen) = (Vec::new(), 0);
    let before = empire.questions();
    for _ in 0..100 {
        let started = Instant::now();
        let unit = empire.begin().await.unwrap();
        seen = unit.cities().await.unwrap().len() + EmpireRules.snapshot(&unit, 2).await.unwrap().len();
        drop(unit);
        times.push(started.elapsed());
    }
    times.sort();
    let questions = (empire.questions() - before) / 100;
    println!("a login: {seen} updates, {questions} questions, median {:.2?}, p99 {:.2?}", times[50], times[98]);
    for timer in EmpireRules.timers() {
        let mut times = Vec::new();
        let before = empire.questions();
        for _ in 0..100 {
            let started = Instant::now();
            let mut unit = empire.begin().await.unwrap();
            (timer.run)(&mut unit).await.unwrap();
            unit.commit().await.unwrap();
            times.push(started.elapsed());
        }
        times.sort();
        let questions = (empire.questions() - before) / 100;
        println!("{}: {questions} questions, median {:.2?}, p99 {:.2?}", timer.name, times[50], times[98]);
    }
    let rankings = ClientMessage::Goals { request: 1, what: GoalRequest::Rankings };
    let mut times = Vec::new();
    for _ in 0..100 {
        let started = Instant::now();
        let mut unit = empire.begin().await.unwrap();
        EmpireRules.handle_request(&mut unit, 2, &rankings).await.unwrap().unwrap();
        unit.commit().await.unwrap();
        times.push(started.elapsed());
    }
    times.sort();
    println!("all the rankings: median {:.2?}, p99 {:.2?}", times[50], times[98]);
    client.batch_execute("update seasons set ends = 1 where closed is null").await.unwrap();
    let started = Instant::now();
    let mut unit = empire.begin().await.unwrap();
    goals::on_timer(&mut unit).await.unwrap();
    unit.commit().await.unwrap();
    println!("the end of a season: {:.2?}", started.elapsed());
    tokio::time::sleep(Duration::from_secs(2)).await;
    // rows that somebody read without an index, in 100 logins and 100 rounds of each timer
    let sql =
        "select relname::text, seq_scan, seq_tup_read from pg_stat_user_tables where seq_tup_read > 0 order by 3 desc";
    for row in client.query(sql, &[]).await.unwrap() {
        let (table, scans, rows): (String, i64, i64) = (row.get(0), row.get(1), row.get(2));
        println!("{table}: {scans} times all of it, {rows} rows");
    }
}
