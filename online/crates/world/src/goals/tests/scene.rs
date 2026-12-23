use crate::economy;
use crate::empire::{Empire, Outgoing, Unit};
use crate::goals::{self, Deed, Report, Trade};
use crate::testing::{self, TestDatabase};
use claudius_protocol::kinds::*;
use claudius_protocol::*;
use std::collections::BTreeMap;
use std::sync::Arc;
use tokio::sync::broadcast;

pub const HOUR: i64 = 3600;
pub const DAY: i64 = 24 * HOUR;

/// The migrations of the version before.
const BEFORE: [(&str, &str); 6] = [
    ("0001_core", include_str!("../../../migrations/0001_core.sql")),
    ("0002_economy", include_str!("../../../migrations/0002_economy.sql")),
    ("0003_war", include_str!("../../../migrations/0003_war.sql")),
    ("0004_world", include_str!("../../../migrations/0004_world.sql")),
    ("0005_sea", include_str!("../../../migrations/0005_sea.sql")),
    ("0006_absence", include_str!("../../../migrations/0006_absence.sql")),
];

/// Some cities that do what the test says, and a clock.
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

    async fn on(database: TestDatabase) -> Scene {
        let empire = database.empire().await;
        let updates = empire.subscribe();
        let client = database.client().await;
        // noon, so that some hours later it is still the same day
        let now = 1_700_000_000_000 / (DAY * 1000) * (DAY * 1000) + 12 * HOUR * 1000;
        Scene { empire, client, database, now, tick: 0, updates }
    }

    /// Three cities that were there before. The first one has traded with Rome, and the second one has paid for a fleet.
    pub async fn before_goals() -> Scene {
        let database = TestDatabase::create().await;
        let client = database.client().await;
        let sql = "create table migrations (name text primary key, applied_at timestamptz not null default now())";
        client.batch_execute(sql).await.unwrap();
        for (name, sql) in BEFORE {
            client.batch_execute(sql).await.unwrap();
            client.execute("insert into migrations (name) values ($1)", &[&name]).await.unwrap();
        }
        let sql = "insert into accounts (public_key, name, name_key)
                       values ('a', 'Aulus', 'aulus'), ('b', 'Bruta', 'bruta'), ('c', 'Cato', 'cato');
                   insert into slots (id, name, x, y, map, seed, produces, coastal)
                       values (1, 'Roma', 400, 300, 'test.map', 1, '{1, 2}', true),
                           (2, 'Capua', 420, 310, 'test.map', 2, '{10}', true),
                           (3, 'Ostia', 410, 310, 'test.map', 3, '{6}', false);
                   insert into cities (slot, owner, name, population, treasury)
                       select s.id, a.id, s.name, case s.id when 1 then 800 when 2 then 100 else 640 end, 1300
                       from slots s join accounts a on a.id = s.id order by s.id;
                   insert into stages (kind, id, city, confirmed_tick) select 0, id, id, 9000 from cities;
                   insert into marches (id, owner, origin, target, state, journey, departed, arrives, mission)
                       overriding system value values (3, 2, 2, 1, 5, 1, 1, 2, 1);
                   insert into ledger_entries
                       (operation, line, at, commodity, amount, from_kind, from_city, to_kind, to_city)
                       values ('rome 1', 0, 1, 1, 10, 0, 1, 1, 0), ('rome 1', 1, 1, 0, 140, 1, 0, 0, 1),
                           ('rome 2', 0, 1, 0, 300, 0, 1, 1, 0), ('rome 2', 1, 1, 6, 5, 1, 0, 0, 1),
                           ('fleet 3', 0, 1, 0, 250, 0, 2, 1, 0)";
        client.batch_execute(sql).await.unwrap();
        Scene::on(database).await
    }

    pub async fn unit(&self) -> Unit {
        let mut unit = self.empire.begin().await.unwrap();
        unit.set_now(self.now);
        unit
    }

    /// A city with an owner of its own, who has the same name.
    pub async fn city(&self, name: &str, population: i32) -> (AccountId, CityId) {
        let unit = self.unit().await;
        let owner = testing::add_account(&unit, name).await.unwrap();
        let city = testing::add_city(&unit, owner, name, (400, 300)).await.unwrap();
        populate(&unit, city, population).await;
        unit.commit().await.unwrap();
        (owner, city)
    }

    /// A city that the server governs.
    pub async fn neighbour(&self, name: &str, population: i32) -> CityId {
        let (_, city) = self.city(name, population).await;
        self.client.execute("update cities set neighbour = 1 where id = $1", &[&city]).await.unwrap();
        city
    }

    /// Seconds go by, and then the timer runs once.
    pub async fn after(&mut self, seconds: i64) {
        self.now += seconds * 1000;
        let mut unit = self.unit().await;
        goals::on_timer(&mut unit).await.unwrap();
        unit.commit().await.unwrap();
    }

    pub async fn deed(&self, deed: Deed<'_>) {
        let mut unit = self.unit().await;
        goals::on_deed(&mut unit, deed).await.unwrap();
        unit.commit().await.unwrap();
    }

    /// People, culture, prosperity, months of food, legions and percent of the people who pay taxes.
    pub async fn month(&self, city: CityId, report: [i32; 6]) {
        let [population, culture, prosperity, food_months, legions, taxed] = report;
        let mut unit = self.unit().await;
        populate(&unit, city, population).await;
        let report = Report { population, culture, prosperity, food_months, legions, taxed };
        goals::on_deed(&mut unit, Deed::Month { city, report }).await.unwrap();
        unit.commit().await.unwrap();
    }

    pub async fn trade(
        &self,
        seller: Option<CityId>,
        buyer: Option<CityId>,
        resource: Resource,
        quantity: i32,
        unit_price: i32,
    ) {
        self.deed(Deed::Trades(&[Trade { seller, buyer, resource, quantity, unit_price }])).await;
    }

    pub async fn siege(&self, attacker: CityId, defender: CityId, attacker_won: bool) {
        self.deed(Deed::Siege { attacker, defender, attacker_won, attacker_losses: 5, defender_losses: 5 }).await;
    }

    /// Does what Rome asks for.
    pub async fn fulfil(&self, city: CityId, state: &mut [i32; 6], request: &RomanRequest) {
        let left = request.target - request.progress;
        match request.kind {
            RequestKind::People => state[0] = request.target,
            RequestKind::Culture => state[1] = request.target,
            RequestKind::Prosperity => state[2] = request.target,
            RequestKind::Food => state[3] = request.target,
            RequestKind::Legions => state[4] = request.target,
            RequestKind::Taxes => state[5] = request.target,
            RequestKind::Sell => return self.trade(Some(city), None, request.resource, left, 14).await,
            RequestKind::Buy | RequestKind::Partners | RequestKind::Victory => {
                let sql = "select id from cities where id <> $1 and neighbour = 0 order by id";
                let others: Vec<CityId> =
                    self.client.query(sql, &[&city]).await.unwrap().iter().map(|row| row.get(0)).collect();
                match request.kind {
                    RequestKind::Buy => {
                        self.trade(Some(others[0]), Some(city), request.resource, left, 30).await;
                    }
                    RequestKind::Victory => self.siege(city, others[0], true).await,
                    _ => {
                        for other in others {
                            self.trade(Some(city), Some(other), 21, 1, 25).await;
                        }
                    }
                }
                return;
            }
        }
        self.month(city, *state).await;
    }

    /// Instead of its first request the city has this one.
    pub async fn want(&self, city: CityId, kind: RequestKind, resource: Resource, target: i32) {
        let sql = "update goal_requests set kind = $2, resource = $3, target = $4, progress = 0, step = 0
                   where id = (select min(id) from goal_requests where city = $1 and state = 0)";
        let (kind, resource) = (kind as i16, i16::from(resource));
        assert_eq!(self.client.execute(sql, &[&city, &kind, &resource, &target]).await.unwrap(), 1);
    }

    /// Through the market. The city gives what it needs, and that answer is returned.
    pub async fn order(
        &mut self,
        (account, city): (AccountId, CityId),
        side: Side,
        resource: Resource,
        quantity: i32,
        unit_price: i32,
    ) -> SimEvent {
        let mut unit = self.unit().await;
        let request = ClientMessage::PlaceOrder { request: 1, city, side, resource, quantity, unit_price };
        economy::handle_request(&mut unit, account, &request).await.unwrap().unwrap();
        unit.commit().await.unwrap();
        let input = self.inbox(city).await.pop().unwrap();
        let (kind, asked) = if input.kind == SYS_EXPORT { (EVT_EXPORTED, 4) } else { (EVT_TREASURY_DEBITED, 3) };
        let args = input.args[..asked].iter().copied().chain([input.args[asked - 1]]).collect();
        self.tick += 1;
        let event = SimEvent { tick: self.tick, seq: 0, kind, args };
        self.repeat(city, &event).await;
        event
    }

    /// The city says it, for the first time or again.
    pub async fn repeat(&self, city: CityId, event: &SimEvent) {
        let mut unit = self.unit().await;
        economy::on_event(&mut unit, city, event).await.unwrap();
        unit.commit().await.unwrap();
    }

    async fn ask(&self, account: AccountId, request: GoalRequest) -> Result<ReplyValue, RequestError> {
        let mut unit = self.unit().await;
        let reply = goals::handle_request(&mut unit, account, request).await.unwrap();
        // as the server does
        match reply {
            Ok(_) => unit.commit().await.unwrap(),
            Err(_) => unit.rollback().await.unwrap(),
        }
        reply
    }

    pub async fn exchange(&self, account: AccountId, id: RequestId) -> Result<ReplyValue, RequestError> {
        self.ask(account, GoalRequest::Exchange { id }).await
    }

    /// The place and the value of a governor in each ranking. What was said until now is forgotten.
    pub async fn places(&mut self, account: AccountId) -> BTreeMap<Ranking, (i32, i64)> {
        self.outgoing();
        self.ask(account, GoalRequest::Rankings).await.unwrap();
        let place = |update| match update {
            GoalUpdate::Ranking { ranking, top, place, value } => {
                assert!(top.len() <= 10 && top.windows(2).all(|two| two[0].value >= two[1].value));
                assert!(!(1..=10).contains(&place) || top[place as usize - 1].account == account);
                (ranking, (place, value))
            }
            other => panic!("{other:?}"),
        };
        self.told_to(account).into_iter().map(place).collect()
    }

    pub async fn hall_of_fame(&mut self, account: AccountId) -> Vec<Title> {
        self.outgoing();
        self.ask(account, GoalRequest::HallOfFame).await.unwrap();
        match self.told_to(account).pop() {
            Some(GoalUpdate::HallOfFame(titles)) => titles,
            other => panic!("{other:?}"),
        }
    }

    pub async fn snapshot(&self, account: AccountId) -> Vec<GoalUpdate> {
        let unit = self.unit().await;
        let updates = goals::snapshot(&unit, account).await.unwrap();
        unit.rollback().await.unwrap();
        updates.into_iter().map(goal).collect()
    }

    async fn update(&self, city: CityId) -> Option<GoalUpdate> {
        let sql = "select owner from cities where id = $1";
        let owner = self.client.query_one(sql, &[&city]).await.unwrap().get(0);
        let is_this =
            |update: &GoalUpdate| matches!(update, GoalUpdate::Requests { city: other, .. } if *other == city);
        self.snapshot(owner).await.into_iter().find(is_this)
    }

    pub async fn requests(&self, city: CityId) -> Vec<RomanRequest> {
        match self.update(city).await {
            Some(GoalUpdate::Requests { requests, .. }) => requests,
            _ => Vec::new(),
        }
    }

    /// When a new request comes.
    pub async fn next(&self, city: CityId) -> Option<Millis> {
        match self.update(city).await {
            Some(GoalUpdate::Requests { next, .. }) => next,
            _ => None,
        }
    }

    /// Of the season and of always.
    pub async fn glory(&self, account: AccountId) -> (i64, i64) {
        let glory = |update| match update {
            GoalUpdate::Glory { season, total } => Some((season, total)),
            _ => None,
        };
        self.snapshot(account).await.into_iter().find_map(glory).unwrap()
    }

    pub async fn season(&self) -> (i32, Millis) {
        let season = |update| match update {
            GoalUpdate::Season { number, ends } => Some((number, ends)),
            _ => None,
        };
        self.snapshot(0).await.into_iter().find_map(season).unwrap()
    }

    /// Those that everybody sees.
    pub async fn titles(&self) -> Vec<Title> {
        let titles = |update| match update {
            GoalUpdate::Titles(titles) => Some(titles),
            _ => None,
        };
        self.snapshot(0).await.into_iter().find_map(titles).unwrap()
    }

    pub async fn inbox(&self, city: CityId) -> Vec<SimInput> {
        let unit = self.unit().await;
        let inputs = testing::take_inbox(&unit, StreamKey::City(city)).await.unwrap();
        unit.commit().await.unwrap();
        inputs
    }

    /// The denarii that the city receives since the last time.
    pub async fn credits(&self, city: CityId) -> Vec<i32> {
        let inputs = self.inbox(city).await;
        inputs.iter().filter(|input| input.kind == SYS_TREASURY_CREDIT).map(|input| input.args[2]).collect()
    }

    /// What left for the players since the last time.
    pub fn outgoing(&mut self) -> Vec<Outgoing> {
        std::iter::from_fn(|| self.updates.try_recv().ok()).flat_map(|batch| batch.to_vec()).collect()
    }

    pub fn notices(&mut self) -> Vec<(AccountId, Notice)> {
        let notice = |outgoing| match outgoing {
            Outgoing::Notice(account, notice) => Some((account, notice)),
            _ => None,
        };
        self.outgoing().into_iter().filter_map(notice).collect()
    }

    /// Who, which step, and denarii.
    pub fn fulfilled(&mut self) -> Vec<(AccountId, u8, i32)> {
        let fulfilled = |(account, notice)| match notice {
            Notice::Goals(GoalNotice::Fulfilled { request, paid, .. }) => Some((account, request.step, paid)),
            _ => None,
        };
        self.notices().into_iter().filter_map(fulfilled).collect()
    }

    pub fn told_to(&mut self, account: AccountId) -> Vec<GoalUpdate> {
        let update = |outgoing| match outgoing {
            Outgoing::World(update @ WorldUpdate::Goals(_)) => Some(goal(update)),
            Outgoing::Private(to, update @ WorldUpdate::Goals(_)) if to == account => Some(goal(update)),
            _ => None,
        };
        self.outgoing().into_iter().filter_map(update).collect()
    }

    /// The books are right.
    pub async fn check(&self) {
        let audit = economy::audit(&mut self.database.client().await).await.unwrap();
        assert_eq!(audit.problems, [""; 0]);
    }
}

async fn populate(unit: &Unit, city: CityId, population: i32) {
    let sql = "update cities set population = $2 where id = $1";
    unit.db().execute(sql, &[&city, &population]).await.unwrap();
}

fn goal(update: WorldUpdate) -> GoalUpdate {
    match update {
        WorldUpdate::Goals(update) => update,
        other => panic!("{other:?}"),
    }
}
