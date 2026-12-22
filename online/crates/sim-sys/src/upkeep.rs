//! What the tests of the upkeep need to see and to change. Mirror of `testkit/upkeep.c`.

use crate::Sim;
use std::ffi::c_int;

extern "C" {
    fn testkit_set_stock(resource: c_int, loads: c_int);
    fn testkit_get_stock(resource: c_int) -> c_int;
    fn testkit_set_stockpiled(resource: c_int, is_stockpiled: c_int);
    fn testkit_build_anywhere(kind: c_int) -> c_int;
    fn testkit_keep_houses(count: c_int);
    fn testkit_close_workplaces();
    fn testkit_measure_entertainment(level: c_int, has_amphitheater: c_int) -> c_int;
    fn testkit_needed_entertainment(level: c_int) -> c_int;
    fn testkit_give_monument(kind: c_int, module: c_int) -> c_int;
    fn testkit_look_at_upkeep(look: *mut UpkeepLook);
}

/// Mirror of `upkeep_supplies` in `src/online/upkeep.h`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Supplies {
    pub grace_months: i32,
    pub months_per_load: i32,
    pub months_left: i32,
    pub is_missing: i32,
    pub is_stockpiled: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UpkeepLook {
    pub has_legions: i32,
    pub legions: Supplies,
    pub has_monuments: i32,
    pub monuments: Supplies,
    pub worn_legions: i32,
    pub bad_legions: i32,
    pub lowest_morale: i32,
    pub highest_morale: i32,
    pub neglected_monuments: i32,
    /// About the end of the supplies, of all that the city has.
    pub messages: i32,
    pub population: i32,
    pub treasury: i32,
    /// Of last year, as the next ones.
    pub taxes: i32,
    pub exports: i32,
    pub wages: i32,
    pub other_expenses: i32,
}

impl Sim {
    /// Replaces all that there is of a resource in the warehouses and in the barracks.
    pub fn set_stock(&mut self, resource: i32, loads: i32) {
        // SAFETY: a city is loaded
        unsafe { testkit_set_stock(resource, loads) }
    }

    /// Loads in the warehouses.
    pub fn stock(&mut self, resource: i32) -> i32 {
        // SAFETY: a city is loaded
        unsafe { testkit_get_stock(resource) }
    }

    /// The order of the governor to keep all that there is of a resource.
    pub fn set_stockpiled(&mut self, resource: i32, is_stockpiled: bool) {
        // SAFETY: a city is loaded
        unsafe { testkit_set_stockpiled(resource, is_stockpiled.into()) }
    }

    /// Without roads nor workers. Returns the id of the building.
    pub fn build_anywhere(&mut self, kind: i32) -> i32 {
        // SAFETY: a city is loaded
        let id = unsafe { testkit_build_anywhere(kind) };
        assert_ne!(id, 0, "no room for a building of type {kind}");
        id
    }

    /// The other houses are gone, with all who lived there.
    pub fn keep_houses(&mut self, count: i32) {
        // SAFETY: a city is loaded
        unsafe { testkit_keep_houses(count) }
    }

    /// All the workers of the city go to its great monuments and warehouses.
    pub fn close_workplaces(&mut self) {
        // SAFETY: a city is loaded
        unsafe { testkit_close_workplaces() }
    }

    /// The entertainment of a house of some level that has a theater, and maybe an amphitheater, and what it needs.
    pub fn entertainment(&mut self, level: i32, has_amphitheater: bool) -> (i32, i32) {
        // SAFETY: a city is loaded, and a house has 20 levels
        assert!((0..20).contains(&level));
        unsafe {
            (testkit_measure_entertainment(level, c_int::from(has_amphitheater)), testkit_needed_entertainment(level))
        }
    }

    /// A finished monument with workers, until those of the city are counted again. Returns the id of the building.
    pub fn give_monument(&mut self, kind: i32, module: i32) -> i32 {
        // SAFETY: a city is loaded
        unsafe { testkit_give_monument(kind, module) }
    }

    pub fn upkeep(&mut self) -> UpkeepLook {
        let mut look = UpkeepLook::default();
        // SAFETY: `look` is writable
        unsafe { testkit_look_at_upkeep(&mut look) };
        look
    }
}
