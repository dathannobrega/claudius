//! The commands of the governor. Mirror of `src/online/city_command.h`, where the arguments and the rules are explained.

use crate::{RawInput, FACTION_CITY, MAX_ARGS};

macro_rules! commands {
    ($($name:ident = $value:literal,)*) => {
        $(pub const $name: u16 = $value;)*

        /// Every command with its name in the C header, without the prefix `CITY_CMD_` or `SIM_CMD_`.
        pub const ALL: &[(&str, u16)] = &[$((stringify!($name), $value),)*];
    };
}

commands! {
    CONSTRUCT = 0x0001,
    REPAIR = 0x0002,
    BUILDING_MOTHBALL = 0x0100,
    MONUMENT_HALT = 0x0101,
    INDUSTRY_STOCKPILE = 0x0102,
    DISTRIBUTION_GOOD = 0x0103,
    DISTRIBUTION_ALL = 0x0104,
    DOCK_ROUTE = 0x0105,
    BARRACKS_PRIORITY = 0x0106,
    BARRACKS_DELIVERY = 0x0107,
    ROADBLOCK_PERMISSION = 0x0108,
    ROADBLOCK_ALL = 0x0109,
    STORAGE_RESOURCE = 0x010a,
    STORAGE_ALL = 0x010b,
    STORAGE_EMPTY = 0x010c,
    STORAGE_PERMISSION = 0x010d,
    DEPOT_ORDER = 0x010e,
    DEPOT_RECALL = 0x010f,
    TEMPLE_MODULE = 0x0110,
    MINT_OUTPUT = 0x0111,
    BUILDING_PASTE = 0x0112,
    TAX_RATE = 0x0200,
    WAGES = 0x0201,
    LABOR_PRIORITY = 0x0202,
    SALARY = 0x0203,
    DONATE = 0x0204,
    GIFT = 0x0205,
    FESTIVAL = 0x0206,
    GAMES = 0x0207,
    RACE_BET = 0x0208,
    REQUEST_DISPATCH = 0x0209,
    DISTANT_BATTLE = 0x020a,
    EMPIRE_SERVICE = 0x020b,
    DEBT_AGREEMENT = 0x020c,
    RESOURCE_STOCKPILE = 0x0300,
    RESOURCE_MOTHBALL = 0x0301,
    RESOURCE_TRADE = 0x0302,
    RESOURCE_LIMIT = 0x0303,
    TRADE_ROUTE_OPEN = 0x0304,
    TRADE_POLICY = 0x0305,
    MESSAGE_READ = 0x0400,
    MESSAGE_DELETE = 0x0401,
    MESSAGE_DELETE_ALL = 0x0402,
    LEGION_MOVE = 0x4000,
    LEGION_LAYOUT = 0x4001,
    LEGION_RETURN = 0x4002,
}

/// Flags of `CONSTRUCT`: the answers to the questions that the game asks.
pub const CONSTRUCT_FORTS: i32 = 1;
pub const CONSTRUCT_MONUMENTS: i32 = 2;
pub const CONSTRUCT_BRIDGES: i32 = 4;
pub const CONSTRUCT_REPAIR: i32 = 8;
pub const CONSTRUCT_MINES: i32 = 16;

/// Instead of a value, for the arguments that allow it.
pub const KEEP: i32 = -1;
pub const NEXT: i32 = -2;
pub const PREVIOUS: i32 = -3;

/// Size of a row of the map in the grid offsets that the commands use.
pub const GRID_SIZE: i32 = 162;

/// Fills an input of the governor. Panics with more than `MAX_ARGS` arguments.
pub fn command(kind: u16, args: &[i32]) -> RawInput {
    assert!(args.len() <= MAX_ARGS, "too many arguments");
    let mut input = RawInput { kind, faction: FACTION_CITY, argc: args.len() as u8, args: [0; MAX_ARGS] };
    input.args[..args.len()].copy_from_slice(args);
    input
}

/// Builds what is not dragged, or drags from one tile to another.
pub fn construct(building_type: i32, from: (i32, i32), to: (i32, i32), rotation: i32, flags: i32) -> RawInput {
    command(CONSTRUCT, &[building_type, from.0, from.1, to.0, to.1, rotation, 0, 1, flags])
}
