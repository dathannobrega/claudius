//! Marches, sieges, blockades and their consequences. See "War" in docs/online/ARCHITECTURE.md.
//!
//! An army leaves its city, crosses the empire, waits for the hours in which the city can be besieged, fights on a copy of
//! it and comes back. Or it goes to a port, to close it or to keep it open, or to the city of an ally, to help to defend it.
//! All the state is in the tables of `migrations/0003_war.sql`, `0005_sea.sql`, `0010_reinforcements.sql` and `0016_revenge.sql`,
//! every change of it is one [`Unit`], and at every moment either the timer or an answer of a city moves it on. A city or a battle
//! that does not answer is asked again and, in the end, given up: nobody stays on the road, nor besieged, for ever.

mod audit;
mod cities;
mod config;
mod marches;
mod reinforcements;
mod revenge;
mod sea;
mod sieges;
#[cfg(test)]
pub mod tests;
mod timer;

use crate::empire::Unit;
use crate::neighbours;
use anyhow::{bail, ensure, Result};
use claudius_protocol::kinds::*;
use claudius_protocol::{
    ref_from_args, AccountId, BattleId, CityId, ClientMessage, ReplyValue, RequestError, SimEvent, StreamKey,
    WorldUpdate,
};
use std::sync::OnceLock;
use std::time::Duration;

pub use audit::audit;
pub use cities::window_minutes;
pub use config::{LootConfig, ReinforcementsConfig, SeaConfig, ShieldConfig, WarConfig};
pub use marches::on_unpaid;
#[cfg(test)]
pub use revenge::send as send_revenge;
pub use sieges::merit;

static CONFIG: OnceLock<WarConfig> = OnceLock::new();

/// Called once by the server, before anything else. The defaults apply if it never is.
pub fn configure(config: WarConfig) {
    let _ = CONFIG.set(config);
}

pub fn config() -> &'static WarConfig {
    CONFIG.get_or_init(WarConfig::default)
}

/// `SendMarch`, `SendFleet`, `Reinforce`, `RecallMarch` and `SetSiegeWindow`. On a refusal the caller drops the unit.
pub async fn handle_request(
    unit: &mut Unit,
    account: AccountId,
    request: &ClientMessage,
) -> Result<Result<ReplyValue, RequestError>> {
    match request {
        ClientMessage::SendMarch { from, to, formations, demand, .. } => {
            marches::send(unit, account, *from, *to, formations, *demand).await
        }
        ClientMessage::SendFleet { from, to, formations, mission, .. } => {
            marches::send_fleet(unit, account, *from, *to, formations, *mission).await
        }
        ClientMessage::Reinforce { from, to, formations, .. } => {
            marches::reinforce(unit, account, *from, *to, formations).await
        }
        ClientMessage::RecallMarch { march, .. } => marches::recall(unit, account, *march).await,
        ClientMessage::SetSiegeWindow { city, start_minute, .. } => {
            cities::set_window(unit, account, *city, *start_minute).await
        }
        _ => Ok(Err(RequestError::Invalid)),
    }
}

/// Events 0x200..0x300 of a city or battle. Called once per event, in the same unit that marks it as seen. Nevertheless, an
/// event that comes again changes nothing.
///
/// After `EVT_BATTLE_FINISHED` the caller, still in this unit, makes the state of the battle the new state of the city and
/// closes the battle stage.
pub async fn on_event(unit: &mut Unit, stage: StreamKey, event: &SimEvent) -> Result<()> {
    let [low, high, ref args @ ..] = event.args[..] else { bail!("an event without a reference: {event:?}") };
    let reference = ref_from_args(low, high);
    // legions also come and go while their city is besieged
    match (event.kind, args) {
        (EVT_LEGION_DEPARTED, &[_formation, figure_type, alive, max, morale, training]) => {
            let departure = marches::Departure { figure_type, alive, max, morale, training };
            return marches::on_departed(unit, reference, &departure).await;
        }
        (EVT_LEGION_HOME, &[_formation, alive]) => return marches::on_home(unit, reference, alive).await,
        _ => {}
    }
    ensure!(stage == StreamKey::Battle(reference), "an event of another battle: {event:?}");
    match (event.kind, args) {
        (EVT_BATTLE_LEGION, &[faction, slot, figure_type, initial, alive, morale]) => {
            sieges::on_legion(unit, reference, [faction, slot, figure_type, initial, alive, morale]).await
        }
        (EVT_BATTLE_ENDED, &[winner, reason, destroyed, _]) => {
            sieges::on_ended(unit, reference, winner, reason, destroyed).await
        }
        (EVT_BATTLE_LOOT, &[resource, amount]) => sieges::on_loot(unit, reference, resource, amount).await,
        (EVT_BATTLE_FINISHED, _) => sieges::on_finished(unit, reference).await,
        _ => bail!("an event that nobody understands: {event:?}"),
    }
}

/// The faction (`kinds::FACTION_*`) that an account plays in a battle. `None` if it may not enter.
pub async fn faction_of(unit: &Unit, battle: BattleId, account: AccountId) -> Result<Option<u8>> {
    sieges::faction_of(unit, battle, account).await
}

/// Called about once per second.
pub async fn on_timer(unit: &mut Unit) -> Result<()> {
    timer::run(unit).await?;
    Ok(())
}

/// Every march, battle and blockade that this player may see, sent when connecting. The same as receiving every update since the
/// beginning.
pub async fn snapshot(unit: &Unit, account: AccountId) -> Result<Vec<WorldUpdate>> {
    let mut updates = sieges::snapshot(unit).await?;
    updates.extend(sea::snapshot(unit).await?);
    let sea = &config().sea;
    updates.push(WorldUpdate::FleetCosts { blockade: sea.blockade_cost, escort: sea.escort_cost });
    updates.extend(marches::snapshot(unit, account).await?);
    updates.push(neighbours::garrisons());
    updates.extend(neighbours::loot_left(unit, account, None).await?);
    Ok(updates)
}

/// These players do not attack each other from now on: their armies on the way turn back, and their fleets open the ports. A
/// siege that has begun goes on.
pub async fn on_peace(unit: &mut Unit, one: AccountId, other: AccountId) -> Result<()> {
    marches::on_peace(unit, one, other).await
}

/// These players are not in the same alliance any more: the legions that one of them has in the city of the other go home.
/// Those that are fighting there do it after the battle.
pub async fn on_alliance_over(unit: &mut Unit, one: AccountId, other: AccountId) -> Result<()> {
    reinforcements::part(unit, one, other).await
}

/// A city that begins now has time to grow before anybody can attack it. The caller publishes the city.
pub async fn protect_new_city(unit: &Unit, city: CityId) -> Result<()> {
    shield(unit, city, config().shield.new_city).await
}

/// Nobody can attack the city for so long. The caller publishes it.
pub async fn shield(unit: &Unit, city: CityId, time: Duration) -> Result<()> {
    cities::raise_shield(unit, city, time).await?;
    Ok(())
}
