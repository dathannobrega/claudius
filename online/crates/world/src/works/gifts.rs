//! What the governors give. It leaves the city at once, and the road to the work is the problem of the engineers.

use super::stages::{self, price};
use super::{config, current, most, publish_mine, publish_work, resource, Current};
use crate::empire::Unit;
use crate::{economy, goals};
use anyhow::{Context, Result};
use claudius_protocol::{AccountId, CityId, Millis, Notice, RequestError, Resource, WorkNotice};
use tokio_postgres::types::ToSql;

/// Fewer denarii only if fewer are missing.
const LEAST_DENARII: i32 = 100;

/// The city is asked for it, and only what is still missing and allowed.
pub async fn give(
    unit: &mut Unit,
    account: AccountId,
    city: CityId,
    good: Resource,
    quantity: i32,
) -> Result<Result<(), RequestError>> {
    if let Err(refusal) = economy::governed(unit, account, city).await? {
        return Ok(Err(refusal));
    }
    let Some(Current { season, stage, is_open: true, .. }) = current(unit).await? else {
        return Ok(Err(RequestError::Refused));
    };
    let sql = "select n.asked, s.governors, s.opened,
                   coalesce((select sum(quantity) from work_gifts g where (g.season, g.stage, g.resource) = ($1, $2, $3)), 0),
                   coalesce((select sum(quantity) from work_gifts g where (g.season, g.stage, g.resource) = ($1, $2, $3)
                             and g.account = $4), 0)
               from work_needs n join work_stages s using (season, stage)
               where n.season = $1 and n.stage = $2 and n.resource = $3";
    let args: [&(dyn ToSql + Sync); 4] = [&season, &stage, &i16::from(good), &account];
    let Some(row) = unit.db().query_opt(&unit.prepare(sql).await?, &args).await? else {
        return Ok(Err(RequestError::Invalid));
    };
    let (asked, governors, opened): (i32, i32, Millis) = (row.get(0), row.get(1), row.get(2));
    let (all, own): (i64, i64) = (row.get(3), row.get(4));
    let mut left = i64::from(asked) - all;
    if unit.now() < opened + super::millis(config().stage_time) {
        left = left.min(i64::from(most(asked, governors)) - own);
    }
    let least = if good == economy::DENARII { i64::from(LEAST_DENARII).min(left) } else { 1 };
    if left <= 0 {
        return Ok(Err(RequestError::LimitReached));
    }
    if i64::from(quantity) < least {
        return Ok(Err(RequestError::Invalid));
    }
    let amount = left.min(quantity.into()).min(economy::largest_gift(good).into()) as i32;
    let outside = match good {
        economy::DENARII => 0,
        _ => economy::take_from_outside(unit, city, good, amount).await?,
    };
    // first what the city has to give, because the rest may finish the stage
    for (amount, is_outside) in [(amount - outside, false), (outside, true)] {
        if amount == 0 {
            continue;
        }
        let sql = "insert into work_gifts (season, stage, resource, account, city, quantity, at)
                   values ($1, $2, $3, $4, $5, $6, $7) returning id";
        let args: [&(dyn ToSql + Sync); 7] = [&season, &stage, &i16::from(good), &account, &city, &amount, &unit.now()];
        let gift = unit.db().query_one(&unit.prepare(sql).await?, &args).await?.get(0);
        if is_outside {
            economy::build_from_outside(unit, city, gift, good, amount).await?;
        } else {
            economy::ask_for_work(unit, city, gift, good, amount).await?;
        }
    }
    publish_mine(unit, &[account]).await?;
    Ok(Ok(()))
}

pub async fn on_answer(unit: &mut Unit, id: i64, given: i32) -> Result<()> {
    let sql = "select season, stage, resource, account, city from work_gifts where id = $1 and not has_arrived";
    let row = unit.db().query_opt(&unit.prepare(sql).await?, &[&id]).await?.context("a gift of nobody")?;
    let (season, stage, good): (i32, i16, Resource) = (row.get(0), row.get(1), resource(&row, 2)?);
    let (account, city): (AccountId, CityId) = (row.get(3), row.get(4));
    if given == 0 {
        unit.db().execute(&unit.prepare("delete from work_gifts where id = $1").await?, &[&id]).await?;
        unit.notify(account, Notice::Works(WorkNotice::Missing { city, resource: good }));
        return publish_mine(unit, &[account]).await;
    }
    let value = price(good) * i64::from(given);
    let sql = "update work_gifts set quantity = $2, value = $3, has_arrived = true where id = $1";
    unit.db().execute(&unit.prepare(sql).await?, &[&id, &given, &value]).await?;
    let sql = "update work_needs set given = given + $4 where season = $1 and stage = $2 and resource = $3";
    unit.db().execute(&unit.prepare(sql).await?, &[&season, &stage, &i16::from(good), &given]).await?;

    let glory = new_glory(unit, season, stage, account).await?;
    unit.db().execute(&unit.prepare("update work_gifts set glory = $2 where id = $1").await?, &[&id, &glory]).await?;
    goals::on_deed(unit, goals::Deed::Built { account, denarii: value, glory }).await?;
    unit.notify(account, Notice::Works(WorkNotice::Given { city, resource: good, quantity: given, glory }));

    // an answer may come after the season is over: it counts for whoever gave it, and builds nothing any more
    let is_current = current(unit).await?.is_some_and(|now| now.is_open && (now.season, now.stage) == (season, stage));
    if is_current && is_ready(unit, season, stage).await? {
        return stages::finish(unit, season, stage).await;
    }
    if is_current {
        publish_work(unit).await?;
    } else {
        // it may be another one of the names on the map
        let monuments = super::monuments(unit).await?;
        unit.publish(monuments);
    }
    publish_mine(unit, &[account]).await
}

async fn is_ready(unit: &Unit, season: i32, stage: i16) -> Result<bool> {
    let sql = "select not exists (select 1 from work_needs where season = $1 and stage = $2 and given < asked)";
    Ok(unit.db().query_one(&unit.prepare(sql).await?, &[&season, &stage]).await?.get(0))
}

/// For what this governor has given to the stage, without what he already got for it. Somebody who gives everything after the
/// others have lost interest builds the stage, but does not buy glory with it.
async fn new_glory(unit: &Unit, season: i32, stage: i16, account: AccountId) -> Result<i32> {
    let sql = "select n.resource, n.asked, s.governors, sum(g.quantity), sum(g.glory)
               from work_gifts g join work_needs n using (season, stage, resource) join work_stages s using (season, stage)
               where season = $1 and stage = $2 and g.account = $3 and g.has_arrived
               group by n.resource, n.asked, s.governors";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&season, &stage, &account]).await?;
    let (mut counted, mut had) = (0, 0);
    for row in &rows {
        let (asked, governors, given): (i32, i32, i64) = (row.get(1), row.get(2), row.get(3));
        counted += price(resource(row, 0)?) * given.min(most(asked, governors).into());
        had += row.get::<_, i64>(4);
    }
    let part = stages::equal_part(unit, season, stage).await?.value;
    Ok((counted * i64::from(config().glory) / part - had).max(0) as i32)
}
