use crate::config::seconds;
use crate::economy::{part, Quota, RomeConfig, GOODS};
use crate::war::WarConfig;
use anyhow::{ensure, Context, Result};
use claudius_protocol::kinds::{MAX_TOWN_LEGIONS, MAX_TOWN_POPULATION, MAX_TOWN_TOWERS};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::Duration;

/// `[neighbours]` in the configuration file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NeighboursConfig {
    /// They come until there are so many. Those that exist stay, also with a lower number.
    pub count: u32,
    /// None comes when so few places are free.
    pub min_free_places: u32,
    /// Before it trades and can be attacked. If a player was founding a city in the same place, it goes to another one.
    #[serde(with = "seconds")]
    pub settling: Duration,
    /// The strength of each one, in the order in which they come, again and again.
    pub strengths: Vec<i16>,
    /// How often they offer everything again.
    #[serde(with = "seconds")]
    pub period: Duration,
    /// Percentages of what the traders of the original game ask, until the first period is over. Then `prices` move them.
    pub sells_at_percent: i32,
    pub buys_at_percent: i32,
    pub prices: PricesConfig,
    /// So many of them buy each good.
    pub buyers: u32,
    /// After losing a siege.
    #[serde(with = "seconds")]
    pub shield: Duration,
    /// After a victory `war.loot.repeated_percent` of its loot is left for the same player. It would take so long to grow from
    /// nothing to all of it, and does so evenly.
    #[serde(with = "seconds")]
    pub loot_recovery: Duration,
    pub revenge: RevengeConfig,
    /// Loads of all of them together in each period.
    pub goods: BTreeMap<String, Quota>,
    /// What the strengths mean, from 1 on.
    pub strength: Vec<Strength>,
}

/// `[neighbours.revenge]`: whoever beat a neighbour may be besieged by it. The army is its garrison, and the siege a small one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RevengeConfig {
    /// In percent, after each victory over a neighbour. 0: they never do it.
    pub chance: i32,
    /// Between one and the next against the same player.
    #[serde(with = "seconds")]
    pub rest: Duration,
    /// From the victory until they come, at least. Then they wait for the hours of siege of the city.
    #[serde(with = "seconds")]
    pub delay: Duration,
    /// The player sees them so long before they come.
    #[serde(with = "seconds")]
    pub warning: Duration,
    /// As those of `[war]`.
    #[serde(with = "seconds")]
    pub battle_duration: Duration,
    pub damage_cap_percent: i32,
    /// Of the whole loot of the neighbour, for a city that resists and lets none of them go home.
    pub prize_percent: i32,
}

/// `[neighbours.prices]`: percentages of what the traders of the original game ask. In each period the prices go a part of the
/// way to those that the trade of the last one deserves.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PricesConfig {
    /// What they ask if nobody buys, and if everything is sold.
    pub sells_at_least: i32,
    pub sells_at_most: i32,
    /// What they pay if nobody sells to them, and if they buy all that they want.
    pub buys_at_most: i32,
    pub buys_at_least: i32,
    /// Percentage of that way.
    pub speed: i32,
    /// A third of the loads costs this, the next one so much more, and the last one more again.
    pub sells_steps: [i32; 3],
    /// The same for what they buy, and so much less.
    pub buys_steps: [i32; 3],
    /// However much it is worth, they never ask for more.
    pub highest: i32,
    /// Days that the graph shows.
    pub history_days: i64,
    pub news: NewsConfig,
}

/// `[neighbours.prices.news]`: something that everybody hears before it changes a price.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NewsConfig {
    /// Chance, in percent, that a period brings some, if there are none.
    pub chance: i32,
    /// Periods between hearing about it and the new price, and how many it lasts.
    pub warning: i64,
    pub duration: i64,
    /// Percentages of the usual price, when something is missing and when there is too much of it. Nobody may starve.
    pub shortage: i32,
    pub shortage_of_food: i32,
    pub glut: i32,
}

/// `[[neighbours.strength]]`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Strength {
    pub population: i32,
    pub legions: i32,
    /// In each legion.
    pub soldiers: i32,
    pub walls: bool,
    pub towers: i32,
    /// What whoever wins a siege takes: denarii, and goods of its land that are worth so many.
    pub loot_denarii: i32,
    pub loot_goods: i32,
}

impl Default for PricesConfig {
    fn default() -> Self {
        PricesConfig {
            sells_at_least: 112,
            sells_at_most: 160,
            buys_at_most: 106,
            buys_at_least: 80,
            speed: 25,
            sells_steps: [0, 10, 30],
            buys_steps: [0, 5, 15],
            highest: 250,
            history_days: 7,
            news: NewsConfig::default(),
        }
    }
}

impl Default for NewsConfig {
    fn default() -> Self {
        NewsConfig { chance: 33, warning: 2, duration: 6, shortage: 140, shortage_of_food: 120, glut: 70 }
    }
}

impl Default for RevengeConfig {
    fn default() -> Self {
        RevengeConfig {
            chance: 50,
            rest: Duration::from_secs(48 * 3600),
            delay: Duration::from_secs(8 * 3600),
            warning: Duration::from_secs(4 * 3600),
            battle_duration: Duration::from_secs(300),
            damage_cap_percent: 3,
            prize_percent: 25,
        }
    }
}

impl RevengeConfig {
    fn check(&self) -> Result<()> {
        for (name, percent) in [
            ("chance", self.chance),
            ("damage_cap_percent", self.damage_cap_percent),
            ("prize_percent", self.prize_percent),
        ] {
            ensure!((0..=100).contains(&percent), "neighbours.revenge.{name} is not a percentage");
        }
        ensure!(self.warning <= self.delay, "neighbours.revenge.warning: they come before that");
        ensure!(
            self.battle_duration >= Duration::from_secs(60),
            "neighbours.revenge.battle_duration: a minute at least"
        );
        Ok(())
    }

    /// The war looks after a battle for as long as the longest one lasts.
    pub fn check_with(&self, war: &WarConfig) -> Result<()> {
        ensure!(
            self.battle_duration <= war.battle_duration,
            "neighbours.revenge.battle_duration: more than war.battle_duration"
        );
        Ok(())
    }
}

impl PricesConfig {
    fn check(&self) -> Result<()> {
        let PricesConfig { sells_at_least, sells_at_most, buys_at_most, buys_at_least, .. } = *self;
        let is_rising = |steps: &[i32; 3]| steps[0] >= 0 && steps.is_sorted();
        ensure!(is_rising(&self.sells_steps) && is_rising(&self.buys_steps), "neighbours.prices: the steps");
        ensure!(
            buys_at_least > self.buys_steps[2] && buys_at_least <= buys_at_most,
            "neighbours.prices: what they pay"
        );
        ensure!(buys_at_most < sells_at_least, "neighbours.prices: they would trade with each other");
        ensure!(sells_at_least <= sells_at_most && sells_at_most <= self.highest, "neighbours.prices: what they ask");
        ensure!(self.highest <= 1000, "neighbours.prices.highest");
        ensure!((1..=100).contains(&self.speed), "neighbours.prices.speed is a percentage");
        ensure!((1..=60).contains(&self.history_days), "neighbours.prices.history_days");
        let news = &self.news;
        ensure!((0..=100).contains(&news.chance), "neighbours.prices.news.chance is a percentage");
        ensure!(news.warning >= 0 && news.duration > 0, "neighbours.prices.news: its time");
        ensure!((1..=100).contains(&news.glut), "neighbours.prices.news.glut");
        let rises = 100..=300;
        ensure!(
            rises.contains(&news.shortage) && rises.contains(&news.shortage_of_food),
            "neighbours.prices.news.shortage"
        );
        Ok(())
    }

    /// The most that they ever pay, and the least that they ever ask, in percent.
    fn extremes(&self) -> (i32, i32) {
        let highest = self.news.shortage.max(self.news.shortage_of_food);
        (self.buys_at_most * highest / 100, self.sells_at_least * self.news.glut / 100)
    }

    /// Buying from Rome to sell to them, or the other way around, must never pay.
    pub fn check_with(&self, rome: &RomeConfig) -> Result<()> {
        let (they_pay, they_ask) = self.extremes();
        let rome_asks = rome.small_sells_at_percent.min(rome.sells_at_percent);
        ensure!(they_pay < rome_asks, "neighbours.prices: they would pay {they_pay}%, and Rome sells at {rome_asks}%");
        for good in &GOODS {
            let rome_pays = part(good.price_paid, rome.small_buys_at_percent.max(rome.buys_at_percent));
            let ask = good.at(they_ask);
            ensure!(rome_pays < ask, "neighbours.prices: {} for {ask}, and Rome pays {rome_pays}", good.name);
        }
        Ok(())
    }
}

impl Default for NeighboursConfig {
    fn default() -> Self {
        // A mine gives some 70 loads in an hour of the player and a workshop half of that. A city of 800 people pays some 7000
        // denarii of wages in an hour
        let quota = |name: &str| match name {
            "iron" => (40, 20),
            "marble" => (12, 10),
            "gold" => (8, 6),
            "weapons" => (10, 0),
            "pottery" | "furniture" | "oil" | "wine" | "bricks" => (80, 0),
            "clay" | "timber" | "olives" | "vines" | "sand" | "stone" => (160, 240),
            _ => (200, 300),
        };
        let entry = |name: &str| {
            let (buys, sells) = quota(name);
            (name.to_owned(), Quota { buys, sells })
        };
        let strength = |population, (legions, soldiers), (walls, towers), loot_denarii, loot_goods| Strength {
            population,
            legions,
            soldiers,
            walls,
            towers,
            loot_denarii,
            loot_goods,
        };
        NeighboursConfig {
            count: 20,
            min_free_places: 40,
            settling: Duration::from_secs(300),
            strengths: vec![1, 1, 2, 1, 2, 3],
            period: Duration::from_secs(3600),
            sells_at_percent: 125,
            buys_at_percent: 90,
            prices: PricesConfig::default(),
            buyers: 4,
            shield: Duration::from_secs(8 * 3600),
            loot_recovery: Duration::from_secs(14 * 24 * 3600),
            revenge: RevengeConfig::default(),
            goods: GOODS.iter().map(|good| entry(good.name)).collect(),
            strength: vec![
                strength(300, (1, 10), (false, 0), 2000, 2000),
                strength(500, (2, 14), (true, 2), 5000, 5000),
                strength(800, (4, 16), (true, 6), 12000, 12000),
            ],
        }
    }
}

impl NeighboursConfig {
    pub fn check(&self) -> Result<()> {
        ensure!(!self.strength.is_empty() && self.strength.len() <= 5, "neighbours.strength: from 1 to 5 of them");
        ensure!(!self.strengths.is_empty(), "neighbours.strengths is empty");
        let known = 1..=self.strength.len() as i16;
        ensure!(
            self.strengths.iter().all(|strength| known.contains(strength)),
            "neighbours.strengths: unknown strength"
        );
        ensure!(self.period >= Duration::from_secs(1), "neighbours.period must be at least 1 second");
        ensure!(self.buyers > 0, "neighbours.buyers must be at least 1");
        let prices = 0 < self.buys_at_percent && self.buys_at_percent < self.sells_at_percent;
        ensure!(prices && self.sells_at_percent <= 1000, "neighbours: they would trade with each other");
        self.prices.check()?;
        ensure!(self.loot_recovery >= Duration::from_secs(1), "neighbours.loot_recovery must be at least 1 second");
        self.revenge.check()?;
        for (name, quota) in &self.goods {
            GOODS
                .iter()
                .find(|good| good.name == name)
                .with_context(|| format!("neighbours.goods: `{name}` cannot be traded"))?;
            ensure!(quota.buys >= 0 && quota.sells >= 0, "neighbours.goods.{name}");
        }
        for (index, strength) in self.strength.iter().enumerate() {
            let what = format!("neighbours.strength {}", index + 1);
            let Strength { population, legions, soldiers, towers, loot_denarii, loot_goods, .. } = *strength;
            ensure!((0..=MAX_TOWN_POPULATION).contains(&population), "{what}: population");
            ensure!((0..=MAX_TOWN_LEGIONS).contains(&legions), "{what}: legions");
            ensure!((1..=16).contains(&soldiers), "{what}: a legion has from 1 to 16 soldiers");
            ensure!((0..=MAX_TOWN_TOWERS).contains(&towers), "{what}: towers");
            ensure!(strength.walls || towers == 0, "{what}: towers need walls");
            let most = 0..=1_000_000;
            ensure!(most.contains(&loot_denarii) && most.contains(&loot_goods), "{what}: loot");
        }
        Ok(())
    }

    /// Of the neighbour that comes after so many others.
    pub fn strength_of(&self, index: usize) -> i16 {
        self.strengths[index % self.strengths.len()]
    }

    /// The database may have some that the configuration does not know any more.
    pub fn strength(&self, strength: i16) -> &Strength {
        &self.strength[(strength.max(1) as usize).min(self.strength.len()) - 1]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_refused() {
        let refuses = |change: fn(&mut NeighboursConfig)| {
            let mut config = NeighboursConfig::default();
            config.check().unwrap();
            change(&mut config);
            config.check().unwrap_err().to_string()
        };
        assert!(refuses(|config| config.strengths.push(4)).contains("strengths"));
        assert!(refuses(|config| config.strength.clear()).contains("strength"));
        assert!(refuses(|config| config.buys_at_percent = 125).contains("each other"));
        assert!(refuses(|config| config.prices.buys_at_most = 112).contains("each other"));
        assert!(refuses(|config| config.prices.sells_steps = [0, 20, 10]).contains("steps"));
        assert!(refuses(|config| config.prices.buys_steps = [0, 30, 80]).contains("what they pay"));
        assert!(refuses(|config| config.prices.news.glut = 101).contains("glut"));
        assert!(refuses(|config| config.goods.extend([("concrete".into(), Quota::default())])).contains("concrete"));
        assert!(refuses(|config| config.strength[0].soldiers = 17).contains("strength 1"));
        assert!(refuses(|config| config.strength[0].towers = 1).contains("walls"));
        assert!(refuses(|config| config.loot_recovery = Duration::ZERO).contains("loot_recovery"));
        assert!(refuses(|config| config.revenge.chance = 101).contains("chance"));
        assert!(refuses(|config| config.revenge.warning = Duration::from_secs(9 * 3600)).contains("before that"));
        assert!(refuses(|config| config.revenge.battle_duration = Duration::ZERO).contains("a minute"));
        let long = RevengeConfig { battle_duration: Duration::from_secs(1201), ..Default::default() };
        assert!(long.check().is_ok() && long.check_with(&WarConfig::default()).is_err());
        let one = NeighboursConfig { strength: NeighboursConfig::default().strength[..1].into(), ..Default::default() };
        assert_eq!(one.strength(3), &one.strength[0]);
    }

    #[test]
    fn nobody_carries_goods_between_rome_and_them() {
        let (rome, prices) = (RomeConfig::default(), PricesConfig::default());
        prices.check_with(&rome).unwrap();
        let news = NewsConfig { shortage: 143, ..Default::default() };
        let error = PricesConfig { news, ..prices.clone() }.check_with(&rome).unwrap_err().to_string();
        assert!(error.contains("Rome sells at 150%"), "{error}");
        let news = NewsConfig { glut: 50, ..Default::default() };
        let error = PricesConfig { news, ..prices }.check_with(&rome).unwrap_err().to_string();
        assert!(error.contains("Rome pays"), "{error}");
    }
}
