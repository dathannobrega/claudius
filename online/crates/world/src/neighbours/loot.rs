//! What whoever beats a neighbour takes. Each player has his own part of it: it is less after each of his victories, and grows back.

use super::config;
use crate::economy;
use crate::empire::Unit;
use crate::war;
use anyhow::Result;
use claudius_protocol::{AccountId, CityId, LootLeft, Millis, Resource, WorldUpdate};
use std::collections::BTreeMap;

/// What is left after more victories than this does not depend on those before.
const MOST_VICTORIES: i64 = 40;

/// How much of the loot there is for somebody who won at these moments, the first one first. From 0 to 1.
fn share(victories: &[Millis], now: Millis, left: f64, recovery: Millis) -> f64 {
    let grown = |share: f64, time: Millis| (share + time.max(0) as f64 / recovery as f64).min(1.0);
    let mut last: Option<(Millis, f64)> = None;
    for &victory in victories {
        let before = last.map_or(1.0, |(at, share)| grown(share, victory - at));
        last = Some((victory, before * left));
    }
    last.map_or(1.0, |(at, share)| grown(share, now - at))
}

fn recovery() -> Millis {
    config().loot_recovery.as_millis() as Millis
}

/// By neighbour, as the unit sees it. Without those that a player has not beaten.
async fn shares(unit: &Unit, account: AccountId, city: Option<CityId>) -> Result<BTreeMap<CityId, f64>> {
    let sql = "select city, finished from (
                   select b.city, b.finished, row_number() over (partition by b.city order by b.finished desc) as place
                   from battles b join cities c on c.id = b.city and c.neighbour > 0
                   where b.attacker = $1 and b.attacker_won and b.finished is not null and ($2::bigint is null or b.city = $2)
               ) v where place <= $3 order by city, finished";
    let mut victories: BTreeMap<CityId, Vec<Millis>> = BTreeMap::new();
    for row in unit.db().query(&unit.prepare(sql).await?, &[&account, &city, &MOST_VICTORIES]).await? {
        victories.entry(row.get(0)).or_default().push(row.get(1));
    }
    let left = f64::from(war::config().loot.repeated_percent) / 100.0;
    Ok(victories.into_iter().map(|(city, times)| (city, share(&times, unit.now(), left, recovery()))).collect())
}

/// What the winner of a siege takes from a neighbour, denarii included as the resource 0.
pub async fn loot(unit: &Unit, city: CityId, winner: AccountId) -> Result<Vec<(Resource, i32)>> {
    let sql = "select c.neighbour, s.produces from cities c join slots s on s.id = c.slot where c.id = $1";
    let row = unit.db().query_one(&unit.prepare(sql).await?, &[&city]).await?;
    let lands: Vec<i16> = row.get(1);
    let share = shares(unit, winner, Some(city)).await?.get(&city).copied().unwrap_or(1.0);
    let strength = config().strength(row.get(0));
    let of = |denarii: i32| (f64::from(denarii) * share) as i32;
    let mut loot = vec![(0, of(strength.loot_denarii))];
    let goods: Vec<Resource> = lands.into_iter().filter_map(|id| id.try_into().ok()).collect();
    loot.extend(economy::goods_worth(&goods, of(strength.loot_goods)));
    loot.retain(|(_, amount)| *amount > 0);
    Ok(loot)
}

/// For the player: the neighbours that do not have all of their loot for him, or only this one.
pub async fn loot_left(unit: &Unit, account: AccountId, city: Option<CityId>) -> Result<Vec<WorldUpdate>> {
    let mut shares = shares(unit, account, city).await?;
    shares.retain(|_, share| *share < 1.0);
    if shares.is_empty() {
        return Ok(Vec::new());
    }
    let cities: Vec<CityId> = shares.keys().copied().collect();
    let sql = "select id, neighbour from cities where id = any($1) order by id";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&cities]).await?;
    let left = |row: &tokio_postgres::Row| {
        let (city, at) = (row.get(0), unit.now());
        let (strength, share) = (config().strength(row.get(1)), shares[&city]);
        let loot = (f64::from(strength.loot_denarii + strength.loot_goods) * share) as i32;
        let whole_at = at + ((1.0 - share) * recovery() as f64).ceil() as Millis;
        WorldUpdate::LootLeft(LootLeft { city, loot, at, whole_at })
    };
    Ok(rows.iter().map(left).collect())
}

#[cfg(test)]
mod tests {
    use super::share;

    #[test]
    fn the_loot_grows_back() {
        const DAY: i64 = 24 * 3_600_000;
        let share = |victories: &[i64], now: i64| {
            let victories: Vec<i64> = victories.iter().map(|day| day * DAY).collect();
            let share = share(&victories, now * DAY, 0.5, 14 * DAY);
            (share * 1000.0).round() as i32
        };
        assert_eq!(share(&[], 5), 1000);
        // half of it is there again in a week
        assert_eq!([0, 1, 3, 7, 30].map(|day| share(&[0], day)), [500, 571, 714, 1000, 1000]);
        // one every day: it never ends
        let days: Vec<i64> = (0..30).collect();
        assert_eq!([0, 1, 2, 3, 4, 5].map(|day| share(&days[..day], day as i64)), [1000, 571, 357, 250, 196, 170]);
        assert_eq!(share(&days, 30), 143);
        // whoever comes back when it was whole does not pay for what he did before
        assert_eq!(share(&[0, 20], 20), share(&[20], 20));
        // two of the same moment, and a clock that went back
        assert_eq!((share(&[3, 3], 3), share(&[3], 2)), (250, 500));
    }
}
