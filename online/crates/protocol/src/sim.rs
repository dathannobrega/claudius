use serde::{Deserialize, Serialize};

pub const MAX_ARGS: usize = 16;

/// A change to a city, see `src/online/sim_types.h`. `kind` is a `sim_input_type`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimInput {
    pub kind: u16,
    pub faction: u8,
    pub args: Vec<i32>,
}

/// Something that happened in a city. `(tick, seq)` identifies it within the city.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimEvent {
    pub tick: u32,
    pub seq: u32,
    pub kind: u16,
    pub args: Vec<i32>,
}

impl SimInput {
    pub fn new(kind: u16, faction: u8, args: impl Into<Vec<i32>>) -> Self {
        SimInput { kind, faction, args: args.into() }
    }

    /// Only the server may create these.
    pub fn is_system(&self) -> bool {
        self.kind >= kinds::SYSTEM_FIRST
    }

    pub fn is_military(&self) -> bool {
        (kinds::MILITARY_FIRST..0x5000).contains(&self.kind)
    }
}

/// A 64-bit reference as two arguments: low, high.
pub fn ref_args(reference: i64) -> [i32; 2] {
    [reference as i32, (reference >> 32) as i32]
}

pub fn ref_from_args(low: i32, high: i32) -> i64 {
    (i64::from(high) << 32) | i64::from(low as u32)
}

/// `sim_input_type` and `sim_event_type`. City commands (below 0x4000) are opaque to the server.
pub mod kinds {
    pub const MILITARY_FIRST: u16 = 0x4000;
    pub const SYSTEM_FIRST: u16 = 0x8000;

    pub const CMD_LEGION_MOVE: u16 = 0x4000;
    pub const CMD_LEGION_LAYOUT: u16 = 0x4001;
    pub const CMD_LEGION_RETURN: u16 = 0x4002;
    pub const CMD_BATTLE_RETREAT_ALL: u16 = 0x4003;
    pub const CMD_LEGION_RALLY: u16 = 0x4004;
    pub const CMD_DEFENSE_DOCTRINE: u16 = 0x4005;
    pub const CMD_LEGION_WITHDRAW: u16 = 0x4006;
    pub const CMD_LEGION_STANCE: u16 = 0x4007;

    pub const SYS_TREASURY_CREDIT: u16 = 0x8000;
    pub const SYS_TREASURY_DEBIT: u16 = 0x8001;
    pub const SYS_EXPORT: u16 = 0x8002;
    pub const SYS_IMPORT: u16 = 0x8003;
    pub const SYS_TRIBUTE: u16 = 0x8004;
    pub const SYS_LEGION_DISPATCH: u16 = 0x8100;
    pub const SYS_LEGION_RETURN: u16 = 0x8101;
    pub const SYS_BATTLE_BEGIN: u16 = 0x8102;
    pub const SYS_BATTLE_ADD_LEGION: u16 = 0x8103;
    pub const SYS_BATTLE_CONTROL: u16 = 0x8104;
    pub const SYS_BATTLE_FINISH: u16 = 0x8105;
    pub const SYS_SET_SHIELD: u16 = 0x8106;
    pub const SYS_BATTLE_NUMBERS: u16 = 0x8107;
    pub const SYS_SET_ABSENCE: u16 = 0x8200;
    pub const SYS_RAISE_TOWN: u16 = 0x8300;

    pub const EVT_CITY_REPORT: u16 = 1;
    pub const EVT_CITY_LOST: u16 = 2;
    pub const EVT_TREASURY_DEBITED: u16 = 0x100;
    pub const EVT_EXPORTED: u16 = 0x101;
    pub const EVT_IMPORTED: u16 = 0x102;
    pub const EVT_TRIBUTE: u16 = 0x103;
    pub const EVT_LEGION_DEPARTED: u16 = 0x200;
    pub const EVT_LEGION_HOME: u16 = 0x201;
    pub const EVT_BATTLE_LEGION: u16 = 0x202;
    pub const EVT_BATTLE_ENDED: u16 = 0x203;
    pub const EVT_BATTLE_LOOT: u16 = 0x204;
    pub const EVT_BATTLE_FINISHED: u16 = 0x205;

    pub const FACTION_CITY: u8 = 1;
    pub const FACTION_ATTACKER: u8 = 2;
    /// On the side of the city.
    pub const FACTION_ALLY: u8 = 3;
    pub const CONTROL_HUMAN: i32 = 0;
    pub const CONTROL_AI: i32 = 1;
    pub const MAX_TRIBUTE_PERCENT: i32 = 50;
    pub const MAX_TOWN_POPULATION: i32 = 2000;
    pub const MAX_TOWN_LEGIONS: i32 = 6;
    pub const MAX_TOWN_TOWERS: i32 = 12;
}

/// `sim_war_number`: the numbers of the fights of a siege, in its order, each one with its name in `[war.fights]` of the
/// configuration, the least and the most that it can be. The usual ones are in `src/online/war_rules.c`.
pub const WAR_NUMBERS: [(&str, i32, i32); 15] = [
    ("truce_ticks", 0, 12_000),
    ("march_speed", 10, 100),
    ("damage_to_attackers", 10, 1000),
    ("damage_to_city", 10, 1000),
    ("damage_of_bolts", 0, 1000),
    ("wall_blow_ticks", 1, 100),
    ("wall_blows_of_heavy_infantry", 1, 1000),
    ("wall_blows_of_others", 1, 1000),
    ("tower_strength", 1, 200),
    ("withdrawal_ticks", 0, 1200),
    ("withdrawal_wait_ticks", 0, 12_000),
    ("withdrawal_morale", 0, 50),
    ("damage_in_line_of_attackers", 10, 100),
    ("damage_in_line_of_city", 10, 100),
    ("damage_behind_line", 100, 500),
];

/// Pairs of a number and its value that fit in one `SYS_BATTLE_NUMBERS`.
pub const WAR_NUMBERS_IN_INPUT: usize = (MAX_ARGS - 2) / 2;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_survive_the_trip() {
        for reference in [0, 1, 0x7fff_ffff, 0x8000_0000, 0xffff_ffff, 0x1_0000_0000, i64::MAX, -1] {
            let [low, high] = ref_args(reference);
            assert_eq!(ref_from_args(low, high), reference);
        }
    }
}
