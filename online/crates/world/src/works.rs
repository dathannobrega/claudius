//! The great work: something that is too large for one city, and that everybody uses. See "The great work" in
//! docs/online/ARCHITECTURE.md.
//!
//! Every season has one, in some stages. A stage asks for goods and denarii, more of them if more people are playing, and
//! thanks its builders: their goods travel faster. All the state is in the tables of `migrations/0011_works.sql`, and every
//! change of it is one [`Unit`].

mod config;
mod gifts;
mod stages;
#[cfg(test)]
mod tests;

use crate::empire::Unit;
use anyhow::{Context, Result};
use claudius_protocol::{
    AccountId, Millis, Monument, ReplyValue, RequestError, Resource, Standing, Work, WorkBoon, WorkKind, WorkNeed,
    WorkRequest, WorkShare, WorkUpdate, WorldUpdate,
};
use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::time::Duration;
use tokio_postgres::Row;

pub use config::{Site, WorksConfig};

/// Governors that everybody reads beside the work, and beside those that are over.
const BUILDERS: i64 = 5;
const MONUMENT_BUILDERS: i64 = 3;
/// Works that are on the map: those of the last two years.
const MONUMENTS: i64 = 26;

static CONFIG: OnceLock<WorksConfig> = OnceLock::new();

/// Called once by the server, before anything else. The defaults apply if it never is.
pub fn configure(config: WorksConfig) {
    let _ = CONFIG.set(config);
}

pub fn config() -> &'static WorksConfig {
    CONFIG.get_or_init(WorksConfig::default)
}

fn millis(duration: Duration) -> Millis {
    duration.as_millis() as Millis
}

/// Called about once per second.
pub async fn on_timer(unit: &mut Unit) -> Result<()> {
    stages::go_on(unit).await
}

/// On a refusal the caller drops the unit.
pub async fn handle_request(
    unit: &mut Unit,
    account: AccountId,
    request: WorkRequest,
) -> Result<Result<ReplyValue, RequestError>> {
    let WorkRequest::Give { city, resource, quantity } = request;
    Ok(gifts::give(unit, account, city, resource, quantity).await?.map(|()| ReplyValue::Done))
}

/// What a city gave of what it was asked for in this gift. It is in the ledger already.
pub async fn on_answer(unit: &mut Unit, gift: i64, given: i32) -> Result<()> {
    gifts::on_answer(unit, gift, given).await
}

/// Less time on the road for the goods of the owner of the city `c`, in percent, by land and by sea. `now` is an argument of
/// the query.
pub fn faster(now: &str) -> String {
    let percent = |kind: WorkKind| {
        format!(
            "(select coalesce(max(w.percent), 0) from work_boons w
              where w.account = c.owner and w.kind = {} and w.until > {now})",
            kind as i16
        )
    };
    format!("{}, {}", percent(WorkKind::Road), percent(WorkKind::Lighthouse))
}

/// Everything that this player may see, sent when connecting. The same as receiving every update since the beginning.
pub async fn snapshot(unit: &Unit, account: AccountId) -> Result<Vec<WorldUpdate>> {
    let mut updates = vec![work(unit).await?];
    updates.extend(mine(unit, &[account]).await?.into_iter().map(|(_, update)| update));
    updates.push(monuments(unit).await?);
    Ok(updates)
}

/// The work of the season that is being played, unless it ended before it was ready.
struct Current {
    season: i32,
    stage: i16,
    is_open: bool,
}

async fn current(unit: &Unit) -> Result<Option<Current>> {
    let sql = "select w.season, stage, is_open from works w join seasons s on s.number = w.season
               where s.closed is null and (w.closed is null or w.stage > w.stages)";
    let row = unit.db().query_opt(&unit.prepare(sql).await?, &[]).await?;
    Ok(row.map(|row| Current { season: row.get(0), stage: row.get(1), is_open: row.get(2) }))
}

fn kind(row: &Row, column: usize) -> Result<WorkKind> {
    let kind: i16 = row.get(column);
    WorkKind::ALL.get(kind as usize).copied().with_context(|| format!("a work of the kind {kind}"))
}

/// Of each good, what one governor may give at first: some equal parts of it.
fn most(asked: i32, governors: i32) -> i32 {
    let (all, governors) = (i64::from(asked) * i64::from(config().most_shares), i64::from(governors.max(1)));
    let most = (all + governors - 1) / governors;
    most.min(asked.into()) as i32
}

async fn work(unit: &Unit) -> Result<WorldUpdate> {
    let Some(Current { season, .. }) = current(unit).await? else { return Ok(WorldUpdate::Works(WorkUpdate::NoWork)) };
    let sql = "select w.kind, w.place, w.x, w.y, w.stage, w.stages, w.opens, w.is_open, w.closed is not null, s.ends,
                   coalesce(t.opened, w.opens), coalesce(t.governors, 1)
               from works w join seasons s on s.number = w.season
               left join work_stages t on t.season = w.season and t.stage = w.stage
               where w.season = $1";
    let row = unit.db().query_one(&unit.prepare(sql).await?, &[&season]).await?;
    let (kind, stage, governors) = (kind(&row, 0)?, row.get::<_, i16>(4), row.get(11));
    let needs = if row.get(7) {
        let sql = "select resource, asked, given from work_needs where season = $1 and stage = $2
                   order by resource = 0, resource";
        let rows = unit.db().query(&unit.prepare(sql).await?, &[&season, &stage]).await?;
        let need = |row: &Row| {
            let (resource, asked, given) = (resource(row, 0)?, row.get(1), row.get(2));
            Ok(WorkNeed { resource, asked, given, most: most(asked, governors) })
        };
        rows.iter().map(need).collect::<Result<_>>()?
    } else if row.get(8) {
        Vec::new()
    } else {
        // nobody knows yet who will be playing, but everybody can begin to store them
        let needs = config().needs(kind, stage)?.into_iter();
        needs.map(|(resource, _)| WorkNeed { resource, asked: 0, given: 0, most: 0 }).collect()
    };
    let sql = "select g.account, a.name, sum(g.value)::bigint from work_gifts g join accounts a on a.id = g.account
               where g.season = $1 and g.has_arrived group by g.account, a.name
               order by 3 desc, max(g.at), g.account limit $2";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&season, &BUILDERS]).await?;
    let builders =
        rows.iter().map(|row| Standing { account: row.get(0), name: row.get(1), value: row.get(2) }).collect();
    let work = Work {
        season,
        kind,
        place: row.get(1),
        x: row.get::<_, i16>(2).try_into()?,
        y: row.get::<_, i16>(3).try_into()?,
        stage: stage.try_into()?,
        stages: row.get::<_, i16>(5).try_into()?,
        opens: row.get(6),
        limited_until: row.get::<_, Millis>(10) + millis(config().stage_time),
        ends: row.get(9),
        needs,
        builders,
    };
    Ok(WorldUpdate::Works(WorkUpdate::Work(work)))
}

/// What each of these governors did for the stage that is being built, and what he has from the others.
async fn mine(unit: &Unit, accounts: &[AccountId]) -> Result<Vec<(AccountId, WorldUpdate)>> {
    let current = current(unit).await?.filter(|current| current.is_open);
    let (season, stage) = current.map_or((0, 0), |current| (current.season, current.stage));
    let builder_from = match season {
        0 => 0,
        _ => stages::equal_part(unit, season, stage).await?.builder_from(),
    };
    let sql = "select account, resource, coalesce(sum(quantity) filter (where has_arrived), 0)::int,
                   coalesce(sum(quantity) filter (where not has_arrived), 0)::int, sum(value)::bigint
               from work_gifts where account = any($1) and season = $2 and stage = $3
               group by account, resource order by account, resource = 0, resource";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&accounts, &season, &stage]).await?;
    let mut shares: BTreeMap<AccountId, (Vec<WorkShare>, i64)> = BTreeMap::new();
    for row in &rows {
        let (own, value) = shares.entry(row.get(0)).or_default();
        own.push(WorkShare { resource: resource(row, 1)?, given: row.get(2), on_way: row.get(3) });
        *value += row.get::<_, i64>(4);
    }
    // of two for the same roads the better one
    let sql = "select distinct on (account, kind) account, kind, percent, until from work_boons
               where account = any($1) and until > $2 order by account, kind, percent desc, until desc";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&accounts, &unit.now()]).await?;
    let mut boons: BTreeMap<AccountId, Vec<WorkBoon>> = BTreeMap::new();
    for row in &rows {
        let boon = WorkBoon { kind: kind(row, 1)?, percent: row.get(2), until: row.get(3) };
        boons.entry(row.get(0)).or_default().push(boon);
    }
    let mine = |&account: &AccountId| {
        let (shares, value) = shares.remove(&account).unwrap_or_default();
        let boons = boons.remove(&account).unwrap_or_default();
        let stage_percent = config().boon_percent;
        (account, WorldUpdate::Works(WorkUpdate::Mine { shares, value, builder_from, boons, stage_percent }))
    };
    Ok(accounts.iter().map(mine).collect())
}

/// What is left of the works of before. The one of this season is the [`Work`] itself, also when it is ready.
async fn monuments(unit: &Unit) -> Result<WorldUpdate> {
    let shown = current(unit).await?.map_or(0, |current| current.season);
    let sql = "select w.season, w.kind, w.place, w.x, w.y, w.stage - 1, w.stages, array(
                   select a.name from work_gifts g join accounts a on a.id = g.account
                   where g.season = w.season and g.has_arrived group by a.id, a.name
                   order by sum(g.value) desc, max(g.at), a.id limit $2)
               from works w where w.closed is not null and w.stage > 1 and w.season <> $1
               order by w.season desc limit $3";
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 3] = [&shown, &MONUMENT_BUILDERS, &MONUMENTS];
    let rows = unit.db().query(&unit.prepare(sql).await?, &args).await?;
    let monument = |row: &Row| {
        Ok(Monument {
            season: row.get(0),
            kind: kind(row, 1)?,
            place: row.get(2),
            x: row.get::<_, i16>(3).try_into()?,
            y: row.get::<_, i16>(4).try_into()?,
            stages_done: i16::try_from(row.get::<_, i32>(5))?.try_into()?,
            stages: row.get::<_, i16>(6).try_into()?,
            builders: row.get(7),
        })
    };
    Ok(WorldUpdate::Works(WorkUpdate::Monuments(rows.iter().map(monument).collect::<Result<_>>()?)))
}

fn resource(row: &Row, column: usize) -> Result<Resource> {
    Resource::try_from(row.get::<_, i16>(column)).context("a resource that does not exist")
}

/// Everybody who has a city.
async fn governors(unit: &Unit) -> Result<Vec<AccountId>> {
    let sql = "select distinct owner from cities where neighbour = 0 order by owner";
    Ok(unit.db().query(&unit.prepare(sql).await?, &[]).await?.iter().map(|row| row.get(0)).collect())
}

async fn publish_mine(unit: &mut Unit, accounts: &[AccountId]) -> Result<()> {
    for (account, update) in mine(unit, accounts).await? {
        unit.publish_to(account, update);
    }
    Ok(())
}

async fn publish_work(unit: &mut Unit) -> Result<()> {
    let update = work(unit).await?;
    unit.publish(update);
    Ok(())
}
