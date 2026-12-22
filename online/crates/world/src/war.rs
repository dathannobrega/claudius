//! Marches, sieges and their consequences. See "War" in docs/online/ARCHITECTURE.md.

use crate::empire::Unit;
use anyhow::Result;
use claudius_protocol::{
    AccountId, BattleId, ClientMessage, ReplyValue, RequestError, SimEvent, StreamKey, WorldUpdate,
};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// `[war]` in the configuration file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WarConfig {
    pub siege_window_minutes: u16,
}

impl Default for WarConfig {
    fn default() -> Self {
        WarConfig { siege_window_minutes: 240 }
    }
}

static CONFIG: OnceLock<WarConfig> = OnceLock::new();

/// Called once by the server, before anything else. The defaults apply if it never is.
pub fn configure(config: WarConfig) {
    let _ = CONFIG.set(config);
}

pub fn config() -> &'static WarConfig {
    CONFIG.get_or_init(WarConfig::default)
}

/// `SendMarch`, `RecallMarch` and `SetSiegeWindow`. On a refusal the caller drops the unit.
pub async fn handle_request(
    _unit: &mut Unit,
    _account: AccountId,
    _request: &ClientMessage,
) -> Result<Result<ReplyValue, RequestError>> {
    Ok(Err(RequestError::Invalid))
}

/// Events 0x200..0x300 of a city or battle. Called once per event, in the same unit that marks it as seen.
///
/// After `EVT_BATTLE_FINISHED` the caller, still in this unit, makes the state of the battle the new state of the city and
/// closes the battle stage.
pub async fn on_event(_unit: &mut Unit, _stage: StreamKey, _event: &SimEvent) -> Result<()> {
    Ok(())
}

/// The faction (`kinds::FACTION_*`) that an account plays in a battle. `None` if it may not enter.
pub async fn faction_of(_unit: &Unit, _battle: BattleId, _account: AccountId) -> Result<Option<u8>> {
    Ok(None)
}

/// Called about once per second.
pub async fn on_timer(_unit: &mut Unit) -> Result<()> {
    Ok(())
}

/// Every march and battle that this player may see, sent when connecting.
pub async fn snapshot(_unit: &Unit, _account: AccountId) -> Result<Vec<WorldUpdate>> {
    Ok(Vec::new())
}
