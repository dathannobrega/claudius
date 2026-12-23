//! Goods that a player sends to the city of another one for nothing. They leave the warehouses like those of an order, and
//! then they travel like any others and belong to whoever receives them. They do not count as trade.

use super::crossing::{self, Crossing, Move, Purpose};
use super::ledger::{self, Account, Posting};
use super::shipments::{self, Departure};
use super::{config, goods, governed, orders, outside, places, resource_of};
use crate::empire::{Delivery, Unit};
use crate::society;
use anyhow::{Context, Result};
use claudius_protocol::{
    AccountId, CityId, Millis, Missed, MissedKind, Notice, RequestError, Resource, ShipmentId, SocietyNotice,
    SocietyUpdate, WorldUpdate,
};
use std::collections::BTreeSet;

const DAY: Millis = 24 * 3_600_000;

fn day(now: Millis) -> i64 {
    now.div_euclid(DAY)
}

/// The city is asked for the goods. What it gives leaves in [`on_answer`].
pub async fn send(
    unit: &mut Unit,
    account: AccountId,
    from: CityId,
    to: CityId,
    resource: Resource,
    quantity: i32,
) -> Result<Result<(), RequestError>> {
    if let Err(refusal) = governed(unit, account, from).await? {
        return Ok(Err(refusal));
    }
    if goods::find(resource).is_none() || !(1..=config().max_quantity).contains(&quantity) || from == to {
        return Ok(Err(RequestError::Invalid));
    }
    let sql = format!("select owner, neighbour > 0, {} from cities where id = $2", orders::open_route("$1", "$2"));
    let Some(row) = unit.db().query_opt(&unit.prepare(&sql).await?, &[&from, &to]).await? else {
        return Ok(Err(RequestError::NotFound));
    };
    let receiver: AccountId = row.get(0);
    if row.get(1) {
        return Ok(Err(RequestError::Neighbour));
    }
    let is_open: bool = row.get(2);
    if !is_open || society::is_silence_between(unit, account, receiver).await? {
        return Ok(Err(RequestError::Refused));
    }

    let is_allied = account == receiver || society::are_allied(unit, account, receiver).await?;
    let limits = &society::config().goods;
    let (most_sent, most_received) = match is_allied {
        true => (limits.per_sender_allied, limits.per_receiver_allied),
        false => (limits.per_sender, limits.per_receiver),
    };
    let today = day(unit.now());
    let sql = "select
                   (select count(*) from gifts where sender = $1 and day = $3),
                   (select coalesce(sum(quantity), 0) from gifts where sender = $1 and day = $3 and is_allied = $4),
                   (select coalesce(sum(quantity), 0) from gifts where receiver = $2 and day = $3 and is_allied = $4)";
    let row = unit.db().query_one(&unit.prepare(sql).await?, &[&account, &receiver, &today, &is_allied]).await?;
    let (times, sent, received): (i64, i64, i64) = (row.get(0), row.get(1), row.get(2));
    let is_too_much = |before: i64, most: i32| before + i64::from(quantity) > i64::from(most);
    if times >= limits.shipments_per_day.into() || is_too_much(sent, most_sent) || is_too_much(received, most_received)
    {
        return Ok(Err(RequestError::LimitReached));
    }

    // what waits outside of the city leaves first, and nobody has to ask the city for it
    let outside = outside::take(unit, from, resource, quantity).await?;
    for (quantity, is_outside) in [(outside, true), (quantity - outside, false)] {
        if quantity == 0 {
            continue;
        }
        let sql = "insert into gifts (sender, receiver, origin, destination, resource, quantity, is_allied, day)
                   values ($1, $2, $3, $4, $5, $6, $7, $8) returning id";
        let args: [&(dyn tokio_postgres::types::ToSql + Sync); 8] =
            [&account, &receiver, &from, &to, &i16::from(resource), &quantity, &is_allied, &today];
        let gift = unit.db().query_one(&unit.prepare(sql).await?, &args).await?.get(0);
        if is_outside {
            leave(unit, gift, quantity, Account::Transit(from)).await?;
            continue;
        }
        let what = Move::Export(Purpose::Gift(gift), resource);
        crossing::send(unit, &[Crossing { city: from, what, amount: quantity }], Delivery::WakeUp).await?;
    }
    show_sent(unit, account).await?;
    Ok(Ok(()))
}

/// The city gave what it had.
pub async fn on_answer(unit: &mut Unit, id: i64, given: i32) -> Result<()> {
    let sql = "select origin from gifts where id = $1";
    let row = unit.db().query_opt(&unit.prepare(sql).await?, &[&id]).await?.context("a gift of nobody")?;
    leave(unit, id, given, Account::City(row.get(0))).await
}

/// The goods were in this account.
async fn leave(unit: &mut Unit, id: i64, given: i32, account: Account) -> Result<()> {
    let sql = "select sender, receiver, origin, destination, resource, quantity from gifts where id = $1";
    let row = unit.db().query_opt(&unit.prepare(sql).await?, &[&id]).await?.context("a gift of nobody")?;
    let (sender, receiver): (AccountId, AccountId) = (row.get(0), row.get(1));
    let (from, to): (CityId, CityId) = (row.get(2), row.get(3));
    let (resource, asked) = (resource_of(&row, 4)?, row.get::<_, i32>(5));
    if given == 0 {
        unit.db().execute(&unit.prepare("delete from gifts where id = $1").await?, &[&id]).await?;
        unit.notify(sender, Notice::Society(SocietyNotice::GoodsMissing { from, to, resource }));
        return show_sent(unit, sender).await;
    }
    let posting = Posting::new(format!("gift {id}"));
    let posting = posting.with(resource, given.into(), account, Account::Transit(to));
    ledger::post(unit, &[posting]).await?;
    let places = places(unit, &[from, to]).await?;
    let departure = Departure { origin: Some(from), destination: to, resource, quantity: given };
    let shipments = shipments::leave(unit, &[departure], &places).await?;
    let shipment = shipments.first().context("the shipment was just written")?;
    let sql = "update gifts set quantity = $2, shipment = $3, has_left = true where id = $1";
    unit.db().execute(&unit.prepare(sql).await?, &[&id, &given, &shipment.id]).await?;
    let arrives = shipment.arrives;
    for account in BTreeSet::from([sender, receiver]) {
        let notice = SocietyNotice::GoodsLeft { from, to, resource, quantity: given, arrives };
        unit.notify(account, Notice::Society(notice));
    }
    if given < asked {
        show_sent(unit, sender).await?;
    }
    Ok(())
}

/// These shipments, with the loads that they still have, are at the gates. Only some of them are gifts.
pub async fn on_arrival(unit: &mut Unit, arrived: &[(ShipmentId, i32)]) -> Result<()> {
    if arrived.is_empty() {
        return Ok(());
    }
    let (ids, loads): (Vec<ShipmentId>, Vec<i32>) = arrived.iter().copied().unzip();
    let sql = "update gifts g set shipment = null from unnest($1::bigint[], $2::int[]) as u (id, loads)
               where g.shipment = u.id returning g.id, sender, receiver, origin, destination, resource, loads";
    let mut rows = unit.db().query(&unit.prepare(sql).await?, &[&ids, &loads]).await?;
    rows.sort_by_key(|row| row.get::<_, i64>(0));
    for row in rows {
        let (sender, receiver): (AccountId, AccountId) = (row.get(1), row.get(2));
        let (from, to, resource, quantity) = (row.get(3), row.get(4), resource_of(&row, 5)?, row.get(6));
        for account in BTreeSet::from([sender, receiver]) {
            unit.notify(account, Notice::Society(SocietyNotice::GoodsArrived { from, to, resource, quantity }));
        }
        let kind = MissedKind::GoodsReceived;
        let quantity = quantity.into();
        unit.remember(receiver, Missed { kind, city: from, resource, battle: 0, times: 1, quantity, denarii: 0 });
    }
    Ok(())
}

/// What the player has sent today.
pub async fn sent(unit: &Unit, account: AccountId) -> Result<SocietyUpdate> {
    let today = day(unit.now());
    let sql = "select coalesce(sum(quantity) filter (where not is_allied), 0)::int,
                   coalesce(sum(quantity) filter (where is_allied), 0)::int
               from gifts where sender = $1 and day = $2";
    let row = unit.db().query_one(&unit.prepare(sql).await?, &[&account, &today]).await?;
    Ok(SocietyUpdate::GoodsSent { day_ends: (today + 1) * DAY, loads: row.get(0), to_allies: row.get(1) })
}

async fn show_sent(unit: &mut Unit, account: AccountId) -> Result<()> {
    let update = sent(unit, account).await?;
    unit.publish_to(account, WorldUpdate::Society(update));
    Ok(())
}

/// Those that nobody will ask about any more: they do not count for today and are not on the road.
pub async fn delete_old(unit: &Unit) -> Result<()> {
    let sql = "delete from gifts where has_left and day < $1 and not exists
                   (select 1 from shipments where id = gifts.shipment)";
    unit.db().execute(&unit.prepare(sql).await?, &[&day(unit.now())]).await?;
    Ok(())
}
