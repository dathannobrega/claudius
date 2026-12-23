//! Mirror of `src/online/sim_types.h`.

use serde::{Deserialize, Serialize};

pub const ABI_VERSION: u32 = 3;
pub const MAX_ARGS: usize = 16;

pub const FACTION_CITY: u8 = 1;
pub const FACTION_ATTACKER: u8 = 2;
/// Of a legion that somebody sent to help the city. Its governor commands it.
pub const FACTION_ALLY: u8 = 3;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RawInput {
    pub kind: u16,
    pub faction: u8,
    pub argc: u8,
    pub args: [i32; MAX_ARGS],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RawEvent {
    pub tick: u32,
    pub seq: u32,
    pub kind: u16,
    pub argc: u16,
    pub args: [i32; MAX_ARGS],
}

/// Current state of the city, for display and for the rules of the empire.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawSummary {
    pub tick: u32,
    pub year: i32,
    pub month: i32,
    pub day: i32,
    pub population: i32,
    pub treasury: i32,
    pub culture: i32,
    pub prosperity: i32,
    pub peace: i32,
    pub favor: i32,
    pub unemployment_percent: i32,
    pub num_legions: i32,
    pub in_battle: i32,
    pub is_coastal: i32,
    pub resource_count: i32,
    pub stored: [i32; 64],
    pub produces: [i32; 64],
}

impl Default for RawSummary {
    fn default() -> Self {
        // SAFETY: a struct of integers is valid when zeroed
        unsafe { std::mem::zeroed() }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Legion {
    pub formation_id: i32,
    pub faction: i32,
    pub figure_type: i32,
    pub alive: i32,
    pub max: i32,
    pub morale: i32,
    pub x: i32,
    pub y: i32,
    pub layout: i32,
    pub in_city: i32,
    pub has_military_training: i32,
}
