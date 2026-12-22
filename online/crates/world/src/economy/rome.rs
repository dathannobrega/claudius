//! Rome buys cheap and sells dear, and never much: a help for those who begin and the last resort when nobody sells. It is
//! the only source and the only end of denarii and goods, besides the cities.
//!
//! What a city asks for is taken from the quota at once, and what the city could not pay or deliver goes back to it.

use super::config::{millis, Quota, RomeConfig};
use super::crossing::{self, Crossing, Move, Purpose};
use super::goods::{self, Good, DENARII, GOODS};
use super::ledger::{self, Account, Posting};
use super::orders::side_of;
use super::shipments::{self, Departure};
use super::{config, governed, places, resource_of};
use crate::empire::{Delivery, Unit};
use anyhow::{Context, Result};
use claudius_protocol::{AccountId, CityId, Notice, ReplyValue, RequestError, Resource, RomeQuota, Side, WorldUpdate};
use tokio_postgres::Row;

fn part(price: i32, percent: i32) -> i32 {
    (i64::from(price) * i64::from(percent) / 100).clamp(1, i32::MAX.into()) as i32
}

/// What Rome pays for a load, and what it asks.
fn prices(rome: &RomeConfig, good: &Good) -> (i32, i32) {
    (part(good.price_paid, rome.buys_at_percent), part(good.price, rome.sells_at_percent))
}

fn city_quota(rome: &RomeConfig, good: &Good) -> Quota {
    rome.goods.get(good.name).copied().unwrap_or_default()
}

/// For the whole empire.
fn empire_quota(rome: &RomeConfig, good: &Good, cities: i64) -> Quota {
    let served = ((cities * i64::from(rome.cities_percent) + 99) / 100).max(rome.min_cities.into());
    let all = |quota: i32| (i64::from(quota) * served).min(i32::MAX.into()) as i32;
    let Quota { buys, sells } = city_quota(rome, good);
    Quota { buys: all(buys), sells: all(sells) }
}

const COLUMNS: &str = "resource, renews, buys - bought, sells - sold";

fn quota(row: &Row) -> Result<RomeQuota> {
    let resource = resource_of(row, 0)?;
    let (buys_at, sells_at) = prices(&config().rome, goods::find(resource).context("a good that was removed")?);
    Ok(RomeQuota { resource, buys_at, sells_at, buys_left: row.get(2), sells_left: row.get(3), renews: row.get(1) })
}

/// Begins the next period if the present one is over, or the first one.
pub async fn renew(unit: &mut Unit) -> Result<()> {
    let sql = "select 1 from rome_quotas where renews > $1 limit 1";
    if unit.db().query_opt(&unit.prepare(sql).await?, &[&unit.now()]).await?.is_some() {
        return Ok(());
    }
    let rome = &config().rome;
    let period = millis(rome.period);
    let renews = (unit.now() / period + 1) * period;
    let cities: i64 = unit.db().query_one("select count(*) from cities", &[]).await?.get(0);
    let (mut resources, mut buys, mut sells) = (Vec::new(), Vec::new(), Vec::new());
    for good in &GOODS {
        let quota = empire_quota(rome, good, cities);
        resources.push(i16::from(good.id));
        buys.push(quota.buys);
        sells.push(quota.sells);
    }
    unit.db().batch_execute("delete from rome_used; delete from rome_quotas").await?;
    let sql = format!(
        "insert into rome_quotas (resource, renews, buys, sells)
         select r, $1, b, s from unnest($2::smallint[], $3::int[], $4::int[]) as u (r, b, s) returning {COLUMNS}"
    );
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&renews, &resources, &buys, &sells]).await?;
    for row in &rows {
        unit.publish(WorldUpdate::Rome(quota(row)?));
    }
    Ok(())
}

/// Takes loads from the quotas, or gives them back with a negative quantity. The caller has checked that there are enough.
async fn take(unit: &mut Unit, city: CityId, side: Side, resource: Resource, quantity: i32) -> Result<()> {
    let (bought, sold) = if side == Side::Sell { (quantity, 0) } else { (0, quantity) };
    let sql = "insert into rome_used (city, resource) values ($1, $2) on conflict do nothing";
    unit.db().execute(&unit.prepare(sql).await?, &[&city, &i16::from(resource)]).await?;
    let sql = "update rome_used set bought = bought + $3, sold = sold + $4 where city = $1 and resource = $2";
    unit.db().execute(&unit.prepare(sql).await?, &[&city, &i16::from(resource), &bought, &sold]).await?;
    let sql = format!(
        "update rome_quotas set bought = bought + $2, sold = sold + $3 where resource = $1 returning {COLUMNS}"
    );
    let row = unit.db().query_one(&unit.prepare(&sql).await?, &[&i16::from(resource), &bought, &sold]).await?;
    unit.publish(WorldUpdate::Rome(quota(&row)?));
    Ok(())
}

/// `side` is what the city does.
pub async fn trade(
    unit: &mut Unit,
    account: AccountId,
    city: CityId,
    side: Side,
    resource: Resource,
    quantity: i32,
) -> Result<Result<ReplyValue, RequestError>> {
    if let Err(refusal) = governed(unit, account, city).await? {
        return Ok(Err(refusal));
    }
    let Some(good) = goods::find(resource).filter(|_| (1..=config().max_quantity).contains(&quantity)) else {
        return Ok(Err(RequestError::Invalid));
    };
    // the timer may not have noticed yet
    renew(unit).await?;
    let sql = "select q.renews, q.buys - q.bought, q.sells - q.sold, coalesce(u.bought, 0), coalesce(u.sold, 0)
               from rome_quotas q left join rome_used u on u.resource = q.resource and u.city = $2
               where q.resource = $1";
    let row = unit.db().query_one(&unit.prepare(sql).await?, &[&i16::from(resource), &city]).await?;
    let rome = &config().rome;
    let limit = city_quota(rome, good);
    let (buys_at, sells_at) = prices(rome, good);
    let (empire_left, city_left, unit_price): (i32, i32, i32) = match side {
        Side::Sell => (row.get(1), limit.buys - row.get::<_, i32>(3), buys_at),
        Side::Buy => (row.get(2), limit.sells - row.get::<_, i32>(4), sells_at),
    };
    if quantity > empire_left.min(city_left) {
        return Ok(Err(RequestError::QuotaExceeded));
    }
    take(unit, city, side, resource, quantity).await?;
    let sql = "insert into rome_trades (city, is_sell, resource, quantity, unit_price, renews)
               values ($1, $2, $3, $4, $5, $6) returning id";
    let is_sell = side == Side::Sell;
    let renews: i64 = row.get(0);
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 6] =
        [&city, &is_sell, &i16::from(resource), &quantity, &unit_price, &renews];
    let id: i64 = unit.db().query_one(&unit.prepare(sql).await?, &args).await?.get(0);
    let crossing = match side {
        Side::Sell => Crossing { city, what: Move::Export(Purpose::Rome(id), resource), amount: quantity },
        Side::Buy => Crossing { city, what: Move::Debit(Purpose::Rome(id)), amount: quantity * unit_price },
    };
    crossing::send(unit, &[crossing], Delivery::WakeUp).await?;
    Ok(Ok(ReplyValue::Done))
}

/// The city delivered its goods, or a part of them, or paid, or did not.
pub async fn on_answer(unit: &mut Unit, id: i64, asked: i32, given: i32) -> Result<()> {
    let sql = "delete from rome_trades where id = $1 returning city, is_sell, resource, quantity, unit_price, renews";
    let row = unit.db().query_opt(&unit.prepare(sql).await?, &[&id]).await?;
    let row = row.with_context(|| format!("the trade {id} with Rome was not waiting"))?;
    let (city, side, resource) = (row.get(0), side_of(row.get(1)), resource_of(&row, 2)?);
    let (quantity, unit_price, renews): (i32, i32, i64) = (row.get(3), row.get(4), row.get(5));
    let done = match side {
        Side::Sell => given,
        Side::Buy if given == asked => quantity,
        Side::Buy => 0,
    };
    if done < quantity {
        let sql = "select 1 from rome_quotas where resource = $1 and renews = $2";
        let is_same_period = unit.db().query_opt(&unit.prepare(sql).await?, &[&i16::from(resource), &renews]).await?;
        if is_same_period.is_some() {
            take(unit, city, side, resource, done - quantity).await?;
        }
    }
    let places = places(unit, &[city]).await?;
    let owner = places.get(&city).map(|place| place.owner);
    let denarii = i64::from(done) * i64::from(unit_price);
    // in case the simulation ever takes a part of the denarii
    let mut credit = if side == Side::Buy { i64::from(given) - denarii } else { 0 };
    if done == 0 {
        if let Some(owner) = owner {
            let reason = if side == Side::Buy { RequestError::NoMoney } else { RequestError::NoGoods };
            unit.notify(owner, Notice::TradeFailed { city, side, resource, quantity, reason });
        }
    } else {
        let posting = Posting::new(format!("trade {id} with Rome"));
        let posting = match side {
            Side::Sell => {
                credit = denarii;
                posting.with(resource, done.into(), Account::City(city), Account::Rome).with(
                    DENARII,
                    denarii,
                    Account::Rome,
                    Account::City(city),
                )
            }
            Side::Buy => posting.with(DENARII, denarii, Account::City(city), Account::Rome).with(
                resource,
                done.into(),
                Account::Rome,
                Account::Transit(city),
            ),
        };
        ledger::post(unit, &[posting]).await?;
        if let Some(owner) = owner {
            unit.notify(owner, Notice::TradeDone { city, side, resource, quantity: done, unit_price });
        }
    }
    let credits: Vec<Crossing> = Crossing::credits(city, credit).collect();
    crossing::send(unit, &credits, Delivery::WhenAwake).await?;
    if side == Side::Buy && done > 0 {
        let departure = Departure { origin: None, destination: city, resource, quantity: done };
        shipments::depart(unit, &[departure], &places).await?;
    }
    Ok(())
}

/// The same for everybody. What a city has left of its own part, only the refusals tell.
pub async fn snapshot(unit: &Unit) -> Result<Vec<WorldUpdate>> {
    let sql = format!("select {COLUMNS} from rome_quotas order by resource");
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[]).await?;
    rows.iter().map(|row| Ok(WorldUpdate::Rome(quota(row)?))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn rome_is_always_a_bad_deal() {
        let config = super::super::EconomyConfig::default();
        for good in &GOODS {
            let (buys_at, sells_at) = prices(&config.rome, good);
            let (lowest, highest) = config.prices(good);
            assert!(buys_at < good.price_paid && good.price < sells_at, "{}", good.name);
            assert!(lowest <= buys_at && sells_at < highest, "players can agree on something better: {}", good.name);
        }
    }

    #[test]
    fn the_quota_grows_with_the_empire() {
        let rome = RomeConfig::default();
        let iron = goods::find(10).unwrap();
        let one = city_quota(&rome, iron).sells;
        let sells = |cities| empire_quota(&rome, iron, cities).sells;
        assert_eq!([sells(0), sells(16), sells(17), sells(100)], [4 * one, 4 * one, 5 * one, 25 * one]);
        let nothing = RomeConfig { goods: BTreeMap::new(), ..rome };
        assert_eq!(empire_quota(&nothing, iron, 100), Quota::default());
    }
}
