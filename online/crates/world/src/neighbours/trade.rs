//! What they offer in the market. The amounts are of all of them together, however many they are.

use super::config;
use crate::economy::{self, Offer, GOODS};
use crate::empire::Unit;
use anyhow::Result;
use claudius_protocol::{CityId, Resource, Side};
use std::cmp::Reverse;

/// Of one unit: everybody else waits meanwhile.
const MAX_RENEWED: i64 = 2;

pub struct Trader {
    pub city: CityId,
    pub produces: Vec<Resource>,
}

/// Those whose time has come offer everything again.
pub async fn renew(unit: &mut Unit) -> Result<()> {
    let sql = "select c.id, s.produces from cities c join slots s on s.id = c.slot where c.neighbour > 0 order by c.id";
    let trader = |row: &tokio_postgres::Row| Trader {
        city: row.get(0),
        produces: row.get::<_, Vec<i16>>(1).into_iter().map(|resource| resource as Resource).collect(),
    };
    let traders: Vec<Trader> = unit.db().query(&unit.prepare(sql).await?, &[]).await?.iter().map(trader).collect();
    // after a pause of the server they do not make up for the time that was lost
    let sql = "update neighbours n set renews = case when old.renews + $2 > $1 then old.renews + $2 else $1 + $2 end
               from (select city, renews from neighbours where renews <= $1 order by renews, city limit $3) old
               where n.city = old.city returning n.city";
    let period = config().period.as_millis() as i64;
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&unit.now(), &period, &MAX_RENEWED]).await?;
    for row in &rows {
        let city = row.get(0);
        economy::keep_offers(unit, city, &offers(&traders, city)).await?;
    }
    Ok(())
}

/// The part of the one with this number of so many, so that all the parts together are the whole.
fn part(total: i32, index: usize, count: usize) -> i32 {
    let until = |index: usize| i64::from(total) * index as i64 / count as i64;
    (until(index + 1) - until(index)) as i32
}

/// A mix of both numbers, so that not all the goods have the same buyers.
fn mixed(city: CityId, resource: Resource) -> u64 {
    let mixed = (city as u64 ^ u64::from(resource) << 32).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    (mixed ^ mixed >> 29).wrapping_mul(0xbf58_476d_1ce4_e5b9)
}

/// It sells what its land gives, and buys a part of what it lacks.
pub fn offers(traders: &[Trader], city: CityId) -> Vec<Offer> {
    let config = config();
    let mut offers = Vec::new();
    for good in &GOODS {
        let Some(quota) = config.goods.get(good.name) else { continue };
        let (sellers, mut buyers): (Vec<&Trader>, Vec<&Trader>) =
            traders.iter().partition(|trader| trader.produces.contains(&good.id));
        buyers.sort_by_key(|trader| Reverse(mixed(trader.city, good.id)));
        buyers.truncate(config.buyers as usize);
        for (side, total, traders, percent) in [
            (Side::Sell, quota.sells, sellers, config.sells_at_percent),
            (Side::Buy, quota.buys, buyers, config.buys_at_percent),
        ] {
            let Some(index) = traders.iter().position(|trader| trader.city == city) else { continue };
            let quantity = part(total, index, traders.len()).min(economy::config().max_quantity);
            if quantity > 0 {
                offers.push(Offer { side, resource: good.id, quantity, unit_price: good.at(percent) });
            }
        }
    }
    offers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parts_are_the_whole() {
        for (total, count) in [(240, 7), (6, 4), (3, 5), (0, 3), (1, 1)] {
            let parts: Vec<i32> = (0..count).map(|index| part(total, index, count)).collect();
            assert_eq!(parts.iter().sum::<i32>(), total);
            assert!(parts.iter().max().unwrap() - parts.iter().min().unwrap() <= 1, "{parts:?}");
        }
    }

    #[test]
    fn however_many_they_are_they_offer_the_same() {
        let lands: [&[Resource]; 5] = [&[1, 6, 10], &[2, 7, 8], &[3, 9, 13], &[4, 11, 14], &[5, 12, 1]];
        for count in [5, 10, 40] {
            let trader = |index: usize| Trader { city: index as CityId + 7, produces: lands[index % 5].into() };
            let traders: Vec<Trader> = (0..count).map(trader).collect();
            let all: Vec<(CityId, Offer)> = traders
                .iter()
                .flat_map(|trader| offers(&traders, trader.city).into_iter().map(|offer| (trader.city, offer)))
                .collect();
            for good in &GOODS {
                let total = |side| {
                    let of = all.iter().filter(|(_, offer)| offer.side == side && offer.resource == good.id);
                    of.map(|(_, offer)| offer.quantity).sum::<i32>()
                };
                let quota = config().goods[good.name];
                let largest = economy::config().max_quantity * (count as i32 / 5).max(1);
                assert_eq!(total(Side::Buy), quota.buys, "{} of {count}", good.name);
                assert!(total(Side::Sell) >= quota.sells.min(largest) || !good.from_land, "{} of {count}", good.name);
            }
            assert!(all.iter().all(|(city, offer)| {
                let trader = traders.iter().find(|trader| trader.city == *city).unwrap();
                trader.produces.contains(&offer.resource) == (offer.side == Side::Sell)
            }));
        }
    }
}
