use super::goods::{self, GOODS};
use super::MAX_AMOUNT;
use crate::config::seconds;
use anyhow::{ensure, Context, Result};
use claudius_protocol::kinds::MAX_TRIBUTE_PERCENT;
use claudius_protocol::Millis;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::Duration;

/// `[economy]` in the configuration file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EconomyConfig {
    /// Of one city, those that wait for its answer included.
    pub max_orders: u32,
    /// Loads in one order.
    pub max_quantity: i32,
    /// Allowed prices, as percentages of what the traders of the original game ask.
    pub min_price_percent: i32,
    pub max_price_percent: i32,
    /// What was not traded in this time goes back to its city.
    #[serde(with = "seconds")]
    pub order_lifetime: Duration,
    /// Time to cross the whole width of the map of the empire.
    #[serde(with = "seconds")]
    pub land_crossing: Duration,
    /// The same by ship, between two coastal cities.
    #[serde(with = "seconds")]
    pub sea_crossing: Duration,
    /// However close the cities are.
    #[serde(with = "seconds")]
    pub shortest_trip: Duration,
    /// When a city that had no room is asked again, twice as long each time...
    #[serde(with = "seconds")]
    pub first_retry: Duration,
    /// ...up to this.
    #[serde(with = "seconds")]
    pub longest_retry: Duration,
    pub rome: RomeConfig,
    pub tribute: TributeConfig,
}

/// `[economy.rome]`
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RomeConfig {
    /// How often the quotas are renewed.
    #[serde(with = "seconds")]
    pub period: Duration,
    /// Percentage of what the traders of the original game pay for something that Rome pays.
    pub buys_at_percent: i32,
    /// Percentage of what the traders of the original game ask that Rome asks.
    pub sells_at_percent: i32,
    /// The quota of the whole empire is enough for this percentage of its cities...
    pub cities_percent: i32,
    /// ...and at least for so many.
    pub min_cities: i32,
    /// Where it is, in thousandths of the map.
    pub x: i16,
    pub y: i16,
    /// Loads for one city in each period. Rome does not trade what is not here.
    pub goods: BTreeMap<String, Quota>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Quota {
    /// Rome buys, the city sells.
    pub buys: i32,
    pub sells: i32,
}

/// `[economy.tribute]`
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TributeConfig {
    /// Part of what the land of the loser gives of a resource.
    pub percent: i32,
    /// In the life of the city that pays, at its normal speed. It does not pass while the city sleeps.
    #[serde(with = "seconds")]
    pub duration: Duration,
    /// Then it ends, whatever that city did meanwhile.
    #[serde(with = "seconds")]
    pub expires: Duration,
    /// That a city pays at once. One more ends the oldest.
    pub max_per_city: u32,
    /// The loads travel together: they wait for others up to this time...
    #[serde(with = "seconds")]
    pub convoy_interval: Duration,
    /// ...or until there are so many.
    pub convoy_loads: i32,
}

impl Default for EconomyConfig {
    fn default() -> Self {
        let seconds = Duration::from_secs;
        EconomyConfig {
            max_orders: 20,
            max_quantity: 200,
            min_price_percent: 10,
            max_price_percent: 1000,
            order_lifetime: seconds(3 * 24 * 3600),
            land_crossing: seconds(3600),
            sea_crossing: seconds(1800),
            shortest_trip: seconds(60),
            first_retry: seconds(30),
            longest_retry: seconds(300),
            rome: RomeConfig::default(),
            tribute: TributeConfig::default(),
        }
    }
}

impl Default for RomeConfig {
    fn default() -> Self {
        // A mine gives some 70 loads in an hour of the player, a workshop half of that. Rome is a help to begin with, and
        // the last resort when nobody sells. With what is worth a war it does not even help much
        let quota = |name: &str| match name {
            "iron" | "marble" => (4, 4),
            "gold" | "weapons" => (2, 2),
            "pottery" | "furniture" | "oil" | "wine" | "bricks" => (20, 10),
            "clay" | "timber" | "olives" | "vines" | "sand" | "stone" => (40, 40),
            _ => (60, 100),
        };
        let entry = |name: &str| {
            let (buys, sells) = quota(name);
            (name.to_owned(), Quota { buys, sells })
        };
        RomeConfig {
            period: Duration::from_secs(3600),
            buys_at_percent: 50,
            sells_at_percent: 200,
            cities_percent: 25,
            min_cities: 4,
            x: 437,
            y: 438,
            goods: GOODS.iter().map(|good| entry(good.name)).collect(),
        }
    }
}

impl Default for TributeConfig {
    fn default() -> Self {
        TributeConfig {
            percent: 20,
            duration: Duration::from_secs(8 * 3600),
            expires: Duration::from_secs(14 * 24 * 3600),
            max_per_city: 2,
            convoy_interval: Duration::from_secs(3600),
            convoy_loads: 20,
        }
    }
}

fn part(price: i32, percent: i32) -> i32 {
    (i64::from(price) * i64::from(percent) / 100).clamp(1, i32::MAX.into()) as i32
}

pub fn millis(duration: Duration) -> Millis {
    duration.as_millis() as Millis
}

impl EconomyConfig {
    pub fn check(&self) -> Result<()> {
        let (rome, tribute) = (&self.rome, &self.tribute);
        ensure!(self.max_orders > 0, "economy.max_orders must be at least 1");
        ensure!(self.max_quantity > 0, "economy.max_quantity must be at least 1");
        let prices = 0 < self.min_price_percent && self.min_price_percent <= self.max_price_percent;
        ensure!(
            prices && self.max_price_percent <= 100_000,
            "economy: no price is between the minimum and the maximum"
        );
        for good in &GOODS {
            let (_, highest) = self.prices(good);
            let most = i64::from(highest) * i64::from(self.max_quantity);
            ensure!(most <= MAX_AMOUNT.into(), "economy: an order of {} could be worth {most} denarii", good.name);
        }
        ensure!(self.first_retry >= Duration::from_secs(1), "economy.first_retry must be at least 1 second");
        ensure!(self.longest_retry >= self.first_retry, "economy.longest_retry is shorter than the first one");
        ensure!(rome.period >= Duration::from_secs(1), "economy.rome.period must be at least 1 second");
        let prices = 0 < rome.buys_at_percent && rome.buys_at_percent <= rome.sells_at_percent;
        ensure!(prices && rome.sells_at_percent <= 100_000, "economy.rome: buying from Rome to sell to Rome would pay");
        ensure!(rome.cities_percent >= 0 && rome.min_cities > 0, "economy.rome: the empire would have no quota");
        for (name, quota) in &rome.goods {
            let good = GOODS.iter().find(|good| good.name == name);
            let good = good.with_context(|| format!("economy.rome.goods: `{name}` cannot be traded"))?;
            let most = i64::from(rome.prices(good).1) * i64::from(quota.sells);
            ensure!(most <= MAX_AMOUNT.into(), "economy.rome.goods.{name}: it could be worth {most} denarii");
            let allowed = 0..=self.max_quantity;
            ensure!(allowed.contains(&quota.buys) && allowed.contains(&quota.sells), "economy.rome.goods.{name}");
        }
        ensure!((1..=MAX_TRIBUTE_PERCENT).contains(&tribute.percent), "economy.tribute.percent: the most is 50");
        ensure!(tribute.months() > 0, "economy.tribute.duration: a month of the game lasts 40 seconds");
        ensure!(tribute.max_per_city > 0, "economy.tribute.max_per_city must be at least 1");
        ensure!(tribute.convoy_loads > 0, "economy.tribute.convoy_loads must be at least 1");
        Ok(())
    }

    /// The lowest and the highest price that an order may have.
    pub fn prices(&self, good: &goods::Good) -> (i32, i32) {
        (part(good.price, self.min_price_percent), part(good.price, self.max_price_percent))
    }
}

impl TributeConfig {
    /// The duration in months of the game.
    pub fn months(&self) -> i32 {
        let ticks = self.duration.as_secs_f64() * f64::from(claudius_protocol::TICKS_PER_SECOND);
        (ticks / f64::from(claudius_protocol::TICKS_PER_MONTH)) as i32
    }
}

impl RomeConfig {
    /// What Rome pays for a load, and what it asks.
    pub fn prices(&self, good: &goods::Good) -> (i32, i32) {
        (part(good.price_paid, self.buys_at_percent), part(good.price, self.sells_at_percent))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_worth_more_than_the_simulation_can_move() {
        let refuses = |change: fn(&mut EconomyConfig)| {
            let mut config = EconomyConfig::default();
            config.check().unwrap();
            change(&mut config);
            config.check().unwrap_err().to_string()
        };
        assert!(refuses(|config| config.max_quantity = 1000).contains("could be worth"));
        assert!(refuses(|config| config.rome.sells_at_percent = 100_000).contains("economy.rome.goods"));
        assert!(
            refuses(|config| config.rome.goods.extend([("concrete".into(), Quota::default())])).contains("concrete")
        );
        assert!(refuses(|config| config.rome.buys_at_percent = 300).contains("would pay"));
        assert!(refuses(|config| config.tribute.percent = 51).contains("percent"));
        assert!(refuses(|config| config.longest_retry = Duration::from_secs(1)).contains("longest_retry"));
    }
}
