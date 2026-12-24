//! The orders of a city that the server governs. They are like any other, but nobody has to ask the city for what they need:
//! its account of the ledger gives it, and goes as far below 0 as it has to.

use super::config;
use super::config::millis;
use super::goods::DENARII;
use super::ledger::{self, Account, Posting};
use super::orders::{self, Incoming};
use crate::empire::Unit;
use anyhow::Result;
use claudius_protocol::{CityId, Order, Resource, Side, WorldUpdate};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Offer {
    pub side: Side,
    pub resource: Resource,
    pub quantity: i32,
    pub unit_price: i32,
}

/// The city has these orders from now on, and no others.
pub async fn offer(unit: &mut Unit, city: CityId, offers: &[Offer]) -> Result<()> {
    withdraw(unit, &[city]).await?;
    let sides: Vec<bool> = offers.iter().map(|offer| offer.side == Side::Sell).collect();
    let resources: Vec<i16> = offers.iter().map(|offer| offer.resource.into()).collect();
    let quantities: Vec<i32> = offers.iter().map(|offer| offer.quantity).collect();
    let prices: Vec<i32> = offers.iter().map(|offer| offer.unit_price).collect();
    // hardly ever somebody waits for one of them. The others enter the market together
    let sql = format!(
        "insert into orders (city, is_sell, resource, remaining, unit_price, placed, is_open, expires)
         select $1, u.is_sell, u.resource, u.quantity, u.price, $2, not is_wanted, case when not is_wanted then $3::bigint end
         from (select u.*, exists (select 1 from orders w where w.resource = u.resource and w.is_open
                       and w.is_sell <> u.is_sell and w.city <> $1
                       and case when u.is_sell then w.unit_price >= u.price else w.unit_price <= u.price end) as is_wanted
               from unnest($4::bool[], $5::smallint[], $6::int[], $7::int[]) with ordinality
                   as u (is_sell, resource, quantity, price, n)) u
         order by n returning {}, is_open",
        orders::COLUMNS
    );
    let expires = unit.now() + millis(config().order_lifetime);
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 7] =
        [&city, &unit.now(), &expires, &sides, &resources, &quantities, &prices];
    let rows = unit.db().query(&unit.prepare(&sql).await?, &args).await?;
    let (mut waiting, mut wanted, mut postings) = (Vec::new(), Vec::new(), Vec::new());
    for row in &rows {
        let order = orders::order(row)?;
        if row.get(6) {
            postings.push(entering(&order));
            waiting.push(order);
        } else {
            wanted.push(order);
        }
    }
    ledger::post(unit, &postings).await?;
    for order in waiting {
        unit.publish(WorldUpdate::Order(order));
    }
    for order in wanted {
        let posting = entering(&order);
        orders::enter(unit, Incoming { order, by_rule: false, is_new: true }, posting).await?;
    }
    Ok(())
}

/// The city gives what the order needs.
fn entering(order: &Order) -> Posting {
    let posting = Posting::new(format!("order {}", order.id));
    let (commodity, amount, held) = held(order);
    posting.with(commodity, amount, Account::City(order.city), held)
}

/// What the market holds for an order.
fn held(order: &Order) -> (Resource, i64, Account) {
    match order.side {
        Side::Sell => (order.resource, order.remaining.into(), Account::Market(order.city)),
        Side::Buy => (DENARII, i64::from(order.remaining) * i64::from(order.unit_price), Account::Escrow(order.city)),
    }
}

/// All that these cities offer disappears. Nothing has to travel back to them.
pub async fn withdraw(unit: &mut Unit, cities: &[CityId]) -> Result<()> {
    let sql = format!("delete from orders where city = any($1) and is_open returning {}", orders::COLUMNS);
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&cities]).await?;
    let orders = rows.iter().map(orders::order).collect::<Result<Vec<Order>>>()?;
    let postings: Vec<Posting> = (orders.iter())
        .map(|order| {
            let (commodity, amount, held) = held(order);
            let posting = Posting::new(format!("order {} is withdrawn", order.id));
            posting.with(commodity, amount, held, Account::City(order.city))
        })
        .collect();
    if !postings.is_empty() {
        ledger::post(unit, &postings).await?;
    }
    for order in orders {
        unit.publish(WorldUpdate::OrderGone(order.id));
    }
    Ok(())
}
