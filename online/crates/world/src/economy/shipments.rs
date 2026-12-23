//! Goods on the road and at the gates of the cities. They never disappear: a shipment is over when everything is inside.

use super::config::millis;
use super::crossing::{self, Crossing, Move, Purpose};
use super::ledger::{self, Account, Posting};
use super::{blockades, config, gifts, goods, outside, place_of, places, resource_of, Places};
use crate::empire::{Delivery, Unit};
use anyhow::Result;
use claudius_protocol::{AccountId, CityId, Millis, Notice, Resource, Shipment, WorldUpdate};
use tokio_postgres::Row;

/// Of one unit, so that nobody waits long for it. The rest comes with the next one.
const MAX_ARRIVALS: i64 = 200;
const MAX_IMPORTS: i64 = 100;
/// More than any city can store.
const MAX_IMPORT: i64 = 100_000;

/// Something that leaves now. Its goods are already in `Account::Transit` of the destination.
#[derive(Clone, Copy, Debug)]
pub struct Departure {
    /// `None` for Rome.
    pub origin: Option<CityId>,
    /// The same as the origin for goods that never left: they are at the gates.
    pub destination: CityId,
    pub resource: Resource,
    pub quantity: i32,
}

/// In a straight line, in thousandths of the map. Never 0.
pub fn distance(a: (i16, i16), b: (i16, i16)) -> i32 {
    let (dx, dy) = (f64::from(a.0) - f64::from(b.0), f64::from(a.1) - f64::from(b.1));
    (dx.hypot(dy).ceil() as i32).max(1)
}

pub fn travel_time(distance: i32, by_sea: bool) -> Millis {
    let config = config();
    let crossing = millis(if by_sea { config.sea_crossing } else { config.land_crossing });
    (crossing * i64::from(distance) / 1000).max(millis(config.shortest_trip))
}

/// The same with so much less time, in percent.
fn faster_time(distance: i32, by_sea: bool, percent: i32) -> Millis {
    (travel_time(distance, by_sea) * i64::from(100 - percent) / 100).max(millis(config().shortest_trip))
}

pub const COLUMNS: &str = "id, origin, destination, resource, quantity, by_sea, departed, arrives, at_gates,
    case when held_by is not null then arrives - way_left end";

pub struct Travelling {
    pub shipment: Shipment,
    pub destination: CityId,
    at_gates: bool,
}

pub fn travelling(row: &Row) -> Result<Travelling> {
    let destination = row.get(2);
    let shipment = Shipment {
        id: row.get(0),
        from: row.get(1),
        to: Some(destination),
        resource: resource_of(row, 3)?,
        quantity: row.get(4),
        by_sea: row.get(5),
        departed: row.get(6),
        arrives: row.get(7),
        held_until: row.get(9),
    };
    Ok(Travelling { shipment, destination, at_gates: row.get(8) })
}

impl Travelling {
    /// Whoever sent it stops seeing it when it arrives.
    fn sender(&self, places: &Places) -> Option<AccountId> {
        let sender = places.get(&self.shipment.from?)?.owner;
        (Some(sender) != self.receiver(places)).then_some(sender)
    }

    pub fn receiver(&self, places: &Places) -> Option<AccountId> {
        Some(places.get(&self.destination)?.owner)
    }

    /// With nothing left it is gone.
    pub fn publish(&self, unit: &mut Unit, places: &Places) {
        let sender = self.sender(places).filter(|_| !self.at_gates);
        for account in self.receiver(places).into_iter().chain(sender) {
            unit.publish_to(
                account,
                match self.shipment.quantity {
                    0 => WorldUpdate::ShipmentGone(self.shipment.id),
                    _ => WorldUpdate::Shipment(self.shipment.clone()),
                },
            );
        }
    }
}

/// `places` has the cities of both ends, as they are now. Rome trades by sea with whoever has a coast. What leaves a closed
/// port waits in it, unless it is for whoever closed it.
pub async fn depart(unit: &mut Unit, departures: &[Departure], places: &Places) -> Result<()> {
    leave(unit, departures, places).await.map(drop)
}

/// The same, for whoever wants to know what became of them.
pub async fn leave(unit: &mut Unit, departures: &[Departure], places: &Places) -> Result<Vec<Shipment>> {
    if departures.is_empty() {
        return Ok(Vec::new());
    }
    let now = unit.now();
    let rome = place_of(&config().rome);
    let (mut origins, mut destinations, mut resources, mut quantities) = (vec![], vec![], vec![], vec![]);
    let (mut by_sea, mut distances, mut arrivals, mut at_gates) = (vec![], vec![], vec![], vec![]);
    let (mut held_by, mut ways) = (vec![], vec![]);
    for departure in departures {
        let is_home = departure.origin == Some(departure.destination);
        let origin = departure.origin.map_or(Some(&rome), |city| places.get(&city));
        // a city that does not exist any more: the shipment turns back as soon as it arrives
        let (sea, length) = match (origin, places.get(&departure.destination)) {
            (Some(a), Some(b)) if !is_home => (a.is_coastal && b.is_coastal, distance(a.position, b.position)),
            _ => (false, 0),
        };
        // the road or the lighthouse that one of the two governors helped to build is good for both of them
        let faster = [origin, places.get(&departure.destination)].into_iter().flatten();
        let faster = faster.map(|place| place.faster[usize::from(sea)]).max().unwrap_or(0);
        let way = if length > 0 { faster_time(length, sea, faster) } else { 0 };
        let receiver = places.get(&departure.destination).map(|place| place.owner);
        let closed = origin.filter(|_| sea).and_then(|origin| origin.closed);
        let closed = closed.filter(|closed| closed.ends > now && receiver != Some(closed.owner));
        if let (Some(closed), Some(port), Some(receiver)) = (closed, departure.origin, receiver) {
            let (resource, held, until) = (departure.resource, departure.quantity, closed.ends);
            unit.notify(receiver, Notice::CargoHeld { port, resource, held, captured: 0, until });
        }
        origins.push(departure.origin);
        destinations.push(departure.destination);
        resources.push(i16::from(departure.resource));
        quantities.push(departure.quantity);
        by_sea.push(sea);
        distances.push(length);
        arrivals.push(closed.map_or(now, |closed| closed.ends) + way);
        held_by.push(closed.map(|closed| closed.blockade));
        ways.push(if closed.is_some() { way } else { 0 });
        at_gates.push(is_home);
    }
    let sql = format!(
        "insert into shipments (origin, destination, resource, quantity, by_sea, distance, departed, arrives, at_gates,
                                held_by, way_left)
         select o, d, r, q, s, l, $1, a, g, h, w
         from unnest($2::bigint[], $3::bigint[], $4::smallint[], $5::int[], $6::bool[], $7::int[], $8::bigint[],
                     $9::bool[], $10::bigint[], $11::bigint[]) as u (o, d, r, q, s, l, a, g, h, w)
         returning {COLUMNS}"
    );
    let statement = unit.prepare(&sql).await?;
    let rows = unit
        .db()
        .query(
            &statement,
            &[
                &now,
                &origins,
                &destinations,
                &resources,
                &quantities,
                &by_sea,
                &distances,
                &arrivals,
                &at_gates,
                &held_by,
                &ways,
            ],
        )
        .await?;
    let mut waiting = Vec::new();
    let mut shipments = Vec::new();
    for row in &rows {
        let shipment = travelling(row)?;
        shipment.publish(unit, places);
        if shipment.at_gates {
            waiting.push((shipment.destination, shipment.shipment.resource));
        }
        shipments.push(shipment.shipment);
    }
    knock(unit, &waiting).await?;
    Ok(shipments)
}

/// Shipments whose time has come.
pub async fn arrive(unit: &mut Unit) -> Result<()> {
    if !blockades::stop(unit).await? {
        // some of those that are due have not met the blockade yet
        return Ok(());
    }
    let sql = format!(
        "update shipments set at_gates = true, held_by = null, way_left = 0
         from (select id as due, held_by is not null as was_held from shipments
               where not at_gates and arrives <= $1 order by arrives, id limit $2) old
         where id = due returning {COLUMNS}, was_held"
    );
    let statement = unit.prepare(&sql).await?;
    let rows = unit.db().query(&statement, &[&unit.now(), &MAX_ARRIVALS]).await?;
    let arrived = rows.iter().map(|row| Ok((travelling(row)?, row.get::<_, bool>(10))));
    let mut arrived = arrived.collect::<Result<Vec<_>>>()?;
    arrived.sort_by_key(|(shipment, _)| (shipment.shipment.arrives, shipment.shipment.id));
    let mut ends: Vec<CityId> = arrived.iter().map(|(shipment, _)| shipment.destination).collect();
    ends.extend(arrived.iter().filter_map(|(shipment, _)| shipment.shipment.from));
    let places = places(unit, &ends).await?;
    let mut waiting = Vec::new();
    let mut at_gates = Vec::new();
    for (shipment, was_held) in arrived {
        if !places.contains_key(&shipment.destination) {
            turn_back(unit, &shipment, &places).await?;
            continue;
        }
        if let Some(sender) = shipment.sender(&places) {
            unit.publish_to(sender, WorldUpdate::ShipmentGone(shipment.shipment.id));
        }
        if was_held {
            // the receiver sees it until it is in the warehouses, and nobody holds it any more
            shipment.publish(unit, &places);
        }
        waiting.push((shipment.destination, shipment.shipment.resource));
        at_gates.push((shipment.shipment.id, shipment.shipment.quantity));
    }
    gifts::on_arrival(unit, &at_gates).await?;
    knock(unit, &waiting).await
}

/// The city where it was going does not exist any more. If there is nowhere to go back to, Rome keeps it.
async fn turn_back(unit: &mut Unit, lost: &Travelling, places: &Places) -> Result<()> {
    let Shipment { id, from, resource, quantity, departed, arrives, .. } = lost.shipment;
    let home = from.filter(|city| *city != lost.destination && places.contains_key(city));
    tracing::warn!(shipment = id, city = lost.destination, ?home, "the destination of a shipment does not exist");
    let keeper = home.map_or(Account::Rome, Account::Transit);
    let posting = Posting::new(format!("shipment {id} turns back"));
    ledger::post(unit, &[posting.with(resource, quantity.into(), Account::Transit(lost.destination), keeper)]).await?;
    let Some(home) = home else {
        unit.db().execute(&unit.prepare("delete from shipments where id = $1").await?, &[&id]).await?;
        return Ok(());
    };
    let sql = format!(
        "update shipments set origin = destination, destination = $2, departed = $3, arrives = $4, at_gates = false
         where id = $1 returning {COLUMNS}"
    );
    let now = unit.now();
    let row = unit.db().query_one(&unit.prepare(&sql).await?, &[&id, &home, &now, &(now + arrives - departed)]).await?;
    travelling(&row)?.publish(unit, places);
    Ok(())
}

/// More goods are at the gates: a city that is not thinking about an earlier answer is asked now.
async fn knock(unit: &mut Unit, gates: &[(CityId, Resource)]) -> Result<()> {
    if gates.is_empty() {
        return Ok(());
    }
    let cities: Vec<CityId> = gates.iter().map(|(city, _)| *city).collect();
    let resources: Vec<i16> = gates.iter().map(|(_, resource)| i16::from(*resource)).collect();
    let sql = "insert into gates (city, resource, next_try)
               select distinct c, r, $1::bigint from unnest($2::bigint[], $3::smallint[]) as u (c, r)
               on conflict (city, resource) do update set next_try = excluded.next_try, tries = 0
               where gates.next_try is not null";
    let statement = unit.prepare(sql).await?;
    unit.db().execute(&statement, &[&unit.now(), &cities, &resources]).await?;
    ask(unit).await
}

/// Asks the cities to take what waits at their gates, where it is time to do it. Those of the server have room for
/// everything.
pub async fn ask(unit: &mut Unit) -> Result<()> {
    let sql = "with due as (
                   select city, resource from gates where next_try <= $1 order by next_try, city, resource limit $2)
               update gates g set next_try = null from due
               where g.city = due.city and g.resource = due.resource
               returning g.city, g.resource,
                   (select least(sum(s.quantity), $3) from shipments s
                    where s.destination = g.city and s.resource = g.resource and s.at_gates)::int,
                   (select bool_and(s.by_sea) from shipments s
                    where s.destination = g.city and s.resource = g.resource and s.at_gates),
                   exists (select 1 from cities c where c.id = g.city and c.neighbour > 0)";
    let statement = unit.prepare(sql).await?;
    let rows = unit.db().query(&statement, &[&unit.now(), &MAX_IMPORTS, &MAX_IMPORT]).await?;
    let mut imports = Vec::new();
    for row in &rows {
        let (city, resource, amount) = (row.get(0), resource_of(row, 1)?, row.get(2));
        if row.get(4) {
            let reference = unit.next_ref().await?;
            // boxed, because it comes back here if there is more
            Box::pin(on_answer(unit, reference, city, resource, amount, amount)).await?;
            continue;
        }
        imports.push(Crossing { city, what: Move::Import(Purpose::Gates, resource, row.get(3)), amount });
    }
    // they wait at the gates of a city that sleeps or is besieged
    crossing::send(unit, &imports, Delivery::WhenAwake).await
}

/// A city took some of the goods that it was asked to take. Those that came first enter first.
pub async fn on_answer(
    unit: &mut Unit,
    reference: i64,
    city: CityId,
    resource: Resource,
    asked: i32,
    stored: i32,
) -> Result<()> {
    let sql = format!(
        "select {COLUMNS} from shipments where destination = $1 and resource = $2 and at_gates order by arrives, id"
    );
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&city, &i16::from(resource)]).await?;
    let mut waiting = rows.iter().map(travelling).collect::<Result<Vec<_>>>()?;
    let owner = places(unit, &[city]).await?.get(&city).map(|place| place.owner);

    let mut left = stored;
    let mut done = Vec::new();
    for Travelling { shipment, .. } in &mut waiting {
        if left == 0 {
            break;
        }
        let entered = left.min(shipment.quantity);
        left -= entered;
        shipment.quantity -= entered;
        if shipment.quantity == 0 {
            done.push(shipment.id);
        } else {
            let sql = "update shipments set quantity = $2 where id = $1";
            unit.db().execute(&unit.prepare(sql).await?, &[&shipment.id, &shipment.quantity]).await?;
        }
        if let Some(owner) = owner {
            unit.publish_to(
                owner,
                match shipment.quantity {
                    0 => WorldUpdate::ShipmentGone(shipment.id),
                    _ => WorldUpdate::Shipment(shipment.clone()),
                },
            );
        }
    }
    anyhow::ensure!(left == 0, "city {city} stored {left} loads of {resource} that nobody sent");
    if !done.is_empty() {
        unit.db().execute(&unit.prepare("delete from shipments where id = any($1)").await?, &[&done]).await?;
    }
    let posting = Posting::new(format!("import {reference}"));
    let posting = posting.with(resource, stored.into(), Account::Transit(city), Account::City(city));
    ledger::post(unit, &[posting]).await?;

    let key: [&(dyn tokio_postgres::types::ToSql + Sync); 2] = [&city, &i16::from(resource)];
    let rest: i32 = waiting.iter().map(|travelling| travelling.shipment.quantity).sum();
    let sql = "select tries, told from gates where city = $1 and resource = $2";
    let row = unit.db().query_one(&unit.prepare(sql).await?, &key).await?;
    let told: i32 = row.get(1);
    if rest == 0 || stored == asked {
        if rest == 0 {
            let sql = "delete from gates where city = $1 and resource = $2";
            unit.db().execute(&unit.prepare(sql).await?, &key).await?;
        } else {
            // the rest came while the city was thinking, and nobody knows yet if it fits
            retry(unit, city, resource, unit.now(), 0, 0).await?;
        }
        return if told > 0 { outside::show(unit, city, resource).await } else { Ok(()) };
    }
    let tries: i32 = if stored > 0 { 0 } else { row.get(0) };
    let first = millis(config().first_retry);
    let wait = (first << tries.min(20)).min(millis(config().longest_retry));
    if let Some(owner) = owner.filter(|_| told != rest) {
        unit.notify(owner, Notice::WarehousesFull { city, resource, waiting: rest });
    }
    if told == 0 {
        // it begins to wait outside now
        let sql = "update gates set loses_in = $3, counted = $4,
                       is_counting = (select governor_present and battle is null from cities where id = $1)
                   where city = $1 and resource = $2";
        let time = millis(config().outside.free) + millis(config().outside.period);
        let statement = unit.prepare(sql).await?;
        unit.db().execute(&statement, &[&city, &i16::from(resource), &time, &unit.now()]).await?;
    }
    retry(unit, city, resource, unit.now() + wait, tries + 1, rest).await?;
    if told != rest {
        outside::show(unit, city, resource).await?;
    }
    Ok(())
}

async fn retry(unit: &mut Unit, city: CityId, resource: Resource, at: Millis, tries: i32, told: i32) -> Result<()> {
    let sql = "update gates set next_try = $3, tries = $4, told = $5
               where city = $1 and resource = $2";
    let statement = unit.prepare(sql).await?;
    unit.db().execute(&statement, &[&city, &i16::from(resource), &at, &tries, &told]).await?;
    if at <= unit.now() {
        ask(unit).await?;
    }
    Ok(())
}

/// What a battle took from a city goes to the city of the winner: the goods as ordinary shipments, and the denarii at
/// once, because whoever counts them is the winner.
pub async fn deliver_loot(
    unit: &mut Unit,
    from: CityId,
    to: CityId,
    loot: &[(Resource, i32)],
    denarii: i32,
) -> Result<()> {
    let mut posting = Posting::new(format!("loot {}", unit.next_ref().await?));
    let mut departures = Vec::new();
    for &(resource, quantity) in loot {
        if quantity <= 0 || goods::find(resource).is_none() {
            tracing::warn!(from, to, resource, quantity, "this cannot be loot");
            continue;
        }
        posting.transfer(resource, quantity.into(), Account::City(from), Account::Transit(to));
        departures.push(Departure { origin: Some(from), destination: to, resource, quantity });
    }
    let denarii = i64::from(denarii.max(0));
    let places = places(unit, &[from, to]).await?;
    // without a winner the denarii go back
    let winner = if places.contains_key(&to) { to } else { from };
    if winner != from {
        posting.transfer(goods::DENARII, denarii, Account::City(from), Account::City(to));
    }
    ledger::post(unit, &[posting]).await?;
    let credits: Vec<Crossing> = Crossing::credits(winner, denarii).collect();
    crossing::send(unit, &credits, Delivery::WhenAwake).await?;
    depart(unit, &departures, &places).await
}

/// What comes to the cities of this player, and what has left them and is still on the road.
pub async fn snapshot(unit: &Unit, account: AccountId) -> Result<Vec<WorldUpdate>> {
    let sql = format!(
        "select {COLUMNS} from shipments s
         where destination in (select id from cities where owner = $1)
            or (not at_gates and origin in (select id from cities where owner = $1))
         order by id"
    );
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&account]).await?;
    let updates = rows.iter().map(|row| Ok(WorldUpdate::Shipment(travelling(row)?.shipment)));
    updates.collect::<Result<_>>()
}
