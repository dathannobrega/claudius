//! Builds populated cities for the tests. Mirror of `testkit/testkit.h`.

use crate::{Sim, SimError};
use std::ffi::c_int;
use std::path::Path;

extern "C" {
    fn testkit_build_city(seed: u32) -> c_int;
    fn testkit_sustain_city();
    fn testkit_event(event: c_int, seed: u32);
    fn testkit_get_stats(stats: *mut Stats);
}

pub const TICKS_PER_DAY: u32 = 50;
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

/// What happens in a test city right before the tick after `tick`: always the same at the same tick, so runs can be compared.
pub fn scheduled_event(tick: u32) -> Option<Event> {
    const EVERY: u32 = 1930; // not a multiple of the length of a day or a month
    (tick != 0 && tick % EVERY == 0).then(|| {
        const SCRIPT: [Event; 20] = [
            Event::Festival,
            Event::Fire,
            Event::Rich,
            Event::LegionsOut,
            Event::Invasion,
            Event::Repair,
            Event::LegionsHome,
            Event::Games,
            Event::Natives,
            Event::Collapse,
            Event::Rich,
            Event::Uprising,
            Event::LegionsOut,
            Event::Unrest,
            Event::Plague,
            Event::Repair,
            Event::Festival,
            Event::LegionsHome,
            Event::Caesar,
            Event::Rich,
        ];
        SCRIPT[(tick / EVERY) as usize % SCRIPT.len()]
    })
}

impl Sim {
    /// Founds a city on `map`, builds it and lets it grow for some months.
    pub fn new_populated_city(&mut self, map: &Path, rules: &str, seed: u32, months: u32) -> Result<Stats, SimError> {
        self.new_city(map, rules, seed)?;
        // SAFETY: a city is loaded
        unsafe { testkit_build_city(seed) };
        for _ in 0..months * TICKS_PER_MONTH {
            self.sustain_if_due();
            self.step();
            while self.poll_event().is_some() {}
        }
        Ok(self.stats())
    }

    /// Once per day of the game: food, goods and happiness for everybody.
    pub fn sustain_if_due(&mut self) {
        if self.tick() % TICKS_PER_DAY == 0 {
            // SAFETY: a city is loaded
            unsafe { testkit_sustain_city() }
        }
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
