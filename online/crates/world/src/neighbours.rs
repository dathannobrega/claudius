//! Cities that the server governs. They trade with the players, and are the first ones to be attacked. See "Neighbours" in
//! docs/online/ARCHITECTURE.md.
//!
//! A neighbour is only rows: one in `cities`, with its strength, and one in `neighbours`. What others would ask its
//! simulation, the empire answers for it. Only a battle needs a real town, and [`raise_town`] makes it.

mod config;
mod places;
mod prices;
#[cfg(test)]
mod tests;
mod town;
mod trade;

use crate::economy;
use crate::empire::Unit;
use crate::{atlas, war};
use anyhow::{Context, Result};
use claudius_protocol::{CityId, Garrison, Resource, SlotId, WorldUpdate};
use std::sync::OnceLock;

pub use config::{NeighboursConfig, PricesConfig, Strength};
pub use prices::snapshot;
pub use town::raise as raise_town;

static CONFIG: OnceLock<NeighboursConfig> = OnceLock::new();

/// Called once by the server, before anything else. The defaults apply if it never is.
pub fn configure(config: NeighboursConfig) {
    let _ = CONFIG.set(config);
}

pub fn config() -> &'static NeighboursConfig {
    CONFIG.get_or_init(NeighboursConfig::default)
}

/// A place whose neighbour has just come, and has no business with anybody yet, is still free for a player. Needs a slot `s`.
/// `{now}` and `{settling}` are milliseconds.
fn is_moving(now: &str, settling: &str) -> String {
    format!(
        "exists (select 1 from cities c join neighbours n on n.city = c.id
                 where c.slot = s.id and c.battle is null and n.settled + {settling} > {now})"
    )
}

/// For a query with a slot `s`: whether a player cannot found a city there, at the time `$2`.
pub fn is_taken() -> String {
    let settling = config().settling.as_millis();
    let is_moving = is_moving("$2::bigint", &settling.to_string());
    format!("(exists (select 1 from cities c where c.slot = s.id) and not {is_moving})")
}

/// Called about once per second.
pub async fn on_timer(unit: &mut Unit) -> Result<()> {
    let sql = "select (select count(*) from cities where neighbour > 0),
                   (select count(*) from slots s where not exists (select 1 from cities c where c.slot = s.id)),
                   not exists (select 1 from neighbour_prices where renews > $1),
                   exists (select 1 from neighbours where renews <= $1)";
    let row = unit.db().query_one(&unit.prepare(sql).await?, &[&unit.now()]).await?;
    let (neighbours, free): (i64, i64) = (row.get(0), row.get(1));
    let config = config();
    // one at a time, so that nobody waits for it
    if neighbours < config.count.into() && free > config.min_free_places.into() {
        settle(unit).await?;
    } else if row.get(2) {
        prices::turn(unit).await?;
    } else if row.get(3) {
        trade::renew(unit).await?;
    }
    Ok(())
}

/// One more neighbour, in the best place that is left.
async fn settle(unit: &mut Unit) -> Result<()> {
    let lands = places::load(unit).await?;
    let Some(slot) = places::choose(&lands) else { return Ok(()) };
    let settled: i64 = unit.db().query_one("select count(*) from neighbours", &[]).await?.get(0);
    let strength = config().strength_of(settled as usize);
    let sql = "insert into cities (slot, owner, name, population, neighbour)
               select s.id, a.id, s.name, $2, $3 from slots s, accounts a where s.id = $1 and a.public_key = '' returning id";
    let population = config().strength(strength).population;
    let row = unit.db().query_opt(&unit.prepare(sql).await?, &[&slot, &population, &strength]).await?;
    let city: CityId = row.context("the account of the neighbours does not exist")?.get(0);
    unit.db().execute("insert into neighbours (city, settled, renews) values ($1, 0, 0)", &[&city]).await?;
    arrive(unit, city, slot).await?;
    tracing::info!(city, slot, strength, "a neighbour settles");
    Ok(())
}

/// It has just come to this place: until it has settled nobody attacks it and it does not trade.
async fn arrive(unit: &mut Unit, city: CityId, slot: SlotId) -> Result<()> {
    let time = config().settling;
    let sql = "update neighbours set settled = $2, renews = $3 where city = $1";
    let trades = unit.now() + time.as_millis() as i64;
    unit.db().execute(&unit.prepare(sql).await?, &[&city, &unit.now(), &trades]).await?;
    war::shield(unit, city, time).await?;
    unit.publish_city(city).await?;
    let slot = atlas::slot(unit, slot).await?;
    unit.publish(WorldUpdate::Slot(slot));
    Ok(())
}

/// A player founds a city here, in the same unit. If he chose the place before a neighbour came, it settles somewhere else.
pub async fn make_way(unit: &mut Unit, slot: SlotId) -> Result<()> {
    let sql = format!(
        "select c.id from slots s join cities c on c.slot = s.id
         where s.id = $1 and c.neighbour > 0 and {}",
        is_moving("$2::bigint", "$3::bigint")
    );
    let settling = config().settling.as_millis() as i64;
    let row = unit.db().query_opt(&unit.prepare(&sql).await?, &[&slot, &unit.now(), &settling]).await?;
    let Some(city) = row.map(|row| row.get::<_, CityId>(0)) else { return Ok(()) };
    let lands = places::load(unit).await?;
    let Some(other) = places::choose(&lands) else { return Ok(()) };
    let sql = "update cities c set slot = s.id, name = s.name from slots s where c.id = $1 and s.id = $2";
    unit.db().execute(&unit.prepare(sql).await?, &[&city, &other]).await?;
    tracing::info!(city, slot, other, "a neighbour makes way for a player");
    arrive(unit, city, other).await
}

/// What the winner of a siege takes from a neighbour, denarii included as the resource 0. `victories` are those that he has
/// had against it lately.
pub async fn loot(unit: &Unit, city: CityId, victories: i64) -> Result<Vec<(Resource, i32)>> {
    let sql = "select c.neighbour, s.produces from cities c join slots s on s.id = c.slot where c.id = $1";
    let row = unit.db().query_one(&unit.prepare(sql).await?, &[&city]).await?;
    let lands: Vec<i16> = row.get(1);
    let part = (f64::from(war::config().loot.repeated_percent) / 100.0).powi(victories.min(100) as i32);
    let strength = config().strength(row.get(0));
    let of = |denarii: i32| (f64::from(denarii) * part) as i32;
    let mut loot = vec![(0, of(strength.loot_denarii))];
    let goods: Vec<Resource> = lands.into_iter().filter_map(|id| id.try_into().ok()).collect();
    loot.extend(economy::goods_worth(&goods, of(strength.loot_goods)));
    loot.retain(|(_, amount)| *amount > 0);
    Ok(loot)
}

/// What everybody may know about the garrisons, by strength.
pub fn garrisons() -> WorldUpdate {
    let garrison = |strength: &Strength| Garrison {
        legions: strength.legions,
        soldiers: strength.legions * strength.soldiers,
        towers: strength.towers,
        has_walls: strength.walls,
        loot: strength.loot_denarii + strength.loot_goods,
    };
    WorldUpdate::Garrisons(config().strength.iter().map(garrison).collect())
}
