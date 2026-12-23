use crate::empire::{Empire, Outgoing, Unit};
use crate::testing::{self, TestDatabase};
use crate::{economy, society, war};
use claudius_protocol::kinds::*;
use claudius_protocol::{
    ref_args, ref_from_args, AccountId, Battle, BattleId, Blockade, CityId, ClientMessage, March, MarchId, Millis,
    Mission, Notice, ReplyValue, RequestError, Resource, SimEvent, SimInput, SocietyRequest, StreamKey, WorldUpdate,
};
use std::sync::Arc;
use tokio::sync::broadcast;

pub const MINUTE: i64 = 60;
pub const HOUR: i64 = 3600;
pub const DAY: i64 = 24 * HOUR;

/// Noon in Rome, more or less. All the cities can be besieged from 19:00 to 23:00.
pub const NOON: Millis = 1_699_963_200_000;

/// A player and the city that they govern.
pub type Governor = (AccountId, CityId);

/// Some cities whose answers are chosen by the test, and a clock.
pub struct Scene {
    pub empire: Empire,
    pub database: TestDatabase,
    /// To look at the tables.
    pub client: tokio_postgres::Client,
    pub now: Millis,
    /// The server dies before each commit, and does everything again.
    pub crashes: bool,
    has_died: bool,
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
        Scene { empire, client, database, now: NOON, crashes: false, has_died: false, tick: 0, updates }
    }

    pub async fn unit(&self) -> Unit {
        let mut unit = self.empire.begin().await.unwrap();
        unit.set_now(self.now);
        unit
    }

    /// A city of a thousand people that anybody may attack, with an owner of its own.
    pub async fn city(&self, name: &str, position: (i16, i16)) -> Governor {
        let unit = self.unit().await;
        let owner = testing::add_account(&unit, name).await.unwrap();
        let city = testing::add_city(&unit, owner, name, position).await.unwrap();
        unit.db().execute("update cities set population = 1000 where id = $1", &[&city]).await.unwrap();
        unit.commit().await.unwrap();
        (owner, city)
    }

    /// Two cities one hour away from each other.
    pub async fn two_cities(&self) -> (Governor, Governor) {
        (self.city("Roma", (200, 500)).await, self.city("Capua", (700, 500)).await)
    }

    /// The same, with a coast: they are half an hour away from each other.
    pub async fn two_ports(&self) -> (Governor, Governor) {
        let cities = self.two_cities().await;
        self.execute("update slots set coastal = true").await;
        cities
    }

    pub async fn execute(&self, sql: &str) {
        self.client.batch_execute(sql).await.unwrap();
    }

    pub async fn number(&self, sql: &str) -> i64 {
        self.client.query_one(sql, &[]).await.unwrap().get(0)
    }

    /// What a stage is asked to do since the last time.
    pub async fn inbox(&self, stage: StreamKey) -> Vec<SimInput> {
        let unit = self.unit().await;
        let inputs = testing::take_inbox(&unit, stage).await.unwrap();
        unit.commit().await.unwrap();
        inputs
    }

    pub async fn event(&mut self, stage: StreamKey, kind: u16, args: &[i32]) {
        self.tick += 1;
        let event = SimEvent { tick: self.tick, seq: 0, kind, args: args.into() };
        for _ in 0..self.times() {
            // the one before was not committed
            let mut unit = self.unit().await;
            match stage {
                StreamKey::City(city) if (0x100..0x200).contains(&kind) => {
                    economy::on_event(&mut unit, city, &event).await
                }
                _ => war::on_event(&mut unit, stage, &event).await,
            }
            .unwrap();
            self.end(unit).await;
        }
    }

    fn times(&self) -> i32 {
        if self.crashes {
            2
        } else {
            1
        }
    }

    /// The first of two units dies.
    async fn end(&mut self, unit: Unit) {
        if self.crashes && !std::mem::replace(&mut self.has_died, true) {
            return drop(unit);
        }
        self.has_died = false;
        unit.commit().await.unwrap();
    }

    pub async fn request(&self, account: AccountId, request: ClientMessage) -> Result<ReplyValue, RequestError> {
        if self.crashes {
            let mut unit = self.unit().await;
            let _ = war::handle_request(&mut unit, account, &request).await.unwrap();
        }
        let mut unit = self.unit().await;
        let reply = war::handle_request(&mut unit, account, &request).await.unwrap();
        // as the server does
        match reply {
            Ok(_) => unit.commit().await.unwrap(),
            Err(_) => unit.rollback().await.unwrap(),
        }
        reply
    }

    pub async fn send(
        &self,
        (account, from): Governor,
        to: CityId,
        formations: &[i32],
        demand: Option<Resource>,
    ) -> Result<MarchId, RequestError> {
        let request = ClientMessage::SendMarch { request: 1, from, to, formations: formations.into(), demand };
        match self.request(account, request).await? {
            ReplyValue::MarchSent(march) => Ok(march),
            other => panic!("{other:?}"),
        }
    }

    pub async fn send_fleet(
        &self,
        (account, from): Governor,
        to: CityId,
        formations: &[i32],
        mission: Mission,
    ) -> Result<MarchId, RequestError> {
        let request = ClientMessage::SendFleet { request: 1, from, to, formations: formations.into(), mission };
        match self.request(account, request).await? {
            ReplyValue::MarchSent(march) => Ok(march),
            other => panic!("{other:?}"),
        }
    }

    pub async fn reinforce(
        &self,
        (account, from): Governor,
        to: CityId,
        formations: &[i32],
    ) -> Result<MarchId, RequestError> {
        let request = ClientMessage::Reinforce { request: 1, from, to, formations: formations.into() };
        match self.request(account, request).await? {
            ReplyValue::MarchSent(march) => Ok(march),
            other => panic!("{other:?}"),
        }
    }

    /// Legions with these soldiers are on their way to help an ally. The formations of a second army begin after `first`.
    pub async fn help(&mut self, from: Governor, to: CityId, first: i32, soldiers: &[i32]) -> MarchId {
        let formations: Vec<i32> = (first..).take(soldiers.len()).collect();
        let march = self.reinforce(from, to, &formations).await.unwrap();
        self.leave(from.1, soldiers).await;
        march
    }

    pub async fn society(&self, account: AccountId, request: SocietyRequest) -> Result<(), RequestError> {
        let mut unit = self.unit().await;
        let reply = society::handle_request(&mut unit, account, &request).await.unwrap();
        match reply {
            Ok(_) => unit.commit().await.unwrap(),
            Err(_) => unit.rollback().await.unwrap(),
        }
        reply.map(|_| ())
    }

    /// The alliance of the first one, with all the others in it.
    pub async fn ally(&self, members: &[AccountId]) {
        let name = format!("Pax {}", members[0]);
        self.society(members[0], SocietyRequest::FoundAlliance { name }).await.unwrap();
        for &member in &members[1..] {
            self.society(members[0], SocietyRequest::Invite { to: member }).await.unwrap();
            let sql = format!("select max(id) from proposals where receiver = {member} and not closed");
            let proposal = self.number(&sql).await;
            self.society(member, SocietyRequest::Answer { proposal, accept: true }).await.unwrap();
        }
    }

    /// Between two players.
    pub async fn pact(&self, one: AccountId, other: AccountId) {
        self.society(one, SocietyRequest::OfferPact { to: other }).await.unwrap();
        self.society(other, SocietyRequest::OfferPact { to: one }).await.unwrap();
    }

    /// A city says how many legions it has.
    pub async fn report(&self, city: CityId, legions: i32) {
        self.execute(&format!(
            "insert into goal_cities (city, waits_for_report, population, best_population, legions)
                 values ({city}, false, 1000, 1000, {legions})
                 on conflict (city) do update set waits_for_report = false, legions = excluded.legions"
        ))
        .await;
    }

    /// A city with this treasury hears that it has to pay a fleet, and then its legions leave.
    pub async fn sail(&mut self, city: CityId, treasury: i32, soldiers: &[i32]) {
        let mut called = self.inbox(StreamKey::City(city)).await;
        called.retain(|input| matches!(input.kind, SYS_LEGION_DISPATCH | SYS_TREASURY_DEBIT));
        let bill = called.remove(0);
        let [low, high, denarii] = bill.args[..] else { panic!("{bill:?}") };
        assert_eq!((bill.kind, called.len()), (SYS_TREASURY_DEBIT, soldiers.len()));
        let paid = if treasury >= denarii { denarii } else { 0 };
        self.event(StreamKey::City(city), EVT_TREASURY_DEBITED, &[low, high, denarii, paid]).await;
        for (input, alive) in called.iter().zip(soldiers) {
            self.departed(city, input, *alive).await;
        }
    }

    /// A fleet with these soldiers is on its way. The formations of a second one begin after `first`.
    pub async fn fleet(
        &mut self,
        from: Governor,
        to: CityId,
        mission: Mission,
        first: i32,
        soldiers: &[i32],
    ) -> MarchId {
        let formations: Vec<i32> = (first..).take(soldiers.len()).collect();
        let march = self.send_fleet(from, to, &formations, mission).await.unwrap();
        self.sail(from.1, i32::MAX, soldiers).await;
        march
    }

    pub async fn recall(&self, account: AccountId, march: MarchId) -> Result<ReplyValue, RequestError> {
        self.request(account, ClientMessage::RecallMarch { request: 1, march }).await
    }

    /// The legions that were called leave their city, each with these soldiers.
    pub async fn leave(&mut self, city: CityId, soldiers: &[i32]) {
        let mut called = self.inbox(StreamKey::City(city)).await;
        called.retain(|input| input.kind == SYS_LEGION_DISPATCH);
        assert_eq!(called.len(), soldiers.len());
        for (input, alive) in called.iter().zip(soldiers) {
            self.departed(city, input, *alive).await;
        }
    }

    pub async fn departed(&mut self, city: CityId, input: &SimInput, alive: i32) {
        let [low, high, formation] = input.args[..] else { panic!("{input:?}") };
        assert_eq!(input.kind, SYS_LEGION_DISPATCH);
        let args = [low, high, formation, 10 + formation, alive, 16, 80, 1];
        self.event(StreamKey::City(city), EVT_LEGION_DEPARTED, &args).await;
    }

    /// An army with these soldiers is on its way.
    pub async fn march(&mut self, from: Governor, to: CityId, soldiers: &[i32], demand: Option<Resource>) -> MarchId {
        let formations: Vec<i32> = (1..=soldiers.len() as i32).collect();
        let march = self.send(from, to, &formations, demand).await.unwrap();
        self.leave(from.1, soldiers).await;
        march
    }

    /// What the city is told about the legions that come back: formation and soldiers. They enter.
    pub async fn come_home(&mut self, city: CityId) -> Vec<(i32, i32)> {
        let mut entered = Vec::new();
        for input in self.inbox(StreamKey::City(city)).await {
            if input.kind != SYS_LEGION_RETURN {
                continue;
            }
            let [low, high, formation, alive, _] = input.args[..] else { panic!("{input:?}") };
            self.event(StreamKey::City(city), EVT_LEGION_HOME, &[low, high, formation, alive]).await;
            entered.push((formation, alive));
        }
        entered
    }

    /// The simulation decides a battle: `(slot, alive)` of the attackers.
    pub async fn decide(&mut self, battle: BattleId, winner: u8, attackers: &[(i32, i32)]) {
        self.decide_with(battle, winner, attackers, &[]).await;
    }

    /// The same, with those of the allies of the city.
    pub async fn decide_with(&mut self, battle: BattleId, winner: u8, attackers: &[(i32, i32)], allies: &[(i32, i32)]) {
        let [low, high] = ref_args(battle);
        let stage = StreamKey::Battle(battle);
        for &(slot, alive) in allies {
            let sql = format!("select soldiers::bigint from battle_allies where battle = {battle} and slot = {slot}");
            let came = self.number(&sql).await as i32;
            self.event(stage, EVT_BATTLE_LEGION, &[low, high, 3, slot, 13, came, alive, 40]).await;
        }
        self.event(stage, EVT_BATTLE_LEGION, &[low, high, 1, 5, 13, 16, 9, 50]).await;
        for &(slot, alive) in attackers {
            let sql = "select coalesce(max(l.departed), 16) from legions l join battles b on b.march = l.march
                       where b.id = $1 and l.slot = $2";
            let row = self.client.query_one(sql, &[&battle, &(slot as i16)]).await.unwrap();
            self.event(stage, EVT_BATTLE_LEGION, &[low, high, 2, slot, 13, row.get(0), alive, 60]).await;
        }
        let reason = if winner == FACTION_ATTACKER { 3 } else { 1 };
        self.event(stage, EVT_BATTLE_ENDED, &[low, high, winner.into(), reason, 4, 80]).await;
    }

    /// The last event of a battle, with what the server does in the same unit.
    pub async fn finish(&mut self, battle: BattleId, loot: &[(i32, i32)]) {
        let [low, high] = ref_args(battle);
        for &(resource, amount) in loot {
            self.event(StreamKey::Battle(battle), EVT_BATTLE_LOOT, &[low, high, resource, amount]).await;
        }
        for _ in 0..self.times() {
            let mut unit = self.unit().await;
            let event = SimEvent { tick: 1, seq: 0, kind: EVT_BATTLE_FINISHED, args: vec![low, high] };
            war::on_event(&mut unit, StreamKey::Battle(battle), &event).await.unwrap();
            unit.db().execute("update cities set battle = null where battle = $1", &[&battle]).await.unwrap();
            unit.db().execute("delete from inbox where kind = 1 and stage = $1", &[&battle]).await.unwrap();
            unit.db().execute("delete from stages where kind = 1 and id = $1", &[&battle]).await.unwrap();
            self.end(unit).await;
        }
    }

    pub async fn timer(&self) {
        if self.crashes {
            let mut unit = self.unit().await;
            war::on_timer(&mut unit).await.unwrap();
        }
        let mut unit = self.unit().await;
        war::on_timer(&mut unit).await.unwrap();
        economy::on_timer(&mut unit).await.unwrap();
        unit.commit().await.unwrap();
    }

    /// Time passes with the server working.
    pub async fn after(&mut self, seconds: i64) {
        let end = self.now + seconds * 1000;
        while self.now < end {
            self.now = end.min(self.now + 4 * 60_000);
            self.timer().await;
        }
        self.timer().await;
    }

    /// Time passes without the server.
    pub async fn stopped(&mut self, seconds: i64) {
        self.now += seconds * 1000;
        self.timer().await;
    }

    async fn snapshot(&self, account: AccountId) -> Vec<WorldUpdate> {
        war::snapshot(&self.unit().await, account).await.unwrap()
    }

    /// The marches that a player sees.
    pub async fn marches(&self, account: AccountId) -> Vec<March> {
        let march = |update| match update {
            WorldUpdate::March(march) => Some(march),
            _ => None,
        };
        self.snapshot(account).await.into_iter().filter_map(march).collect()
    }

    /// The only march that a player sees.
    pub async fn only_march(&self, account: AccountId) -> March {
        let mut marches = self.marches(account).await;
        assert_eq!(marches.len(), 1, "{marches:?}");
        marches.remove(0)
    }

    pub async fn battles(&self) -> Vec<Battle> {
        let battle = |update| match update {
            WorldUpdate::Battle(battle) => Some(battle),
            _ => None,
        };
        self.snapshot(0).await.into_iter().filter_map(battle).collect()
    }

    /// The closed ports, as anybody sees them.
    pub async fn blockades(&self) -> Vec<Blockade> {
        let blockade = |update| match update {
            WorldUpdate::Blockade(blockade) => Some(blockade),
            _ => None,
        };
        self.snapshot(0).await.into_iter().filter_map(blockade).collect()
    }

    /// The only battle that goes on.
    pub async fn battle(&self) -> BattleId {
        let mut battles = self.battles().await;
        battles.retain(|battle| battle.outcome.is_none());
        assert_eq!(battles.len(), 1, "{battles:?}");
        battles[0].id
    }

    /// When the shield of a city ends, in seconds from now.
    pub async fn shield(&self, city: CityId) -> Option<i64> {
        let city = self.unit().await.city(city).await.unwrap().unwrap();
        city.shield_until.map(|until| (until - self.now) / 1000)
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

    /// Everything has a way to its end.
    pub async fn audit(&self) {
        assert_eq!(war::audit(&mut self.database.client().await).await.unwrap(), [""; 0]);
    }

    /// The same, and nobody is on the road.
    pub async fn check_peace(&self) {
        self.audit().await;
        assert_eq!(self.number("select count(*) from marches where state <> 5").await, 0, "armies on the road");
        assert_eq!(self.number("select count(*) from legions where state < 3").await, 0, "legions on the road");
        assert_eq!(self.number("select count(*) from cities where battle is not null").await, 0, "cities at war");
    }
}

/// Kind of the inputs and their arguments after the reference.
pub fn brief(inputs: &[SimInput]) -> Vec<(u16, Vec<i32>)> {
    inputs.iter().map(|input| (input.kind, input.args[2..].to_vec())).collect()
}

pub fn reference(input: &SimInput) -> i64 {
    ref_from_args(input.args[0], input.args[1])
}
