use super::TestDatabase;
use crate::empire::{Delivery, Unit};
use crate::rules::{RuleFuture, Rules, Timer};
use anyhow::Result;
use claudius_protocol::kinds::*;
use claudius_protocol::{
    ref_args, ref_from_args, AccountId, BattleId, CityId, ClientMessage, ReplyValue, RequestError, SimEvent, SimInput,
    StreamKey, WorldUpdate,
};

/// Rules that write down what they are told, so that a test can compare it with what the simulation did.
///
/// - `PlaceOrder` gives the city `quantity` units of `resource`
/// - `SendMarch` besieges the city `to` at once, with one legion for each formation
///
/// `test_pushed` has every input, by reference; `test_events` every event. Repeating an event is an error, because it means
/// that its effects were done twice.
pub struct RecordingRules;

impl RecordingRules {
    /// Creates its tables.
    pub async fn new(database: &TestDatabase) -> Box<RecordingRules> {
        let sql = "create table if not exists test_pushed (
                       ref bigint primary key, kind smallint, stage bigint, input int, resource int, amount int);
                   create table if not exists test_events (
                       city bigint, stage_kind smallint, stage bigint, tick bigint, seq int, event int, args int[],
                       unique (stage_kind, stage, tick, seq));
                   create table if not exists test_sieges (battle bigint primary key, city bigint, attacker bigint);
                   create table if not exists test_seconds (count bigint);
                   insert into test_seconds select 0 where not exists (select 1 from test_seconds)";
        database.client().await.batch_execute(sql).await.expect("tables of the test");
        Box::new(RecordingRules)
    }

    /// Something for a city, with a new reference. `input` is one of the inputs of the economy.
    pub async fn push(unit: &Unit, city: CityId, input: u16, resource: i32, amount: i32) -> Result<i64> {
        let reference = unit.next_ref().await?;
        let [low, high] = ref_args(reference);
        let args = match input {
            SYS_TREASURY_CREDIT | SYS_TREASURY_DEBIT => vec![low, high, amount],
            _ => vec![low, high, resource, amount, 0],
        };
        let stage = StreamKey::City(city);
        unit.push_input(stage, &SimInput::new(input, FACTION_CITY, args), Delivery::WakeUp).await?;
        let sql = "insert into test_pushed values ($1, 0, $2, $3, $4, $5)";
        unit.db().execute(sql, &[&reference, &city, &i32::from(input), &resource, &amount]).await?;
        Ok(reference)
    }

    /// Fails if the city is already besieged.
    pub async fn besiege(unit: &Unit, attacker: AccountId, city: CityId, legions: i32, ticks: i32) -> Result<BattleId> {
        let battle = unit.next_ref().await?;
        unit.open_battle(battle, city).await?;
        unit.db().execute("insert into test_sieges values ($1, $2, $3)", &[&battle, &city, &attacker]).await?;
        let [low, high] = ref_args(battle);
        let stage = StreamKey::Battle(battle);
        let begin = [low, high, ticks, 50, CONTROL_AI, CONTROL_AI];
        unit.push_input(stage, &SimInput::new(SYS_BATTLE_BEGIN, FACTION_CITY, begin), Delivery::WakeUp).await?;
        for slot in 0..legions {
            let legion = SimInput::new(SYS_BATTLE_ADD_LEGION, FACTION_ATTACKER, [low, high, slot, 11, 16, 16, 80, 1]);
            unit.push_input(stage, &legion, Delivery::WakeUp).await?;
        }
        Ok(battle)
    }
}

impl Rules for RecordingRules {
    fn handle_request<'a>(
        &'a self,
        unit: &'a mut Unit,
        account: AccountId,
        request: &'a ClientMessage,
    ) -> RuleFuture<'a, Result<ReplyValue, RequestError>> {
        Box::pin(async move {
            match request {
                ClientMessage::PlaceOrder { city, resource, quantity, .. } => {
                    if *quantity <= 0 {
                        return Ok(Err(RequestError::Invalid));
                    }
                    let order = Self::push(unit, *city, SYS_IMPORT, (*resource).into(), *quantity).await?;
                    Ok(Ok(ReplyValue::OrderPlaced(order)))
                }
                ClientMessage::SendMarch { to, formations, .. } => {
                    let battle = Self::besiege(unit, account, *to, formations.len() as i32, 5000).await?;
                    Ok(Ok(ReplyValue::MarchSent(battle)))
                }
                _ => Ok(Err(RequestError::Refused)),
            }
        })
    }

    fn on_founding<'a>(&'a self, _unit: &'a mut Unit, _account: AccountId, _city: CityId) -> RuleFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn on_event<'a>(
        &'a self,
        unit: &'a mut Unit,
        stage: StreamKey,
        city: CityId,
        event: &'a SimEvent,
    ) -> RuleFuture<'a, ()> {
        Box::pin(async move {
            let (kind, id) = crate::empire::stage_key(stage);
            let sql = "insert into test_events values ($1, $2, $3, $4, $5, $6, $7)";
            let (tick, seq, what) = (i64::from(event.tick), event.seq as i32, i32::from(event.kind));
            unit.db().execute(sql, &[&city, &kind, &id, &tick, &seq, &what, &event.args]).await?;
            if event.kind == EVT_BATTLE_ENDED {
                let [low, high] = ref_args(ref_from_args(event.args[0], event.args[1]));
                let finish = SimInput::new(SYS_BATTLE_FINISH, FACTION_CITY, [low, high, 50, 10]);
                unit.push_input(stage, &finish, Delivery::WakeUp).await?;
            }
            Ok(())
        })
    }

    fn timers(&self) -> &'static [Timer] {
        &[Timer {
            name: "test",
            run: |unit| {
                Box::pin(async move {
                    unit.db().execute("update test_seconds set count = count + 1", &[]).await?;
                    Ok(())
                })
            },
        }]
    }

    fn snapshot<'a>(&'a self, _unit: &'a Unit, _account: AccountId) -> RuleFuture<'a, Vec<WorldUpdate>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn faction_of<'a>(&'a self, unit: &'a Unit, battle: BattleId, account: AccountId) -> RuleFuture<'a, Option<u8>> {
        Box::pin(async move {
            let sql = "select s.attacker, c.owner from test_sieges s join cities c on c.id = s.city
                       where s.battle = $1 and c.battle = s.battle";
            let Some(row) = unit.db().query_opt(sql, &[&battle]).await? else { return Ok(None) };
            Ok(if row.get::<_, AccountId>(0) == account {
                Some(FACTION_ATTACKER)
            } else {
                (row.get::<_, AccountId>(1) == account).then_some(FACTION_CITY)
            })
        })
    }
}
