//! Who is the first in what. The people and the culture are how the cities are, and the rest is counted in each season.

use super::{config, Trade};
use crate::economy;
use crate::empire::Unit;
use crate::war;
use anyhow::{Context, Result};
use claudius_protocol::{AccountId, CityId, GoalUpdate, Millis, Ranking, Standing, WorldUpdate};
use std::collections::BTreeMap;
use tokio_postgres::Row;

const DAY: Millis = 24 * 3_600_000;
/// Of each ranking, for everybody.
const TOP: i32 = 10;

/// The places of everybody: of two with the same value the first is the one who had it before.
pub const PLACES: &str = "select s.ranking, s.account, a.name, s.value, row_number() over
                              (partition by s.ranking order by s.value desc, s.since, s.account)::int as place
                          from standings s join accounts a on a.id = s.account where s.value > 0 and not a.banned";

pub fn ranking(row: &Row, column: usize) -> Result<Ranking> {
    let ranking: i16 = row.get(column);
    Ranking::ALL.get(ranking as usize).copied().with_context(|| format!("ranking {ranking}"))
}

async fn add(unit: &Unit, ranking: Ranking, points: &BTreeMap<AccountId, i64>) -> Result<()> {
    let (accounts, points): (Vec<AccountId>, Vec<i64>) = points.iter().filter(|(_, points)| **points > 0).unzip();
    if accounts.is_empty() {
        return Ok(());
    }
    let sql = "insert into standings (account, ranking, value, since)
               select account, $3, points, $4 from unnest($1::bigint[], $2::bigint[]) as u (account, points)
               on conflict (ranking, account) do update set value = standings.value + excluded.value,
                   since = excluded.since";
    unit.db().execute(&unit.prepare(sql).await?, &[&accounts, &points, &(ranking as i16), &unit.now()]).await?;
    Ok(())
}

pub async fn add_glory(unit: &mut Unit, account: AccountId, glory: i32) -> Result<()> {
    add(unit, Ranking::Glory, &BTreeMap::from([(account, glory.into())])).await?;
    let update = self::glory(unit, account).await?;
    unit.publish_to(account, update);
    Ok(())
}

pub async fn on_built(unit: &Unit, account: AccountId, denarii: i64) -> Result<()> {
    add(unit, Ranking::Builders, &BTreeMap::from([(account, denarii)])).await
}

/// The cities of this governor may have changed.
pub async fn on_month(unit: &Unit, account: AccountId) -> Result<()> {
    let sql = "with cities as (
                   select sum(g.population)::bigint as people, max(g.culture + g.prosperity)::bigint as culture
                   from goal_cities g join cities c on c.id = g.city where c.owner = $1 and c.neighbour = 0),
               now as (select $2::smallint as ranking, people as value from cities
                       union all select $3::smallint, culture from cities)
               insert into standings (account, ranking, value, since)
               select $1, ranking, coalesce(value, 0), $4 from now
               on conflict (ranking, account) do update set value = excluded.value, since = excluded.since
                   where standings.value <> excluded.value";
    let (people, culture) = (Ranking::People as i16, Ranking::Culture as i16);
    unit.db().execute(&unit.prepare(sql).await?, &[&account, &people, &culture, &unit.now()]).await?;
    Ok(())
}

/// One side of a trade or of a siege.
#[derive(Clone, Copy, Debug)]
pub struct Side {
    pub city: CityId,
    pub owner: AccountId,
    pub population: i32,
    pub is_neighbour: bool,
}

fn part(whole: f64, other: &Side) -> f64 {
    if other.is_neighbour {
        whole * f64::from(config().rankings.neighbour_percent) / 100.0
    } else {
        whole
    }
}

/// The governors of both sides have traded with each other.
pub async fn on_trades(unit: &Unit, trades: &[([&Side; 2], Trade)]) -> Result<()> {
    let most = config().rankings.pair_denarii;
    let mut pairs: BTreeMap<(CityId, CityId), ([&Side; 2], i64)> = BTreeMap::new();
    for (sides, trade) in trades {
        // whoever pays too much does not trade more
        let price = economy::price(trade.resource).map_or(trade.unit_price, |price| price.min(trade.unit_price));
        let [one, other] = sides.map(|side| side.city);
        let (_, denarii) = pairs.entry((one.min(other), one.max(other))).or_insert((*sides, 0));
        *denarii = (*denarii + i64::from(trade.quantity) * i64::from(price)).clamp(0, most);
    }
    if pairs.is_empty() {
        return Ok(());
    }
    let (ones, others): (Vec<CityId>, Vec<CityId>) = pairs.keys().copied().unzip();
    let denarii: Vec<i64> = pairs.values().map(|(_, denarii)| *denarii).collect();
    let day = (unit.now() / DAY) as i32;
    let sql = "with new as (select * from unnest($1::bigint[], $2::bigint[], $3::bigint[]) as u (one, other, denarii)),
               after as (
                   insert into trade_days (one, other, day, denarii) select one, other, $4, denarii from new
                   on conflict (one, other, day) do update
                       set denarii = greatest(least(trade_days.denarii + excluded.denarii, $5), trade_days.denarii)
                   returning one, other, denarii)
               select one, other, denarii - coalesce((select b.denarii from trade_days b
                   where b.one = after.one and b.other = after.other and b.day = $4), 0) from after";
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 5] = [&ones, &others, &denarii, &day, &most];
    let mut points: BTreeMap<AccountId, i64> = BTreeMap::new();
    for row in unit.db().query(&unit.prepare(sql).await?, &args).await? {
        let ([one, other], _) = pairs[&(row.get(0), row.get(1))];
        let counted = row.get::<_, i64>(2) as f64;
        for (side, with) in [(one, other), (other, one)] {
            if !side.is_neighbour {
                *points.entry(side.owner).or_default() += part(counted, with) as i64;
            }
        }
    }
    add(unit, Ranking::Trade, &points).await
}

/// What the winner of a siege did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Victory {
    Conquest,
    Defence,
    /// It helped somebody else to defend himself.
    Help,
}

pub async fn on_victory(unit: &Unit, winner: &Side, loser: &Side, victory: Victory) -> Result<()> {
    if winner.is_neighbour {
        return Ok(());
    }
    let sql = "insert into victories (winner, loser, times) values ($1, $2, 1)
               on conflict (winner, loser) do update set times = victories.times + 1 returning times - 1";
    let before: i32 = unit.db().query_one(&unit.prepare(sql).await?, &[&winner.owner, &loser.city]).await?.get(0);
    let rules = &config().rankings;
    let whole = match victory {
        Victory::Conquest => f64::from(rules.conquest),
        Victory::Defence => f64::from(rules.defence),
        Victory::Help => f64::from(rules.defence) * f64::from(rules.help_percent) / 100.0,
    };
    let points = whole
        * war::merit(winner.population, loser.population, 0)
        * (f64::from(rules.repeated_percent) / 100.0).powi(before.min(100));
    let points = part(points, loser).round() as i64;
    add(unit, Ranking::War, &BTreeMap::from([(winner.owner, points)])).await
}

pub async fn glory(unit: &Unit, account: AccountId) -> Result<WorldUpdate> {
    let (_, glory) = glories(unit, &[account]).await?.pop().context("one for each account")?;
    Ok(glory)
}

/// Of the season and of always, of each of these governors.
pub async fn glories(unit: &Unit, accounts: &[AccountId]) -> Result<Vec<(AccountId, WorldUpdate)>> {
    let sql = "select a.id, coalesce((select value from standings where account = a.id and ranking = $2), 0),
                   (select coalesce(sum(r.glory), 0)::bigint from cities c join goal_requests r on r.city = c.id
                    where c.owner = a.id and r.state = 1)
                   + (select coalesce(sum(g.glory), 0)::bigint from work_gifts g where g.account = a.id)
               from unnest($1::bigint[]) as a (id)";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&accounts, &(Ranking::Glory as i16)]).await?;
    let glory = |row: &Row| {
        let glory = GoalUpdate::Glory { season: row.get(1), total: row.get(2) };
        (row.get(0), WorldUpdate::Goals(glory))
    };
    Ok(rows.iter().map(glory).collect())
}

/// Every ranking, as this governor sees it.
pub async fn all(unit: &Unit, account: AccountId) -> Result<Vec<WorldUpdate>> {
    let sql = format!(
        "with places as ({PLACES})
         select ranking, account, name, value, place from places where place <= $1 or account = $2
         order by ranking, place"
    );
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&TOP, &account]).await?;
    let mut rankings = Ranking::ALL.map(|ranking| (ranking, Vec::new(), 0, 0));
    for row in &rows {
        let (_, top, own_place, own_value) = &mut rankings[ranking(row, 0)? as usize];
        let (standing, place) = (Standing { account: row.get(1), name: row.get(2), value: row.get(3) }, row.get(4));
        if standing.account == account {
            (*own_place, *own_value) = (place, standing.value);
        }
        if place <= TOP {
            top.push(standing);
        }
    }
    let update = |(ranking, top, place, value)| GoalUpdate::Ranking { ranking, top, place, value };
    Ok(rankings.into_iter().map(|ranking| WorldUpdate::Goals(update(ranking))).collect())
}
