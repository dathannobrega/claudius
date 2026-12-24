//! Rules with which a city buys and sells by itself, month after month. See `src/economy/rules.rs` of the server.

use crate::{CityId, OrderId, Resource, Side};
use serde::{Deserialize, Serialize};

/// A city has one of them for a good at the most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TradeRule {
    pub resource: Resource,
    pub side: Side,
    /// It never sells for less, nor buys for more.
    pub unit_price: i32,
    /// Loads that it does not sell, or up to which it buys.
    pub amount: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuleRequest {
    /// Instead of the one that the city had for the same good.
    Set {
        city: CityId,
        rule: TradeRule,
    },
    Remove {
        city: CityId,
        resource: Resource,
    },
    /// Denarii that all the rules of the city may spend in an hour, and whether they rest.
    Limit {
        city: CityId,
        budget: i32,
        is_paused: bool,
    },
}

/// What a rule found the last time that a month of its city ended. The numbers are kept in the database.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RuleState {
    /// It begins with the next month.
    New,
    /// Somebody wants the goods that it sells, or sells those that it wants.
    Trading,
    /// It waits in the market: nobody agrees with its price now.
    Waiting,
    /// There is nothing above what it keeps, or the city already has what it wants.
    Satisfied,
    /// The treasury would have less than [`RuleLimits::treasury`].
    NoMoney,
    /// The rules of the city have spent what they may in an hour.
    NoBudget,
    /// Loads of this good wait outside of the walls.
    NoRoom,
}

impl RuleState {
    pub const ALL: [RuleState; 7] = [
        RuleState::New,
        RuleState::Trading,
        RuleState::Waiting,
        RuleState::Satisfied,
        RuleState::NoMoney,
        RuleState::NoBudget,
        RuleState::NoRoom,
    ];
}

/// Only its governor knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleStatus {
    pub city: CityId,
    pub rule: TradeRule,
    pub state: RuleState,
    /// What it has sold or bought in the last hour, and for how much.
    pub loads: i32,
    pub denarii: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleLimits {
    pub city: CityId,
    pub budget: i32,
    pub is_paused: bool,
    /// By all of them in the last hour.
    pub spent: i64,
    /// Denarii that they always leave in the treasury.
    pub treasury: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuleUpdate {
    Rule(RuleStatus),
    Gone {
        city: CityId,
        resource: Resource,
    },
    Limits(RuleLimits),
    /// This order of the market belongs to a rule of the player. It ends like any other.
    Order(OrderId),
}
