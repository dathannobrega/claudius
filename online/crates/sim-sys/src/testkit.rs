//! Builds populated cities for the tests. Mirror of `testkit/testkit.h`.

use crate::{Sim, SimError};
use std::ffi::{c_char, c_int, CStr};
use std::path::Path;

extern "C" {
    fn testkit_build_city(seed: u32) -> c_int;
    fn testkit_before_tick(tick: u32, events: c_int);
    fn testkit_event(event: c_int, seed: u32);
    fn testkit_get_stats(stats: *mut Stats);
    fn testkit_set_garrison(legions: c_int, soldiers: c_int, training: c_int, morale: c_int) -> c_int;
    fn testkit_set_garrison_of(
        types: *const i32,
        legions: c_int,
        soldiers: c_int,
        training: c_int,
        morale: c_int,
    ) -> c_int;
    fn testkit_build_walls(distance: c_int, towers: c_int, has_gates: c_int) -> c_int;
    fn testkit_delete_fort(formation_id: c_int) -> c_int;
    fn testkit_count_foreigners() -> c_int;
    fn testkit_kill_soldiers(is_invader: c_int) -> c_int;
    fn testkit_count_resting(formation_id: c_int) -> c_int;
    fn testkit_look_at_legion(formation_id: c_int, out: *mut i32) -> c_int;
    fn testkit_count_manned_towers() -> c_int;
    fn testkit_strike(days: c_int, striker_id: c_int) -> c_int;
    fn testkit_count_strikes() -> c_int;
    fn testkit_flee_at_border(formation_id: c_int, num_outside: *mut i32) -> c_int;
    fn testkit_set_sentiment(value: c_int);
    fn testkit_count_natives_at_war() -> c_int;
    fn testkit_pacify_natives();
    fn testkit_get_figures(kind: c_int, ids: *mut i32, max: c_int) -> c_int;
    fn testkit_block_exit() -> c_int;
    fn testkit_dig_moat(x_center: c_int, y_center: c_int, distance: c_int);
    fn testkit_get_map_points(points: *mut i32);
    fn war_get_battle(info: *mut BattleInfo) -> c_int;
    fn war_get_legions(faction: c_int, legions: *mut BattleLegion, max: c_int) -> c_int;
    fn war_get_rally_point(formation_id: c_int, x: *mut c_int, y: *mut c_int, layout: *mut c_int) -> c_int;
    fn war_get_defense_doctrine() -> c_int;
    fn war_set_player_faction(faction: c_int);
    fn war_get_player_faction() -> c_int;
    fn war_in_battle() -> c_int;
    fn testkit_remove_war_from_snapshot(snapshot: *mut u8, size: usize) -> usize;
    fn testkit_remove_siege_from_snapshot(snapshot: *mut u8, size: usize) -> usize;
    fn testkit_remove_tactics_from_snapshot(snapshot: *mut u8, size: usize) -> usize;
    fn testkit_describe_war_number(number: c_int, values: *mut i32) -> *const c_char;
    fn war_get_withdrawal(formation_id: c_int, withdrawal: *mut Withdrawal);
    fn war_get_stance(formation_id: c_int, stance: *mut Stance);
    fn sim_set_online(online: c_int);
}

pub const TICKS_PER_MONTH: u32 = 800;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub buildings: i32,
    pub houses: i32,
    pub figures: i32,
    pub population: i32,
    pub legions: i32,
    pub soldiers: i32,
    pub enemies: i32,
    pub natives: i32,
    pub animals: i32,
    pub bridges: i32,
    pub docks: i32,
    pub towers: i32,
    pub gatehouses: i32,
    pub ruins_on_fire: i32,
    pub monuments: i32,
    pub ships: i32,
    pub traders: i32,
    pub figure_types: i32,
    pub building_types: i32,
}

/// Mirror of `war_battle_info` in `src/online/war.h`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BattleInfo {
    pub battle_lo: u32,
    pub battle_hi: u32,
    pub is_fighting: i32,
    pub has_ended: i32,
    pub winner: i32,
    pub end_reason: i32,
    pub ticks_left: i32,
    pub objective_x: i32,
    pub objective_y: i32,
    pub objective_radius: i32,
    pub capture_ticks: i32,
    pub capture_ticks_needed: i32,
    pub buildings_before: i32,
    pub buildings_destroyed: i32,
    pub damage_cap_percent: i32,
    pub city_control: i32,
    pub attacker_control: i32,
    /// `war_stage`: 0 approach, 1 breach, 2 streets, 3 heart.
    pub stage: i32,
    pub rout_ticks: i32,
    pub rout_ticks_needed: i32,
    pub wall_x: i32,
    pub wall_y: i32,
    pub truce_ticks_left: i32,
}

/// Mirror of `war_legion_info` in `src/online/war.h`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BattleLegion {
    pub formation_id: i32,
    pub faction: i32,
    pub slot: i32,
    pub figure_type: i32,
    pub initial: i32,
    pub alive: i32,
    pub morale: i32,
    pub is_broken: i32,
    pub can_rally: i32,
    pub is_retreating: i32,
}

/// Mirror of `war_withdrawal` in `src/online/war.h`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Withdrawal {
    /// `war_withdrawal_state`: 0 impossible, 1 no fight, 2 ready, 3 goes on, 4 too soon, 5 broken.
    pub state: i32,
    pub ticks_left: i32,
    pub morale_cost: i32,
}

/// Mirror of `war_stance_info` in `src/online/war.h`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stance {
    pub can_choose: i32,
    /// `sim_stance`: 0 none, 1 holds its place.
    pub stance: i32,
    /// `war_stance_action`: 0 in place, 1 obeys, 2 attacks.
    pub action: i32,
    /// Direction, or -1 while it does not stand in line.
    pub front: i32,
    pub damage_in_line: i32,
    pub damage_behind_line: i32,
}

/// Name of a `sim_war_number`, with its usual value, the least and the most.
pub fn describe_war_number(number: i32) -> Option<(String, [i32; 3])> {
    let mut values = [0; 3];
    // SAFETY: three values are written, and the name is a constant
    let name = unsafe { testkit_describe_war_number(number, values.as_mut_ptr()) };
    // SAFETY: as above
    (!name.is_null()).then(|| (unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned(), values))
}

/// Where the soldiers of a legion are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Whereabouts {
    pub x: i32,
    pub y: i32,
    pub alive: i32,
    pub fighting: i32,
    /// Where the legion looks, 0 to 7 from the north clockwise.
    pub direction: i32,
    /// They are neither on their way nor in a fight.
    pub standing: i32,
}

/// Unusual things that can happen to a city. Same order as in `testkit.h`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Fire,
    Collapse,
    Invasion,
    Uprising,
    Festival,
    Games,
    Plague,
    Natives,
    LegionsOut,
    LegionsHome,
    Caesar,
    Repair,
    Unrest,
    Rich,
}

impl Event {
    pub const ALL: [Event; 14] = [
        Event::Fire,
        Event::Collapse,
        Event::Invasion,
        Event::Uprising,
        Event::Festival,
        Event::Games,
        Event::Plague,
        Event::Natives,
        Event::LegionsOut,
        Event::LegionsHome,
        Event::Caesar,
        Event::Repair,
        Event::Unrest,
        Event::Rich,
    ];
}

impl Sim {
    /// Founds a city on `map`, builds it and lets it grow for some months.
    pub fn new_populated_city(&mut self, map: &Path, rules: &str, seed: u32, months: u32) -> Result<Stats, SimError> {
        self.new_city(map, rules, seed)?;
        // SAFETY: a city is loaded
        unsafe { testkit_build_city(seed) };
        for _ in 0..months * TICKS_PER_MONTH {
            self.before_test_tick(false);
            self.step();
            while self.poll_event().is_some() {}
        }
        Ok(self.stats())
    }

    /// Call it before every tick of a test city. Helps the city every day and, with `events`, makes something unusual happen
    /// from time to time: always the same at the same tick, so runs can be compared.
    pub fn before_test_tick(&mut self, events: bool) {
        // SAFETY: a city is loaded
        unsafe { testkit_before_tick(self.tick(), events.into()) }
    }

    pub fn make_happen(&mut self, event: Event) {
        let seed = self.tick();
        // SAFETY: a city is loaded
        unsafe { testkit_event(event as c_int, seed) }
    }

    /// Fills the first legions of the city with resting soldiers, the others stay empty. Returns how many got soldiers.
    pub fn set_garrison(&mut self, legions: i32, soldiers: i32, training: bool, morale: i32) -> i32 {
        // SAFETY: a city is loaded
        unsafe { testkit_set_garrison(legions, soldiers, training.into(), morale) }
    }

    /// The same with soldiers of these types, whatever the forts of the city were built for.
    pub fn set_garrison_of(&mut self, types: &[i32], soldiers: i32, training: bool, morale: i32) -> i32 {
        // SAFETY: a city is loaded, and the engine reads one type for each legion
        unsafe { testkit_set_garrison_of(types.as_ptr(), types.len() as c_int, soldiers, training.into(), morale) }
    }

    /// Surrounds the senate with walls and manned towers. Returns the number of towers, or `None` if there was no space.
    pub fn build_walls(&mut self, distance: i32, towers: i32, gates: bool) -> Option<i32> {
        // SAFETY: a city is loaded
        let result = unsafe { testkit_build_walls(distance, towers, gates.into()) };
        (result > 0).then(|| result - 1)
    }

    /// The governor removes the fort of a legion, which is gone within one day of the game.
    pub fn delete_fort(&mut self, formation_id: i32) -> bool {
        // SAFETY: a city is loaded
        unsafe { testkit_delete_fort(formation_id) != 0 }
    }

    /// What the client does when the attacker goes back to the main menu in the middle of the siege.
    /// Returns whether the single player game would still be at war, and the faction of the player there.
    pub fn leave_online_game_as_attacker(&mut self) -> (bool, i32) {
        // SAFETY: the engine is only used by the thread that owns `self`
        unsafe {
            war_set_player_faction(2);
            sim_set_online(0);
            let result = (war_in_battle() != 0, war_get_player_faction());
            sim_set_online(1);
            result
        }
    }

    /// A snapshot as the versions without wars wrote it.
    pub fn save_without_war(&mut self) -> Vec<u8> {
        let mut snapshot = self.save().expect("snapshot");
        // SAFETY: it only makes the snapshot shorter
        let size = unsafe { testkit_remove_war_from_snapshot(snapshot.as_mut_ptr(), snapshot.len()) };
        snapshot.truncate(size);
        snapshot
    }

    /// A snapshot as the versions wrote it in which a siege took two minutes.
    pub fn save_without_siege(&mut self) -> Vec<u8> {
        let mut snapshot = self.save().expect("snapshot");
        // SAFETY: it only makes the snapshot shorter
        let size = unsafe { testkit_remove_siege_from_snapshot(snapshot.as_mut_ptr(), snapshot.len()) };
        snapshot.truncate(size);
        snapshot
    }

    /// A snapshot as the versions wrote it in which a legion could not leave its fight.
    pub fn save_without_tactics(&mut self) -> Vec<u8> {
        let mut snapshot = self.save().expect("snapshot");
        // SAFETY: it only makes the snapshot shorter
        let size = unsafe { testkit_remove_tactics_from_snapshot(snapshot.as_mut_ptr(), snapshot.len()) };
        snapshot.truncate(size);
        snapshot
    }

    /// Figures and formations of other players, invaders or allies.
    pub fn count_foreigners(&mut self) -> i32 {
        // SAFETY: a city is loaded
        unsafe { testkit_count_foreigners() }
    }

    /// All the soldiers of one side die at once.
    pub fn kill_soldiers(&mut self, invaders: bool) -> i32 {
        // SAFETY: a city is loaded
        unsafe { testkit_kill_soldiers(invaders.into()) }
    }

    /// Soldiers of the legion that rest in its fort.
    pub fn count_resting(&mut self, formation_id: i32) -> i32 {
        // SAFETY: a city is loaded
        unsafe { testkit_count_resting(formation_id) }
    }

    pub fn look_at_legion(&mut self, formation_id: i32) -> Whereabouts {
        let mut out = [0; 5];
        // SAFETY: writes five numbers, and it returns nobody for a legion that does not exist
        let alive = unsafe { testkit_look_at_legion(formation_id, out.as_mut_ptr()) };
        let [x, y, fighting, direction, standing] = out;
        Whereabouts { x, y, alive, fighting, direction, standing }
    }

    /// Towers that have a sentry and a ballista.
    pub fn count_manned_towers(&mut self) -> i32 {
        // SAFETY: a city is loaded
        unsafe { testkit_count_manned_towers() }
    }

    /// Mines and workshops go on strike, and it returns how many. With a `striker` they have this figure as theirs, whoever
    /// it is, as in a snapshot of a version that forgot them there.
    pub fn strike(&mut self, days: i32, striker: Option<i32>) -> i32 {
        // SAFETY: a city is loaded
        unsafe { testkit_strike(days, striker.unwrap_or(0)) }
    }

    /// Buildings on strike.
    pub fn count_strikes(&mut self) -> i32 {
        // SAFETY: a city is loaded
        unsafe { testkit_count_strikes() }
    }

    /// The soldiers of a legion that stands next to the border of the map flee. Returns how many, and how many of them go to
    /// a place that is not on the map.
    pub fn flee_at_border(&mut self, formation_id: i32) -> (i32, i32) {
        let mut outside = 0;
        // SAFETY: a city is loaded, and `outside` lives during the call
        let total = unsafe { testkit_flee_at_border(formation_id, &mut outside) };
        (total, outside)
    }

    /// What the city thinks of its governor, 0 to 100, until the game calculates it again.
    pub fn set_sentiment(&mut self, value: i32) {
        // SAFETY: a city is loaded
        unsafe { testkit_set_sentiment(value) }
    }

    /// Natives that are on their way to attack, or that fight.
    pub fn count_natives_at_war(&mut self) -> i32 {
        // SAFETY: a city is loaded
        unsafe { testkit_count_natives_at_war() }
    }

    /// The natives do not mind the city for 228 days, whatever it built on their land.
    pub fn pacify_natives(&mut self) {
        // SAFETY: a city is loaded
        unsafe { testkit_pacify_natives() }
    }

    /// Ids of the figures of a type that are alive.
    pub fn figures_of(&mut self, kind: i32) -> Vec<i32> {
        let mut ids = [0; 1000];
        // SAFETY: the engine writes at most `len` numbers
        let count = unsafe { testkit_get_figures(kind, ids.as_mut_ptr(), ids.len() as c_int) };
        ids[..count.max(0) as usize].to_vec()
    }

    /// Walls around the exit of the map: nobody can leave.
    pub fn block_exit(&mut self) -> i32 {
        // SAFETY: a city is loaded
        unsafe { testkit_block_exit() }
    }

    /// Water all around a place, as when the only bridge is gone.
    pub fn dig_moat(&mut self, (x, y): (i32, i32), distance: i32) {
        // SAFETY: a city is loaded
        unsafe { testkit_dig_moat(x, y, distance) }
    }

    /// Where the road enters and leaves the map.
    pub fn map_points(&mut self) -> [(i32, i32); 2] {
        let mut points = [0; 4];
        // SAFETY: writes four numbers
        unsafe { testkit_get_map_points(points.as_mut_ptr()) };
        [(points[0], points[1]), (points[2], points[3])]
    }

    pub fn battle(&mut self) -> Option<BattleInfo> {
        let mut info = BattleInfo::default();
        // SAFETY: `info` is writable
        (unsafe { war_get_battle(&mut info) } != 0).then_some(info)
    }

    pub fn battle_legions(&mut self, faction: u8) -> Vec<BattleLegion> {
        let mut legions = [BattleLegion::default(); 48];
        // SAFETY: the engine writes at most `len` entries
        let count = unsafe { war_get_legions(faction.into(), legions.as_mut_ptr(), legions.len() as c_int) };
        legions[..count.max(0) as usize].to_vec()
    }

    pub fn withdrawal(&mut self, formation_id: i32) -> Withdrawal {
        let mut withdrawal = Withdrawal::default();
        // SAFETY: `withdrawal` is writable
        unsafe { war_get_withdrawal(formation_id, &mut withdrawal) };
        withdrawal
    }

    pub fn stance(&mut self, formation_id: i32) -> Stance {
        let mut stance = Stance::default();
        // SAFETY: `stance` is writable
        unsafe { war_get_stance(formation_id, &mut stance) };
        stance
    }

    /// Tile and layout chosen by the governor for a legion.
    pub fn rally_point(&mut self, formation_id: i32) -> Option<(i32, i32, i32)> {
        let (mut x, mut y, mut layout) = (0, 0, 0);
        // SAFETY: three writable numbers
        let found = unsafe { war_get_rally_point(formation_id, &mut x, &mut y, &mut layout) };
        (found != 0).then_some((x, y, layout))
    }

    pub fn defense_doctrine(&mut self) -> i32 {
        // SAFETY: a city is loaded
        unsafe { war_get_defense_doctrine() }
    }

    pub fn stats(&mut self) -> Stats {
        let mut stats = Stats::default();
        // SAFETY: `stats` is writable
        unsafe { testkit_get_stats(&mut stats) };
        stats
    }
}
