use crate::economy;
use crate::empire::{Empire, Outgoing, Unit};
use crate::testing::{self, TestDatabase};
use crate::{goals, works};
use claudius_protocol::kinds::*;
use claudius_protocol::*;
use std::collections::BTreeMap;
use std::sync::Arc;
use tokio::sync::broadcast;

pub const HOUR: i64 = 3600;
pub const DAY: i64 = 24 * HOUR;
pub const DENARII: Resource = 0;

pub type Governor = (AccountId, CityId);

/// What a governor knows about himself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mine {
    pub shares: BTreeMap<Resource, (i32, i32)>,
    pub value: i64,
    pub builder_from: i64,
    pub boons: Vec<(WorkKind, i32, Millis)>,
}

/// Some cities that give whatever they are asked for, and a clock.
pub struct Scene {
    pub empire: Empire,
    database: TestDatabase,
    /// To look at the tables.
    pub client: tokio_postgres::Client,
    pub now: Millis,
    tick: u32,
    updates: broadcast::Receiver<Arc<Vec<Outgoing>>>,
}

impl Scene {
    pub async fn new() -> Scene {
        Scene::on(TestDatabase::create().await).await
    }

    pub async fn on(database: TestDatabase) -> Scene {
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

    /// Somebody in his city, by the sea or not.
    pub async fn governor_at(&self, name: &str, population: i32, position: (i16, i16), is_coastal: bool) -> Governor {
        let unit = self.unit().await;
        let owner = testing::add_account(&unit, name).await.unwrap();
        let slot = testing::add_slot(&unit, name, position, is_coastal).await.unwrap();
        let city = testing::add_city_on(&unit, owner, name, slot).await.unwrap();
        let sql = "update cities set population = $2, governor_present = true where id = $1";
        unit.db().execute(sql, &[&city, &population]).await.unwrap();
        unit.commit().await.unwrap();
        (owner, city)
    }

    pub async fn governor(&self, name: &str, population: i32) -> Governor {
        self.governor_at(name, population, (400, 300), true).await
    }

    /// He left so many seconds ago.
    pub async fn leaves(&self, (_, city): Governor, seconds: i64) {
        let left = (self.now - seconds * 1000) as f64;
        let sql = "update cities set governor_present = false, governor_left = to_timestamp($2::float8 / 1000)
                   where id = $1";
        self.client.execute(sql, &[&city, &left]).await.unwrap();
    }

    /// Seconds go by, and then the timers run once.
    pub async fn after(&mut self, seconds: i64) {
        self.now += seconds * 1000;
        let mut unit = self.unit().await;
        goals::on_timer(&mut unit).await.unwrap();
        unit.commit().await.unwrap();
        let mut unit = self.unit().await;
        works::on_timer(&mut unit).await.unwrap();
        unit.commit().await.unwrap();
    }

    pub async fn ask(&self, (account, city): Governor, resource: Resource, quantity: i32) -> Result<(), RequestError> {
        let mut unit = self.unit().await;
        let what = WorkRequest::Give { city, resource, quantity };
        let reply = works::handle_request(&mut unit, account, what).await.unwrap();
        // as the server does
        match reply {
            Ok(_) => unit.commit().await.unwrap(),
            Err(_) => unit.rollback().await.unwrap(),
        }
        reply.map(drop)
    }

    /// What the city is asked for since the last time: resource and amount.
    pub async fn inbox(&self, city: CityId) -> Vec<SimInput> {
        let unit = self.unit().await;
        let inputs = testing::take_inbox(&unit, StreamKey::City(city)).await.unwrap();
        unit.commit().await.unwrap();
        inputs
    }

    /// The city gives this much of it. Returns the event, to repeat it.
    pub async fn answer(&mut self, city: CityId, input: &SimInput, given: i32) -> SimEvent {
        let (kind, asked) = if input.kind == SYS_EXPORT { (EVT_EXPORTED, 4) } else { (EVT_TREASURY_DEBITED, 3) };
        self.tick += 1;
        let args = input.args[..asked].iter().copied().chain([given]).collect();
        let event = SimEvent { tick: self.tick, seq: 0, kind, args };
        self.event(city, &event).await;
        event
    }

    pub async fn event(&self, city: CityId, event: &SimEvent) {
        let mut unit = self.unit().await;
        economy::on_event(&mut unit, city, event).await.unwrap();
        unit.commit().await.unwrap();
    }

    /// Asks, and the city gives everything. Returns how much the server took.
    pub async fn give(&mut self, governor: Governor, resource: Resource, quantity: i32) -> Result<i32, RequestError> {
        self.ask(governor, resource, quantity).await?;
        let input = self.inbox(governor.1).await.pop().unwrap();
        let amount = if input.kind == SYS_EXPORT { input.args[3] } else { input.args[2] };
        self.answer(governor.1, &input, amount).await;
        Ok(amount)
    }

    /// Everything that the stage still needs and this governor may give.
    pub async fn give_all(&mut self, governor: Governor) {
        for need in self.work().await.unwrap().needs {
            while self.is_missing(need.resource).await && self.give(governor, need.resource, 1_000_000).await.is_ok() {}
        }
    }

    async fn is_missing(&self, resource: Resource) -> bool {
        let work = self.work().await.unwrap();
        work.needs.iter().any(|need| need.resource == resource && need.given < need.asked)
    }

    pub async fn snapshot(&self, account: AccountId) -> Vec<WorkUpdate> {
        let unit = self.unit().await;
        let updates = works::snapshot(&unit, account).await.unwrap();
        unit.rollback().await.unwrap();
        updates.into_iter().map(work_update).collect()
    }

    pub async fn work(&self) -> Option<Work> {
        self.snapshot(0).await.into_iter().find_map(|update| match update {
            WorkUpdate::Work(work) => Some(work),
            _ => None,
        })
    }

    /// Asked and given.
    pub async fn need(&self, resource: Resource) -> (i32, i32) {
        let work = self.work().await.unwrap();
        let need = work.needs.iter().find(|need| need.resource == resource).unwrap();
        (need.asked, need.given)
    }

    pub async fn mine(&self, (account, _): Governor) -> Mine {
        let updates = self.snapshot(account).await;
        let mine = updates.iter().find_map(mine);
        mine.unwrap()
    }

    pub async fn monuments(&self) -> Vec<Monument> {
        let monuments = |update| match update {
            WorkUpdate::Monuments(monuments) => Some(monuments),
            _ => None,
        };
        self.snapshot(0).await.into_iter().find_map(monuments).unwrap()
    }

    /// In percent, of the last stage.
    pub async fn size(&self) -> i32 {
        let sql = "select size from work_stages order by season desc, stage desc limit 1";
        self.client.query_one(sql, &[]).await.unwrap().get(0)
    }

    pub async fn glory(&self, (account, _): Governor) -> i64 {
        let unit = self.unit().await;
        let updates = goals::snapshot(&unit, account).await.unwrap();
        unit.rollback().await.unwrap();
        let glory = |update| match update {
            WorldUpdate::Goals(GoalUpdate::Glory { season, total }) => Some((season, total)),
            _ => None,
        };
        let (season, total) = updates.into_iter().find_map(glory).unwrap();
        assert!(season <= total);
        total
    }

    /// What left for the players since the last time.
    pub fn outgoing(&mut self) -> Vec<Outgoing> {
        std::iter::from_fn(|| self.updates.try_recv().ok()).flat_map(|batch| batch.to_vec()).collect()
    }

    pub fn notices(&mut self) -> Vec<(AccountId, WorkNotice)> {
        let notice = |outgoing| match outgoing {
            Outgoing::Notice(account, Notice::Works(notice)) => Some((account, notice)),
            _ => None,
        };
        self.outgoing().into_iter().filter_map(notice).collect()
    }

    pub async fn problems(&self) -> Vec<String> {
        economy::audit(&mut self.database.client().await).await.unwrap().problems
    }

    /// The books are right.
    pub async fn check(&self) {
        assert_eq!(self.problems().await, [""; 0]);
    }
}

pub fn mine(update: &WorkUpdate) -> Option<Mine> {
    let WorkUpdate::Mine { shares, value, builder_from, boons, .. } = update else { return None };
    let shares = shares.iter().map(|share| (share.resource, (share.given, share.on_way))).collect();
    let boons = boons.iter().map(|boon| (boon.kind, boon.percent, boon.until)).collect();
    Some(Mine { shares, value: *value, builder_from: *builder_from, boons })
}

pub fn work_update(update: WorldUpdate) -> WorkUpdate {
    match update {
        WorldUpdate::Works(update) => update,
        other => panic!("{other:?}"),
    }
}
