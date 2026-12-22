//! What a war is for: a part of what the land of the loser gives of one resource, for some years of that city.
//!
//! The simulation takes the loads at their source and tells how many every month. They always belong to whoever collected
//! that tribute, however late the news arrive.

use super::config::millis;
use super::ledger::{self, Account, Posting};
use super::shipments::{self, Departure};
use super::{config, goods, places, resource_of};
use crate::empire::{Delivery, Unit};
use anyhow::{bail, Result};
use claudius_protocol::kinds::{FACTION_CITY, SYS_TRIBUTE};
use claudius_protocol::{
    ref_args, ref_from_args, CityId, Missed, MissedKind, Resource, SimEvent, SimInput, StreamKey, Tribute, TributeId,
    WorldUpdate,
};
use tokio_postgres::Row;

/// Of one unit.
const MAX_ENDS: i64 = 50;
const MAX_CONVOYS: i64 = 100;

const COLUMNS: &str = "id, payer, collector, resource, percent, until, months_left";
/// How often everybody hears how much is left.
const MONTHS_BETWEEN_NEWS: i32 = 12;

fn tribute(row: &Row) -> Result<Tribute> {
    Ok(Tribute {
        id: row.get(0),
        from: row.get(1),
        to: row.get(2),
        resource: resource_of(row, 3)?,
        percent: row.get(4),
        until: row.get(5),
        months: row.get(6),
    })
}

/// From now on `percent` of what the land gives leaves the city at its source. 0 ends it.
async fn tell(unit: &Unit, tribute: &Tribute, percent: i32) -> Result<()> {
    let [low, high] = ref_args(tribute.id);
    let input = SimInput::new(SYS_TRIBUTE, FACTION_CITY, [low, high, tribute.resource.into(), percent]);
    // a city that sleeps produces nothing
    unit.push_input(StreamKey::City(tribute.from), &input, Delivery::WhenAwake).await
}

/// `from` lost a war against `to`, which wanted this resource. If somebody else was collecting it, not any more.
pub async fn start(unit: &mut Unit, from: CityId, to: CityId, resource: Resource) -> Result<()> {
    if from == to || !super::can_be_tribute(resource) {
        tracing::warn!(from, to, resource, "this cannot be a tribute");
        return Ok(());
    }
    let config = &config().tribute;
    let (now, until, months) = (unit.now(), unit.now() + millis(config.expires), config.months());
    let sql = format!("select {COLUMNS} from tributes where payer = $1 and ended is null order by months_left, id");
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&from]).await?;
    let mut active = rows.iter().map(tribute).collect::<Result<Vec<_>>>()?;

    if let Some(index) = active.iter().position(|tribute| tribute.resource == resource) {
        let old = active.remove(index);
        if old.to == to {
            let again = Tribute { percent: config.percent, until, months, ..old };
            let sql = "update tributes set percent = $2, until = $3, months_left = $4 where id = $1";
            unit.db().execute(&unit.prepare(sql).await?, &[&old.id, &again.percent, &until, &months]).await?;
            if again.percent != old.percent {
                tell(unit, &again, again.percent).await?;
            }
            unit.publish(WorldUpdate::Tribute(again));
            return Ok(());
        }
        // the simulation forgets the old one when it hears about the new one
        let sql = "update tributes set ended = $2 where id = $1";
        unit.db().execute(&unit.prepare(sql).await?, &[&old.id, &now]).await?;
        unit.publish(WorldUpdate::TributeGone(old.id));
    }
    let too_many = (active.len() + 1).saturating_sub(config.max_per_city as usize);
    end(unit, active.iter().take(too_many).map(|tribute| tribute.id).collect()).await?;

    let sql = format!(
        "insert into tributes (payer, collector, resource, percent, started, until, months_left)
         values ($1, $2, $3, $4, $5, $6, $7) returning {COLUMNS}"
    );
    let statement = unit.prepare(&sql).await?;
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 7] =
        [&from, &to, &i16::from(resource), &config.percent, &now, &until, &months];
    let new = tribute(&unit.db().query_one(&statement, &args).await?)?;
    tell(unit, &new, new.percent).await?;
    unit.publish(WorldUpdate::Tribute(new));
    Ok(())
}

/// `from` is free from `to`.
pub async fn end_all(unit: &mut Unit, from: CityId, to: CityId) -> Result<()> {
    let sql = "select id from tributes where payer = $1 and collector = $2 and ended is null order by id";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&from, &to]).await?;
    end(unit, rows.iter().map(|row| row.get(0)).collect()).await
}

/// A month went by in the life of a city: what it owes is a little less.
pub async fn on_month(unit: &mut Unit, city: CityId) -> Result<()> {
    let sql = format!(
        "update tributes set months_left = months_left - 1 where payer = $1 and ended is null returning {COLUMNS}"
    );
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&city]).await?;
    let tributes = rows.iter().map(tribute).collect::<Result<Vec<_>>>()?;
    let (over, rest): (Vec<_>, Vec<_>) = tributes.into_iter().partition(|tribute| tribute.months <= 0);
    for tribute in rest.into_iter().filter(|tribute| tribute.months % MONTHS_BETWEEN_NEWS == 0) {
        unit.publish(WorldUpdate::Tribute(tribute));
    }
    end(unit, over.iter().map(|tribute| tribute.id).collect()).await
}

/// It took too long, because the city that pays slept.
pub async fn end_old(unit: &mut Unit) -> Result<()> {
    let sql = "select id from tributes where ended is null and until <= $1 order by until, id limit $2";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&unit.now(), &MAX_ENDS]).await?;
    end(unit, rows.iter().map(|row| row.get(0)).collect()).await
}

async fn end(unit: &mut Unit, ids: Vec<TributeId>) -> Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let sql = format!("update tributes set ended = $2 where id = any($1) returning {COLUMNS}");
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&ids, &unit.now()]).await?;
    for row in &rows {
        let tribute = tribute(row)?;
        tell(unit, &tribute, 0).await?;
        unit.publish(WorldUpdate::TributeGone(tribute.id));
    }
    Ok(())
}

/// `EVT_TRIBUTE`. It carries no reference, so the ledger knows it by its place in the history of the city.
pub async fn on_loads(unit: &mut Unit, city: CityId, event: &SimEvent) -> Result<()> {
    let [low, high, resource, loads] = event.args[..] else { bail!("tribute with {} arguments", event.args.len()) };
    let id = ref_from_args(low, high);
    let Some(good) = Resource::try_from(resource).ok().and_then(goods::find) else { bail!("tribute of {resource}") };
    if loads <= 0 {
        return Ok(());
    }
    let sql = "select collector from tributes where id = $1 and payer = $2 and resource = $3";
    let row = unit.db().query_opt(&unit.prepare(sql).await?, &[&id, &city, &i16::from(good.id)]).await?;
    let collector: Option<CityId> = row.map(|row| row.get(0));
    let keeper = Account::Transit(collector.unwrap_or(city));
    let posting = Posting::new(format!("tribute {id} from {city} at {}.{}", event.tick, event.seq));
    let posting = posting.with(good.id, loads.into(), Account::City(city), keeper);
    if !ledger::post_once(unit, &posting).await? {
        return Ok(());
    }
    if collector.is_none() {
        tracing::warn!(city, tribute = id, loads, "nobody collects this tribute, the loads go back");
        let back = Departure { origin: Some(city), destination: city, resource: good.id, quantity: loads };
        let places = places(unit, &[city]).await?;
        return shipments::depart(unit, &[back], &places).await;
    }
    let config = &config().tribute;
    let sql = "update tributes set loads = loads + $2,
                   convoy_at = case when loads + $2 >= $3 then $4 else coalesce(convoy_at, $4 + $5) end
               where id = $1 returning convoy_at <= $4";
    let statement = unit.prepare(sql).await?;
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 5] =
        [&id, &loads, &config.convoy_loads, &unit.now(), &millis(config.convoy_interval)];
    if unit.db().query_one(&statement, &args).await?.get(0) {
        send_convoys(unit).await?;
    }
    Ok(())
}

/// The loads that have waited enough, or are enough, leave as one shipment for each tribute.
pub async fn send_convoys(unit: &mut Unit) -> Result<()> {
    let sql = "with due as (select id, loads from tributes where convoy_at <= $1 order by convoy_at, id limit $2)
               update tributes t set loads = 0, convoy_at = null from due where t.id = due.id
               returning t.payer, t.collector, t.resource, due.loads";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&unit.now(), &MAX_CONVOYS]).await?;
    let (mut departures, mut ends) = (Vec::new(), Vec::new());
    for row in &rows {
        let (payer, destination, resource) = (row.get(0), row.get(1), resource_of(row, 2)?);
        departures.push(Departure { origin: Some(payer), destination, resource, quantity: row.get(3) });
        ends.extend([payer, destination]);
    }
    let places = places(unit, &ends).await?;
    for Departure { origin, destination, resource, quantity } in &departures {
        let ends = [(*origin, MissedKind::TributePaid), (Some(*destination), MissedKind::TributeReceived)];
        for (city, kind) in ends {
            let Some((city, place)) = city.and_then(|city| Some((city, places.get(&city)?))) else { continue };
            let (resource, quantity) = (*resource, (*quantity).into());
            let missed = Missed { kind, city, resource, battle: 0, times: 1, quantity, denarii: 0 };
            unit.remember(place.owner, missed);
        }
    }
    shipments::depart(unit, &departures, &places).await
}

/// Everybody sees who pays whom.
pub async fn snapshot(unit: &Unit) -> Result<Vec<WorldUpdate>> {
    let sql = format!("select {COLUMNS} from tributes where ended is null order by id");
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[]).await?;
    rows.iter().map(|row| Ok(WorldUpdate::Tribute(tribute(row)?))).collect()
}
