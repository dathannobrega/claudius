//! Why to go on: seasons with winners, rankings and what Rome asks for.

use crate::empire::Unit;
use anyhow::Result;
use claudius_protocol::{AccountId, CityId, Resource, WorldUpdate};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// `[goals]` in the configuration.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GoalsConfig {}

static CONFIG: OnceLock<GoalsConfig> = OnceLock::new();

/// Called once by the server, before anything else. The defaults apply if it never is.
pub fn configure(config: GoalsConfig) {
    let _ = CONFIG.set(config);
}

pub fn config() -> &'static GoalsConfig {
    CONFIG.get_or_init(GoalsConfig::default)
}

/// Called about once per second.
pub async fn on_timer(_unit: &mut Unit) -> Result<()> {
    Ok(())
}

/// What happens in the empire and counts for something. Everybody who knows of one calls [`on_deed`], in the same unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deed {
    /// A month went by. The ratings are those of the advisors, 0 to 100.
    Month { city: CityId, population: i32, culture: i32, prosperity: i32, peace: i32 },
    /// Goods changed hands between two cities, or between a city and Rome (`None`). It is called once per deal.
    Trade { seller: Option<CityId>, buyer: Option<CityId>, resource: Resource, quantity: i32, unit_price: i32 },
    /// A siege with a winner. The losses are soldiers.
    Siege { attacker: CityId, defender: CityId, attacker_won: bool, attacker_losses: i32, defender_losses: i32 },
}

pub async fn on_deed(_unit: &mut Unit, _deed: Deed) -> Result<()> {
    Ok(())
}

/// Everything that this player may see, sent when connecting. The same as receiving every update since the beginning.
pub async fn snapshot(_unit: &Unit, _account: AccountId) -> Result<Vec<WorldUpdate>> {
    Ok(Vec::new())
}
