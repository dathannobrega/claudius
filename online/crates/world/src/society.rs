//! What players are to each other: pacts, alliances and messages.

use crate::empire::Unit;
use anyhow::Result;
use claudius_protocol::{AccountId, ReplyValue, RequestError, SocietyRequest, WorldUpdate};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// `[society]` in the configuration.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SocietyConfig {}

static CONFIG: OnceLock<SocietyConfig> = OnceLock::new();

/// Called once by the server, before anything else. The defaults apply if it never is.
pub fn configure(config: SocietyConfig) {
    let _ = CONFIG.set(config);
}

pub fn config() -> &'static SocietyConfig {
    CONFIG.get_or_init(SocietyConfig::default)
}

/// Called about once per second.
pub async fn on_timer(_unit: &mut Unit) -> Result<()> {
    Ok(())
}

/// On a refusal the caller drops the unit.
pub async fn handle_request(
    _unit: &mut Unit,
    _account: AccountId,
    _request: &SocietyRequest,
) -> Result<Result<ReplyValue, RequestError>> {
    Ok(Err(RequestError::Refused))
}

/// Whether these players may not attack each other. The war asks when an army leaves and again when it arrives.
pub async fn are_at_peace(_unit: &Unit, _one: AccountId, _other: AccountId) -> Result<bool> {
    Ok(false)
}

/// Everything that this player may see, sent when connecting. The same as receiving every update since the beginning.
pub async fn snapshot(_unit: &Unit, _account: AccountId) -> Result<Vec<WorldUpdate>> {
    Ok(Vec::new())
}
