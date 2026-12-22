//! The orders of a city that the server governs. They are like any other, but nobody has to ask the city for what they need:
//! its account of the ledger gives it, and goes as far below 0 as it has to.

use super::config::millis;
use super::goods::DENARII;
use super::ledger::{self, Account, Posting};
use super::{config, orders};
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

impl Offer {
    fn is_of(&self, order: &Order) -> bool {
        (self.side, self.resource, self.unit_price) == (order.side, order.resource, order.unit_price)
    }

    /// The city gives what `quantity` loads need.
    fn posting(&self, operation: String, city: CityId, quantity: i32) -> Posting {
        let quantity = i64::from(quantity);
        let posting = Posting::new(operation);
        match self.side {
            Side::Sell => posting.with(self.resource, quantity, Account::City(city), Account::Market(city)),
            Side::Buy => {
                let denarii = quantity * i64::from(self.unit_price);
                posting.with(DENARII, denarii, Account::City(city), Account::Escrow(city))
            }
        }
    }
}

/// From now on the city has these orders and no others, each of them with at least so many loads.
pub async fn keep(unit: &mut Unit, city: CityId, offers: &[Offer]) -> Result<()> {
    let sql = format!("select {} from orders where city = $1 and is_open order by id", orders::COLUMNS);
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&city]).await?;
    let current = rows.iter().map(orders::order).collect::<Result<Vec<_>>>()?;
    let (mut kept, unwanted): (Vec<Order>, Vec<Order>) =
        current.into_iter().partition(|order| offers.iter().any(|offer| offer.is_of(order)));
    orders::close(unit, &unwanted).await?;
    for order in unwanted {
        unit.publish(WorldUpdate::OrderGone(order.id));
    }

    // whoever would have traded with one that is still there has already done it, so more of the same changes nothing for him
    let reference = unit.next_ref().await?;
    let mut postings = Vec::new();
    for order in &mut kept {
        let offer = offers.iter().find(|offer| offer.is_of(order)).expect("one of those above");
        let more = offer.quantity - order.remaining;
        if more > 0 {
            postings.push(offer.posting(format!("offer {} grows {reference}", order.id), city, more));
            order.remaining = offer.quantity;
            unit.publish(WorldUpdate::Order(order.clone()));
        }
    }
    ledger::post(unit, &postings).await?;
    let ids: Vec<i64> = kept.iter().map(|order| order.id).collect();
    let quantities: Vec<i32> = kept.iter().map(|order| order.remaining).collect();
    let expires = unit.now() + millis(config().order_lifetime);
    let sql = "update orders o set remaining = u.q, expires = $3
               from unnest($1::bigint[], $2::int[]) as u (id, q) where o.id = u.id";
    unit.db().execute(&unit.prepare(sql).await?, &[&ids, &quantities, &expires]).await?;

    for offer in offers.iter().filter(|offer| !kept.iter().any(|order| offer.is_of(order))) {
        let sql = format!(
            "insert into orders (city, is_sell, resource, remaining, unit_price, placed) values ($1, $2, $3, $4, $5, $6)
             returning {}",
            orders::COLUMNS
        );
        let is_sell = offer.side == Side::Sell;
        let args: [&(dyn tokio_postgres::types::ToSql + Sync); 6] =
            [&city, &is_sell, &i16::from(offer.resource), &offer.quantity, &offer.unit_price, &unit.now()];
        let order = orders::order(&unit.db().query_one(&unit.prepare(&sql).await?, &args).await?)?;
        let posting = offer.posting(format!("order {}", order.id), city, offer.quantity);
        orders::enter(unit, order, posting, true).await?;
    }
    Ok(())
}
