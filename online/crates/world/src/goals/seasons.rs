//! Seasons begin and end by themselves. The cities go on: only the points begin again.

use super::config;
use super::rankings::{self, PLACES};
use crate::empire::Unit;
use anyhow::Result;
use claudius_protocol::{AccountId, GoalNotice, GoalUpdate, Millis, Notice, Ranking, Title, WorldUpdate};

/// Titles that are shown at most: those of the last years. The table keeps all of them.
const MOST_TITLES: i64 = 500;

struct Season {
    number: i32,
    ends: Millis,
}

async fn current(unit: &Unit) -> Result<Option<Season>> {
    let sql = "select number, ends from seasons where closed is null";
    let row = unit.db().query_opt(&unit.prepare(sql).await?, &[]).await?;
    Ok(row.map(|row| Season { number: row.get(0), ends: row.get(1) }))
}

/// A season that ended while the server was stopped ends now, and the next one lasts as long as any other.
pub async fn go_on(unit: &mut Unit) -> Result<()> {
    let last = match current(unit).await? {
        Some(season) if season.ends > unit.now() => return Ok(()),
        Some(season) => {
            close(unit, season.number).await?;
            season.number
        }
        None => 0,
    };
    let (number, now) = (last + 1, unit.now());
    let ends = now + config().season.as_millis() as Millis;
    let sql = "insert into seasons (number, started, ends) values ($1, $2, $3)";
    unit.db().execute(sql, &[&number, &now, &ends]).await?;
    tracing::info!(number, "a season begins");
    unit.publish(WorldUpdate::Goals(GoalUpdate::Season { number, ends }));
    Ok(())
}

async fn close(unit: &mut Unit, number: i32) -> Result<()> {
    let sql = format!(
        "insert into titles (season, ranking, place, account, value)
         select $1, ranking, place, account, value from ({PLACES}) as places where place <= 3"
    );
    unit.db().execute(&sql, &[&number]).await?;
    unit.db().execute("update seasons set closed = $2 where number = $1", &[&number, &unit.now()]).await?;
    let sql = "select distinct account from standings order by account";
    let players: Vec<AccountId> = unit.db().query(sql, &[]).await?.iter().map(|row| row.get(0)).collect();
    let counted = [Ranking::Trade, Ranking::War, Ranking::Glory, Ranking::Builders].map(|ranking| ranking as i16);
    unit.db().execute("delete from standings where ranking = any($1)", &[&&counted[..]]).await?;
    unit.db().batch_execute("delete from trade_days; delete from victories").await?;

    let titles = titles_of(unit, number).await?;
    tracing::info!(number, players = players.len(), titles = titles.len(), "a season is over");
    for (account, glory) in rankings::glories(unit, &players).await? {
        unit.notify(account, Notice::Goals(GoalNotice::SeasonOver { number }));
        unit.publish_to(account, glory);
    }
    for title in &titles {
        let Title { season, ranking, place, account, .. } = *title;
        unit.notify(account, Notice::Goals(GoalNotice::Title { season, ranking, place }));
    }
    unit.publish(WorldUpdate::Goals(GoalUpdate::Titles(titles)));
    Ok(())
}

async fn titles_of(unit: &Unit, season: i32) -> Result<Vec<Title>> {
    titles(unit, "where t.season = $1 order by t.ranking, t.place", &[&season]).await
}

async fn titles(unit: &Unit, which: &str, args: &[&(dyn tokio_postgres::types::ToSql + Sync)]) -> Result<Vec<Title>> {
    let sql = format!(
        "select t.season, t.ranking, t.place, t.account, a.name, t.value
         from titles t join accounts a on a.id = t.account {which}"
    );
    let rows = unit.db().query(&unit.prepare(&sql).await?, args).await?;
    let title = |row: &tokio_postgres::Row| {
        Ok(Title {
            season: row.get(0),
            ranking: rankings::ranking(row, 1)?,
            place: row.get::<_, i16>(2).try_into()?,
            account: row.get(3),
            name: row.get(4),
            value: row.get(5),
        })
    };
    rows.iter().map(title).collect()
}

pub async fn hall_of_fame(unit: &Unit) -> Result<WorldUpdate> {
    let which = "order by t.season desc, t.ranking, t.place limit $1";
    Ok(WorldUpdate::Goals(GoalUpdate::HallOfFame(titles(unit, which, &[&MOST_TITLES]).await?)))
}

pub async fn snapshot(unit: &Unit) -> Result<Vec<WorldUpdate>> {
    // before the first run of the timer there is none
    let Some(Season { number, ends }) = current(unit).await? else { return Ok(Vec::new()) };
    let titles = titles_of(unit, number - 1).await?;
    Ok(vec![WorldUpdate::Goals(GoalUpdate::Season { number, ends }), WorldUpdate::Goals(GoalUpdate::Titles(titles))])
}
