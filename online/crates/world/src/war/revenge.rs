//! A city that the server governs was beaten, and its people come after the winner. See "Neighbours" in
//! docs/online/ARCHITECTURE.md.
//!
//! It is a siege as any other, with the hours and the shield of the city, but a small one: it is short, breaks little, takes nothing
//! and changes neither shields nor tributes. The army has no simulation to come from nor to go back to.

use super::cities::{self, City};
use super::config::millis;
use super::marches::{Army, State, AWAY, OVER};
use super::sieges::Siege;
use crate::economy;
use crate::empire::Unit;
use crate::neighbours::{self, RevengeConfig, Strength};
use anyhow::{Context, Result};
use claudius_protocol::{AccountId, CityId, MarchId, Notice, MIN_ARMY_SOLDIERS};

/// `figure_type` of the engine, one for each legion: legionaries, javelins, legionaries and infantry, again and again.
const TYPES: [i32; 4] = [13, 11, 13, 92];
const WHOLE_LEGION: i32 = 16;
/// They are angry, not trained.
const MORALE: i32 = 70;
const TRAINING: i32 = 0;

fn config() -> &'static RevengeConfig {
    &neighbours::config().revenge
}

/// The neighbour of this siege was beaten.
pub async fn on_defeat(unit: &mut Unit, siege: &Siege) -> Result<()> {
    let sql = "select random() * 100 < $1::float8";
    let chance = f64::from(config().chance);
    if unit.db().query_one(&unit.prepare(sql).await?, &[&chance]).await?.get(0) {
        send(unit, siege.city, siege.origin).await?;
    }
    Ok(())
}

/// Whoever is protected, governs a small city or has just had such a visit is left in peace. `None` then.
pub async fn send(unit: &mut Unit, from: CityId, to: CityId) -> Result<Option<MarchId>> {
    let (Some(origin), Some(target)) = (cities::find(unit, from).await?, cities::find(unit, to).await?) else {
        return Ok(None);
    };
    if !may_come(unit, from, &target).await? {
        return Ok(None);
    }
    let now = unit.now();
    // when the governor said that he would be there
    let arrives = target.next_opening(now + millis(config().delay));
    let detect_at = (arrives - millis(config().warning)).max(now);
    let sql = "insert into marches (owner, origin, target, state, journey, departed, arrives, due, detect_at, needed, is_revenge)
               values ($1, $2, $3, 1, $4, $5, $6, $6, $7, $8, true) returning id";
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 8] =
        [&origin.owner, &from, &to, &(arrives - now), &now, &arrives, &detect_at, &MIN_ARMY_SOLDIERS];
    let id: MarchId = unit.db().query_one(&unit.prepare(sql).await?, &args).await?.get(0);
    let strength = strength_of(unit, from).await?;
    for slot in 0..strength.legions {
        let reference = unit.next_ref().await?;
        let sql = "insert into legions (ref, march, slot, formation, state, figure_type, max, morale, training, departed, alive)
                   values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $10)";
        let figure_type = TYPES[slot as usize % TYPES.len()];
        let args: [&(dyn tokio_postgres::types::ToSql + Sync); 10] = [
            &reference,
            &id,
            &(slot as i16),
            &(slot + 1),
            &AWAY,
            &figure_type,
            &WHOLE_LEGION,
            &MORALE,
            &TRAINING,
            &strength.soldiers,
        ];
        unit.db().execute(&unit.prepare(sql).await?, &args).await?;
    }
    tracing::info!(march = id, from, to, arrives, "a neighbour comes for revenge");
    Ok(Some(id))
}

async fn may_come(unit: &Unit, from: CityId, target: &City) -> Result<bool> {
    let is_in_peace = target.is_neighbour
        || target.is_shielded(unit.now())
        || target.population < super::config().shield.min_population;
    if is_in_peace {
        return Ok(false);
    }
    // its garrison can only be in one place, and nobody has to defend himself every day
    let sql = "select not exists (select 1 from marches where is_revenge and origin = $1 and state <> 5)
                   and not exists (select 1 from marches m join cities c on c.id = m.target
                                   where m.is_revenge and c.owner = $2 and (m.state <> 5 or m.departed > $3))";
    let recently = unit.now() - millis(config().rest);
    let owner: AccountId = target.owner;
    Ok(unit.db().query_one(&unit.prepare(sql).await?, &[&from, &owner, &recently]).await?.get(0))
}

async fn strength_of(unit: &Unit, city: CityId) -> Result<&'static Strength> {
    let sql = "select neighbour from cities where id = $1";
    let row = unit.db().query_opt(&unit.prepare(sql).await?, &[&city]).await?;
    Ok(neighbours::config().strength(row.context("a neighbour that does not exist")?.get(0)))
}

/// What the city that resisted gets, once the fallen are counted. The more of them, the more: to hide behind the walls until they
/// leave is worth nothing.
pub async fn prize(unit: &Unit, siege: &Siege) -> Result<i32> {
    let sql = "select coalesce(sum(departed), 0)::bigint from legions where march = $1";
    let came: i64 = unit.db().query_one(&unit.prepare(sql).await?, &[&siege.march]).await?.get(0);
    let strength = strength_of(unit, siege.origin).await?;
    let whole = i64::from(strength.loot_denarii + strength.loot_goods) * i64::from(config().prize_percent) / 100;
    let fallen = i64::from(siege.outcome.attacker_losses.max(0)).min(came);
    Ok((whole * fallen / came.max(1)) as i32)
}

pub async fn pay(unit: &mut Unit, siege: &Siege, denarii: i32) -> Result<()> {
    if denarii <= 0 {
        return Ok(());
    }
    economy::deliver_loot(unit, siege.origin, siege.city, &[], denarii).await?;
    unit.notify(siege.defender, Notice::Prize { battle: siege.id, city: siege.city, denarii });
    Ok(())
}

/// It is over, wherever they are. Their town is always whole, so nobody has to go back to it.
pub async fn disperse(unit: &mut Unit, army: &mut Army) -> Result<()> {
    let sql = "update legions set state = $2, look_at = null, home = alive where march = $1 and state < $2";
    unit.db().execute(&unit.prepare(sql).await?, &[&army.id, &OVER]).await?;
    if army.state == State::Over {
        return Ok(());
    }
    army.finish(unit).await
}
