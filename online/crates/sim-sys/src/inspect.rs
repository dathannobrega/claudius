//! What the tests of the commands need to see of a city, and the part of the user interface that builds.
//! Mirror of `testkit/inspect.h`.

use crate::{commands::GRID_SIZE, RawInput, Sim, FACTION_CITY, MAX_ARGS};
use std::ffi::{c_char, c_int, CStr, CString};

extern "C" {
    fn inspect_get_map(map: *mut Map);
    fn inspect_terrain(x: c_int, y: c_int) -> u32;
    fn inspect_get_building(id: c_int, building: *mut Building) -> c_int;
    fn inspect_building_at(x: c_int, y: c_int) -> c_int;
    fn inspect_building_count() -> c_int;
    fn inspect_denarii() -> i64;
    fn inspect_goods(goods: *mut i64);
    fn inspect_value(name: *const c_char) -> c_int;
    fn inspect_show_preview(kind: c_int, x1: c_int, y1: c_int, x2: c_int, y2: c_int, rotation: c_int);
    fn inspect_refresh_preview();
    fn inspect_show_roamers(kind: c_int);
    fn inspect_hide_preview();
    fn inspect_release_mouse(kind: *mut u16, args: *mut i32) -> c_int;
    fn inspect_make_prosperous();
    fn inspect_employ();
    fn inspect_collapse(building_id: c_int);
    fn inspect_copy_settings(from_id: c_int, to_id: c_int, kind: *mut u16, args: *mut i32) -> c_int;
    fn inspect_rotate_camera(quarter_turns: c_int);
    fn inspect_tile_under_mouse(size: c_int, x: *mut c_int, y: *mut c_int);
    fn inspect_get_land_uses(uses: *mut LandUses);
    fn land_last_attempts() -> c_int;
    fn land_kind_name(index: c_int) -> *const c_char;
    fn land_survey_measure(survey: *mut LandSurvey, pieces: *mut u8);
    fn sim_snapshot_write_checksum(snapshot: *mut u8, size: usize);
}

const MAX_RESOURCES: usize = 32;

pub mod terrain {
    pub const TREE: u32 = 1 << 0;
    pub const ROCK: u32 = 1 << 1;
    pub const WATER: u32 = 1 << 2;
    pub const BUILDING: u32 = 1 << 3;
    pub const SHRUB: u32 = 1 << 4;
    pub const GARDEN: u32 = 1 << 5;
    pub const ROAD: u32 = 1 << 6;
    pub const AQUEDUCT: u32 = 1 << 8;
    pub const ELEVATION: u32 = 1 << 9;
    pub const ACCESS_RAMP: u32 = 1 << 10;
    pub const MEADOW: u32 = 1 << 11;
    pub const RUBBLE: u32 = 1 << 12;
    pub const NOT_CLEAR: u32 =
        TREE | ROCK | WATER | BUILDING | SHRUB | GARDEN | ROAD | AQUEDUCT | ELEVATION | ACCESS_RAMP | RUBBLE;
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Map {
    pub width: i32,
    pub height: i32,
    pub start_offset: i32,
    pub entry_x: i32,
    pub entry_y: i32,
    pub exit_x: i32,
    pub exit_y: i32,
}

impl Map {
    /// How the commands call a tile.
    pub fn grid_offset(&self, x: i32, y: i32) -> i32 {
        self.start_offset + x + y * GRID_SIZE
    }
}

/// Mirror of `land_survey` in `src/online/land_survey.h`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LandSurvey {
    pub size: i32,
    pub free: i32,
    pub main_piece: i32,
    pub main_room: i32,
    pub second_piece: i32,
    pub pockets: i32,
    pub pocket_tiles: i32,
    pub rock: i32,
    pub water: i32,
    pub raised: i32,
    pub is_exit_reached: i32,
}

/// Mirror of `inspect_land_uses`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LandUses {
    pub farms: i32,
    pub mines: i32,
    pub clay_pits: i32,
    pub lumber_yards: i32,
    pub docks: i32,
    pub fishing_points: i32,
    pub wharves: i32,
    pub bridges: i32,
    pub shortest_bridge: i32,
    pub is_river_open: i32,
}

/// Names of the kinds of `src/online/land.h`, as in `land:valley`.
pub fn land_kinds() -> Vec<String> {
    (0..)
        .map_while(|index| {
            // SAFETY: the function only returns texts of the program, or null
            let name = unsafe { land_kind_name(index) };
            (!name.is_null()).then(|| unsafe { CStr::from_ptr(name) }.to_str().expect("UTF-8").to_owned())
        })
        .collect()
}

/// Makes a snapshot good again after a test changed it.
pub fn write_checksum(snapshot: &mut [u8]) {
    assert!(snapshot.len() > 28, "not even the header");
    // SAFETY: writes in the header, and reads the rest
    unsafe { sim_snapshot_write_checksum(snapshot.as_mut_ptr(), snapshot.len()) }
}

pub const PIECE_OTHER: u8 = 1;
pub const PIECE_MAIN: u8 = 2;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Building {
    pub id: i32,
    pub kind: i32,
    pub state: i32,
    pub x: i32,
    pub y: i32,
    pub size: i32,
    pub grid_offset: i32,
    pub num_workers: i32,
    pub house_population: i32,
    pub house_level: i32,
    pub formation_id: i32,
    pub resources: [i32; MAX_RESOURCES],
}

// SAFETY of every call: the functions read or preview the city of this process, and `&mut Sim` proves that it exists
impl Sim {
    pub fn map(&mut self) -> Map {
        let mut map = Map::default();
        unsafe { inspect_get_map(&mut map) };
        map
    }

    /// How much room there is for a city, and for each tile of the grid whether it is in the main piece or in another one.
    pub fn land_survey(&mut self) -> (LandSurvey, Vec<u8>) {
        let mut survey = LandSurvey::default();
        let mut pieces = vec![0; (GRID_SIZE * GRID_SIZE) as usize];
        unsafe { land_survey_measure(&mut survey, pieces.as_mut_ptr()) };
        (survey, pieces)
    }

    pub fn land_uses(&mut self) -> LandUses {
        let mut uses = LandUses::default();
        unsafe { inspect_get_land_uses(&mut uses) };
        uses
    }

    /// How often the generator had to begin again for the last land, counting from 1.
    pub fn land_attempts(&mut self) -> i32 {
        unsafe { land_last_attempts() }
    }

    /// Flags of [`terrain`]. All of them outside of the map.
    pub fn terrain(&mut self, x: i32, y: i32) -> u32 {
        unsafe { inspect_terrain(x, y) }
    }

    pub fn building(&mut self, id: i32) -> Option<Building> {
        let mut building = Building::default();
        (unsafe { inspect_get_building(id, &mut building) } != 0).then_some(building)
    }

    pub fn building_at(&mut self, x: i32, y: i32) -> Option<Building> {
        let id = unsafe { inspect_building_at(x, y) };
        self.building(id)
    }

    pub fn buildings(&mut self) -> Vec<Building> {
        let count = unsafe { inspect_building_count() };
        (1..count).filter_map(|id| self.building(id)).collect()
    }

    pub fn buildings_of(&mut self, kind: i32) -> Vec<Building> {
        self.buildings().into_iter().filter(|b| b.kind == kind).collect()
    }

    /// Treasury and savings of the governor.
    pub fn denarii(&mut self) -> i64 {
        unsafe { inspect_denarii() }
    }

    /// Units of every resource in the buildings and on the way.
    pub fn goods(&mut self) -> [i64; MAX_RESOURCES] {
        let mut goods = [0; MAX_RESOURCES];
        unsafe { inspect_goods(goods.as_mut_ptr()) };
        goods
    }

    /// A setting of the city: `tax`, `wages`, `salary`... Panics if there is none with this name.
    pub fn value(&mut self, name: &str) -> i32 {
        let c_name = CString::new(name).expect("name");
        let value = unsafe { inspect_value(c_name.as_ptr()) };
        assert_ne!(value, -1, "unknown value {name}");
        value
    }

    pub fn show_preview(&mut self, kind: i32, from: (i32, i32), to: (i32, i32), rotation: i32) {
        unsafe { inspect_show_preview(kind, from.0, from.1, to.0, to.1, rotation) }
    }

    /// The client does it before every frame.
    pub fn refresh_preview(&mut self) {
        unsafe { inspect_refresh_preview() }
    }

    pub fn show_roamers(&mut self, kind: i32) {
        unsafe { inspect_show_roamers(kind) }
    }

    pub fn hide_preview(&mut self) {
        unsafe { inspect_hide_preview() }
    }

    /// Ends the drag that `show_preview` started: the command that the client would send.
    pub fn release_mouse(&mut self) -> Option<RawInput> {
        let mut input = RawInput { kind: 0, faction: FACTION_CITY, argc: 0, args: [0; MAX_ARGS] };
        input.argc = unsafe { inspect_release_mouse(&mut input.kind, input.args.as_mut_ptr()) } as u8;
        (input.argc > 0).then_some(input)
    }

    /// What a city only has after years: finished monuments, workers, soldiers, goods, savings, trade
    /// routes, and the emperor asking for some of it.
    pub fn make_prosperous(&mut self) {
        unsafe { inspect_make_prosperous() }
    }

    /// Every building gets all its workers, until the city calculates them again at the end of the day.
    pub fn employ(&mut self) {
        unsafe { inspect_employ() }
    }

    /// The building falls down and leaves rubble that can be repaired.
    pub fn collapse(&mut self, building: &Building) {
        unsafe { inspect_collapse(building.id) }
    }

    /// Copies the settings of a building and pastes them on another one: the command that the client would send.
    pub fn copy_settings(&mut self, from: &Building, to: &Building) -> Option<RawInput> {
        let mut input = RawInput { kind: 0, faction: FACTION_CITY, argc: 0, args: [0; MAX_ARGS] };
        let args = input.args.as_mut_ptr();
        input.argc = unsafe { inspect_copy_settings(from.id, to.id, &mut input.kind, args) } as u8;
        (input.argc > 0).then_some(input)
    }

    pub fn rotate_camera(&mut self, quarter_turns: i32) {
        unsafe { inspect_rotate_camera(quarter_turns) }
    }

    /// Where the mouse is to place a building with its northern corner at `corner`, as the camera is now.
    pub fn tile_under_mouse(&mut self, size: i32, corner: (i32, i32)) -> (i32, i32) {
        let (mut x, mut y) = corner;
        unsafe { inspect_tile_under_mouse(size, &mut x, &mut y) };
        (x, y)
    }
}
