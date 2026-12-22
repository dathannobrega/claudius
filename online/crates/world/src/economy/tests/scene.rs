use crate::economy;
use crate::empire::{Empire, Outgoing, Unit};
use crate::testing::{self, TestDatabase};
use claudius_protocol::kinds::*;
use claudius_protocol::{AccountId, CityId, Millis, Resource, SimEvent, SimInput, StreamKey};
use std::sync::Arc;
use tokio::sync::broadcast;

/// Some cities whose answers are chosen by the test, and a clock.
pub struct Scene {
    pub empire: Empire,
    pub database: TestDatabase,
    pub now: Millis,
    tick: u32,
    updates: broadcast::Receiver<Arc<Vec<Outgoing>>>,
}

impl Scene {
    pub async fn new() -> Scene {
        let database = TestDatabase::create().await;
        let empire = database.empire().await;
        let updates = empire.subscribe();
        Scene { empire, database, now: 1_700_000_000_000, tick: 0, updates }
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

    /// What left for the players since the last time.
    pub fn outgoing(&mut self) -> Vec<Outgoing> {
        std::iter::from_fn(|| self.updates.try_recv().ok()).flat_map(|batch| batch.to_vec()).collect()
    }

    /// The balances of the ledger that are not 0: `(kind, city, commodity, balance)`.
    pub async fn balances(&self) -> Vec<(i16, CityId, i16, i64)> {
        let sql = "select kind, city, commodity, balance from ledger_accounts where balance <> 0 order by 1, 2, 3";
        let rows = self.database.client().await.query(sql, &[]).await.unwrap();
        rows.iter().map(|row| (row.get(0), row.get(1), row.get(2), row.get(3))).collect()
    }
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
