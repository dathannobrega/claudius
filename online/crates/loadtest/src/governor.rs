//! What a player without a brain does to a city: builds here and there, and touches everything in the offices.
//!
//! It knows nothing about the city, so many commands are refused. That is part of the test. The commands and their
//! arguments are in `src/online/city_command.h`.

use claudius_protocol::kinds::FACTION_CITY;
use claudius_protocol::SimInput;

const CONSTRUCT: u16 = 0x0001;
const TAX_RATE: u16 = 0x0200;
const WAGES: u16 = 0x0201;
const LABOR_PRIORITY: u16 = 0x0202;
const FESTIVAL: u16 = 0x0206;
const RESOURCE_STOCKPILE: u16 = 0x0300;
const RESOURCE_MOTHBALL: u16 = 0x0301;

const ROAD: i32 = 5;
const CLEAR_LAND: i32 = 9;
const HOUSE: i32 = 10;
const GARDENS: i32 = 39;
/// Prefecture, engineers, market, granary, warehouse, fountain, well, wheat farm, clay pit
const BUILDINGS: [i32; 9] = [55, 81, 70, 71, 72, 91, 92, 100, 109];

/// The same number always does the same.
pub struct Random(u64);

impl Random {
    pub fn new(number: u64) -> Random {
        Random(number.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    /// From 0 to `limit - 1`.
    pub fn below(&mut self, limit: i32) -> i32 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        ((self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33) % limit as u64) as i32
    }
}

pub struct Governor(Random);

impl Governor {
    pub fn new(number: u64) -> Governor {
        Governor(Random::new(number))
    }

    fn below(&mut self, limit: i32) -> i32 {
        self.0.below(limit)
    }

    pub fn next_command(&mut self) -> SimInput {
        // most maps are not larger than this
        let (x, y) = (self.below(120), self.below(120));
        let (length, is_flat) = (self.below(8), self.below(2) == 0);
        let (to_x, to_y) = if is_flat { (x + length, y) } else { (x, y + length) };
        let (kind, args) = match self.below(20) {
            0..=4 => (CONSTRUCT, vec![ROAD, x, y, to_x, to_y, 0, 0, 1, 0]),
            5..=8 => (CONSTRUCT, vec![HOUSE, x, y, x + 2, y + 2, 0, 0, 1, 0]),
            9..=12 => {
                let building = BUILDINGS[self.below(BUILDINGS.len() as i32) as usize];
                (CONSTRUCT, vec![building, x, y, x, y, self.below(4), 0, 1, 0])
            }
            13 => (CONSTRUCT, vec![GARDENS, x, y, to_x, to_y, 0, self.below(64), 1, 0]),
            14 => (CONSTRUCT, vec![CLEAR_LAND, x, y, x + 1, y + 1, 0, 0, 1, 0]),
            15 => (TAX_RATE, vec![self.below(12), 0]),
            16 => (WAGES, vec![25 + self.below(20), 0]),
            17 => (LABOR_PRIORITY, vec![self.below(9), self.below(4)]),
            18 => (FESTIVAL, vec![self.below(5), 1]),
            _ => {
                let kind = if self.below(2) == 0 { RESOURCE_STOCKPILE } else { RESOURCE_MOTHBALL };
                (kind, vec![1 + self.below(14), self.below(2)])
            }
        };
        SimInput::new(kind, FACTION_CITY, args)
    }
}
