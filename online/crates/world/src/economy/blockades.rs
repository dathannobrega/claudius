//! What a blockade does to the goods. Who closes a port, and until when, is decided in `src/war/sea.rs`: here only the table
//! of the blockades counts.
//!
//! What was going to arrive in a closed port is searched: the fleet takes its part, and the rest waits. What was going to
//! leave it only waits, because it already belongs to somebody else. So a city only loses goods because of the fleet in
//! front of its own port. Everything has a time of arrival, also what waits: nothing would stay there for ever even if
//! nobody told that the blockade is over.

use super::crossing::{self, Crossing, Move, Purpose};
use super::goods::DENARII;
use super::ledger::{self, Account, Posting};
use super::places;
use super::shipments::{self, travelling, Departure, Travelling, COLUMNS};
use crate::empire::{Delivery, Unit};
use crate::war;
use anyhow::{Context, Result};
use claudius_protocol::{AccountId, BlockadeId, CityId, MarchId, Millis, Notice, Resource};
use std::collections::{BTreeMap, BTreeSet};

/// Of one unit, so that nobody waits long for it.
const MAX_STOPS: i64 = 200;

/// The fleet in front of a port, as it is towards the goods.
struct Fleet {
    port: CityId,
    /// Its city.
    home: CityId,
    ends: Millis,
    percent: i64,
    searched: i64,
    captured: i64,
}

impl Fleet {
    /// The loads that it takes from a shipment. The rounding is on everything that it has searched.
    fn search(&mut self, quantity: i32) -> i32 {
        self.searched += i64::from(quantity);
        let before = std::mem::replace(&mut self.captured, self.searched * self.percent / 100);
        (self.captured - before) as i32
    }
}

/// The goods that arrive now in a closed port. A fleet stops the same goods only once. Rome has no enemies: what comes from
/// there passes. Returns `false` if there are more.
pub async fn stop(unit: &mut Unit) -> Result<bool> {
    let now = unit.now();
    let sql = format!(
        "select {COLUMNS}, (select b.id from blockades b where b.port = destination and b.finished is null) as fleet
         from shipments where not at_gates and arrives <= $1 and by_sea and origin is not null and not is_searched
             and exists (select 1 from blockades b where b.port = destination and b.finished is null and b.ends > $1)
         order by arrives, id limit $2"
    );
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&now, &MAX_STOPS]).await?;
    if rows.is_empty() {
        return Ok(true);
    }
    let blockades: BTreeSet<BlockadeId> = rows.iter().map(|row| row.get(10)).collect();
    let blockades: Vec<BlockadeId> = blockades.into_iter().collect();
    let sql = "select id, port, origin, ends, percent, searched, captured from blockades where id = any($1)";
    let mut fleets = BTreeMap::new();
    for row in unit.db().query(&unit.prepare(sql).await?, &[&blockades]).await? {
        let fleet = Fleet {
            port: row.get(1),
            home: row.get(2),
            ends: row.get(3),
            percent: row.get::<_, i32>(4).into(),
            searched: row.get(5),
            captured: row.get(6),
        };
        fleets.insert(row.get::<_, BlockadeId>(0), fleet);
    }
    let mut ends: Vec<CityId> = fleets.values().flat_map(|fleet| [fleet.port, fleet.home]).collect();
    let mut stopped = Vec::new();
    for row in &rows {
        let goods = travelling(row)?;
        ends.extend(goods.shipment.from);
        stopped.push((row.get::<_, BlockadeId>(10), goods));
    }
    let places = places(unit, &ends).await?;

    let mut postings = Vec::new();
    let (mut ids, mut quantities, mut holders, mut arrivals, mut gone) = (vec![], vec![], vec![], vec![], vec![]);
    // held and captured
    let mut parcels: BTreeMap<(BlockadeId, Resource), [i32; 2]> = BTreeMap::new();
    for (blockade, Travelling { shipment, destination, .. }) in stopped.iter_mut().map(|(id, goods)| (*id, goods)) {
        let fleet = fleets.get_mut(&blockade).context("a blockade that has just been there")?;
        // nobody would get it
        let taken = if places.contains_key(&fleet.home) { fleet.search(shipment.quantity) } else { 0 };
        let posting = Posting::new(format!("blockade {blockade} stops {}", shipment.id));
        let (loser, winner) = (Account::Transit(*destination), Account::Transit(fleet.home));
        postings.push(posting.with(shipment.resource, taken.into(), loser, winner));
        shipment.quantity -= taken;
        (shipment.arrives, shipment.held_until) = (fleet.ends, Some(fleet.ends));
        let parcel = parcels.entry((blockade, shipment.resource)).or_default();
        parcel[0] += shipment.quantity;
        parcel[1] += taken;
        if shipment.quantity == 0 {
            gone.push(shipment.id);
        } else {
            ids.push(shipment.id);
            quantities.push(shipment.quantity);
            holders.push(blockade);
            arrivals.push(fleet.ends);
        }
    }
    ledger::post(unit, &postings).await?;
    let sql = "update shipments s set quantity = u.q, held_by = u.h, arrives = u.a, way_left = 0, is_searched = true
               from unnest($1::bigint[], $2::int[], $3::bigint[], $4::bigint[]) as u (id, q, h, a) where s.id = u.id";
    unit.db().execute(&unit.prepare(sql).await?, &[&ids, &quantities, &holders, &arrivals]).await?;
    unit.db().execute(&unit.prepare("delete from shipments where id = any($1)").await?, &[&gone]).await?;
    let sql = "update blockades set searched = $2, captured = $3 where id = $1";
    let statement = unit.prepare(sql).await?;
    for (id, fleet) in &fleets {
        unit.db().execute(&statement, &[id, &fleet.searched, &fleet.captured]).await?;
    }
    for (_, goods) in &stopped {
        goods.publish(unit, &places);
    }
    let mut prizes = Vec::new();
    for ((blockade, resource), [held, captured]) in parcels {
        let Fleet { port, home, ends, .. } = fleets[&blockade];
        if let Some(place) = places.get(&port) {
            unit.notify(place.owner, Notice::CargoHeld { port, resource, held, captured, until: ends });
        }
        if captured > 0 {
            prizes.push(Departure { origin: Some(port), destination: home, resource, quantity: captured });
        }
    }
    shipments::depart(unit, &prizes, &places).await?;
    Ok((rows.len() as i64) < MAX_STOPS)
}

/// The goods that a blockade held go on: what was in front of the port is there, and the rest has its whole way to go.
/// Returns their owners.
pub async fn release(unit: &mut Unit, blockade: BlockadeId) -> Result<BTreeSet<AccountId>> {
    let sql = format!(
        "update shipments set held_by = null, way_left = 0, arrives = least(arrives, $2 + way_left),
             departed = case when way_left > 0 then least(arrives, $2 + way_left) - way_left else departed end
         where held_by = $1 returning {COLUMNS}"
    );
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&blockade, &unit.now()]).await?;
    let mut released = rows.iter().map(travelling).collect::<Result<Vec<_>>>()?;
    released.sort_by_key(|goods| goods.shipment.id);
    let ends = released.iter().flat_map(|goods| goods.shipment.from.into_iter().chain([goods.destination]));
    let places = places(unit, &ends.collect::<Vec<_>>()).await?;
    released.iter().for_each(|goods| goods.publish(unit, &places));
    Ok(released.iter().filter_map(|goods| goods.receiver(&places)).collect())
}

pub async fn charge(unit: &Unit, city: CityId, march: MarchId, denarii: i32) -> Result<()> {
    if denarii <= 0 {
        return Ok(());
    }
    let what = Move::Debit(Purpose::Fleet(march));
    crossing::send(unit, &[Crossing { city, what, amount: denarii }], Delivery::WakeUp).await
}

/// The ships are paid, and Rome keeps the denarii. Or they are not, and the fleet does not sail.
pub async fn on_paid(unit: &mut Unit, march: MarchId, city: CityId, asked: i32, given: i32) -> Result<()> {
    if given == asked {
        let posting = Posting::new(format!("fleet {march}"));
        return ledger::post(unit, &[posting.with(DENARII, given.into(), Account::City(city), Account::Rome)]).await;
    }
    // the simulation takes everything or nothing. If it ever did something else, nobody loses it
    let credits: Vec<Crossing> = Crossing::credits(city, given.into()).collect();
    crossing::send(unit, &credits, Delivery::WhenAwake).await?;
    war::on_unpaid(unit, march, asked).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_small_shipments_do_not_save_anything() {
        let mut fleet = Fleet { port: 1, home: 2, ends: 0, percent: 20, searched: 0, captured: 0 };
        let taken: Vec<i32> = [1, 1, 1, 1, 1, 4, 1, 100].map(|quantity| fleet.search(quantity)).into();
        assert_eq!(taken, [0, 0, 0, 0, 1, 0, 1, 20]);
        assert_eq!((fleet.searched, fleet.captured), (110, 22));
    }
}
