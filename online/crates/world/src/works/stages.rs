//! How a work goes from one stage to the next, and how large each one is.

use super::{config, governors, millis, publish_mine, publish_work};
use crate::economy;
use crate::empire::Unit;
use crate::goals;
use anyhow::Result;
use claudius_protocol::{AccountId, Millis, Missed, MissedKind, Notice, WorkKind, WorkNotice};
use tokio_postgres::types::ToSql;

/// One of the equal parts of a stage, as if everybody who plays gave the same.
pub struct EqualPart {
    /// In denarii.
    pub value: i64,
}

impl EqualPart {
    /// From so many denarii on somebody is one of the builders.
    pub fn builder_from(&self) -> i64 {
        (self.value * i64::from(config().builder_percent) / 100).max(1)
    }
}

/// What a load is worth, and a denarius.
pub fn price(resource: claudius_protocol::Resource) -> i64 {
    economy::price(resource).map_or(1, i64::from)
}

pub async fn equal_part(unit: &Unit, season: i32, stage: i16) -> Result<EqualPart> {
    let sql = "select n.resource, n.asked, s.governors from work_needs n join work_stages s using (season, stage)
               where season = $1 and stage = $2";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&season, &stage]).await?;
    let mut value = 0;
    let mut governors = 1;
    for row in &rows {
        value += price(super::resource(row, 0)?) * i64::from(row.get::<_, i32>(1));
        governors = i64::from(row.get::<_, i32>(2)).max(1);
    }
    Ok(EqualPart { value: (value / governors).max(1) })
}

/// Whatever is due now.
pub async fn go_on(unit: &mut Unit) -> Result<()> {
    let sql = "select s.number, s.ends, w.season is not null, coalesce(w.closed is null and not w.is_open and w.opens <= $1, false),
                   exists (select 1 from works o where o.closed is null and o.season < s.number),
                   exists (select 1 from work_boons b where b.until <= $1)
               from seasons s left join works w on w.season = s.number where s.closed is null";
    let Some(row) = unit.db().query_opt(&unit.prepare(sql).await?, &[&unit.now()]).await? else { return Ok(()) };
    let (season, ends): (i32, Millis) = (row.get(0), row.get(1));
    let (has_work, is_due, has_old, has_old_boons): (bool, bool, bool, bool) =
        (row.get(2), row.get(3), row.get(4), row.get(5));
    if has_old {
        // what was built stays on the map, and what was given is given
        close(unit, "season < $2", season).await?;
    }
    if has_old_boons {
        let sql = "delete from work_boons where until <= $1 returning account";
        let rows = unit.db().query(sql, &[&unit.now()]).await?;
        let accounts: Vec<AccountId> = rows.iter().map(|row| row.get(0)).collect();
        publish_mine(unit, &accounts).await?;
    }
    let time_left = ends - unit.now();
    let is_new = !has_work && config().enabled && time_left >= millis(config().stage_time);
    if is_new {
        begin(unit, season).await?;
    }
    if is_new || is_due {
        // without time for it nobody begins a stage
        if time_left < millis(config().stage_time) / 2 {
            close(unit, "season = $2", season).await?;
        } else {
            open(unit, season).await?;
        }
    }
    Ok(())
}

/// Ends what is not ready.
async fn close(unit: &mut Unit, which: &str, season: i32) -> Result<()> {
    let sql = format!("update works set closed = $1, is_open = false where closed is null and {which}");
    unit.db().execute(&sql, &[&unit.now(), &season]).await?;
    tracing::info!(season, "a great work stops here");
    publish_work(unit).await?;
    let monuments = super::monuments(unit).await?;
    unit.publish(monuments);
    let everybody = governors(unit).await?;
    publish_mine(unit, &everybody).await
}

async fn begin(unit: &mut Unit, season: i32) -> Result<()> {
    let Some(site) = config().site(season) else { return Ok(()) };
    let stages = config().stages(site.kind);
    let sql = "insert into works (season, kind, place, x, y, stages, opens) values ($1, $2, $3, $4, $5, $6, $7)";
    let args: [&(dyn ToSql + Sync); 7] =
        [&season, &(site.kind as i16), &site.name, &site.x, &site.y, &stages, &unit.now()];
    unit.db().execute(sql, &args).await?;
    tracing::info!(season, kind = ?site.kind, place = site.name, "a great work begins");
    // the one of the season before is on the map from now on
    let monuments = super::monuments(unit).await?;
    unit.publish(monuments);
    Ok(())
}

/// What a stage asks for depends on who is playing now, and on how it went the last time.
async fn open(unit: &mut Unit, season: i32) -> Result<()> {
    let row = unit.db().query_one("select kind, stage, stages, place from works where season = $1", &[&season]).await?;
    let (kind, stage, stages) = (super::kind(&row, 0)?, row.get::<_, i16>(1), row.get::<_, i16>(2));
    let place: String = row.get(3);
    let recipe = config().needs(kind, stage)?;
    if recipe.is_empty() {
        // the file has fewer stages than when the work began
        return close(unit, "season = $2", season).await;
    }
    let players = players(unit).await?;
    let size = next_size(unit).await?;
    let sql = "insert into work_stages (season, stage, size, governors, opened) values ($1, $2, $3, $4, $5)";
    unit.db().execute(sql, &[&season, &stage, &size, &players.governors, &unit.now()]).await?;
    for (resource, amount) in recipe {
        let asked = f64::from(amount) * players.shares * f64::from(size) / 100.0;
        let sql = "insert into work_needs (season, stage, resource, asked) values ($1, $2, $3, $4)";
        unit.db().execute(sql, &[&season, &stage, &i16::from(resource), &round(asked)]).await?;
    }
    unit.db().execute("update works set is_open = true where season = $1", &[&season]).await?;
    tracing::info!(season, stage, governors = players.governors, shares = players.shares, size, "a stage begins");

    publish_work(unit).await?;
    let everybody = governors(unit).await?;
    publish_mine(unit, &everybody).await?;
    for account in everybody {
        let (place, stage, stages) = (place.clone(), stage.try_into()?, stages.try_into()?);
        unit.notify(account, Notice::Works(WorkNotice::StageBegins { kind, place, stage, stages }));
    }
    Ok(())
}

struct Players {
    governors: i32,
    /// Recipes: larger cities can do more.
    shares: f64,
}

/// Those who were in their cities not long ago. A city that nobody visits asks nothing of the others.
async fn players(unit: &Unit) -> Result<Players> {
    let config = config();
    let sql = "select c.owner, c.population from cities c join accounts a on a.id = c.owner
               where c.neighbour = 0 and not a.banned and c.population >= $1
                   and (c.governor_present or c.governor_left > to_timestamp($2::float8 / 1000))
               order by c.owner";
    let since = (unit.now() - millis(config.active_time)) as f64;
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&config.min_population, &since]).await?;
    let mut owners: Vec<AccountId> = rows.iter().map(|row| row.get(0)).collect();
    owners.dedup();
    let (least, most) = (f64::from(config.smallest_share) / 100.0, f64::from(config.largest_share) / 100.0);
    let share = |people: i32| (f64::from(people) / f64::from(config.share_population)).clamp(least, most);
    // with nobody there it is the smallest one, for whoever comes
    let shares: f64 = rows.iter().map(|row| share(row.get(1))).sum();
    Ok(Players { governors: (owners.len() as i32).max(1), shares: shares.max(least) })
}

/// In percent of the recipe. No file knows how rich the players are, but the last stage does.
async fn next_size(unit: &Unit) -> Result<i32> {
    const SMALLEST: f64 = 20.0;
    const LARGEST: f64 = 1000.0;
    let config = config();
    let sql = "select s.season, s.stage, s.size, coalesce(s.finished, w.closed, $1) - s.opened
               from work_stages s join works w using (season) order by s.season desc, s.stage desc limit 1";
    let Some(row) = unit.db().query_opt(sql, &[&unit.now()]).await? else { return Ok(100) };
    let (season, stage, size): (i32, i16, i32) = (row.get(0), row.get(1), row.get(2));
    let sql = "select resource, asked, given from work_needs where season = $1 and stage = $2";
    let rows = unit.db().query(sql, &[&season, &stage]).await?;
    let (mut asked, mut given) = (0, 0);
    for row in &rows {
        let price = price(super::resource(row, 0)?);
        asked += price * i64::from(row.get::<_, i32>(1));
        given += price * i64::from(row.get::<_, i32>(2));
    }
    // what is not ready would have taken longer
    let progress = (given as f64 / asked.max(1) as f64).max(0.01);
    let took = (row.get::<_, Millis>(3).max(1)) as f64 / progress;
    // A stage of a week should be ready in five days. If it is ready when the week ends, a day more or less, it may be that
    // those few who help had to wait until they were allowed to give the rest: they are not too poor for it
    let week = millis(config.stage_time) as f64;
    let least = if took <= week * 8.0 / 7.0 { 100 } else { 100 - config.shrink_percent };
    let change = (100.0 * week * 5.0 / 7.0 / took).clamp(f64::from(least), f64::from(100 + config.grow_percent));
    Ok((f64::from(size) * change / 100.0).round().clamp(SMALLEST, LARGEST) as i32)
}

/// Numbers that are easy to read. Never 0.
fn round(amount: f64) -> i32 {
    let step = match amount {
        ..20.0 => 1.0,
        ..200.0 => 5.0,
        ..1000.0 => 10.0,
        ..10_000.0 => 100.0,
        _ => 1000.0,
    };
    ((amount / step).round() * step).clamp(1.0, 1e9) as i32
}

/// Everything that this stage needs is there.
pub async fn finish(unit: &mut Unit, season: i32, stage: i16) -> Result<()> {
    let sql = "update work_stages set finished = $3 where season = $1 and stage = $2 returning opened";
    let opened: Millis = unit.db().query_one(sql, &[&season, &stage, &unit.now()]).await?.get(0);
    let opens = unit.now().max(opened + millis(config().stage_time));
    let sql = "update works w set stage = stage + 1, is_open = false, opens = $2,
                   closed = case when stage = stages then $3::bigint end
               from seasons s where w.season = $1 and s.number = w.season returning kind, place, stages, s.ends";
    let row = unit.db().query_one(sql, &[&season, &opens, &unit.now()]).await?;
    let (kind, place, stages) = (super::kind(&row, 0)?, row.get::<_, String>(1), row.get::<_, i16>(2));
    tracing::info!(season, stage, hours = (unit.now() - opened) / 3_600_000, "a stage is ready");

    let percent = config().boon_percent;
    let until = row.get::<_, Millis>(3) + millis(goals::config().season);
    let from = equal_part(unit, season, stage).await?.builder_from();
    let sql = "insert into work_boons (account, season, kind, percent, until)
               select account, $1, $3, $4, $5 from work_gifts where season = $1 and stage = $2 and has_arrived
               group by account having sum(value)::bigint >= $6 order by account
               on conflict (account, season) do update set percent = work_boons.percent + excluded.percent
               returning account, percent";
    let args: [&(dyn ToSql + Sync); 6] = [&season, &stage, &(kind as i16), &percent, &until, &from];
    let builders = unit.db().query(sql, &args).await?;

    publish_work(unit).await?;
    let everybody = governors(unit).await?;
    publish_mine(unit, &everybody).await?;
    for account in everybody {
        let own = builders.iter().find(|row| row.get::<_, AccountId>(0) == account);
        let (place, stage, stages) = (place.clone(), stage.try_into()?, stages.try_into()?);
        let done = match own {
            Some(row) => WorkNotice::StageDone { kind, place, stage, stages, percent: row.get(1), until },
            None => WorkNotice::StageDone { kind, place, stage, stages, percent: 0, until: 0 },
        };
        unit.notify(account, Notice::Works(done));
        if own.is_some() {
            unit.remember(account, built(kind, season, percent));
        }
    }
    Ok(())
}

fn built(kind: WorkKind, season: i32, percent: i32) -> Missed {
    let (kind_of_work, battle) = (kind as u8, season.into());
    Missed {
        kind: MissedKind::StageBuilt,
        city: 0,
        resource: kind_of_work,
        battle,
        times: 1,
        quantity: percent.into(),
        denarii: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::round;

    #[test]
    fn numbers_are_round() {
        let rounded = [0.2, 7.4, 61.0, 133.0, 437.0, 5449.0, 78_123.0].map(round);
        assert_eq!(rounded, [1, 7, 60, 135, 440, 5400, 78_000]);
    }
}
