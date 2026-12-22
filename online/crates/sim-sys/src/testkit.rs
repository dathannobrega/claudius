//! Builds populated cities for the tests. Mirror of `testkit/testkit.h`.

use crate::{Sim, SimError};
use std::ffi::c_int;
use std::path::Path;

extern "C" {
    fn testkit_build_city(seed: u32) -> c_int;
    fn testkit_before_tick(tick: u32, events: c_int);
    fn testkit_event(event: c_int, seed: u32);
    fn testkit_get_stats(stats: *mut Stats);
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

    pub fn stats(&mut self) -> Stats {
        let mut stats = Stats::default();
        // SAFETY: `stats` is writable
        unsafe { testkit_get_stats(&mut stats) };
        stats
    }
}
