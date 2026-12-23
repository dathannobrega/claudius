//! What they ask and pay. After each period the prices of a good go a part of the way to those that its trade deserves: what
//! was sold out gets dearer, and what they were offered too much of gets cheaper. Some news move them too, and everybody hears
//! those before they do.

use super::{config, trade, PricesConfig};
use crate::economy::{self, Good, Quota, GOODS};
use crate::empire::Unit;
use anyhow::Result;
use claudius_protocol::{Millis, News, Price, PricePoint, Resource, Side, WorldUpdate};
use std::collections::BTreeMap;
use tokio_postgres::Row;

const DAY: Millis = 24 * 3_600_000;
/// Of the graph. More of them would not fit in it.
const HISTORY_POINTS: i64 = 56;

/// Of one good, in percent of what the traders of the original game ask.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    pub sells_at: f64,
    pub buys_at: f64,
    /// Of the usual price: what the news do to it.
    pub percent: i32,
}

pub type Levels = BTreeMap<Resource, Level>;

impl Level {
    pub fn first() -> Level {
        let config = config();
        Level { sells_at: config.sells_at_percent.into(), buys_at: config.buys_at_percent.into(), percent: 100 }
    }

    /// Of each third of the loads, the best one for the player first.
    pub fn steps(&self, config: &PricesConfig, good: &Good, side: Side) -> [i32; 3] {
        let at = |percent: f64| good.at((percent * f64::from(self.percent) / 100.0).round() as i32);
        match side {
            Side::Sell => {
                config.sells_steps.map(|step| at(self.sells_at + f64::from(step)).min(good.at(config.highest)))
            }
            Side::Buy => config.buys_steps.map(|step| at(self.buys_at - f64::from(step))),
        }
    }

    /// After a period in which this part of what they offered was taken, from 0 to 1.
    pub fn next(&self, config: &PricesConfig, sold: f64, bought: f64) -> Level {
        let between = |idle: i32, busy: i32, part: f64| f64::from(idle) + f64::from(busy - idle) * part.clamp(0.0, 1.0);
        let go = |from: f64, to: f64| from + (to - from) * f64::from(config.speed) / 100.0;
        Level {
            sells_at: go(self.sells_at, between(config.sells_at_least, config.sells_at_most, sold)),
            buys_at: go(self.buys_at, between(config.buys_at_most, config.buys_at_least, bought)),
            percent: self.percent,
        }
    }
}

fn period() -> Millis {
    config().period.as_millis() as Millis
}

pub async fn load(unit: &Unit) -> Result<Levels> {
    let sql = "select p.resource, p.sells_at, p.buys_at,
                   coalesce((select n.percent from news n where n.resource = p.resource and n.starts <= $1 and n.ends > $1
                             order by n.id desc limit 1), 100)
               from neighbour_prices p";
    let level = |row: &Row| Level { sells_at: row.get(1), buys_at: row.get(2), percent: row.get(3) };
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&unit.now()]).await?;
    Ok(rows.iter().map(|row| (row.get::<_, i16>(0) as Resource, level(row))).collect())
}

/// Begins the next period if the present one is over, or the first one. From then on they offer everything at the new prices.
pub async fn turn(unit: &mut Unit) -> Result<()> {
    let now = unit.now();
    let sql = "select p.resource, p.sells_at, p.buys_at, p.sells, p.buys,
                   coalesce(sum(o.remaining) filter (where o.is_sell), 0)::int,
                   coalesce(sum(o.remaining) filter (where not o.is_sell), 0)::int
               from neighbour_prices p
               left join orders o on o.resource = p.resource and o.is_open
                   and o.city in (select id from cities where neighbour > 0)
               group by p.resource";
    let taken = |offered: i32, left: i32| if offered > 0 { 1.0 - f64::from(left) / f64::from(offered) } else { 0.0 };
    let mut levels = Levels::new();
    for row in unit.db().query(&unit.prepare(sql).await?, &[]).await? {
        let level = Level { sells_at: row.get(1), buys_at: row.get(2), percent: 100 };
        let (sold, bought) = (taken(row.get(3), row.get(5)), taken(row.get(4), row.get(6)));
        levels.insert(row.get::<_, i16>(0) as Resource, level.next(&config().prices, sold, bought));
    }

    let traders = trade::traders(unit).await?;
    let renews = (now / period() + 1) * period();
    let (mut ids, mut sells_at, mut buys_at, mut sells, mut buys) = (vec![], vec![], vec![], vec![], vec![]);
    for good in GOODS.iter().filter(|good| config().goods.contains_key(good.name)) {
        let level = levels.entry(good.id).or_insert_with(Level::first);
        let offered = trade::offered(&traders, good);
        ids.push(i16::from(good.id));
        sells_at.push(level.sells_at);
        buys_at.push(level.buys_at);
        sells.push(offered.sells);
        buys.push(offered.buys);
    }
    let sql = "insert into neighbour_prices (resource, sells_at, buys_at, sells, buys, renews)
               select r, s, b, ns, nb, $1 from unnest($2::smallint[], $3::float8[], $4::float8[], $5::int[], $6::int[])
                   as u (r, s, b, ns, nb)
               on conflict (resource) do update set sells_at = excluded.sells_at, buys_at = excluded.buys_at,
                   sells = excluded.sells, buys = excluded.buys, renews = excluded.renews";
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 6] = [&renews, &ids, &sells_at, &buys_at, &sells, &buys];
    unit.db().execute(&unit.prepare(sql).await?, &args).await?;
    unit.db().execute(&unit.prepare("delete from neighbour_prices where resource <> all($1)").await?, &[&ids]).await?;

    hear(unit).await?;
    write(unit).await?;
    // all at once: while some of them had the old prices others would trade with them
    let sql = "select id from cities where neighbour > 0";
    let cities: Vec<i64> = unit.db().query(sql, &[]).await?.iter().map(|row| row.get(0)).collect();
    economy::withdraw_offers(unit, &cities).await?;
    // but those that have not settled yet wait for their time. In a realm of an older version each one has a time of its own
    let settling = config().settling.as_millis() as Millis;
    let sql = "update neighbours set renews = $1 where renews <= $1 or settled + $2 <= $1";
    unit.db().execute(&unit.prepare(sql).await?, &[&now, &settling]).await?;
    Ok(())
}

/// What the news said is over, and maybe there are others.
async fn hear(unit: &mut Unit) -> Result<()> {
    let now = unit.now();
    let old = unit.db().query(&unit.prepare("delete from news where ends <= $1 returning id").await?, &[&now]).await?;
    for row in old {
        unit.publish(WorldUpdate::NewsGone(row.get(0)));
    }
    let config = &config().prices.news;
    let sql = "select random() * 100 < $1::float8 and not exists (select 1 from news), random()";
    let row = unit.db().query_one(&unit.prepare(sql).await?, &[&f64::from(config.chance)]).await?;
    if !row.get::<_, bool>(0) {
        return Ok(());
    }
    // the same chance for each good that they trade, and for both kinds of news
    let traders = trade::traders(unit).await?;
    let is_traded = |good: &&Good| trade::offered(&traders, good) != Quota::default();
    let goods: Vec<&Good> = GOODS.iter().filter(is_traded).collect();
    if goods.is_empty() {
        return Ok(());
    }
    let which = (row.get::<_, f64>(1) * goods.len() as f64 * 2.0) as usize;
    let good = goods[(which / 2).min(goods.len() - 1)];
    let percent = match which % 2 {
        0 => config.glut,
        _ if (1..=5).contains(&good.id) => config.shortage_of_food,
        _ => config.shortage,
    };
    announce(unit, good.id, percent).await
}

/// It begins some periods later, with the new prices of everything else.
pub async fn announce(unit: &mut Unit, resource: Resource, percent: i32) -> Result<()> {
    let config = &config().prices.news;
    let starts = (unit.now() / period() + config.warning) * period();
    let ends = starts + config.duration * period();
    let sql = "insert into news (resource, percent, starts, ends) values ($1, $2, $3, $4) returning id";
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 4] = [&i16::from(resource), &percent, &starts, &ends];
    let id = unit.db().query_one(&unit.prepare(sql).await?, &args).await?.get(0);
    tracing::info!(resource, percent, starts, ends, "news of the market");
    unit.publish(WorldUpdate::News(News { id, resource, percent, starts, ends }));
    Ok(())
}

/// Everybody sees the new prices, and the graph remembers them.
async fn write(unit: &mut Unit) -> Result<()> {
    let (now, traders) = (unit.now(), trade::traders(unit).await?);
    let (mut ids, mut asks, mut bids) = (Vec::new(), Vec::new(), Vec::new());
    for (resource, level) in load(unit).await? {
        let Some(good) = GOODS.iter().find(|good| good.id == resource) else { continue };
        let offered = trade::offered(&traders, good);
        let best = |side, loads| if loads > 0 { level.steps(&config().prices, good, side)[0] } else { 0 };
        ids.push(i16::from(resource));
        asks.push(best(Side::Sell, offered.sells));
        bids.push(best(Side::Buy, offered.buys));
    }
    let sql = "insert into price_history (resource, at, sells_at, buys_at)
               select r, $1, s, b from unnest($2::smallint[], $3::int[], $4::int[]) as u (r, s, b)
               on conflict (resource, at) do update set sells_at = excluded.sells_at, buys_at = excluded.buys_at";
    unit.db().execute(&unit.prepare(sql).await?, &[&now, &ids, &asks, &bids]).await?;
    let oldest = now - config().prices.history_days * DAY;
    unit.db().execute(&unit.prepare("delete from price_history where at < $1").await?, &[&oldest]).await?;
    for ((resource, sells_at), buys_at) in ids.into_iter().zip(asks).zip(bids) {
        let point = PricePoint { at: now, sells_at, buys_at };
        unit.publish(WorldUpdate::Price(Price { resource: resource as Resource, points: vec![point] }));
    }
    Ok(())
}

/// The graph of each good, with the present price at its end, and the news. The same for everybody.
pub async fn snapshot(unit: &Unit) -> Result<Vec<WorldUpdate>> {
    let step = (config().prices.history_days * DAY / HISTORY_POINTS).max(1);
    // one of each part of the graph, and always the last one
    let sql = "select distinct on (resource, slice) resource, at, sells_at, buys_at
               from (select *, ($1 - at) / $2 as slice from price_history where at <= $1) h
               order by resource, slice desc, at desc";
    let mut prices: BTreeMap<Resource, Vec<PricePoint>> = BTreeMap::new();
    for row in unit.db().query(&unit.prepare(sql).await?, &[&unit.now(), &step]).await? {
        let point = PricePoint { at: row.get(1), sells_at: row.get(2), buys_at: row.get(3) };
        prices.entry(row.get::<_, i16>(0) as Resource).or_default().push(point);
    }
    let prices = prices.into_iter().map(|(resource, points)| WorldUpdate::Price(Price { resource, points }));
    let sql = "select id, resource, percent, starts, ends from news where ends > $1 order by id";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&unit.now()]).await?;
    let news = rows.iter().map(|row| {
        WorldUpdate::News(News {
            id: row.get(0),
            resource: row.get::<_, i16>(1) as Resource,
            percent: row.get(2),
            starts: row.get(3),
            ends: row.get(4),
        })
    });
    Ok(prices.chain(news).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(mut level: Level, periods: usize, sold: f64, bought: f64) -> Level {
        for _ in 0..periods {
            level = level.next(&PricesConfig::default(), sold, bought);
        }
        level
    }

    #[test]
    fn what_everybody_wants_gets_dear() {
        let config = PricesConfig::default();
        let first = Level { sells_at: 125.0, buys_at: 90.0, percent: 100 };
        let is_near = |level: Level, sells_at: f64, buys_at: f64| {
            assert!((level.sells_at - sells_at).abs() < 0.5 && (level.buys_at - buys_at).abs() < 0.5, "{level:?}");
        };
        is_near(after(first, 30, 0.0, 0.0), 112.0, 106.0);
        is_near(after(first, 30, 1.0, 1.0), 160.0, 80.0);
        is_near(after(first, 30, 0.5, 0.5), 136.0, 93.0);
        // the first period goes a quarter of the way
        is_near(first.next(&config, 1.0, 0.0), 133.75, 94.0);
    }

    #[test]
    fn they_never_pay_as_much_as_they_ask() {
        let config = PricesConfig::default();
        let news = [config.news.glut, 100, config.news.shortage_of_food, config.news.shortage];
        for (good, percent) in GOODS.iter().flat_map(|good| news.map(|percent| (good, percent))) {
            let dearest = Level { sells_at: 112.0, buys_at: 106.0, percent };
            let [asks, second, third] = dearest.steps(&config, good, Side::Sell);
            let pays = dearest.steps(&config, good, Side::Buy);
            assert!(pays[0] < asks, "{} at {percent} %", good.name);
            assert!(asks < second && second < third && pays[0] > pays[1] && pays[1] > pays[2] && pays[2] > 0);
            let most = Level { sells_at: 160.0, buys_at: 80.0, percent }.steps(&config, good, Side::Sell);
            assert!(most[2] <= good.at(config.highest));
        }
    }

    #[test]
    fn a_large_order_pays_more_for_each_load() {
        let config = PricesConfig::default();
        let timber = GOODS.iter().find(|good| good.id == 7).unwrap();
        let level = Level { sells_at: 112.0, buys_at: 106.0, percent: 100 };
        assert_eq!(level.steps(&config, timber, Side::Sell), [56, 61, 71]);
        assert_eq!(level.steps(&config, timber, Side::Buy), [53, 50, 45]);
    }
}
