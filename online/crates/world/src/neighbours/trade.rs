//! What they offer in the market. The amounts are of all of them together, however many they are.

use super::config;
use super::prices::{self, Level, Levels};
use crate::economy::{self, Good, Offer, Quota, GOODS};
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

pub async fn traders(unit: &Unit) -> Result<Vec<Trader>> {
    let sql = "select c.id, s.produces from cities c join slots s on s.id = c.slot where c.neighbour > 0 order by c.id";
    let trader = |row: &tokio_postgres::Row| Trader {
        city: row.get(0),
        produces: row.get::<_, Vec<i16>>(1).into_iter().map(|resource| resource as Resource).collect(),
    };
    Ok(unit.db().query(&unit.prepare(sql).await?, &[]).await?.iter().map(trader).collect())
}

/// Those whose time has come offer everything, at the prices of this period.
pub async fn renew(unit: &mut Unit) -> Result<()> {
    let sql = "update neighbours n set renews = (select min(renews) from neighbour_prices)
               from (select city from neighbours where renews <= $1 order by renews, city limit $2) old
               where n.city = old.city returning n.city";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&unit.now(), &MAX_RENEWED]).await?;
    if rows.is_empty() {
        return Ok(());
    }
    let (traders, levels) = (traders(unit).await?, prices::load(unit).await?);
    for row in &rows {
        let city = row.get(0);
        economy::offer(unit, city, &offers(&traders, &levels, city)).await?;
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

/// Who sells this good and who buys it. The land of the first ones gives it.
fn sides<'a>(traders: &'a [Trader], good: &Good) -> (Vec<&'a Trader>, Vec<&'a Trader>) {
    let (sellers, mut buyers): (Vec<&Trader>, Vec<&Trader>) =
        traders.iter().partition(|trader| trader.produces.contains(&good.id));
    buyers.sort_by_key(|trader| Reverse(mixed(trader.city, good.id)));
    buyers.truncate(config().buyers as usize);
    (sellers, buyers)
}

/// The loads of each one of them.
fn parts(total: i32, count: usize) -> impl Iterator<Item = i32> {
    (0..count).map(move |index| part(total, index, count).min(economy::config().max_quantity))
}

/// What all of them together offer of this good in one period.
pub fn offered(traders: &[Trader], good: &Good) -> Quota {
    let Some(quota) = config().goods.get(good.name) else { return Quota::default() };
    let (sellers, buyers) = sides(traders, good);
    Quota { buys: parts(quota.buys, buyers.len()).sum(), sells: parts(quota.sells, sellers.len()).sum() }
}

/// It sells what its land gives, and buys a part of what it lacks. The first loads at the best price, and the last ones at the
/// worst.
pub fn offers(traders: &[Trader], levels: &Levels, city: CityId) -> Vec<Offer> {
    let config = config();
    let mut offers: Vec<Offer> = Vec::new();
    for good in &GOODS {
        let Some(quota) = config.goods.get(good.name) else { continue };
        let level = levels.get(&good.id).copied().unwrap_or_else(Level::first);
        let (sellers, buyers) = sides(traders, good);
        for (side, total, traders) in [(Side::Sell, quota.sells, sellers), (Side::Buy, quota.buys, buyers)] {
            let Some(index) = traders.iter().position(|trader| trader.city == city) else { continue };
            let quantity = parts(total, traders.len()).nth(index).unwrap_or(0);
            for (step, unit_price) in level.steps(&config.prices, good, side).into_iter().enumerate() {
                // of a few loads more are cheap than dear
                let quantity = part(quantity, 2 - step, 3);
                match offers.last_mut() {
                    _ if quantity == 0 => {}
                    Some(last) if (last.side, last.resource, last.unit_price) == (side, good.id, unit_price) => {
                        last.quantity += quantity
                    }
                    _ => offers.push(Offer { side, resource: good.id, quantity, unit_price }),
                }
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
    fn a_third_of_the_loads_has_each_price() {
        let traders = [Trader { city: 7, produces: vec![7] }];
        let sells: Vec<(i32, i32)> = (offers(&traders, &Levels::new(), 7).iter())
            .filter(|offer| offer.side == Side::Sell)
            .map(|offer| (offer.quantity, offer.unit_price))
            .collect();
        // 240 loads of timber, but no order has more than 200
        assert_eq!(sells, [(67, 62), (67, 67), (66, 77)]);
        assert_eq!([2, 1, 0].map(|index| part(2, index, 3)), [1, 1, 0]);
    }

    #[test]
    fn however_many_they_are_they_offer_the_same() {
        let lands: [&[Resource]; 5] = [&[1, 6, 10], &[2, 7, 8], &[3, 9, 13], &[4, 11, 14], &[5, 12, 1]];
        for count in [5, 10, 40] {
            let trader = |index: usize| Trader { city: index as CityId + 7, produces: lands[index % 5].into() };
            let traders: Vec<Trader> = (0..count).map(trader).collect();
            let all: Vec<(CityId, Offer)> = traders
                .iter()
                .flat_map(|trader| {
                    offers(&traders, &Levels::new(), trader.city).into_iter().map(|offer| (trader.city, offer))
                })
                .collect();
            for good in &GOODS {
                let total = |side| {
                    let of = all.iter().filter(|(_, offer)| offer.side == side && offer.resource == good.id);
                    of.map(|(_, offer)| offer.quantity).sum::<i32>()
                };
                let quota = config().goods[good.name];
                let largest = economy::config().max_quantity * (count as i32 / 5).max(1);
                assert_eq!(total(Side::Buy), quota.buys, "{} of {count}", good.name);
                let all = offered(&traders, good);
                assert_eq!((all.buys, all.sells), (total(Side::Buy), total(Side::Sell)), "{} of {count}", good.name);
                assert!(total(Side::Sell) >= quota.sells.min(largest) || !good.from_land, "{} of {count}", good.name);
            }
            assert!(all.iter().all(|(city, offer)| {
                let trader = traders.iter().find(|trader| trader.city == *city).unwrap();
                trader.produces.contains(&offer.resource) == (offer.side == Side::Sell)
            }));
        }
    }
}
