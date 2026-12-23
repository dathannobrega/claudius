//! Seasons, rankings and what Rome asks for. See `src/goals.rs` of the server.

use crate::{AccountId, CityId, Millis, Resource};
use serde::{Deserialize, Serialize};

pub type RequestId = i64;

/// Requests that guide a new city, before all others.
pub const FIRST_STEPS: u8 = 7;

/// What Rome can ask of a city.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RequestKind {
    /// People who live in the city.
    People,
    /// Months that the food in the granaries lasts.
    Food,
    /// Loads that the city sells, to anybody. The resource 0 stands for any.
    Sell,
    /// Loads that it buys from other cities. The resource 0 stands for any, and then also from Rome.
    Buy,
    Legions,
    /// The ratings of the advisors, 0 to 100.
    Culture,
    Prosperity,
    /// Cities that it trades with.
    Partners,
    /// Sieges that it wins, at its own walls or at those of somebody else.
    Victory,
    /// People whose taxes are collected, in percent. Only one of the first steps.
    Taxes,
}

impl RequestKind {
    pub const ALL: [RequestKind; 10] = [
        RequestKind::People,
        RequestKind::Food,
        RequestKind::Sell,
        RequestKind::Buy,
        RequestKind::Legions,
        RequestKind::Culture,
        RequestKind::Prosperity,
        RequestKind::Partners,
        RequestKind::Victory,
        RequestKind::Taxes,
    ];
}

/// It is over as soon as `progress` reaches `target`. There is no hurry: it waits for ever.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RomanRequest {
    pub id: RequestId,
    pub kind: RequestKind,
    pub resource: Resource,
    pub target: i32,
    pub progress: i32,
    /// What Rome pays.
    pub denarii: i32,
    pub glory: i32,
    /// 1 for the first of the steps that a new city begins with, and so on. 0 for all other requests.
    pub step: u8,
}

/// Each one orders the governors, not their cities.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Ranking {
    /// Of all the cities of the governor.
    People,
    /// Denarii of what was traded with others in this season.
    Trade,
    /// Culture and prosperity together, 0 to 200, of his best city.
    Culture,
    /// Points for the sieges won in this season.
    War,
    /// Won in this season.
    Glory,
    /// Denarii that he gave to the great work of this season, with what the goods are worth.
    Builders,
}

impl Ranking {
    pub const ALL: [Ranking; 6] =
        [Ranking::People, Ranking::Trade, Ranking::Culture, Ranking::War, Ranking::Glory, Ranking::Builders];
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Standing {
    pub account: AccountId,
    pub name: String,
    pub value: i64,
}

/// For the first ones of each ranking when a season ends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Title {
    pub season: i32,
    pub ranking: Ranking,
    /// 1 to 3.
    pub place: u8,
    pub account: AccountId,
    pub name: String,
    pub value: i64,
}

/// The answer is a [`Reply`](crate::ServerMessage::Reply). What was asked for comes apart, as [`GoalUpdate`]s.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GoalRequest {
    /// Another one instead of this one.
    Exchange {
        id: RequestId,
    },
    /// Every ranking as it is now.
    Rankings,
    HallOfFame,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GoalUpdate {
    /// The one that is being played.
    Season { number: i32, ends: Millis },
    /// What Rome asks of a city now, for its governor.
    Requests {
        city: CityId,
        requests: Vec<RomanRequest>,
        /// When the missing ones come. `None` if none is missing.
        next: Option<Millis>,
        /// Since when one can be exchanged.
        exchange: Millis,
        /// Denarii that Rome paid to the city in the last 7 days, and the most that it pays.
        paid: i32,
        most: i32,
    },
    /// Of the governor who receives it. Glory buys nothing.
    Glory { season: i64, total: i64 },
    /// The titles that everybody sees, those of the season before. They replace the ones of before.
    Titles(Vec<Title>),
    /// The first ones, and the place of the governor who receives it: 0 if he is not in it.
    Ranking { ranking: Ranking, top: Vec<Standing>, place: i32, value: i64 },
    /// The titles of all seasons, the last ones first.
    HallOfFame(Vec<Title>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GoalNotice {
    SeasonOver {
        number: i32,
    },
    /// `paid` is less than what was promised if Rome has already paid enough in these days.
    Fulfilled {
        city: CityId,
        request: RomanRequest,
        paid: i32,
    },
    Title {
        season: i32,
        ranking: Ranking,
        place: u8,
    },
}
