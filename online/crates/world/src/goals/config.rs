use crate::config::seconds;
use anyhow::{ensure, Result};
use claudius_protocol::RequestKind;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// `[goals]` in the configuration file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GoalsConfig {
    /// The one that is being played keeps the end that it had when it began.
    #[serde(with = "seconds")]
    pub season: Duration,
    /// That each city has at once. With 0 Rome asks for nothing.
    pub requests: u32,
    /// After so many in 24 hours the next ones have to wait. The first steps do not count.
    pub daily_requests: u32,
    /// Time between one exchange and the next.
    #[serde(with = "seconds")]
    pub exchange_every: Duration,
    /// The most that Rome pays to a city in 7 days. After that only the glory remains.
    pub weekly_denarii: i32,
    pub first_steps: StepsConfig,
    pub rewards: RewardsConfig,
    pub sizes: SizesConfig,
    pub rankings: RankingsConfig,
}

/// `[goals.first_steps]`
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StepsConfig {
    /// People for the first step, and for the fifth.
    pub settlers: i32,
    pub people: i32,
    /// Percent of the people who pay taxes, for the sixth.
    pub taxed: i32,
    /// For each of them.
    pub denarii: i32,
    pub glory: i32,
}

/// `[goals.rewards]`
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RewardsConfig {
    /// Denarii for any city, and for each 1000 people...
    pub denarii: i32,
    pub denarii_per_1000: i32,
    /// ...up to this.
    pub most: i32,
    pub glory: i32,
    /// Percentages of both, for what is easier or harder.
    pub sell: i32,
    pub buy: i32,
    pub people: i32,
    pub culture: i32,
    pub prosperity: i32,
    pub partners: i32,
    pub victory: i32,
}

/// `[goals.sizes]`
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SizesConfig {
    /// Denarii of what has to be sold, for any city and for each 1000 people. What is worth more takes fewer loads.
    pub sell: i32,
    pub sell_per_1000: i32,
    /// The part of it that has to be bought instead, in percent.
    pub buy_percent: i32,
    /// The most loads in both cases.
    pub most_loads: i32,
    /// More people than the best that the city had, in percent.
    pub growth_percent: i32,
    /// More points of culture or prosperity than the best.
    pub rating: i32,
    /// The most cities to trade with.
    pub partners: i32,
    /// With fewer people nobody asks for a victory.
    pub siege_population: i32,
}

/// `[goals.rankings]`
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RankingsConfig {
    /// The most that counts of what two cities trade with each other in a day, so that going back and forth is no way to win.
    pub pair_denarii: i64,
    /// Points for a siege against a city with as many people or more. Fewer people, fewer points.
    pub conquest: i32,
    pub defence: i32,
    /// What an ally whose legions helped to win a defence gets, in percent of that.
    pub help_percent: i32,
    /// For each time that the same player beat the same city in the season.
    pub repeated_percent: i32,
    /// What counts of a trade with a city that the server governs, or of a victory over it.
    pub neighbour_percent: i32,
}

impl Default for GoalsConfig {
    fn default() -> Self {
        GoalsConfig {
            season: Duration::from_secs(28 * 24 * 3600),
            requests: 3,
            daily_requests: 5,
            exchange_every: Duration::from_secs(12 * 3600),
            weekly_denarii: 12_000,
            first_steps: StepsConfig::default(),
            rewards: RewardsConfig::default(),
            sizes: SizesConfig::default(),
            rankings: RankingsConfig::default(),
        }
    }
}

impl Default for StepsConfig {
    fn default() -> Self {
        StepsConfig { settlers: 50, people: 500, taxed: 50, denarii: 150, glory: 5 }
    }
}

impl Default for RewardsConfig {
    fn default() -> Self {
        RewardsConfig {
            denarii: 150,
            denarii_per_1000: 100,
            most: 400,
            glory: 10,
            sell: 100,
            buy: 120,
            people: 100,
            culture: 100,
            prosperity: 120,
            partners: 150,
            victory: 300,
        }
    }
}

impl Default for SizesConfig {
    fn default() -> Self {
        SizesConfig {
            sell: 300,
            sell_per_1000: 500,
            buy_percent: 50,
            most_loads: 60,
            growth_percent: 15,
            rating: 5,
            partners: 4,
            siege_population: 1500,
        }
    }
}

impl Default for RankingsConfig {
    fn default() -> Self {
        RankingsConfig {
            pair_denarii: 5000,
            conquest: 100,
            defence: 60,
            help_percent: 50,
            repeated_percent: 50,
            neighbour_percent: 50,
        }
    }
}

impl GoalsConfig {
    pub fn check(&self) -> Result<()> {
        let (steps, rewards, sizes, rankings) = (&self.first_steps, &self.rewards, &self.sizes, &self.rankings);
        ensure!(self.season >= Duration::from_secs(1), "goals.season must be at least 1 second");
        ensure!(self.requests <= 5, "goals.requests: the most is 5");
        ensure!(self.daily_requests > 0, "goals.daily_requests must be at least 1. goals.requests = 0 turns them off");
        ensure!((0..=1_000_000).contains(&self.weekly_denarii), "goals.weekly_denarii must be from 0 to 1000000");
        ensure!(steps.settlers > 0 && steps.people > 0, "goals.first_steps: nothing would have to be done");
        ensure!((1..=100).contains(&steps.taxed), "goals.first_steps.taxed must be from 1 to 100");
        for (name, denarii) in [
            ("first_steps.denarii", steps.denarii),
            ("first_steps.glory", steps.glory),
            ("rewards.denarii", rewards.denarii),
            ("rewards.denarii_per_1000", rewards.denarii_per_1000),
            ("rewards.most", rewards.most),
            ("rewards.glory", rewards.glory),
            ("sizes.sell", sizes.sell),
            ("sizes.sell_per_1000", sizes.sell_per_1000),
            ("sizes.growth_percent", sizes.growth_percent),
            ("rankings.conquest", rankings.conquest),
            ("rankings.defence", rankings.defence),
        ] {
            ensure!((0..=100_000).contains(&denarii), "goals.{name} must be from 0 to 100000");
        }
        for (name, percent) in [
            ("rewards.sell", rewards.sell),
            ("rewards.buy", rewards.buy),
            ("rewards.people", rewards.people),
            ("rewards.culture", rewards.culture),
            ("rewards.prosperity", rewards.prosperity),
            ("rewards.partners", rewards.partners),
            ("rewards.victory", rewards.victory),
            ("sizes.buy_percent", sizes.buy_percent),
        ] {
            ensure!((0..=1000).contains(&percent), "goals.{name} must be from 0 to 1000");
        }
        for (name, percent) in [
            ("help_percent", rankings.help_percent),
            ("repeated_percent", rankings.repeated_percent),
            ("neighbour_percent", rankings.neighbour_percent),
        ] {
            ensure!((0..=100).contains(&percent), "goals.rankings.{name} must be from 0 to 100");
        }
        ensure!(sizes.most_loads > 0, "goals.sizes.most_loads must be at least 1");
        ensure!((1..=100).contains(&sizes.rating), "goals.sizes.rating must be from 1 to 100");
        ensure!(sizes.partners >= 2, "goals.sizes.partners must be at least 2");
        ensure!(rankings.pair_denarii >= 0, "goals.rankings.pair_denarii must not be negative");
        Ok(())
    }
}

impl RewardsConfig {
    /// `(denarii, glory)`
    pub fn of(&self, kind: RequestKind, population: i32) -> (i32, i32) {
        let percent = match kind {
            RequestKind::Sell => self.sell,
            RequestKind::Buy => self.buy,
            RequestKind::Culture => self.culture,
            RequestKind::Prosperity => self.prosperity,
            RequestKind::Partners => self.partners,
            RequestKind::Victory => self.victory,
            RequestKind::People | RequestKind::Food | RequestKind::Legions | RequestKind::Taxes => self.people,
        };
        let part = |whole: i64| (whole * i64::from(percent) / 100) as i32;
        let people = i64::from(population.max(0));
        let denarii =
            (i64::from(self.denarii) + i64::from(self.denarii_per_1000) * people / 1000).min(self.most.into());
        // round numbers are easier to read
        (part(denarii) / 10 * 10, part(self.glory.into()))
    }
}
