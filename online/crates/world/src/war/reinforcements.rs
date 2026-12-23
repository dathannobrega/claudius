//! Legions that camp in the city of an ally and help to defend it.
//!
//! They are there until one of both governors calls them back or sends them home, or until the alliance between them ends.
//! In a siege they fight for the city from its first minute, or from the moment in which they arrive, unless there is peace
//! between their governor and the attacker. Whoever governs the city commands them.

use super::config::MAX_ALLIES;
use super::marches::{self, Army, State};
use super::sieges::{self, Siege};
use super::{cities, config};
use crate::empire::Unit;
use crate::goals::{self, Deed};
use crate::society;
use anyhow::{Context, Result};
use claudius_protocol::kinds::*;
use claudius_protocol::{ref_args, AccountId, CityId, HelpEnd, MarchId, Notice, SimInput};
use std::collections::BTreeSet;

/// Morale of soldiers who had time to rest. The simulation takes the most that a legion can have.
const RESTED: i32 = 100;

/// Legions of allies that a city takes: one more than it has itself. Until its first report nobody knows how many those are.
fn room(garrison: Option<i32>) -> i64 {
    let most = config().reinforcements.max_legions;
    garrison.map_or(most, |legions| most.min(legions.max(0) + 1)).into()
}

/// Whether so many more legions may go to the city. Those that are on their way have their place.
pub async fn has_room(unit: &Unit, city: CityId, legions: usize) -> Result<bool> {
    let sql = "select count(*) from marches m join legions l on l.march = m.id
               where m.target = $1 and m.mission = 3 and m.state in (0, 1, 7) and (l.state = 0 or (l.state = 1 and l.alive > 0))";
    let there: i64 = unit.db().query_one(&unit.prepare(sql).await?, &[&city]).await?.get(0);
    Ok(there + legions as i64 <= room(goals::legions_of(unit, city).await?))
}

/// The soldiers left their city.
pub fn announce(unit: &mut Unit, army: &Army) {
    if let Some(host) = army.defender {
        let Army { id: march, origin: from, target: city, soldiers, arrives, .. } = *army;
        unit.notify(host, Notice::HelpComing { march, from, city, soldiers, arrives });
    }
}

/// The army is in the city, or in front of those who besiege it: their lines are not closed.
pub async fn arrive(unit: &mut Unit, army: &mut Army) -> Result<()> {
    let city = cities::find(unit, army.target).await?;
    let is_welcome = match &city {
        Some(city) => society::are_allied(unit, army.owner, city.owner).await?,
        None => false,
    };
    let Some(city) = city.filter(|_| is_welcome) else { return army.go_home(unit, army.journey).await };
    (army.state, army.due) = (State::Camped, None);
    if let Some(battle) = city.battle {
        if let Some(siege) = sieges::load(unit, battle).await?.filter(Siege::goes_on) {
            join(unit, army, &siege, true).await?;
        }
    }
    army.save(unit, true).await?;
    if let Some(battle) = army.battle {
        sieges::publish(unit, battle).await?;
    }
    on_change(unit, army.target).await?;
    let Army { id: march, origin: from, target: city, soldiers, battle, .. } = *army;
    for account in [Some(army.owner), army.defender].into_iter().flatten() {
        unit.notify(account, Notice::HelpArrived { march, from, city, soldiers, battle });
    }
    Ok(())
}

/// A siege begins: whoever camps in the city fights from the first minute. `false` if nobody does.
pub async fn join_all(unit: &mut Unit, siege: &Siege) -> Result<bool> {
    let mut has_help = false;
    let sql = "select id from marches where target = $1 and state = 7 order by arrives, id";
    for row in unit.db().query(&unit.prepare(sql).await?, &[&siege.city]).await? {
        let mut army = load(unit, row.get(0)).await?;
        if join(unit, &mut army, siege, false).await? {
            army.save(unit, true).await?;
            unit.notify(army.owner, Notice::SiegeStarted { battle: siege.id, city: siege.city });
            has_help = true;
        }
    }
    Ok(has_help)
}

/// `false` if the army stays in the camp. The caller saves it.
async fn join(unit: &Unit, army: &mut Army, siege: &Siege, is_late: bool) -> Result<bool> {
    if army.owner == siege.attacker || society::are_at_peace(unit, army.owner, siege.attacker).await? {
        return Ok(false);
    }
    let sql = "select coalesce(max(slot) + 1, 0)::int from battle_allies where battle = $1";
    let first: i32 = unit.db().query_one(&unit.prepare(sql).await?, &[&siege.id]).await?.get(0);
    let sql = "select ref, figure_type, alive, max, morale, training from legions
               where march = $1 and state = 1 and alive > 0 order by slot";
    let legions = unit.db().query(&unit.prepare(sql).await?, &[&army.id]).await?;
    if first as usize + legions.len() > MAX_ALLIES {
        return Ok(false);
    }
    let [low, high] = ref_args(siege.id);
    for (slot, legion) in (first..).zip(&legions) {
        let (reference, alive): (i64, i32) = (legion.get(0), legion.get(2));
        let sql = "insert into battle_allies (battle, slot, legion, soldiers) values ($1, $2, $3, $4)";
        unit.db().execute(&unit.prepare(sql).await?, &[&siege.id, &(slot as i16), &reference, &alive]).await?;
        let morale = if is_late { legion.get(4) } else { RESTED };
        let (kind, max, training) = (legion.get(1), legion.get(3), legion.get(5));
        let args = [low, high, slot, kind, alive, max, morale, training, FACTION_ALLY.into(), is_late.into()];
        siege.push(unit, &SimInput::new(SYS_BATTLE_ADD_LEGION, FACTION_ALLY, args)).await?;
    }
    army.battle = Some(siege.id);
    Ok(true)
}

/// Each legion has lost what the simulation says. Those without a report did not fight. Returns the losses of all.
pub async fn bury(unit: &Unit, siege: &Siege) -> Result<i32> {
    let sql = "update legions l set alive = least(l.alive, r.alive), morale = r.morale
               from battle_allies a join battle_legions r on r.battle = a.battle and r.slot = a.slot
               where a.battle = $1 and r.faction = $2 and l.ref = a.legion and l.state = 1";
    unit.db().execute(&unit.prepare(sql).await?, &[&siege.id, &i16::from(FACTION_ALLY)]).await?;
    let sql = "select coalesce(sum(losses), 0)::int from battle_helpers where battle = $1";
    Ok(unit.db().query_one(&unit.prepare(sql).await?, &[&siege.id]).await?.get(0))
}

/// The battle is over, with the losses of [`bury`]. The survivors go back to the camp.
pub async fn disband(unit: &mut Unit, siege: &Siege) -> Result<()> {
    let sql = "select id from marches where helps = $1 order by id";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&siege.id]).await?;
    for row in &rows {
        let mut army = load(unit, row.get(0)).await?;
        army.battle = None;
        army.send_dead_home(unit).await?;
        let is_allied = match army.defender {
            Some(host) => society::are_allied(unit, army.owner, host).await?,
            None => false,
        };
        if army.soldiers == 0 {
            army.finish(unit).await?;
        } else if is_allied {
            army.save(unit, true).await?;
        } else {
            leave(unit, &mut army, HelpEnd::NoAlliance).await?;
        }
    }
    if !rows.is_empty() {
        on_change(unit, siege.city).await?;
    }
    Ok(())
}

/// Whoever fought hears how it was, and has his part of the glory if the city won. Somebody else pays the loot.
pub async fn thank(unit: &mut Unit, siege: &Siege, has_winner: bool) -> Result<()> {
    let sql = "select owner, origin, soldiers, losses from battle_helpers where battle = $1 and has_fought
               order by first_slot";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&siege.id]).await?;
    let won = !siege.outcome.attacker_won;
    let mut thanked = BTreeSet::new();
    for row in &rows {
        let (account, from, came, losses): (AccountId, CityId, i32, i32) =
            (row.get(0), row.get(1), row.get(2), row.get(3));
        let (battle, city, soldiers) = (siege.id, siege.city, came - losses);
        unit.notify(account, Notice::HelpFought { battle, city, won, soldiers, losses });
        // two armies of the same governor are not two deeds
        if won && has_winner && thanked.insert(account) {
            goals::on_deed(unit, Deed::Help { helper: from, attacker: siege.origin }).await?;
        }
    }
    Ok(())
}

/// By one of both governors, or because they are not allies any more. `false` if they cannot go now.
pub async fn call_back(unit: &mut Unit, army: &mut Army, reason: HelpEnd) -> Result<bool> {
    let (was_seen, was_there) = (army.is_seen(), army.state == State::Camped);
    if was_there && army.battle.is_none() {
        leave(unit, army, reason).await?;
        on_change(unit, army.target).await?;
        return Ok(true);
    }
    if !army.turn_back(unit).await? {
        return Ok(false);
    }
    tell_end(unit, army, reason, was_seen);
    Ok(true)
}

/// From the camp.
async fn leave(unit: &mut Unit, army: &mut Army, reason: HelpEnd) -> Result<()> {
    army.go_home(unit, army.journey).await?;
    tell_end(unit, army, reason, true);
    Ok(())
}

fn tell_end(unit: &mut Unit, army: &Army, reason: HelpEnd, was_seen: bool) {
    let Army { id: march, origin: from, target: city, soldiers, .. } = *army;
    let host = army.defender.filter(|_| was_seen && reason != HelpEnd::SentHome);
    let owner = Some(army.owner).filter(|_| reason != HelpEnd::Recalled);
    for account in owner.into_iter().chain(host) {
        unit.notify(account, Notice::HelpLeft { march, from, city, soldiers, reason });
    }
}

/// These players are not allies any more. Whoever is fighting goes home after the battle.
pub async fn part(unit: &mut Unit, one: AccountId, other: AccountId) -> Result<()> {
    let sql = "select m.id from marches m join cities c on c.id = m.target
               where m.mission = 3 and m.state in (0, 1, 7)
                   and ((m.owner = $1 and c.owner = $2) or (m.owner = $2 and c.owner = $1))
               order by m.id";
    for row in unit.db().query(&unit.prepare(sql).await?, &[&one, &other]).await? {
        let mut army = load(unit, row.get(0)).await?;
        call_back(unit, &mut army, HelpEnd::NoAlliance).await?;
    }
    Ok(())
}

/// Everybody sees how many soldiers of allies are in a city, and whoever is on his way to attack it hears it.
async fn on_change(unit: &mut Unit, id: CityId) -> Result<()> {
    let Some(city) = unit.city(id).await? else { return Ok(()) };
    let allied_soldiers = city.allied_soldiers;
    unit.publish_city(id).await?;
    let sql = "select id, owner from marches where target = $1 and mission = 0 and state in (0, 1, 2) order by id";
    for row in unit.db().query(&unit.prepare(sql).await?, &[&id]).await? {
        let march = row.get(0);
        unit.notify(row.get(1), Notice::GarrisonChanged { march, city: id, allied_soldiers });
    }
    Ok(())
}

async fn load(unit: &Unit, id: MarchId) -> Result<Army> {
    marches::load(unit, id).await?.context("an army that has just been there")
}
