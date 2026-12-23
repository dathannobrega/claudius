//! Goods that did not fit in a city. They wait outside of its walls, where everybody sees them: they get lost little by little
//! while the governor does nothing about it, and whoever wins a siege finds all of them.
//!
//! They are the shipments at the gates that the city refused when it was asked the last time, `gates.told`. What it was not
//! asked about yet, because it sleeps, is not outside: nobody knows whether it fits.

use super::config::millis;
use super::goods;
use super::ledger::{self, Account, Posting};
use super::shipments::{self, Departure};
use super::{config, places, resource_of};
use crate::empire::Unit;
use anyhow::Result;
use claudius_protocol::kinds::{FACTION_CITY, SYS_IMPORT};
use claudius_protocol::{
    ref_args, AccountId, BattleId, CityId, Millis, Missed, MissedKind, Notice, Outside, Resource, ShipmentId, SimInput,
    WorldUpdate,
};
use std::cmp::Reverse;
use std::collections::BTreeMap;
use tokio_postgres::types::ToSql;
use tokio_postgres::Row;

/// How often the time is counted. A pause of the server does not count.
const MINUTE: Millis = 60_000;

/// Loads that are lost at once of so many.
fn loss(resource: Resource, loads: i32) -> i32 {
    let config = &config().outside;
    let percent = if (1..=5).contains(&resource) { config.food_percent } else { config.percent };
    if percent == 0 {
        return 0;
    }
    ((i64::from(loads) * i64::from(percent) + 50) / 100).clamp(1, loads.max(1).into()) as i32
}

const COLUMNS: &str = "g.city, g.resource, g.told, g.loses_in, g.is_counting, g.counted";

fn outside(row: &Row) -> Result<Outside> {
    let (resource, loads) = (resource_of(row, 1)?, row.get(2));
    let loses = loss(resource, loads);
    let loses_at = (loses > 0 && row.get(4)).then(|| row.get::<_, Millis>(5) + row.get::<_, Millis>(3));
    Ok(Outside { city: row.get(0), resource, loads, loses, loses_at })
}

/// How many loads of a good are outside has changed: its governor and everybody else hear it.
pub async fn show(unit: &mut Unit, city: CityId, resource: Resource) -> Result<()> {
    let sql = format!(
        "select c.owner, coalesce((select sum(told) from gates where city = $1), 0)::int, {COLUMNS}
         from cities c left join gates g on g.city = c.id and g.resource = $2 and g.told > 0
         where c.id = $1 and c.neighbour = 0"
    );
    let row = unit.db().query_opt(&unit.prepare(&sql).await?, &[&city, &i16::from(resource)]).await?;
    let Some(row) = row else { return Ok(()) };
    let mut now = Outside { city, resource, loads: 0, loses: 0, loses_at: None };
    if let Some(loads) = row.get::<_, Option<i32>>(4) {
        let loses = loss(resource, loads);
        let loses_at = (loses > 0 && row.get(6)).then(|| row.get::<_, Millis>(7) + row.get::<_, Millis>(5));
        now = Outside { loads, loses, loses_at, ..now };
    }
    unit.publish_to(row.get(0), WorldUpdate::Outside(now));
    unit.publish(WorldUpdate::OutsideTotal { city, loads: row.get(1) });
    Ok(())
}

pub async fn snapshot(unit: &Unit, account: AccountId) -> Result<Vec<WorldUpdate>> {
    let sql = format!(
        "select {COLUMNS} from gates g join cities c on c.id = g.city where g.told > 0 and c.owner = $1
         order by g.city, g.resource"
    );
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&account]).await?;
    let mut updates = rows.iter().map(|row| Ok(WorldUpdate::Outside(outside(row)?))).collect::<Result<Vec<_>>>()?;
    let sql = "select g.city, sum(g.told)::int from gates g join cities c on c.id = g.city and c.neighbour = 0
               where g.told > 0 group by g.city order by g.city";
    let rows = unit.db().query(sql, &[]).await?;
    updates.extend(rows.iter().map(|row| WorldUpdate::OutsideTotal { city: row.get(0), loads: row.get(1) }));
    Ok(updates)
}

/// Another minute with the governor in his city, for each good that waits outside of one.
pub async fn count(unit: &mut Unit) -> Result<()> {
    let sql = format!(
        "select {COLUMNS}, c.owner, c.governor_present and c.battle is null from gates g join cities c on c.id = g.city
         where g.told > 0 and g.counted <= $1 order by g.city, g.resource for update of g"
    );
    let now = unit.now();
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&(now - MINUTE)]).await?;
    for row in &rows {
        let Outside { city, resource, loads, loses, .. } = outside(row)?;
        let (mut loses_in, was_counting, counted): (Millis, bool, Millis) = (row.get(3), row.get(4), row.get(5));
        let (owner, is_counting): (AccountId, bool) = (row.get(6), row.get(7));
        if is_counting && was_counting {
            loses_in -= (now - counted).clamp(0, 2 * MINUTE);
        }
        let is_lost = is_counting && loses_in <= 0 && loses > 0;
        if loses_in <= 0 {
            loses_in += millis(config().outside.period);
        }
        let sql = "update gates set loses_in = $3, is_counting = $4, counted = $5 where city = $1 and resource = $2";
        let args: [&(dyn ToSql + Sync); 5] = [&city, &i16::from(resource), &loses_in, &is_counting, &now];
        unit.db().execute(&unit.prepare(sql).await?, &args).await?;
        if is_lost {
            // what the city is asked for right now stays until the next minute
            let lost = take(unit, city, resource, loses).await?;
            if lost > 0 {
                let posting = Posting::new(format!("spoil {}", unit.next_ref().await?));
                let posting = posting.with(resource, lost.into(), Account::Transit(city), Account::Rome);
                ledger::post(unit, &[posting]).await?;
                unit.notify(owner, Notice::CargoLost { city, resource, lost, left: loads - lost });
            }
        }
        if is_lost || is_counting != was_counting || now - counted > 2 * MINUTE {
            show(unit, city, resource).await?;
        }
    }
    Ok(())
}

/// Up to so many loads leave from outside of the walls, those that came first before the others. They are still in
/// [`Account::Transit`] of the city: the caller says where they go. Returns how many.
pub async fn take(unit: &mut Unit, city: CityId, resource: Resource, most: i32) -> Result<i32> {
    let sql = "select least(g.told, (select coalesce(sum(s.quantity), 0) from shipments s
                                     where s.destination = $1 and s.resource = $2 and s.at_gates)
                                  - (select coalesce(sum(c.amount), 0) from crossings c
                                     where c.city = $1 and c.resource = $2 and c.purpose = 2))::int
               from gates g where g.city = $1 and g.resource = $2 and g.told > 0";
    let key: [&(dyn ToSql + Sync); 2] = [&city, &i16::from(resource)];
    let row = unit.db().query_opt(&unit.prepare(sql).await?, &key).await?;
    let taken = row.map_or(0, |row| row.get::<_, i32>(0)).min(most).max(0);
    if taken == 0 {
        return Ok(0);
    }
    let sql =
        "select id, quantity from shipments where destination = $1 and resource = $2 and at_gates order by arrives, id";
    let mut left = taken;
    let (mut gone, mut changed): (Vec<ShipmentId>, Option<(ShipmentId, i32)>) = (Vec::new(), None);
    for row in unit.db().query(&unit.prepare(sql).await?, &key).await? {
        let (id, quantity): (ShipmentId, i32) = (row.get(0), row.get(1));
        if left >= quantity {
            left -= quantity;
            gone.push(id);
        } else {
            changed = (left > 0).then_some((id, quantity - left));
            break;
        }
    }
    unit.db().execute(&unit.prepare("delete from shipments where id = any($1)").await?, &[&gone]).await?;
    let owner = places(unit, &[city]).await?.get(&city).map(|place| place.owner);
    if let Some((id, quantity)) = changed {
        let sql = format!("update shipments set quantity = $2 where id = $1 returning {}", shipments::COLUMNS);
        let row = unit.db().query_one(&unit.prepare(&sql).await?, &[&id, &quantity]).await?;
        if let Some(owner) = owner {
            unit.publish_to(owner, WorldUpdate::Shipment(shipments::travelling(&row)?.shipment));
        }
    }
    if let Some(owner) = owner {
        gone.into_iter().for_each(|id| unit.publish_to(owner, WorldUpdate::ShipmentGone(id)));
    }
    let sql = "update gates set told = told - $3 where city = $1 and resource = $2";
    unit.db().execute(&unit.prepare(sql).await?, &[&city, &i16::from(resource), &taken]).await?;
    let sql = "delete from gates g where city = $1 and resource = $2 and not exists (
                   select 1 from shipments s where s.destination = $1 and s.resource = $2 and s.at_gates)";
    unit.db().execute(&unit.prepare(sql).await?, &key).await?;
    show(unit, city, resource).await?;
    Ok(taken)
}

/// A besieged city does nothing: what it was asked to take in is still in its inbox, and it can be forgotten. To be called
/// before the city goes on.
async fn recall(unit: &Unit, city: CityId) -> Result<()> {
    let sql = "select ref, resource, amount from crossings where city = $1 and purpose = 2";
    for row in unit.db().query(&unit.prepare(sql).await?, &[&city]).await? {
        let (reference, resource): (i64, Resource) = (row.get(0), resource_of(&row, 1)?);
        let [low, high] = ref_args(reference);
        let input = |by_sea: bool| {
            let args = [low, high, resource.into(), row.get(2), by_sea.into()];
            postcard::to_stdvec(&SimInput::new(SYS_IMPORT, FACTION_CITY, args))
        };
        let inputs = [input(false)?, input(true)?];
        let sql = "delete from inbox where kind = 0 and stage = $1 and input = any($2)";
        if unit.db().execute(&unit.prepare(sql).await?, &[&city, &&inputs[..]]).await? == 0 {
            continue; // it has already done it, and the answer is on its way
        }
        unit.db().execute(&unit.prepare("delete from crossings where ref = $1").await?, &[&reference]).await?;
        let sql = "update gates set next_try = $3 where city = $1 and resource = $2";
        unit.db().execute(&unit.prepare(sql).await?, &[&city, &i16::from(resource), &unit.now()]).await?;
    }
    Ok(())
}

/// See [`super::sack`].
pub async fn sack(
    unit: &mut Unit,
    battle: BattleId,
    from: CityId,
    to: CityId,
    soldiers: i32,
    percent: i32,
) -> Result<()> {
    let places = places(unit, &[from, to]).await?;
    let Some(loser) = places.get(&from).map(|place| place.owner).filter(|_| from != to) else { return Ok(()) };
    let winner = places.get(&to).map(|place| place.owner);
    recall(unit, from).await?;
    let mut posting = Posting::new(format!("sack {battle}"));
    // where each of them is
    let mut found: BTreeMap<(Resource, Account), i32> = BTreeMap::new();
    let sql = "select city, resource from gates where city = $1 and told > 0 order by resource";
    for row in unit.db().query(&unit.prepare(sql).await?, &[&from]).await? {
        let resource = resource_of(&row, 1)?;
        let loads = take(unit, from, resource, i32::MAX).await?;
        found.insert((resource, Account::Transit(from)), loads);
    }
    for (resource, loads) in super::orders::take_hidden(unit, from).await? {
        found.insert((resource, Account::Market(from)), loads);
    }
    found.retain(|_, loads| *loads > 0);
    if found.is_empty() {
        return Ok(());
    }

    // the soldiers know what is worth the most
    let mut found: Vec<((Resource, Account), i32)> = found.into_iter().collect();
    found.sort_by_key(|((resource, _), _)| Reverse(goods::find(*resource).map_or(0, |good| good.price)));
    let carried = i64::from(soldiers) * i64::from(config().outside.loads_per_soldier) * i64::from(percent) / 100;
    let mut room = if winner.is_some() { carried.clamp(0, i32::MAX.into()) as i32 } else { 0 };
    let mut parcels: BTreeMap<Resource, i32> = BTreeMap::new();
    let (mut lost, mut taken) = (0, 0);
    for ((resource, account), loads) in found {
        let carried = loads.min(room);
        room -= carried;
        lost += loads;
        taken += carried;
        posting.transfer(resource, carried.into(), account, Account::Transit(to));
        posting.transfer(resource, (loads - carried).into(), account, Account::Rome);
        if carried > 0 {
            *parcels.entry(resource).or_default() += carried;
        }
    }
    ledger::post(unit, &[posting]).await?;
    for account in [Some(loser), winner].into_iter().flatten() {
        unit.notify(account, Notice::CargoSacked { battle, city: from, lost, taken });
    }
    let mut remember = |account, kind, quantity: i32| {
        let quantity = quantity.into();
        unit.remember(account, Missed { kind, city: from, resource: 0, battle, times: 1, quantity, denarii: 0 });
    };
    remember(loser, MissedKind::CargoSacked, lost);
    if let Some(winner) = winner.filter(|_| taken > 0) {
        remember(winner, MissedKind::SackedCargo, taken);
    }
    let departure = |(resource, quantity)| Departure { origin: Some(from), destination: to, resource, quantity };
    let departures: Vec<Departure> = parcels.into_iter().map(departure).collect();
    shipments::depart(unit, &departures, &places).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_lost() {
        const TIMBER: Resource = 7;
        const WHEAT: Resource = 1;
        assert_eq!([1, 9, 10, 136].map(|loads| loss(TIMBER, loads)), [1, 1, 1, 7]);
        assert_eq!([1, 14, 15, 136].map(|loads| loss(WHEAT, loads)), [1, 1, 2, 14]);
        let after = |resource, periods| (0..periods).fold(136, |loads, _| loads - loss(resource, loads));
        assert_eq!([1, 5, 11].map(|periods| after(TIMBER, periods)), [129, 105, 77]);
        assert_eq!([1, 5, 11].map(|periods| after(WHEAT, periods)), [122, 80, 42]);
    }
}
