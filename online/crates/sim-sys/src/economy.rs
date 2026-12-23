//! Towns on paper, to measure what the numbers of the game give and cost. Mirror of `testkit/economy.c`.

use crate::Sim;
use std::ffi::c_int;

extern "C" {
    fn testkit_model_house(level: c_int) -> c_int;
    fn testkit_model_workplace(kind: c_int) -> c_int;
    fn testkit_model_open(kind: c_int, count: c_int);
    fn testkit_model_before_tick();
    fn testkit_model_without_collectors();
    fn testkit_model_reset(also_town: c_int);
    fn testkit_set_finances(tax_rate: c_int, treasury: c_int);
    fn testkit_set_savings(savings: c_int, salary_rank: c_int, bet: c_int);
    fn testkit_building_facts(kind: c_int, cost: *mut i32, workers: *mut i32, size: *mut i32);
    fn testkit_look_at_economy(look: *mut EconomyLook);
}

/// Everything about denarii is of last year.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EconomyLook {
    pub population: i32,
    pub workforce: i32,
    pub employed: i32,
    pub needed: i32,
    pub treasury: i32,
    pub savings: i32,
    pub happiness: i32,
    /// What decides whether people come or go, from -50 to 100.
    pub migration: i32,
    /// People, since the count began.
    pub left: i32,
    pub came: i32,
    pub taxes: i32,
    pub exports: i32,
    pub donated: i32,
    /// Tourists and the mint.
    pub others: i32,
    pub wages: i32,
    pub imports: i32,
    pub levies: i32,
    pub salary: i32,
    pub interest: i32,
    pub sundries: i32,
    pub tribute: i32,
    pub construction: i32,
    pub stolen: i32,
    /// Units of every resource since the count began: made, used by the houses and by the workshops.
    pub made: [i32; 32],
    pub used: [i32; 32],
    pub worked: [i32; 32],
}

/// What it takes to have a building.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts {
    pub cost: i32,
    pub workers: i32,
    pub tiles: i32,
}

// SAFETY of every call: they work on the city of this process, and `&mut Sim` proves that it exists
impl Sim {
    /// A block of 2x2 tiles, or one of the larger houses, that stays at this level. Returns whether there was room.
    pub fn model_house(&mut self, level: i32) -> bool {
        unsafe { testkit_model_house(level) != 0 }
    }

    pub fn model_workplace(&mut self, kind: i32) -> bool {
        unsafe { testkit_model_workplace(kind) != 0 }
    }

    /// Only so many workplaces of this type stay open.
    pub fn model_open(&mut self, kind: i32, count: i32) {
        unsafe { testkit_model_open(kind, count) }
    }

    /// Before every step, instead of the walkers of the town.
    pub fn before_model_tick(&mut self) {
        unsafe { testkit_model_before_tick() }
    }

    /// Nobody collects the taxes of the town.
    pub fn model_without_collectors(&mut self) {
        unsafe { testkit_model_without_collectors() }
    }

    pub fn reset_model(&mut self, also_town: bool) {
        unsafe { testkit_model_reset(also_town.into()) }
    }

    pub fn set_finances(&mut self, tax_rate: i32, treasury: i32) {
        unsafe { testkit_set_finances(tax_rate, treasury) }
    }

    /// What a city of before could have: the savings of its governor, a salary and a bet.
    pub fn set_savings(&mut self, savings: i32, salary_rank: i32, bet: i32) {
        unsafe { testkit_set_savings(savings, salary_rank, bet) }
    }

    pub fn building_facts(&mut self, kind: i32) -> Facts {
        let (mut cost, mut workers, mut size) = (0, 0, 0);
        unsafe { testkit_building_facts(kind, &mut cost, &mut workers, &mut size) };
        Facts { cost, workers, tiles: size * size }
    }

    pub fn economy(&mut self) -> EconomyLook {
        let mut look = EconomyLook::default();
        unsafe { testkit_look_at_economy(&mut look) };
        look
    }
}
