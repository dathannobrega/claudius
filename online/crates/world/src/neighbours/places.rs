//! Where they settle.

use crate::economy::{self, distance};
use crate::empire::Unit;
use anyhow::Result;
use claudius_protocol::{Resource, SlotId};
use std::collections::{BTreeMap, BTreeSet};

/// At least so many sell each food and raw material, or it would be missing whenever one of them has sold everything.
const SELLERS: usize = 2;
/// With fewer than one in so many places that give it, a good is scarce: players should find it too.
const SCARCE: usize = 8;
/// Thousandths of the map. Closer to another neighbour than this they would be in each other's way.
const ELBOW_ROOM: i32 = 90;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holder {
    Nobody,
    Neighbour,
    Player,
}

#[derive(Clone, Debug)]
pub struct Land {
    pub slot: SlotId,
    pub position: (i16, i16),
    pub produces: Vec<Resource>,
    pub holder: Holder,
}

pub async fn load(unit: &Unit) -> Result<Vec<Land>> {
    let sql =
        "select s.id, s.x, s.y, s.produces, c.neighbour from slots s left join cities c on c.slot = s.id order by s.id";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[]).await?;
    let land = |row: &tokio_postgres::Row| Land {
        slot: row.get(0),
        position: (row.get(1), row.get(2)),
        produces: row.get::<_, Vec<i16>>(3).into_iter().map(|resource| resource as Resource).collect(),
        holder: match row.get::<_, Option<i16>>(4) {
            None => Holder::Nobody,
            Some(0) => Holder::Player,
            Some(_) => Holder::Neighbour,
        },
    };
    Ok(rows.iter().map(land).collect())
}

/// The place for one more: first those whose goods nobody else sells, and then those that are near the cities of players.
pub fn choose(lands: &[Land]) -> Option<SlotId> {
    let mut places: BTreeMap<Resource, usize> = BTreeMap::new();
    let mut sellers: BTreeMap<Resource, usize> = BTreeMap::new();
    for land in lands {
        for &resource in land.produces.iter().filter(|resource| economy::is_from_land(**resource)) {
            *places.entry(resource).or_default() += 1;
            *sellers.entry(resource).or_default() += usize::from(land.holder == Holder::Neighbour);
        }
    }
    let scarce: BTreeSet<Resource> =
        places.iter().filter(|(_, count)| *count * SCARCE < lands.len()).map(|(resource, _)| *resource).collect();
    let nearest = |land: &Land, holder| {
        let others = lands.iter().filter(|other| other.holder == holder && other.slot != land.slot);
        others.map(|other| distance(land.position, other.position)).min()
    };
    let merit = |land: &&Land| {
        let mut merit = 0;
        for resource in &land.produces {
            let Some(&count) = sellers.get(resource) else { continue };
            if count < SELLERS {
                merit += 1000 * (SELLERS - count) as i32;
            } else if scarce.contains(resource) {
                merit -= 1500;
            }
        }
        merit -= nearest(land, Holder::Player).unwrap_or(0);
        let crowd = nearest(land, Holder::Neighbour).unwrap_or(ELBOW_ROOM);
        (merit - 10 * (ELBOW_ROOM - crowd).max(0), std::cmp::Reverse(land.slot))
    };
    lands.iter().filter(|land| land.holder == Holder::Nobody).max_by_key(merit).map(|land| land.slot)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A map with a place every 100 thousandths. Iron is in 5 of its 100 places.
    fn map() -> Vec<Land> {
        let land = |index: i16| Land {
            slot: i32::from(index) + 1,
            position: (index % 10 * 100, index / 10 * 100),
            produces: match index {
                _ if index % 20 == 7 => vec![1, 6, 10],
                _ if index % 2 == 0 => vec![1, 2, 6],
                _ => vec![3, 7],
            },
            holder: Holder::Nobody,
        };
        (0..100).map(land).collect()
    }

    fn settle(lands: &mut [Land], count: usize) -> Vec<SlotId> {
        let one = |_| {
            let slot = choose(lands).unwrap();
            lands.iter_mut().find(|land| land.slot == slot).unwrap().holder = Holder::Neighbour;
            slot
        };
        (0..count).map(one).collect()
    }

    #[test]
    fn everything_is_sold_and_what_is_scarce_is_left() {
        let mut lands = map();
        lands[0].holder = Holder::Player;
        let slots = settle(&mut lands, 20);
        let sellers = |resource: Resource| {
            lands.iter().filter(|land| slots.contains(&land.slot) && land.produces.contains(&resource)).count()
        };
        for resource in [1, 2, 3, 6, 7] {
            assert!(sellers(resource) >= SELLERS, "{resource}");
        }
        assert_eq!(sellers(10), SELLERS, "the rest of the iron is for players");
        assert!(!slots.contains(&1));
    }

    #[test]
    fn they_come_near_the_players() {
        let mut lands = map();
        lands[99].holder = Holder::Player;
        let slots = settle(&mut lands, 20);
        let is_near = |slot: &&SlotId| distance(lands[**slot as usize - 1].position, (900, 900)) <= 600;
        assert!(slots.iter().filter(is_near).count() >= 17, "{slots:?}");
        let mut full = map();
        full.iter_mut().for_each(|land| land.holder = Holder::Player);
        assert_eq!(choose(&full), None);
    }
}
