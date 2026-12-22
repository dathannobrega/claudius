//! Cities that the server governs. They trade with the players, and are the first ones to be attacked.

use crate::empire::Unit;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// `[neighbours]` in the configuration.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NeighboursConfig {}

static CONFIG: OnceLock<NeighboursConfig> = OnceLock::new();

/// Called once by the server, before anything else. The defaults apply if it never is.
pub fn configure(config: NeighboursConfig) {
    let _ = CONFIG.set(config);
}

pub fn config() -> &'static NeighboursConfig {
    CONFIG.get_or_init(NeighboursConfig::default)
}

/// Called about once per second.
pub async fn on_timer(_unit: &mut Unit) -> Result<()> {
    Ok(())
}
