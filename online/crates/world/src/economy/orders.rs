//! The market. The best price goes first, and among equals the order that was placed first. The price is that of the order
//! that was waiting; a buyer who offered more gets the difference back at once.
//!
//! With a city of the server the price is always its own: a governor who left an order in the market gets what he would have
//! got if he had waited for the offer.
//!
//! An order enters the market when its city has given the goods or the denarii, so whatever is in the market can be
//! fulfilled. A city never trades with itself: its own orders are skipped.

use super::config::millis;
use super::crossing::{self, Crossing, Move, Purpose};
use super::goods::{self, DENARII};
use super::ledger::{self, Account, Posting};
use super::shipments::{self, Departure};
use super::{config, governed, outside, places, resource_of, rome, rules, Places};
use crate::empire::{Delivery, Unit};
use crate::goals::{self, Deed, Trade};
use anyhow::{Context, Result};
use claudius_protocol::{
    AccountId, CityId, LastTrade, Notice, Order, OrderId, ReplyValue, RequestError, Resource, RuleUpdate, Side,
    WorldUpdate,
};
use std::collections::BTreeMap;
use tokio_postgres::Row;

/// Of one unit.
const MAX_EXPIRED: i64 = 50;

pub const COLUMNS: &str = "id, city, is_sell, resource, remaining, unit_price";

pub fn side_of(is_sell: bool) -> Side {
    if is_sell {
        Side::Sell
    } else {
        Side::Buy
    }
}

pub fn order(row: &Row) -> Result<Order> {
    Ok(Order {
        id: row.get(0),
        city: row.get(1),
        side: side_of(row.get(2)),
        resource: resource_of(row, 3)?,
        remaining: row.get(4),
        unit_price: row.get(5),
    })
}

/// Denarii held for a buy order.
fn worth(order: &Order) -> i64 {
    i64::from(order.remaining) * i64::from(order.unit_price)
}

/// What enters the market.
pub struct Incoming {
    pub order: Order,
    /// A rule of the city placed it. Its governor does not know it yet, and is not told about its trades.
    pub by_rule: bool,
    /// Otherwise it was already there, and everybody knows it.
    pub is_new: bool,
}

pub async fn place(
    unit: &mut Unit,
    account: AccountId,
    city: CityId,
    side: Side,
    resource: Resource,
    quantity: i32,
    unit_price: i32,
) -> Result<Result<ReplyValue, RequestError>> {
    if let Err(refusal) = governed(unit, account, city).await? {
        return Ok(Err(refusal));
    }
    let config = config();
    let Some(good) = goods::find(resource) else { return Ok(Err(RequestError::Invalid)) };
    let (lowest, highest) = config.prices(good);
    if !(1..=config.max_quantity).contains(&quantity) || !(lowest..=highest).contains(&unit_price) {
        return Ok(Err(RequestError::Invalid));
    }
    let statement = unit.prepare("select count(*) from orders where city = $1 and not by_rule").await?;
    if unit.db().query_one(&statement, &[&city]).await?.get::<_, i64>(0) >= config.max_orders.into() {
        return Ok(Err(RequestError::LimitReached));
    }
    let mut quantity = quantity;
    if side == Side::Sell {
        let sold = sell_from_outside(unit, account, city, (resource, quantity, unit_price), false).await?;
        if let Some((id, sold)) = sold {
            quantity -= sold;
            if quantity == 0 {
                return Ok(Ok(ReplyValue::OrderPlaced(id)));
            }
        }
    }

    let sql = format!(
        "insert into orders (city, is_sell, resource, remaining, unit_price, placed) values ($1, $2, $3, $4, $5, $6)
         returning {COLUMNS}"
    );
    let statement = unit.prepare(&sql).await?;
    let is_sell = side == Side::Sell;
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 6] =
        [&city, &is_sell, &i16::from(resource), &quantity, &unit_price, &unit.now()];
    let new = order(&unit.db().query_one(&statement, &args).await?)?;
    crossing::send(unit, &[asked_for(&new)], Delivery::WakeUp).await?;
    let id = new.id;
    // until the city answers only its governor sees it
    unit.publish_to(account, WorldUpdate::Order(new));
    Ok(Ok(ReplyValue::OrderPlaced(id)))
}

/// An order of a rule. It takes what it finds in the market up to its price, and leaves a small lot in it with the rest.
pub struct Wish {
    pub side: Side,
    pub resource: Resource,
    pub quantity: i32,
    pub unit_price: i32,
}

/// The rules of an awake city place these orders, and nobody sees them until the city answers. The caller knows that the city
/// can give what they need, more or less.
pub async fn place_by_rules(unit: &Unit, city: CityId, wishes: &[Wish]) -> Result<()> {
    if wishes.is_empty() {
        return Ok(());
    }
    let sides: Vec<bool> = wishes.iter().map(|wish| wish.side == Side::Sell).collect();
    let resources: Vec<i16> = wishes.iter().map(|wish| wish.resource.into()).collect();
    let quantities: Vec<i32> = wishes.iter().map(|wish| wish.quantity).collect();
    let prices: Vec<i32> = wishes.iter().map(|wish| wish.unit_price).collect();
    let sql = format!(
        "insert into orders (city, is_sell, resource, remaining, unit_price, placed, by_rule)
         select $1, s, r, q, p, $2, true from unnest($3::bool[], $4::smallint[], $5::int[], $6::int[]) as u (s, r, q, p)
         returning {COLUMNS}"
    );
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 6] =
        [&city, &unit.now(), &sides, &resources, &quantities, &prices];
    let rows = unit.db().query(&unit.prepare(&sql).await?, &args).await?;
    let crossings = rows.iter().map(|row| Ok(asked_for(&order(row)?))).collect::<Result<Vec<_>>>()?;
    // somebody else may have woken it up, but never a rule
    crossing::send(unit, &crossings, Delivery::WhenAwake).await
}

/// What the city has to give before an order enters the market.
fn asked_for(order: &Order) -> Crossing {
    let &Order { id, city, resource, remaining, .. } = order;
    match order.side {
        Side::Sell => Crossing { city, what: Move::Export(Purpose::Order(id), resource), amount: remaining },
        Side::Buy => Crossing { city, what: Move::Debit(Purpose::Order(id)), amount: worth(order) as i32 },
    }
}

/// What waits outside of the city goes first, but only to those who want it now: in the market it would be safe for nothing.
/// Returns the order and its loads.
pub async fn sell_from_outside(
    unit: &mut Unit,
    account: AccountId,
    city: CityId,
    (resource, quantity, unit_price): (Resource, i32, i32),
    by_rule: bool,
) -> Result<Option<(OrderId, i32)>> {
    let sql = format!(
        "select coalesce(sum(remaining), 0) from orders
         where resource = $1 and is_open and not is_sell and unit_price >= $2 and city <> $3 and {}
             and exists (select 1 from gates where city = $3 and resource = $1 and told > 0)",
        open_route("city", "$3")
    );
    let row = unit.db().query_one(&unit.prepare(&sql).await?, &[&i16::from(resource), &unit_price, &city]).await?;
    let wanted = row.get::<_, i64>(0).min(quantity.into()) as i32;
    if wanted == 0 {
        return Ok(None);
    }
    let sold = outside::take(unit, city, resource, wanted).await?;
    if sold == 0 {
        return Ok(None);
    }
    let sql = format!(
        "insert into orders (city, is_sell, resource, remaining, unit_price, placed, by_rule)
         values ($1, true, $2, $3, $4, $5, $6) returning {COLUMNS}"
    );
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 6] =
        [&city, &i16::from(resource), &sold, &unit_price, &unit.now(), &by_rule];
    let order = order(&unit.db().query_one(&unit.prepare(&sql).await?, &args).await?)?;
    let id = order.id;
    let posting = Posting::new(format!("order {id}"));
    let posting = posting.with(resource, sold.into(), Account::Transit(city), Account::Market(city));
    // as if the city had answered at once
    if !by_rule {
        unit.publish_to(account, WorldUpdate::Order(order.clone()));
    }
    enter(unit, Incoming { order, by_rule, is_new: true }, posting).await?;
    Ok(Some((id, sold)))
}

/// What a city offers for more than Rome asks is not for sale: nobody buys it before the quota of Rome is used up. The orders
/// disappear, and the goods are still in [`Account::Market`]: the caller says where they go.
pub async fn take_hidden(unit: &mut Unit, city: CityId) -> Result<BTreeMap<Resource, i32>> {
    let limits = rome::hidden_above(unit).await?;
    let (resources, prices): (Vec<i16>, Vec<i32>) =
        limits.iter().map(|&(good, price)| (i16::from(good), price)).unzip();
    let sql = format!(
        "delete from orders where city = $1 and is_open and is_sell and unit_price >
             (select price from unnest($2::smallint[], $3::int[]) as u (good, price) where good = resource)
         returning {COLUMNS}"
    );
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&city, &resources, &prices]).await?;
    let mut hidden: BTreeMap<Resource, i32> = BTreeMap::new();
    for order in rows.iter().map(order).collect::<Result<Vec<_>>>()? {
        *hidden.entry(order.resource).or_default() += order.remaining;
        unit.publish(WorldUpdate::OrderGone(order.id));
    }
    Ok(hidden)
}

/// Not during a siege, or what is in the market would escape from [`plunder`].
pub async fn cancel(unit: &mut Unit, account: AccountId, id: OrderId) -> Result<Result<ReplyValue, RequestError>> {
    let sql = format!("select {COLUMNS}, is_open from orders where id = $1 and not is_cancelled");
    let Some(row) = unit.db().query_opt(&unit.prepare(&sql).await?, &[&id]).await? else {
        return Ok(Err(RequestError::NotFound));
    };
    if let Err(refusal) = governed(unit, account, row.get(1)).await? {
        return Ok(Err(refusal));
    }
    if row.get(6) {
        close(unit, &[order(&row)?]).await?;
        unit.publish(WorldUpdate::OrderGone(id));
    } else {
        // what the city gives will be returned as soon as it does
        unit.db().execute(&unit.prepare("update orders set is_cancelled = true where id = $1").await?, &[&id]).await?;
        unit.publish_to(account, WorldUpdate::OrderGone(id));
    }
    Ok(Ok(ReplyValue::Done))
}

/// Orders that nobody wanted for too long.
pub async fn expire(unit: &mut Unit) -> Result<()> {
    let sql = format!("select {COLUMNS} from orders where is_open and expires <= $1 order by expires, id limit $2");
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&unit.now(), &MAX_EXPIRED]).await?;
    let expired = rows.iter().map(order).collect::<Result<Vec<_>>>()?;
    close(unit, &expired).await?;
    for order in expired {
        unit.publish(WorldUpdate::OrderGone(order.id));
    }
    Ok(())
}

/// Returns everything that the market holds for them.
pub async fn close(unit: &mut Unit, orders: &[Order]) -> Result<()> {
    if orders.is_empty() {
        return Ok(());
    }
    let ids: Vec<OrderId> = orders.iter().map(|order| order.id).collect();
    unit.db().execute(&unit.prepare("delete from orders where id = any($1)").await?, &[&ids]).await?;
    let closed = |order: &Order| (order.clone(), format!("order {} is closed", order.id));
    give_back(unit, orders.iter().map(closed).collect()).await
}

/// An order in the market is for so many loads from now on, less than before. With none it is gone.
pub async fn shrink(unit: &mut Unit, order: &Order, remaining: i32) -> Result<()> {
    if remaining == 0 {
        close(unit, std::slice::from_ref(order)).await?;
        unit.publish(WorldUpdate::OrderGone(order.id));
        return Ok(());
    }
    let sql = "update orders set remaining = $2 where id = $1";
    unit.db().execute(&unit.prepare(sql).await?, &[&order.id, &remaining]).await?;
    unit.publish(WorldUpdate::Order(Order { remaining, ..order.clone() }));
    let operation = format!("order {} shrinks {}", order.id, unit.next_ref().await?);
    give_back(unit, vec![(Order { remaining: order.remaining - remaining, ..order.clone() }, operation)]).await
}

/// What the market holds for the remaining loads of these orders goes back to their cities, each one with its operation.
async fn give_back(unit: &mut Unit, orders: Vec<(Order, String)>) -> Result<()> {
    let cities: Vec<CityId> = orders.iter().map(|(order, _)| order.city).collect();
    let places = places(unit, &cities).await?;
    let mut postings = Vec::new();
    let mut returned = BTreeMap::new();
    let mut departures = Vec::new();
    for (order, operation) in &orders {
        let posting = Posting::new(operation.clone());
        let &Order { city, resource, remaining, .. } = order;
        postings.push(match order.side {
            Side::Sell => {
                departures.push(Departure { origin: Some(city), destination: city, resource, quantity: remaining });
                posting.with(resource, remaining.into(), Account::Market(city), Account::Transit(city))
            }
            Side::Buy => {
                *returned.entry(city).or_default() += worth(order);
                posting.with(DENARII, worth(order), Account::Escrow(city), Account::City(city))
            }
        });
    }
    ledger::post(unit, &postings).await?;
    pay(unit, &returned).await?;
    show_escrow(unit, returned.keys().copied().collect(), &places).await?;
    shipments::depart(unit, &departures, &places).await
}

/// `from` lost a siege against `to`, that takes a share of what it has in the market: of its goods for sale, and of the
/// denarii of its buy orders, that ask for less from then on. The oldest orders lose first. The rounding is on the total of
/// each good, so that many small orders do not save anything.
pub async fn plunder(
    unit: &mut Unit,
    from: CityId,
    to: CityId,
    goods_percent: i32,
    denarii_percent: i32,
) -> Result<()> {
    let places = places(unit, &[from, to]).await?;
    if from == to || !places.contains_key(&to) {
        return Ok(());
    }
    let sql = format!("select {COLUMNS} from orders where city = $1 and is_open order by id for update");
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&from]).await?;
    let mut orders = rows.iter().map(order).collect::<Result<Vec<_>>>()?;
    let share = |total: i64, percent: i32| total * i64::from(percent.clamp(0, 100)) / 100;
    // what is still to be taken of each thing
    let mut left: BTreeMap<Resource, i64> = BTreeMap::new();
    for order in &orders {
        match order.side {
            Side::Sell => *left.entry(order.resource).or_default() += i64::from(order.remaining),
            Side::Buy => *left.entry(DENARII).or_default() += worth(order),
        }
    }
    for (commodity, amount) in &mut left {
        *amount = share(*amount, if *commodity == DENARII { denarii_percent } else { goods_percent });
    }

    let mut posting = Posting::new(format!("plunder {}", unit.next_ref().await?));
    let mut goods: BTreeMap<Resource, i32> = BTreeMap::new();
    let mut denarii = 0;
    let (mut changed, mut quantities, mut gone) = (Vec::new(), Vec::new(), Vec::new());
    for order in &mut orders {
        let (commodity, each) = match order.side {
            Side::Sell => (order.resource, 1),
            Side::Buy => (DENARII, i64::from(order.unit_price)),
        };
        let budget = left.get_mut(&commodity).expect("counted above");
        let taken = i64::from(order.remaining).min(*budget / each) as i32;
        if taken == 0 {
            continue;
        }
        let amount = i64::from(taken) * each;
        *budget -= amount;
        order.remaining -= taken;
        match order.side {
            Side::Sell => {
                posting.transfer(commodity, amount, Account::Market(from), Account::Transit(to));
                *goods.entry(commodity).or_default() += taken;
            }
            Side::Buy => {
                posting.transfer(DENARII, amount, Account::Escrow(from), Account::City(to));
                denarii += amount;
            }
        }
        if order.remaining == 0 {
            gone.push(order.id);
            unit.publish(WorldUpdate::OrderGone(order.id));
        } else {
            changed.push(order.id);
            quantities.push(order.remaining);
            unit.publish(WorldUpdate::Order(order.clone()));
        }
    }
    if changed.is_empty() && gone.is_empty() {
        return Ok(());
    }
    let sql = "update orders o set remaining = u.q from unnest($1::bigint[], $2::int[]) as u (id, q) where o.id = u.id";
    unit.db().execute(&unit.prepare(sql).await?, &[&changed, &quantities]).await?;
    unit.db().execute(&unit.prepare("delete from orders where id = any($1)").await?, &[&gone]).await?;
    ledger::post(unit, &[posting]).await?;
    if denarii > 0 {
        pay(unit, &BTreeMap::from([(to, denarii)])).await?;
        show_escrow(unit, vec![from], &places).await?;
    }
    let departure = |(&resource, &quantity): (&Resource, &i32)| Departure {
        origin: Some(from),
        destination: to,
        resource,
        quantity,
    };
    let departures: Vec<Departure> = goods.iter().map(departure).collect();
    shipments::depart(unit, &departures, &places).await
}

async fn pay(unit: &Unit, denarii: &BTreeMap<CityId, i64>) -> Result<()> {
    let credits: Vec<Crossing> = denarii.iter().flat_map(|(&city, &sum)| Crossing::credits(city, sum)).collect();
    crossing::send(unit, &credits, Delivery::WhenAwake).await
}

/// Tells each owner how much the market holds of his city.
async fn show_escrow(unit: &mut Unit, cities: Vec<CityId>, places: &Places) -> Result<()> {
    let (kind, _) = Account::Escrow(0).key();
    let sql = "select city, balance from ledger_accounts where kind = $1 and city = any($2) and commodity = 0";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&kind, &cities]).await?;
    for row in &rows {
        let (city, denarii) = (row.get(0), row.get(1));
        if let Some(place) = places.get(&city) {
            unit.publish_to(place.owner, WorldUpdate::Escrow { city, denarii });
        }
    }
    Ok(())
}

/// The city gave what the order needs, or a part of the goods, or nothing.
pub async fn on_answer(unit: &mut Unit, id: OrderId, asked: i32, given: i32) -> Result<()> {
    let sql = format!("select {COLUMNS}, is_cancelled, by_rule from orders where id = $1 and not is_open");
    let row = unit.db().query_opt(&unit.prepare(&sql).await?, &[&id]).await?;
    let row = row.with_context(|| format!("the order {id} was not waiting"))?;
    let (mut order, is_cancelled, by_rule) = (order(&row)?, row.get::<_, bool>(6), row.get::<_, bool>(7));
    let &Order { city, side, resource, remaining, .. } = &order;
    if given == 0 || (side == Side::Buy && given < asked) {
        unit.db().execute(&unit.prepare("delete from orders where id = $1").await?, &[&id]).await?;
        // the simulation takes everything or nothing. If it ever did something else, nobody loses it
        pay(unit, &BTreeMap::from([(city, given.into())])).await?;
        // a rule tries again next month, without a word
        if is_cancelled || by_rule {
            return Ok(());
        }
        if let Some(place) = places(unit, &[city]).await?.get(&city) {
            let reason = if side == Side::Buy { RequestError::NoMoney } else { RequestError::NoGoods };
            unit.publish_to(place.owner, WorldUpdate::OrderGone(id));
            unit.notify(place.owner, Notice::TradeFailed { city, side, resource, quantity: remaining, reason });
        }
        return Ok(());
    }
    let posting = Posting::new(format!("order {id}"));
    let posting = match side {
        Side::Sell => {
            order.remaining = given;
            posting.with(resource, given.into(), Account::City(city), Account::Market(city))
        }
        Side::Buy => posting.with(DENARII, given.into(), Account::City(city), Account::Escrow(city)),
    };
    if is_cancelled {
        ledger::post(unit, &[posting]).await?;
        return close(unit, &[order]).await;
    }
    if by_rule {
        return rules::on_answer(unit, order, posting).await;
    }
    enter(unit, Incoming { order, by_rule, is_new: true }, posting).await.map(drop)
}

/// Whether the goods of one city can reach another one: not by sea while one of both ports is closed. Rome has no orders.
/// Nothing of this depends on the row, so each list is made once for the whole query.
pub fn open_route(a: &str, b: &str) -> String {
    let closed = "select port from blockades where finished is null";
    let inland = "select c.id from cities c join slots s on s.id = c.slot where not s.coastal";
    format!("(({a} not in ({closed}) and {b} not in ({closed})) or {a} in ({inland}) or {b} in ({inland}))")
}

/// The port of a city is open again. Its orders look for those that they could not meet, one after another, as if they had
/// just come to the market.
pub async fn reopen(unit: &mut Unit, city: CityId) -> Result<()> {
    let sql = format!(
        "select {COLUMNS}, by_rule from orders o where city = $1 and is_open and exists (
             select 1 from orders w where w.resource = o.resource and w.is_open and w.is_sell <> o.is_sell
                 and w.city <> o.city and {}
                 and case when o.is_sell then w.unit_price >= o.unit_price else w.unit_price <= o.unit_price end)
         order by id",
        open_route("o.city", "w.city")
    );
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&city]).await?;
    // a city does not trade with itself, so none of them changes another one
    for row in &rows {
        let (order, by_rule) = (order(row)?, row.get(6));
        let posting = Posting::new(format!("order {} comes back {}", order.id, unit.next_ref().await?));
        enter(unit, Incoming { order, by_rule, is_new: false }, posting).await?;
    }
    Ok(())
}

/// How much of the incoming order each one of the waiting ones takes. The best one comes first, and all of them have an
/// acceptable price.
fn fill(wanted: i32, waiting: &[Order]) -> Vec<i32> {
    let mut left = wanted;
    let take = |order: &Order| {
        let taken = left.min(order.remaining);
        left -= taken;
        (taken > 0).then_some(taken)
    };
    waiting.iter().map_while(take).collect()
}

/// Trades with whoever is waiting, and waits with the rest, that is returned. `posting` already has what the city gave.
pub async fn enter(unit: &mut Unit, incoming: Incoming, mut posting: Posting) -> Result<i32> {
    let Incoming { order: mut incoming, by_rule, is_new } = incoming;
    let Order { id, city, side, resource, unit_price, .. } = incoming;
    // each one of them has at least one load, so there is no need to look at more
    let (others, sorting) = match side {
        Side::Buy => ("is_sell and unit_price <= $2", "unit_price"),
        Side::Sell => ("not is_sell and unit_price >= $2", "unit_price desc"),
    };
    let sql = format!(
        "select {COLUMNS}, by_rule from orders where resource = $1 and is_open and {others} and city <> $3 and {}
         order by {sorting}, id limit $4",
        open_route("city", "$3")
    );
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 4] =
        [&i16::from(resource), &unit_price, &city, &i64::from(incoming.remaining)];
    let rows = unit.db().query(&unit.prepare(&sql).await?, &args).await?;
    let mut waiting = rows.iter().map(order).collect::<Result<Vec<_>>>()?;
    if waiting.is_empty() && !is_new {
        return Ok(incoming.remaining);
    }
    let fills = fill(incoming.remaining, &waiting);
    waiting.truncate(fills.len());

    let others: Vec<CityId> = waiting.iter().map(|order| order.city).collect();
    let places = places(unit, &[&others[..], &[city]].concat()).await?;
    let is_neighbour = |city: &CityId| places.get(city).is_some_and(|place| place.is_neighbour);
    let mut income: BTreeMap<CityId, i64> = BTreeMap::new();
    // a city may have several orders: its goods travel together, and it hears about each price only once
    let mut parcels: BTreeMap<CityId, i32> = BTreeMap::new();
    let mut deals: BTreeMap<(CityId, i32, bool), i32> = BTreeMap::new();
    let mut gone = Vec::new();
    // only the last one can be left with something
    let mut left = None;
    let mut last_price = None;
    for ((order, &quantity), row) in waiting.iter_mut().zip(&fills).zip(&rows) {
        let (buyer, seller) = if side == Side::Buy { (city, order.city) } else { (order.city, city) };
        let its_own = is_neighbour(&city) && !is_neighbour(&order.city);
        let price = if its_own { unit_price } else { order.unit_price };
        let most = if side == Side::Buy { unit_price } else { order.unit_price };
        let denarii = i64::from(quantity) * i64::from(price);
        let saved = i64::from(quantity) * i64::from(most - price);
        posting.transfer(DENARII, denarii, Account::Escrow(buyer), Account::City(seller));
        posting.transfer(DENARII, saved, Account::Escrow(buyer), Account::City(buyer));
        posting.transfer(resource, quantity.into(), Account::Market(seller), Account::Transit(buyer));
        *income.entry(seller).or_default() += denarii;
        *income.entry(buyer).or_default() += saved;
        *parcels.entry(order.city).or_default() += quantity;
        *deals.entry((order.city, price, row.get(6))).or_default() += quantity;
        last_price = Some(price);
        order.remaining -= quantity;
        incoming.remaining -= quantity;
        if order.remaining == 0 {
            gone.push(order.id);
            unit.publish(WorldUpdate::OrderGone(order.id));
        } else {
            left = Some((order.id, order.remaining));
            unit.publish(WorldUpdate::Order(order.clone()));
        }
    }
    let owner = places.get(&city).map(|place| place.owner);
    let rest = incoming.remaining;
    if rest == 0 {
        gone.push(id);
        match owner {
            _ if !is_new => unit.publish(WorldUpdate::OrderGone(id)),
            Some(owner) if !by_rule => unit.publish_to(owner, WorldUpdate::OrderGone(id)),
            _ => {}
        }
    } else {
        unit.publish(WorldUpdate::Order(incoming));
        if let Some(owner) = owner.filter(|_| by_rule && is_new) {
            unit.publish_to(owner, WorldUpdate::TradeRules(RuleUpdate::Order(id)));
        }
    }
    income.retain(|_, denarii| *denarii > 0);
    let mut prices: BTreeMap<i32, i32> = BTreeMap::new();
    let mut by_rules = Vec::new();
    for (&(other, unit_price, is_rule), &quantity) in &deals {
        *prices.entry(unit_price).or_default() += quantity;
        if is_rule {
            let side = if side == Side::Buy { Side::Sell } else { Side::Buy };
            by_rules.push(rules::Deal { city: other, side, resource, quantity, unit_price });
        }
    }
    if by_rule {
        let deal = |(&unit_price, &quantity)| rules::Deal { city, side, resource, quantity, unit_price };
        by_rules.extend(prices.iter().map(deal));
    }
    // together, because a unit is mostly made of trips to the database
    let shared: &Unit = unit;
    tokio::try_join!(
        async {
            let Some((id, remaining)) = left else { return Ok(()) };
            let statement = shared.prepare("update orders set remaining = $2 where id = $1").await?;
            shared.db().execute(&statement, &[&id, &remaining]).await?;
            Ok(())
        },
        async {
            if rest == 0 {
                return Ok(());
            }
            let expires = shared.now() + millis(config().order_lifetime);
            let sql = "update orders set remaining = $2, is_open = true, expires = coalesce(expires, $3) where id = $1";
            shared.db().execute(&shared.prepare(sql).await?, &[&id, &rest, &expires]).await?;
            Ok(())
        },
        async {
            if !gone.is_empty() {
                let statement = shared.prepare("delete from orders where id = any($1)").await?;
                shared.db().execute(&statement, &[&gone]).await?;
            }
            anyhow::Ok(())
        },
        ledger::post(shared, std::slice::from_ref(&posting)),
        pay(shared, &income),
        rules::remember(shared, &by_rules),
    )?;
    show_escrow(unit, if side == Side::Buy { vec![city] } else { others }, &places).await?;

    if let Some(unit_price) = last_price {
        let sql = "insert into last_trades (resource, unit_price, at) values ($1, $2, $3)
                   on conflict (resource) do update set unit_price = excluded.unit_price, at = excluded.at";
        let last = LastTrade { resource, unit_price, at: unit.now() };
        let statement = unit.prepare(sql).await?;
        unit.db().execute(&statement, &[&i16::from(resource), &last.unit_price, &last.at]).await?;
        unit.publish(WorldUpdate::LastTrade(last));
    }
    let mut trades = Vec::new();
    for (&(other, unit_price, is_rule), &quantity) in &deals {
        if let Some(place) = places.get(&other).filter(|_| !is_rule) {
            let side = if side == Side::Buy { Side::Sell } else { Side::Buy };
            unit.notify(place.owner, Notice::TradeDone { city: other, side, resource, quantity, unit_price });
        }
        let (seller, buyer) = if side == Side::Sell { (city, other) } else { (other, city) };
        let (seller, buyer) = (Some(seller), Some(buyer));
        trades.push(Trade { seller, buyer, resource, quantity, unit_price });
    }
    if !trades.is_empty() {
        goals::on_deed(unit, Deed::Trades(&trades)).await?;
    }
    if let Some(owner) = owner.filter(|_| !by_rule) {
        for (unit_price, quantity) in prices {
            unit.notify(owner, Notice::TradeDone { city, side, resource, quantity, unit_price });
        }
    }
    for deal in by_rules {
        if let Some(place) = places.get(&deal.city) {
            deal.tell(unit, place.owner);
        }
    }
    let departure = |(&other, &quantity): (&CityId, &i32)| {
        let (origin, destination) = if side == Side::Buy { (other, city) } else { (city, other) };
        Departure { origin: Some(origin), destination, resource, quantity }
    };
    let departures: Vec<Departure> = parcels.iter().map(departure).collect();
    shipments::depart(unit, &departures, &places).await?;
    Ok(rest)
}

/// The whole market, what the cities of this player have not answered yet, and their denarii in it. What their rules ask for
/// is nobody's business until it is in the market.
pub async fn snapshot(unit: &Unit, account: AccountId) -> Result<Vec<WorldUpdate>> {
    let sql = format!(
        "select {COLUMNS} from orders where is_open
             or (not is_cancelled and not by_rule and city in (select id from cities where owner = $1)) order by id"
    );
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&account]).await?;
    let mut updates =
        rows.iter().map(|row| Ok(WorldUpdate::Order(order(row)?))).collect::<Result<Vec<WorldUpdate>>>()?;
    let (kind, _) = Account::Escrow(0).key();
    let sql = "select a.city, a.balance from ledger_accounts a join cities c on c.id = a.city
               where a.kind = $2 and a.commodity = 0 and a.balance > 0 and c.owner = $1 order by a.city";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&account, &kind]).await?;
    updates.extend(rows.iter().map(|row| WorldUpdate::Escrow { city: row.get(0), denarii: row.get(1) }));
    let rows = unit.db().query("select resource, unit_price, at from last_trades order by resource", &[]).await?;
    for row in &rows {
        let last = LastTrade { resource: resource_of(row, 0)?, unit_price: row.get(1), at: row.get(2) };
        updates.push(WorldUpdate::LastTrade(last));
    }
    Ok(updates)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn waiting(amounts: &[i32]) -> Vec<Order> {
        let order = |(id, &remaining): (OrderId, &i32)| Order {
            id,
            city: id,
            side: Side::Sell,
            resource: 1,
            remaining,
            unit_price: 10,
        };
        (1..).zip(amounts).map(order).collect()
    }

    #[test]
    fn the_first_ones_are_taken_whole() {
        assert_eq!(fill(10, &waiting(&[4, 3, 8, 5])), [4, 3, 3]);
        assert_eq!(fill(10, &waiting(&[4, 6, 8])), [4, 6]);
        assert_eq!(fill(10, &waiting(&[4, 3])), [4, 3]);
        assert_eq!(fill(1, &waiting(&[200])), [1]);
        assert_eq!(fill(1, &[]), []);
    }
}
