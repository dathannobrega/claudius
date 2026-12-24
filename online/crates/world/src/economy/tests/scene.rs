use crate::economy::{self, Audit, Stock};
use crate::empire::{Empire, Outgoing, Unit};
use crate::testing::{self, TestDatabase};
use claudius_protocol::kinds::*;
use claudius_protocol::{
    AccountId, BlockadeId, CityId, ClientMessage, Millis, Notice, OrderId, ReplyValue, RequestError, Resource,
    RuleRequest, RuleUpdate, Side, SimEvent, SimInput, StreamKey, TradeRule,
};
use std::collections::BTreeSet;
use std::sync::Arc;
use tokio::sync::broadcast;

/// Some cities whose answers are chosen by the test, and a clock.
pub struct Scene {
    pub empire: Empire,
    pub database: TestDatabase,
    /// To look at the tables.
    pub client: tokio_postgres::Client,
    pub now: Millis,
    tick: u32,
    updates: broadcast::Receiver<Arc<Vec<Outgoing>>>,
}

impl Scene {
    pub async fn new() -> Scene {
        let database = TestDatabase::create().await;
        let empire = database.empire().await;
        let updates = empire.subscribe();
        let client = database.client().await;
        Scene { empire, client, database, now: 1_700_000_000_000, tick: 0, updates }
    }

    pub async fn unit(&self) -> Unit {
        let mut unit = self.empire.begin().await.unwrap();
        unit.set_now(self.now);
        unit
    }

    /// A city with an owner of its own, who has the same name.
    pub async fn city(&self, name: &str, position: (i16, i16), is_coastal: bool) -> (AccountId, CityId) {
        let unit = self.unit().await;
        let owner = testing::add_account(&unit, name).await.unwrap();
        let slot = testing::add_slot(&unit, name, position, is_coastal).await.unwrap();
        let city = testing::add_city_on(&unit, owner, name, slot).await.unwrap();
        unit.commit().await.unwrap();
        (owner, city)
    }

    /// What the city is asked to do since the last time.
    pub async fn inbox(&self, city: CityId) -> Vec<SimInput> {
        let unit = self.unit().await;
        let inputs = testing::take_inbox(&unit, StreamKey::City(city)).await.unwrap();
        unit.commit().await.unwrap();
        inputs
    }

    pub async fn event(&mut self, city: CityId, kind: u16, args: &[i32]) {
        self.tick += 1;
        let event = SimEvent { tick: self.tick, seq: 0, kind, args: args.into() };
        let mut unit = self.unit().await;
        economy::on_event(&mut unit, city, &event).await.unwrap();
        unit.commit().await.unwrap();
    }

    /// Time goes by in a city.
    pub async fn months(&self, city: CityId, months: usize) {
        for _ in 0..months {
            let mut unit = self.unit().await;
            economy::on_month(&mut unit, city).await.unwrap();
            unit.commit().await.unwrap();
        }
    }

    /// A month ends in a city that has this, and its rules do what they have to. What its governor knew before is `shown`.
    pub async fn trade(&self, city: CityId, stock: &Stock, shown: &[RuleUpdate]) -> Vec<RuleUpdate> {
        let question = self.client.prepare(economy::rules_question()).await.unwrap();
        let is_idle = economy::are_rules_idle(&self.client, &question, self.now, city, stock, shown).await.unwrap();
        let before = self.empire.questions();
        let mut unit = self.unit().await;
        let known = economy::follow_rules(&mut unit, city, stock, shown).await.unwrap();
        unit.commit().await.unwrap();
        if is_idle && !known.is_empty() {
            assert!(self.empire.questions() - before <= 4, "it was idle, and did something");
            assert_eq!(known, shown);
        }
        known
    }

    pub async fn rule(
        &self,
        (account, city): (AccountId, CityId),
        side: Side,
        resource: Resource,
        unit_price: i32,
        amount: i32,
    ) -> Result<ReplyValue, RequestError> {
        let rule = TradeRule { resource, side, unit_price, amount };
        let what = RuleRequest::Set { city, rule };
        self.request(account, ClientMessage::TradeRules { request: 1, what }).await
    }

    pub async fn request(&self, account: AccountId, request: ClientMessage) -> Result<ReplyValue, RequestError> {
        let mut unit = self.unit().await;
        let reply = economy::handle_request(&mut unit, account, &request).await.unwrap();
        // as the server does
        match reply {
            Ok(_) => unit.commit().await.unwrap(),
            Err(_) => unit.rollback().await.unwrap(),
        }
        reply
    }

    pub async fn place(
        &self,
        (account, city): (AccountId, CityId),
        side: Side,
        resource: Resource,
        quantity: i32,
        unit_price: i32,
    ) -> Result<OrderId, RequestError> {
        let request = ClientMessage::PlaceOrder { request: 1, city, side, resource, quantity, unit_price };
        match self.request(account, request).await? {
            ReplyValue::OrderPlaced(order) => Ok(order),
            other => panic!("{other:?}"),
        }
    }

    /// Places an order, and the city gives what it needs.
    pub async fn order(
        &mut self,
        governor: (AccountId, CityId),
        side: Side,
        resource: Resource,
        quantity: i32,
        unit_price: i32,
    ) -> OrderId {
        let order = self.place(governor, side, resource, quantity, unit_price).await.unwrap();
        let inputs = self.inbox(governor.1).await;
        let input = inputs.last().unwrap();
        self.answer(governor.1, input, *input.args[..].get(3).unwrap_or(&input.args[2])).await;
        order
    }

    pub async fn cancel(&self, account: AccountId, order: OrderId) -> Result<ReplyValue, RequestError> {
        self.request(account, ClientMessage::CancelOrder { request: 1, order }).await
    }

    /// The city answers one input.
    pub async fn answer(&mut self, city: CityId, input: &SimInput, done: i32) {
        let kind = match input.kind {
            SYS_TREASURY_DEBIT => EVT_TREASURY_DEBITED,
            SYS_EXPORT => EVT_EXPORTED,
            SYS_IMPORT => EVT_IMPORTED,
            other => panic!("{other:x} has no answer"),
        };
        let asked = if input.kind == SYS_TREASURY_DEBIT { 3 } else { 4 };
        let args: Vec<i32> = input.args[..asked].iter().copied().chain([done]).collect();
        self.event(city, kind, &args).await;
    }

    /// Time passes, and then the timer runs once.
    pub async fn after(&mut self, seconds: i64) {
        self.now += seconds * 1000;
        let mut unit = self.unit().await;
        economy::on_timer(&mut unit).await.unwrap();
        unit.commit().await.unwrap();
    }

    /// A fleet of `by` closes a port for so long at the most, as `src/war/sea.rs` does.
    pub async fn close(&self, port: CityId, by: (AccountId, CityId), percent: i32, seconds: i64) -> BlockadeId {
        let sql = "with fleet as (
                       insert into marches (owner, origin, target, state, journey, departed, arrives, due, mission)
                       values ($1, $2, $3, 6, 0, $5, $5, $6, 1) returning id)
                   insert into blockades (march, port, origin, owner, percent, started, ends)
                   select id, $3, $2, $1, $4, $5, $6 from fleet returning id";
        let ends = self.now + seconds * 1000;
        self.client.query_one(sql, &[&by.0, &by.1, &port, &percent, &self.now, &ends]).await.unwrap().get(0)
    }

    /// The fleet leaves. Returns whose goods it held.
    pub async fn open(&self, port: CityId) -> BTreeSet<AccountId> {
        let mut unit = self.unit().await;
        let owners = open(&mut unit, port).await.unwrap();
        unit.commit().await.unwrap();
        owners
    }

    /// What left for the players since the last time.
    pub fn outgoing(&mut self) -> Vec<Outgoing> {
        std::iter::from_fn(|| self.updates.try_recv().ok()).flat_map(|batch| batch.to_vec()).collect()
    }

    /// Only the notices, with who gets them.
    pub fn notices(&mut self) -> Vec<(AccountId, Notice)> {
        let notice = |outgoing| match outgoing {
            Outgoing::Notice(account, notice) => Some((account, notice)),
            _ => None,
        };
        self.outgoing().into_iter().filter_map(notice).collect()
    }

    /// The market as everybody sees it: order, loads and price.
    pub async fn market(&self) -> Vec<(OrderId, i32, i32)> {
        let sql = "select id, remaining, unit_price from orders where is_open order by id";
        let rows = self.client.query(sql, &[]).await.unwrap();
        rows.iter().map(|row| (row.get(0), row.get(1), row.get(2))).collect()
    }

    pub async fn check_books(&self) {
        assert_eq!(self.audit().await.problems, [""; 0]);
    }

    pub async fn audit(&self) -> Audit {
        economy::audit(&mut self.database.client().await).await.unwrap()
    }

    /// The balances of the ledger that are not 0: `(kind, city, commodity, balance)`.
    pub async fn balances(&self) -> Vec<(i16, CityId, i16, i64)> {
        let sql = "select kind, city, commodity, balance from ledger_accounts where balance <> 0 order by 1, 2, 3";
        let rows = self.client.query(sql, &[]).await.unwrap();
        rows.iter().map(|row| (row.get(0), row.get(1), row.get(2), row.get(3))).collect()
    }
}

pub async fn open(unit: &mut Unit, port: CityId) -> anyhow::Result<BTreeSet<AccountId>> {
    let sql = "with over as (update blockades set finished = $2, reason = 1
                             where port = $1 and finished is null returning id, march),
                   home as (update marches set state = 5, due = null where id = (select march from over))
               select id from over";
    let blockade = unit.db().query_one(sql, &[&port, &unit.now()]).await?.get(0);
    economy::reopen_port(unit, blockade, port).await
}

/// A treasury, and some loads of one good.
pub fn stock(treasury: i32, resource: Resource, loads: i32) -> Stock {
    let mut stored = vec![0; 22];
    stored[usize::from(resource)] = loads;
    Stock { treasury, stored }
}

/// Kind of the input, resource and amount.
pub fn brief(inputs: &[SimInput]) -> Vec<(u16, i32, i32)> {
    let one = |input: &SimInput| match input.kind {
        SYS_TREASURY_CREDIT | SYS_TREASURY_DEBIT => (input.kind, 0, input.args[2]),
        _ => (input.kind, input.args[2], input.args[3]),
    };
    inputs.iter().map(one).collect()
}

pub const IRON: Resource = 10;
pub const WHEAT: Resource = 1;
