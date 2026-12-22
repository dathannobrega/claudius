//! Seasons, rankings and what Rome asks for. See `src/goals.rs` of the server.

use crate::Millis;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GoalUpdate {
    /// The one that is being played.
    Season { number: i32, ends: Millis },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GoalNotice {
    SeasonOver { number: i32 },
}
