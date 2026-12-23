//! Rome buys cheap and sells dear, and never much: a help for those who begin and the last resort when nobody sells. It is
//! the only source and the only end of denarii and goods, besides the cities. While the empire has few cities of players there
//! is hardly anybody to trade with, and Rome helps more.
//!
//! What a city asks for is taken from the quota at once, and what the city could not pay or deliver goes back to it.

use super::config::{millis, Quota, RomeConfig};
use super::crossing::{self, Crossing, Move, Purpose};
use super::goods::{self, Good, DENARII, GOODS};
use super::ledger::{self, Account, Posting};
use super::orders::side_of;
use super::shipments::{self, Departure};
use super::{config, governed, outside, places, resource_of};
use crate::empire::{Delivery, Unit};
use crate::goals::{self, Deed, Trade};
use anyhow::{Context, Result};
use claudius_protocol::{
    AccountId, CityId, Notice, ReplyValue, RequestError, Resource, RomeQuota, RomeUsed, Side, WorldUpdate,
};
use tokio_postgres::Row;

/// `cities` are those of players, here and below.
fn city_quota(rome: &RomeConfig, good: &Good, cities: i64) -> Quota {
    rome.quota(&rome.goods.get(good.name).copied().unwrap_or_default(), cities)
}

/// For the whole empire.
fn empire_quota(rome: &RomeConfig, good: &Good, cities: i64) -> Quota {
    let served = ((cities * i64::from(rome.cities_percent) + 99) / 100).max(rome.min_cities.into());
    let all = |quota: i32| (i64::from(quota) * served).min(i32::MAX.into()) as i32;
    let Quota { buys, sells } = city_quota(rome, good, cities);
    Quota { buys: all(buys), sells: all(sells) }
}

const COLUMNS: &str = "resource, renews, buys - bought, sells - sold, cities";

fn quota(row: &Row) -> Result<RomeQuota> {
    let resource = resource_of(row, 0)?;
    let good = goods::find(resource).context("a good that was removed")?;
    let rome = &config().rome;
    let (buys_at, sells_at) = rome.prices(good, row.get(4));
    let Quota { buys: city_buys, sells: city_sells } = city_quota(rome, good, row.get(4));
    let (renews, buys_left, sells_left) = (row.get(1), row.get(2), row.get(3));
    let (lowest_price, highest_price) = config().prices(good);
    Ok(RomeQuota {
        resource,
        buys_at,
        sells_at,
        buys_left,
        sells_left,
        renews,
        city_buys,
        city_sells,
        lowest_price,
        highest_price,
        hidden_above: sells_at,
    })
}

/// What everybody was told in this period: see [`RomeQuota::hidden_above`].
pub async fn hidden_above(unit: &Unit) -> Result<Vec<(Resource, i32)>> {
    let sql = format!("select {COLUMNS} from rome_quotas");
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[]).await?;
    rows.iter().map(quota).map(|quota| quota.map(|quota| (quota.resource, quota.hidden_above))).collect()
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
    let sql = "select count(*) from cities where neighbour = 0";
    let cities: i64 = unit.db().query_one(sql, &[]).await?.get(0);
    let (mut resources, mut buys, mut sells) = (Vec::new(), Vec::new(), Vec::new());
    for good in &GOODS {
        let quota = empire_quota(rome, good, cities);
        resources.push(i16::from(good.id));
        buys.push(quota.buys);
        sells.push(quota.sells);
    }
    unit.db().batch_execute("delete from rome_used; delete from rome_quotas").await?;
    let sql = format!(
        "insert into rome_quotas (resource, renews, buys, sells, cities)
         select r, $1, b, s, $5 from unnest($2::smallint[], $3::int[], $4::int[]) as u (r, b, s) returning {COLUMNS}"
    );
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&renews, &resources, &buys, &sells, &cities]).await?;
    for row in &rows {
        unit.publish(WorldUpdate::Rome(quota(row)?));
    }
    Ok(())
}

/// Takes loads from the quotas, or gives them back with a negative quantity. The caller has checked that there are enough.
async fn take(
    unit: &mut Unit,
    owner: Option<AccountId>,
    city: CityId,
    side: Side,
    resource: Resource,
    quantity: i32,
) -> Result<()> {
    let (bought, sold) = if side == Side::Sell { (quantity, 0) } else { (0, quantity) };
    let sql = "insert into rome_used (city, resource) values ($1, $2) on conflict do nothing";
    unit.db().execute(&unit.prepare(sql).await?, &[&city, &i16::from(resource)]).await?;
    let sql = "update rome_used set bought = bought + $3, sold = sold + $4 where city = $1 and resource = $2
               returning bought, sold";
    let used = unit.db().query_one(&unit.prepare(sql).await?, &[&city, &i16::from(resource), &bought, &sold]).await?;
    let sql = format!(
        "update rome_quotas set bought = bought + $2, sold = sold + $3 where resource = $1 returning {COLUMNS}"
    );
    let row = unit.db().query_one(&unit.prepare(&sql).await?, &[&i16::from(resource), &bought, &sold]).await?;
    unit.publish(WorldUpdate::Rome(quota(&row)?));
    if let Some(owner) = owner {
        let used = RomeUsed { city, resource, bought: used.get(0), sold: used.get(1), renews: row.get(1) };
        unit.publish_to(owner, WorldUpdate::RomeUsed(used));
    }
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
    let sql =
        "select q.renews, q.buys - q.bought, q.sells - q.sold, coalesce(u.bought, 0), coalesce(u.sold, 0), q.cities
               from rome_quotas q left join rome_used u on u.resource = q.resource and u.city = $2
               where q.resource = $1";
    let row = unit.db().query_one(&unit.prepare(sql).await?, &[&i16::from(resource), &city]).await?;
    let rome = &config().rome;
    let cities = row.get(5);
    let limit = city_quota(rome, good, cities);
    let (buys_at, sells_at) = rome.prices(good, cities);
    let (empire_left, city_left, unit_price): (i32, i32, i32) = match side {
        Side::Sell => (row.get(1), limit.buys - row.get::<_, i32>(3), buys_at),
        Side::Buy => (row.get(2), limit.sells - row.get::<_, i32>(4), sells_at),
    };
    // which one is in the way: waiting for others does not help who has used up his own part
    if quantity > empire_left.min(city_left) {
        let is_own = city_left <= empire_left;
        return Ok(Err(if is_own { RequestError::QuotaExceeded } else { RequestError::EmpireQuotaExceeded }));
    }
    take(unit, Some(account), city, side, resource, quantity).await?;
    let mut quantity = quantity;
    let outside = if side == Side::Sell { outside::take(unit, city, resource, quantity).await? } else { 0 };
    if outside > 0 {
        // Rome takes what waits outside of the walls first
        let id = unit.next_ref().await?;
        let operation = format!("trade {id} with Rome from outside");
        sell(unit, operation, city, Account::Transit(city), (resource, outside, unit_price)).await?;
        quantity -= outside;
        if quantity == 0 {
            return Ok(Ok(ReplyValue::Done));
        }
    }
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

/// Rome pays for loads that have just left this account of the city.
async fn sell(
    unit: &mut Unit,
    operation: String,
    city: CityId,
    from: Account,
    (resource, quantity, unit_price): (Resource, i32, i32),
) -> Result<()> {
    let denarii = i64::from(quantity) * i64::from(unit_price);
    let posting = Posting::new(operation).with(resource, quantity.into(), from, Account::Rome);
    ledger::post(unit, &[posting.with(DENARII, denarii, Account::Rome, Account::City(city))]).await?;
    let credits: Vec<Crossing> = Crossing::credits(city, denarii).collect();
    crossing::send(unit, &credits, Delivery::WhenAwake).await?;
    let trade = Trade { seller: Some(city), buyer: None, resource, quantity, unit_price };
    tell(unit, city, Side::Sell, trade).await
}

/// It counts as trade for the governor, and he hears about it.
async fn tell(unit: &mut Unit, city: CityId, side: Side, trade: Trade) -> Result<()> {
    let Some(owner) = places(unit, &[city]).await?.get(&city).map(|place| place.owner) else { return Ok(()) };
    let Trade { resource, quantity, unit_price, .. } = trade;
    unit.notify(owner, Notice::TradeDone { city, side, resource, quantity, unit_price });
    goals::on_deed(unit, Deed::Trades(&[trade])).await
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
    let places = places(unit, &[city]).await?;
    let owner = places.get(&city).map(|place| place.owner);
    if done < quantity {
        let sql = "select 1 from rome_quotas where resource = $1 and renews = $2";
        let is_same_period = unit.db().query_opt(&unit.prepare(sql).await?, &[&i16::from(resource), &renews]).await?;
        if is_same_period.is_some() {
            take(unit, owner, city, side, resource, done - quantity).await?;
        }
    }
    if done == 0 {
        if let Some(owner) = owner {
            let reason = if side == Side::Buy { RequestError::NoMoney } else { RequestError::NoGoods };
            unit.notify(owner, Notice::TradeFailed { city, side, resource, quantity, reason });
        }
    }
    let operation = format!("trade {id} with Rome");
    if side == Side::Sell {
        return match done {
            0 => Ok(()),
            _ => sell(unit, operation, city, Account::City(city), (resource, done, unit_price)).await,
        };
    }
    let denarii = i64::from(done) * i64::from(unit_price);
    // in case the simulation ever takes a part of the denarii
    let credits: Vec<Crossing> = Crossing::credits(city, i64::from(given) - denarii).collect();
    crossing::send(unit, &credits, Delivery::WhenAwake).await?;
    if done == 0 {
        return Ok(());
    }
    let posting = Posting::new(operation).with(DENARII, denarii, Account::City(city), Account::Rome);
    let posting = posting.with(resource, done.into(), Account::Rome, Account::Transit(city));
    ledger::post(unit, &[posting]).await?;
    tell(unit, city, side, Trade { seller: None, buyer: Some(city), resource, quantity: done, unit_price }).await?;
    let departure = Departure { origin: None, destination: city, resource, quantity: done };
    shipments::depart(unit, &[departure], &places).await
}

/// The same for everybody, and then what the cities of this player have used.
pub async fn snapshot(unit: &Unit, account: AccountId) -> Result<Vec<WorldUpdate>> {
    let sql = format!("select {COLUMNS} from rome_quotas order by resource");
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[]).await?;
    let mut updates = rows.iter().map(|row| Ok(WorldUpdate::Rome(quota(row)?))).collect::<Result<Vec<_>>>()?;
    let sql = "select u.city, u.resource, u.bought, u.sold, q.renews
               from rome_used u join cities c on c.id = u.city join rome_quotas q on q.resource = u.resource
               where c.owner = $1 order by u.city, u.resource";
    for row in unit.db().query(&unit.prepare(sql).await?, &[&account]).await? {
        let (city, resource) = (row.get(0), resource_of(&row, 1)?);
        let used = RomeUsed { city, resource, bought: row.get(2), sold: row.get(3), renews: row.get(4) };
        updates.push(WorldUpdate::RomeUsed(used));
    }
    Ok(updates)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn rome_is_always_a_bad_deal() {
        let config = super::super::EconomyConfig::default();
        for (good, cities) in GOODS.iter().flat_map(|good| [0, 1, 2, 5, 9, 10, 1000].map(|cities| (good, cities))) {
            let (buys_at, sells_at) = config.rome.prices(good, cities);
            let (lowest, highest) = config.prices(good);
            assert!(buys_at < good.price_paid && good.price < sells_at, "{}", good.name);
            assert!(lowest <= buys_at && sells_at < highest, "players can agree on something better: {}", good.name);
        }
    }

    #[test]
    fn the_quota_grows_with_the_empire() {
        let rome = RomeConfig::default();
        let iron = goods::find(10).unwrap();
        let one = city_quota(&rome, iron, 10).sells;
        let sells = |cities| empire_quota(&rome, iron, cities).sells;
        assert_eq!([sells(10), sells(16), sells(17), sells(100)], [4 * one, 4 * one, 5 * one, 25 * one]);
        let nothing = RomeConfig { goods: BTreeMap::new(), ..rome };
        assert_eq!(empire_quota(&nothing, iron, 100), Quota::default());
    }

    #[test]
    fn the_help_for_a_small_empire_has_no_cliff() {
        let rome = RomeConfig::default();
        for good in &GOODS {
            let terms = |cities| {
                let (Quota { buys, sells }, (buys_at, sells_at)) =
                    (city_quota(&rome, good, cities), rome.prices(good, cities));
                [buys, sells, buys_at, -sells_at]
            };
            assert_eq!(terms(0), terms(1));
            assert_eq!(terms(10), terms(1000));
            let part = |price: i32, percent: i32| price * percent / 100;
            assert_eq!(terms(10)[2..], [part(good.price_paid, 50), -part(good.price, 200)], "as in a large empire");
            for cities in 1..10 {
                for (before, after) in terms(cities).into_iter().zip(terms(cities + 1)) {
                    // one more city is never better for the others, and never takes much from them
                    let most = (terms(1)[0].max(before.abs()) + 5) / 6 + 1;
                    assert!((before - most..=before).contains(&after), "{}, {cities}: {before}, {after}", good.name);
                }
            }
        }
    }
}
