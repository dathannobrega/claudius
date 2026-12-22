//! Market, ledger, shipments and trade with Rome. See "Money and goods" in docs/online/ARCHITECTURE.md.

use crate::empire::Unit;
use anyhow::Result;
use claudius_protocol::{AccountId, CityId, ClientMessage, ReplyValue, RequestError, SimEvent, WorldUpdate};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// `[economy]` in the configuration file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EconomyConfig {}

static CONFIG: OnceLock<EconomyConfig> = OnceLock::new();

/// Called once by the server, before anything else. The defaults apply if it never is.
pub fn configure(config: EconomyConfig) {
    let _ = CONFIG.set(config);
}

pub fn config() -> &'static EconomyConfig {
    CONFIG.get_or_init(EconomyConfig::default)
}

/// `PlaceOrder`, `CancelOrder` and `TradeWithRome`. On a refusal the caller drops the unit.
pub async fn handle_request(
    _unit: &mut Unit,
    _account: AccountId,
    _request: &ClientMessage,
) -> Result<Result<ReplyValue, RequestError>> {
    Ok(Err(RequestError::Invalid))
}

/// Events 0x100..0x200 of a city. Called once per event, in the same unit that marks it as seen.
pub async fn on_event(_unit: &mut Unit, _city: CityId, _event: &SimEvent) -> Result<()> {
    Ok(())
}

/// Called about once per second.
pub async fn on_timer(_unit: &mut Unit) -> Result<()> {
    Ok(())
}

/// Everything about the economy that this player may see, sent when connecting.
pub async fn snapshot(_unit: &Unit, _account: AccountId) -> Result<Vec<WorldUpdate>> {
    Ok(Vec::new())
}
