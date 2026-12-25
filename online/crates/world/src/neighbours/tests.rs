mod day;
mod revenge;

use super::{config, loot, on_timer};
use crate::economy::{self, GOODS};
use crate::empire::{Empire, Outgoing, Unit};
use crate::testing::{self, TestDatabase};
use crate::war;
use claudius_protocol::kinds::*;
use claudius_protocol::{
    ref_args, AccountId, BattleId, CityId, ClientMessage, LootLeft, MarchState, Millis, Mission, Notice, ReplyValue,
    RequestError, Resource, Side, SimEvent, SimInput, SlotId, StreamKey, WorldUpdate,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use tokio::sync::broadcast;

const HOUR: i64 = 3600;
type Governor = (AccountId, CityId);

/// An empire with a place every 100 thousandths of the map, and a clock.
struct Scene {
    empire: Empire,
    database: TestDatabase,
    client: tokio_postgres::Client,
    now: Millis,
    tick: u32,
    updates: broadcast::Receiver<Arc<Vec<Outgoing>>>,
}

impl Scene {
    async fn new(places: i16) -> Scene {
        Scene::on(TestDatabase::create().await, places).await
    }

    async fn on(database: TestDatabase, places: i16) -> Scene {
        let empire = database.empire().await;
        let updates = empire.subscribe();
        let client = database.client().await;
        let scene = Scene { empire, database, client, now: 1_700_000_000_000, tick: 0, updates };
        let sql = "insert into slots (id, name, x, y, map, seed, produces, coastal)
                   select i + 1, 'Place ' || (i + 1), i % 10 * 100, i / 10 * 100, 'test.map', i,
                       case i % 5 when 0 then '{1, 2, 6}' when 1 then '{3, 7, 8, 13}' when 2 then '{4, 9, 14}'
                           when 3 then '{1, 5, 6, 13}' else '{2, 7, 9}' end::smallint[]
                           || case when i % 15 = 4 then '{10}' when i % 30 = 7 then '{11, 12}' else '{}' end::smallint[],
                       i % 2 = 0
                   from generate_series(0, $1::int - 1) i";
        scene.client.execute(sql, &[&i32::from(places)]).await.unwrap();
        scene
    }

    async fn unit(&self) -> Unit {
        let mut unit = self.empire.begin().await.unwrap();
        unit.set_now(self.now);
        unit
    }

    async fn player(&self, slot: SlotId) -> Governor {
        let unit = self.unit().await;
        let name = format!("Player {slot}");
        let owner = testing::add_account(&unit, &name).await.unwrap();
        let city = testing::add_city_on(&unit, owner, &name, slot).await.unwrap();
        unit.db().execute("update cities set population = 1000 where id = $1", &[&city]).await.unwrap();
        unit.commit().await.unwrap();
        (owner, city)
    }

    /// Everything that the server does once per second.
    async fn timer(&self) {
        for timer in 0..3 {
            let mut unit = self.unit().await;
            match timer {
                0 => economy::on_timer(&mut unit).await.unwrap(),
                1 => war::on_timer(&mut unit).await.unwrap(),
                _ => on_timer(&mut unit).await.unwrap(),
            }
            unit.commit().await.unwrap();
        }
    }

    /// Time passes, in steps of so many seconds.
    async fn after(&mut self, seconds: i64, step: i64) {
        let end = self.now + seconds * 1000;
        while self.now < end {
            self.now = end.min(self.now + step * 1000);
            self.timer().await;
        }
    }

    /// Everybody has settled, and offers something.
    async fn settle(&mut self) {
        self.after(30, 1).await;
        self.after(config().settling.as_secs() as i64, 60).await;
        self.after(15, 1).await;
    }

    async fn numbers(&self, sql: &str) -> Vec<i64> {
        self.client.query(sql, &[]).await.unwrap().iter().map(|row| row.get(0)).collect()
    }

    async fn number(&self, sql: &str) -> i64 {
        self.numbers(sql).await[0]
    }

    async fn request(&self, account: AccountId, request: ClientMessage) -> Result<ReplyValue, RequestError> {
        let mut unit = self.unit().await;
        let reply = match request {
            ClientMessage::PlaceOrder { .. }
            | ClientMessage::CancelOrder { .. }
            | ClientMessage::TradeWithRome { .. } => {
                economy::handle_request(&mut unit, account, &request).await.unwrap()
            }
            _ => war::handle_request(&mut unit, account, &request).await.unwrap(),
        };
        match reply {
            Ok(_) => unit.commit().await.unwrap(),
            Err(_) => unit.rollback().await.unwrap(),
        }
        reply
    }

    async fn inbox(&self, stage: StreamKey) -> Vec<SimInput> {
        let unit = self.unit().await;
        let inputs = testing::take_inbox(&unit, stage).await.unwrap();
        unit.commit().await.unwrap();
        inputs
    }

    async fn event(&mut self, stage: StreamKey, kind: u16, args: &[i32]) {
        self.tick += 1;
        let event = SimEvent { tick: self.tick, seq: 0, kind, args: args.into() };
        let mut unit = self.unit().await;
        match stage {
            StreamKey::City(city) if (0x100..0x200).contains(&kind) => economy::on_event(&mut unit, city, &event).await,
            _ => war::on_event(&mut unit, stage, &event).await,
        }
        .unwrap();
        unit.commit().await.unwrap();
    }

    /// Places an order, and the city gives everything that it needs. Returns the denarii that it had received until then.
    async fn order(
        &mut self,
        (account, city): Governor,
        side: Side,
        resource: Resource,
        quantity: i32,
        unit_price: i32,
    ) -> i64 {
        let request = ClientMessage::PlaceOrder { request: 1, city, side, resource, quantity, unit_price };
        self.request(account, request).await.unwrap();
        self.answer(city).await
    }

    /// The city does everything that it was asked to do. Returns the denarii that it received.
    async fn answer(&mut self, city: CityId) -> i64 {
        let mut denarii = 0;
        for input in self.inbox(StreamKey::City(city)).await {
            let args = &input.args;
            let kind = match input.kind {
                SYS_TREASURY_CREDIT => {
                    denarii += i64::from(args[2]);
                    continue;
                }
                SYS_TREASURY_DEBIT => {
                    self.event(StreamKey::City(city), EVT_TREASURY_DEBITED, &[args[0], args[1], args[2], args[2]])
                        .await;
                    continue;
                }
                SYS_EXPORT => EVT_EXPORTED,
                SYS_IMPORT => EVT_IMPORTED,
                _ => continue,
            };
            let report = [args[0], args[1], args[2], args[3], args[3]];
            self.event(StreamKey::City(city), kind, &report).await;
        }
        denarii
    }

    async fn check(&self) {
        assert_eq!(economy::audit(&mut self.database.client().await).await.unwrap().problems, [""; 0]);
        assert_eq!(war::audit(&mut self.database.client().await).await.unwrap(), [""; 0]);
        let sql = "select count(*) from inbox i join cities c on i.kind = 0 and c.id = i.stage where c.neighbour > 0";
        assert_eq!(self.number(sql).await, 0, "something for a city without a simulation");
        let sql = "select count(*) from missed m join accounts a on a.id = m.account where a.public_key = ''";
        assert_eq!(self.number(sql).await, 0, "nobody will ever read this");
    }

    fn outgoing(&mut self) -> Vec<Outgoing> {
        std::iter::from_fn(|| self.updates.try_recv().ok()).flat_map(|batch| batch.to_vec()).collect()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn they_settle_one_by_one_and_trade() {
    let mut scene = Scene::new(100).await;
    scene.player(45).await;
    scene.after(5, 1).await;
    assert_eq!(scene.number("select count(*) from neighbours").await, 5);
    let mut slots = BTreeMap::new();
    for outgoing in scene.outgoing() {
        match outgoing {
            Outgoing::World(WorldUpdate::City(city)) if city.neighbour > 0 => {
                assert_eq!((city.siege_window_minutes, city.online), (1440, false));
                assert_eq!(city.shield_until, Some(scene.now + 300_000 - (5 - slots.len() as i64 - 1) * 1000));
                slots.insert(city.slot, city.id);
            }
            Outgoing::World(WorldUpdate::Slot(slot)) => assert_eq!(slot.city, Some(slots[&slot.id])),
            _ => {}
        }
    }
    assert_eq!(slots.len(), 5);

    scene.after(40, 1).await;
    assert_eq!(scene.number("select count(*) from neighbours").await, 20);
    assert_eq!(scene.number("select count(*) from orders").await, 0, "nobody knows yet where they stay");
    let strengths =
        scene.numbers("select count(*) from cities where neighbour > 0 group by neighbour order by neighbour");
    assert_eq!(strengths.await, [11, 6, 3]);
    scene.settle().await;
    for good in &GOODS {
        let total = |is_sell: bool| {
            let sql = "select coalesce(sum(remaining), 0) from orders where resource = $1 and is_sell = $2 and is_open";
            let client = &scene.client;
            async move { client.query_one(sql, &[&i16::from(good.id), &is_sell]).await.unwrap().get::<_, i64>(0) }
        };
        let quota = config().goods[good.name];
        assert_eq!((total(false).await, total(true).await), (quota.buys.into(), quota.sells.into()), "{}", good.name);
    }
    scene.check().await;

    // an hour later nothing was sold, so nothing grows
    let before =
        scene.numbers("select sum(remaining) from orders group by resource, is_sell order by resource, is_sell");
    let before = before.await;
    scene.after(2 * HOUR, 60).await;
    let sql = "select sum(remaining) from orders group by resource, is_sell order by resource, is_sell";
    assert_eq!(scene.numbers(sql).await, before);
    scene.check().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn there_is_always_room_for_players() {
    let mut scene = Scene::new(50).await;
    scene.after(30, 1).await;
    let free = "select count(*) from slots where id not in (select slot from cities)";
    assert_eq!(scene.number(free).await, config().min_free_places.into());
}

#[tokio::test(flavor = "multi_thread")]
async fn trade_with_a_player() {
    let mut scene = Scene::new(100).await;
    let governor = scene.player(45).await;
    scene.settle().await;
    let price = |resource: Resource, percent| GOODS.iter().find(|good| good.id == resource).unwrap().at(percent);

    // clay: he buys all that there is, and most of it for less than he offered. The more he buys the more it costs
    let sql = "select sum(remaining) from orders where resource = 6 and is_sell";
    let worth = "select sum(remaining * unit_price) from orders where resource = 6 and is_sell";
    assert_eq!(scene.number(sql).await, 240);
    let worth = scene.number(worth).await;
    let of_third = i64::from(price(6, 125) + price(6, 135) + price(6, 155)) * 80;
    assert!((worth - of_third).abs() < of_third / 50, "{worth} {of_third}");
    let mut income = scene.order(governor, Side::Buy, 6, 200, price(6, 155)).await;
    income += scene.order(governor, Side::Buy, 6, 60, price(6, 155)).await;
    assert_eq!(scene.number("select count(*) from orders where resource = 6 and is_sell").await, 0);
    // pottery: for so much they only take the first 28 of 80, and he waits with the rest
    income += scene.order(governor, Side::Sell, 15, 100, price(15, 90)).await;
    let waiting = "select sum(remaining) from orders where resource = 15 and is_sell and city = ";
    assert_eq!(scene.number(&format!("{waiting}{}", governor.1)).await, 72);
    income += scene.answer(governor.1).await;
    let saved = i64::from(price(6, 155)) * 240 - worth;
    assert_eq!(income, i64::from(price(15, 90)) * 28 + saved);
    scene.check().await;

    // the pottery arrives and nobody has to take it in. The clay does too
    scene.after(HOUR / 2, 30).await;
    for _ in 0..8 {
        scene.answer(governor.1).await;
    }
    assert_eq!(scene.number("select count(*) from shipments").await, 0);
    assert_eq!(scene.number("select count(*) from gates").await, 0);
    scene.check().await;

    // when they offer everything again, first come those who were waiting: 28 of pottery, and 20 of clay
    scene.after(HOUR, 30).await;
    assert_eq!(scene.number("select sum(remaining) from orders where resource = 15 and not is_sell").await, 80 - 28);
    assert_eq!(scene.number(sql).await, 220);
    assert_eq!(scene.number(&format!("{waiting}{}", governor.1)).await, 72 - 28);
    assert_eq!(scene.number("select count(*) from orders where resource = 6 and not is_sell and city = 2").await, 0);
    // and now they know what clay is worth
    let cheapest = scene.number("select min(unit_price)::bigint from orders where resource = 6 and is_sell").await;
    assert_eq!(cheapest, price(6, 134).into());
    scene.check().await;
}

/// What they ask and pay for the first loads, as everybody sees it.
async fn price_of(scene: &Scene, resource: Resource) -> (i32, i32, usize) {
    let updates = super::snapshot(&scene.unit().await).await.unwrap();
    let price = updates.into_iter().find_map(|update| match update {
        WorldUpdate::Price(price) if price.resource == resource => Some(price),
        _ => None,
    });
    let price = price.unwrap();
    let last = price.points.last().unwrap();
    (last.sells_at, last.buys_at, price.points.len())
}

/// Up to the beginning of the next period, and until everybody has offered everything again.
async fn next_period(scene: &mut Scene) {
    let period = config().period.as_millis() as Millis;
    scene.after((period - scene.now % period) / 1000, 600).await;
    scene.after(60, 1).await;
}

/// Before the prices moved each neighbour had its own time to renew its offers.
#[tokio::test(flavor = "multi_thread")]
async fn the_market_of_an_older_realm_is_not_empty_after_the_update() {
    let mut scene = Scene::new(100).await;
    scene.settle().await;
    let offering = "select count(distinct city) from orders where is_open and city in (select city from neighbours)";
    let before = scene.number(offering).await;
    assert_eq!(before, i64::from(config().count));
    let times = "delete from neighbour_prices; delete from price_history; delete from news;
                 update neighbours n set renews = n.renews + 60000 * (select count(*) from neighbours o where o.city < n.city)";
    scene.client.batch_execute(times).await.unwrap();
    scene.after(15, 1).await;
    assert_eq!(scene.number(offering).await, before);
    assert_eq!(scene.numbers("select distinct renews from neighbours").await.len(), 1, "all at once from now on");

    // but who has just arrived still has to settle
    let city = scene.number("select min(city) from neighbours").await;
    let settles = scene.now + config().settling.as_millis() as Millis;
    scene.client.batch_execute("delete from neighbour_prices").await.unwrap();
    let sql = "update neighbours set settled = $1, renews = $2 where city = $3";
    scene.client.execute(sql, &[&scene.now, &settles, &city]).await.unwrap();
    scene.after(15, 1).await;
    assert_eq!(scene.number(offering).await, before - 1);
    scene.after(config().settling.as_secs() as i64, 10).await;
    assert_eq!(scene.number(offering).await, before);
    scene.check().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn prices_follow_what_is_traded() {
    let mut scene = Scene::new(100).await;
    scene.settle().await;
    scene.client.batch_execute("delete from news").await.unwrap();
    let price = |resource: Resource, percent| GOODS.iter().find(|good| good.id == resource).unwrap().at(percent);
    let (clay, pottery) = (6, 15);
    let first = [price_of(&scene, clay).await, price_of(&scene, pottery).await];
    // nobody buys, and nobody sells
    for _ in 0..12 {
        next_period(&mut scene).await;
        scene.client.batch_execute("delete from news").await.unwrap();
    }
    let rest = [price_of(&scene, clay).await, price_of(&scene, pottery).await];
    assert!(rest[0].0 < first[0].0 && rest[1].1 > first[1].1, "{first:?} {rest:?}");
    assert!((price(clay, 112)..=price(clay, 113)).contains(&rest[0].0), "{rest:?}");
    assert!((price(pottery, 105)..=price(pottery, 106)).contains(&rest[1].1), "{rest:?}");
    assert!(rest[0].2 > first[0].2, "the graph gets longer");
    scene.check().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_news_come_before_the_price() {
    let mut scene = Scene::new(100).await;
    scene.settle().await;
    // no others meanwhile
    for _ in 0..12 {
        next_period(&mut scene).await;
        scene.client.batch_execute("delete from news").await.unwrap();
    }
    next_period(&mut scene).await;
    scene.client.batch_execute("delete from news").await.unwrap();
    let timber = 7;
    let usual = price_of(&scene, timber).await;
    scene.outgoing(); // some of those news may have been of timber
    let mut unit = scene.unit().await;
    super::prices::announce(&mut unit, timber, config().prices.news.shortage).await.unwrap();
    unit.commit().await.unwrap();
    let news = scene.outgoing().into_iter().find_map(|outgoing| match outgoing {
        Outgoing::World(WorldUpdate::News(news)) if news.resource == timber => Some(news),
        _ => None,
    });
    let news = news.unwrap();
    let hours = (news.starts - scene.now) as f64 / 3_600_000.0;
    assert!((1.0..=2.0).contains(&hours) && news.ends - news.starts == 6 * HOUR * 1000, "{news:?}");
    let snapshot = super::snapshot(&scene.unit().await).await.unwrap();
    assert!(snapshot.contains(&WorldUpdate::News(news)), "whoever comes later knows it too");

    next_period(&mut scene).await;
    assert_eq!(price_of(&scene, timber).await.0, usual.0, "not yet");
    let mut dear = 0;
    while scene.now < news.ends {
        next_period(&mut scene).await;
        let now = price_of(&scene, timber).await;
        if scene.now < news.ends {
            assert!((usual.0 * 135 / 100..=usual.0 * 145 / 100).contains(&now.0), "{usual:?} {now:?}");
            assert!(now.1 > usual.1 && now.1 < now.0);
            dear += 1;
        }
    }
    assert_eq!(dear, 6);
    assert_eq!(price_of(&scene, timber).await.0, usual.0);
    assert!(scene.outgoing().contains(&Outgoing::World(WorldUpdate::NewsGone(news.id))));
    scene.check().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_neighbour_makes_way_for_a_player() {
    let mut scene = Scene::new(100).await;
    scene.after(1, 1).await;
    let (city, slot) = (scene.number("select city from neighbours").await, "select slot::bigint from cities");
    let first = scene.number(slot).await as SlotId;
    let mut unit = scene.unit().await;
    super::make_way(&mut unit, first).await.unwrap();
    unit.commit().await.unwrap();
    assert_ne!(scene.number(slot).await, first.into());
    let governor = scene.player(first).await;
    let updates = scene.outgoing();
    let moved = scene.unit().await.city(city).await.unwrap().unwrap();
    assert_eq!(moved.name, format!("Place {}", moved.slot));
    assert!(updates.contains(&Outgoing::World(WorldUpdate::City(moved.clone()))));
    assert!(updates.iter().any(|update| matches!(update, Outgoing::World(WorldUpdate::Slot(slot))
        if slot.id == moved.slot && slot.city == Some(city))));

    // a city of a player stays, and so does a neighbour that everybody knows
    for (slot, seconds) in [(first, 0), (moved.slot, 301)] {
        scene.now += seconds * 1000;
        let mut unit = scene.unit().await;
        super::make_way(&mut unit, slot).await.unwrap();
        let sql = "select id from cities where slot = $1";
        let there: CityId = unit.db().query_one(sql, &[&slot]).await.unwrap().get(0);
        assert_eq!(there, if slot == first { governor.1 } else { city });
        let sql = format!("select {} from slots s where id = $1", super::is_taken());
        assert!(unit.db().query_one(&sql, &[&slot, &scene.now]).await.unwrap().get::<_, bool>(0));
    }
}

/// The player has a legion in front of the neighbour, and the battle begins.
async fn attack(scene: &mut Scene, (account, from): Governor, to: CityId) -> BattleId {
    let request = ClientMessage::SendMarch { request: 1, from, to, formations: vec![1], demand: None };
    scene.request(account, request).await.unwrap();
    for input in scene.inbox(StreamKey::City(from)).await {
        if input.kind == SYS_LEGION_DISPATCH {
            let args = [input.args[0], input.args[1], 1, 11, 16, 16, 80, 1];
            scene.event(StreamKey::City(from), EVT_LEGION_DEPARTED, &args).await;
        }
    }
    scene.after(2 * HOUR, 60).await;
    scene.number("select id from battles where state = 0").await
}

/// As the simulation and `src/stage/effects.rs` do it. All the legionaries come back.
async fn end(scene: &mut Scene, (_, from): Governor, battle: BattleId, winner: u8) {
    let stage = StreamKey::Battle(battle);
    let [low, high] = ref_args(battle);
    scene.event(stage, EVT_BATTLE_ENDED, &[low, high, winner.into(), 3, 4, 80]).await;
    let finish = scene.inbox(stage).await.pop().unwrap();
    assert_eq!((finish.kind, &finish.args[2..]), (SYS_BATTLE_FINISH, &[0, 0][..]), "the town has nothing");
    scene.event(stage, EVT_BATTLE_FINISHED, &[low, high]).await;
    scene.client.execute("update cities set battle = null where battle = $1", &[&battle]).await.unwrap();
    scene.client.execute("delete from stages where kind = 1 and id = $1", &[&battle]).await.unwrap();
    scene.after(2 * HOUR, 60).await;
    let returning = scene.inbox(StreamKey::City(from)).await;
    for input in returning.iter().filter(|input| input.kind == SYS_LEGION_RETURN) {
        scene.event(StreamKey::City(from), EVT_LEGION_HOME, &[input.args[0], input.args[1], 1, input.args[3]]).await;
    }
}

/// What this player hears about the loot when he connects.
async fn loot_left(scene: &Scene, account: AccountId) -> Vec<LootLeft> {
    let left = |update| match update {
        WorldUpdate::LootLeft(left) => Some(left),
        _ => None,
    };
    war::snapshot(&scene.unit().await, account).await.unwrap().into_iter().filter_map(left).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_siege_of_a_neighbour() {
    let mut scene = Scene::new(100).await;
    let governor = scene.player(45).await;
    let victim = scene.player(46).await;
    scene.after(1, 1).await;
    let target = scene.number("select city from neighbours").await;
    let shield = "update cities set shield_until = now() + interval '20 years' where id = ";
    scene.client.batch_execute(&format!("{shield}{}", governor.1)).await.unwrap();
    let march =
        |demand| ClientMessage::SendMarch { request: 1, from: governor.1, to: target, formations: vec![1], demand };
    assert_eq!(scene.request(governor.0, march(None)).await, Err(RequestError::Shielded), "it is still settling");
    scene.settle().await;
    let land =
        scene.number("select produces[1]::bigint from slots s join cities c on c.slot = s.id where c.neighbour = 1");
    let land = land.await as Resource;
    assert_eq!(scene.request(governor.0, march(Some(land))).await, Err(RequestError::Neighbour));
    let port =
        scene.number("select c.id from cities c join slots s on s.id = c.slot where coastal and neighbour > 0").await;
    scene.client.batch_execute("update slots set coastal = true where id = 45").await.unwrap();
    for mission in [Mission::Blockade, Mission::Escort] {
        let (from, to, formations) = (governor.1, port, vec![1]);
        let fleet = ClientMessage::SendFleet { request: 1, from, to, formations, mission };
        assert_eq!(scene.request(governor.0, fleet).await, Err(RequestError::Neighbour));
    }

    let mut takings = Vec::new();
    let (mut denarii, mut told) = (Vec::new(), Vec::new());
    for victory in 0..3 {
        scene.outgoing();
        let battle = attack(&mut scene, governor, target).await;
        end(&mut scene, governor, battle, FACTION_ATTACKER).await;
        let over = scene.outgoing().into_iter().find_map(|outgoing| match outgoing {
            Outgoing::Notice(account, Notice::BattleOver { outcome, .. }) if account == governor.0 => Some(outcome),
            _ => None,
        });
        let outcome = over.unwrap();
        let worth = |(resource, amount): &(Resource, i32)| match resource {
            0 => *amount,
            _ => GOODS.iter().find(|good| good.id == *resource).unwrap().price * amount,
        };
        takings.push(outcome.loot.iter().map(worth).sum::<i32>());
        denarii.push(outcome.loot[0].1);
        assert!(outcome.loot.len() > 3 || victory > 0, "{outcome:?}");
        let income = scene.inbox(StreamKey::City(governor.1)).await;
        assert!(income.iter().all(|input| input.kind != SYS_LEGION_RETURN), "{income:?}");
        let request = scene.request(governor.0, march(None)).await;
        assert_eq!(request, Err(RequestError::Shielded), "it needs time");
        assert_eq!(scene.number("select count(*) from tributes").await, 0);
        assert_eq!(scene.number("select count(*) from marches where state <> 5").await, 0);
        scene.check().await;
        scene.after(8 * HOUR, 300).await;
        told.push(loot_left(&scene, governor.0).await);
        assert_eq!(loot_left(&scene, victim.0).await, [], "it is his affair alone");
    }
    // it takes less each time, and some of it grows back in between
    let strength = config().strength(1);
    let most = strength.loot_denarii + strength.loot_goods;
    assert!((most * 9 / 10..=most).contains(&takings[0]), "{takings:?}");
    for victory in 1..3 {
        let [left] = told[victory - 1][..] else { panic!("{told:?}") };
        assert_eq!(left.city, target);
        // the army needs some hours more, and half of it are denarii
        assert!((left.loot..left.loot + 60).contains(&(2 * denarii[victory])), "{denarii:?} {told:?}");
    }
    let whole = strength.loot_denarii;
    assert!(denarii[0] == whole && denarii[1] > whole / 2 && denarii[2] > whole / 4, "{denarii:?}");
    assert!(takings.is_sorted_by(|before, after| before > after), "{takings:?}");
    let whole_at = told[2][0].whole_at;
    assert!((9 * 24 * HOUR..14 * 24 * HOUR).contains(&((whole_at - scene.now) / 1000)), "{told:?}");
    let now = std::mem::replace(&mut scene.now, whole_at);
    assert_eq!(loot_left(&scene, governor.0).await, []);
    let loot = loot(&scene.unit().await, target, governor.0).await.unwrap();
    assert_eq!(loot[0], (0, strength.loot_denarii));
    scene.now = now;
    assert_eq!(scene.number("select count(*) from marches where is_revenge").await, 0, "his city is protected");

    // it won this time, and it is there for the next one
    let battle = attack(&mut scene, governor, target).await;
    end(&mut scene, governor, battle, FACTION_CITY).await;
    let unit = scene.unit().await;
    assert_eq!(unit.city(target).await.unwrap().unwrap().shield_until.filter(|until| *until > scene.now), None);

    // all this was no war against players. An attack on one of them is
    let attacker = unit.city(governor.1).await.unwrap().unwrap();
    assert!(attacker.shield_until.is_some_and(|until| until > scene.now));
    drop(unit);
    let is_aggressor = "select has_attacked::int::bigint from cities where id = ";
    assert_eq!(scene.number(&format!("{is_aggressor}{}", governor.1)).await, 0);
    let (from, to, formations) = (governor.1, victim.1, vec![1]);
    let request = ClientMessage::SendMarch { request: 1, from, to, formations, demand: None };
    scene.request(governor.0, request).await.unwrap();
    for input in scene.inbox(StreamKey::City(from)).await {
        let args = [input.args[0], input.args[1], 1, 11, 16, 16, 80, 1];
        scene.event(StreamKey::City(from), EVT_LEGION_DEPARTED, &args).await;
    }
    assert_eq!(scene.number(&format!("{is_aggressor}{}", governor.1)).await, 1);
    let updates = war::snapshot(&scene.unit().await, governor.0).await.unwrap();
    assert!(updates.iter().any(|update| matches!(update, WorldUpdate::March(march)
        if march.to == victim.1 && march.state == MarchState::Marching)));
    assert!(updates.contains(&super::garrisons()));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_loot_is_of_its_land() {
    let mut scene = Scene::new(100).await;
    scene.after(30, 1).await;
    let unit = scene.unit().await;
    for row in unit
        .db()
        .query("select c.id, s.produces, c.neighbour from cities c join slots s on s.id = c.slot", &[])
        .await
        .unwrap()
    {
        let loot = loot(&unit, row.get(0), 0).await.unwrap(); // somebody who has never been there
        let goods: BTreeSet<i16> = loot.iter().map(|(resource, _)| i16::from(*resource)).collect();
        let mut expected: BTreeSet<i16> = row.get::<_, Vec<i16>>(1).into_iter().collect();
        expected.insert(0);
        assert_eq!(goods, expected);
        assert_eq!(loot[0], (0, config().strength(row.get(2)).loot_denarii));
    }
    assert!(super::garrisons() != WorldUpdate::Garrisons(Vec::new()));
}

/// Two players founded their cities before there were neighbours.
#[tokio::test(flavor = "multi_thread")]
async fn an_old_realm_gets_them_too() {
    let database = TestDatabase::create().await;
    let client = database.client().await;
    let old = [
        ("0001_core", include_str!("../../migrations/0001_core.sql")),
        ("0002_economy", include_str!("../../migrations/0002_economy.sql")),
        ("0003_war", include_str!("../../migrations/0003_war.sql")),
        ("0004_world", include_str!("../../migrations/0004_world.sql")),
        ("0005_sea", include_str!("../../migrations/0005_sea.sql")),
        ("0006_absence", include_str!("../../migrations/0006_absence.sql")),
    ];
    client
        .batch_execute("create table migrations (name text primary key, applied_at timestamptz default now())")
        .await
        .unwrap();
    for (name, sql) in old {
        client.batch_execute(sql).await.unwrap();
        client.execute("insert into migrations (name) values ($1)", &[&name]).await.unwrap();
    }
    let cities = "insert into accounts (public_key, name, name_key) values ('\\x01', 'Ana', 'ana'), ('\\x02', 'Rui', 'rui');
         insert into slots (id, name, x, y, map, seed, produces, coastal)
             values (1, 'Old 1', 500, 500, 'old.map', 1, '{1, 7}', false), (2, 'Old 2', 520, 500, 'old.map', 2, '{2, 10}', true);
         insert into cities (slot, owner, name, population, treasury) values (1, 1, 'Roma', 820, 1300), (2, 2, 'Capua', 700, 1200);
         insert into stages (kind, id, city, confirmed_tick) values (0, 1, 1, 5000), (0, 2, 2, 4000);
         insert into rome_quotas (resource, renews, buys, sells, bought, sold) values (10, 1700000100000, 16, 16, 3, 16);";
    client.batch_execute(cities).await.unwrap();
    let look = "select string_agg(concat_ws(' ', c.id, slot, owner, c.name, population, treasury, s.confirmed_tick), ', ' order by c.id)
                from cities c join stages s on s.kind = 0 and s.id = c.id where c.owner < 3";
    let before: String = client.query_one(look, &[]).await.unwrap().get(0);

    let mut scene = Scene::on(database, 0).await;
    let places = "insert into slots (id, name, x, y, map, seed, produces, coastal)
                  select i, 'Place ' || i, i % 10 * 100, i / 10 * 100, 'test.map', i, array[1 + i % 14]::smallint[], false
                  from generate_series(3, 99) i";
    scene.client.batch_execute(places).await.unwrap();
    // what Rome had promised for this period stays as it was, and it helps in the next one
    assert_eq!(scene.number("select buys::bigint from rome_quotas where resource = 10 and bought = 3").await, 16);
    scene.settle().await;
    assert_eq!(scene.number("select count(*) from neighbours").await, 20);
    assert_eq!(scene.number("select count(*) from accounts").await, 3);
    assert!(scene.number("select buys::bigint from rome_quotas where resource = 10 and cities = 2").await > 16);
    let after: String = scene.client.query_one(look, &[]).await.unwrap().get(0);
    assert_eq!(after, before);
    let near = scene
        .number(
            "select count(*) from cities c join slots s on s.id = c.slot
                             where neighbour > 0 and abs(x - 510) <= 250 and abs(y - 500) <= 250",
        )
        .await;
    assert!(near >= 6, "only {near} near the players");
    // they trade with them at once
    let (seller, wood) = ((1, 1), 7);
    scene.order(seller, Side::Sell, wood, 50, 45).await;
    assert_eq!(scene.answer(1).await, 50 * 45);
    scene.check().await;
}
