use crate::config::seconds;
use crate::economy::{Quota, GOODS};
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
    /// Percentages of what the traders of the original game ask.
    pub sells_at_percent: i32,
    pub buys_at_percent: i32,
    /// So many of them buy each good.
    pub buyers: u32,
    /// After losing a siege.
    #[serde(with = "seconds")]
    pub shield: Duration,
    /// Loads of all of them together in each period.
    pub goods: BTreeMap<String, Quota>,
    /// What the strengths mean, from 1 on.
    pub strength: Vec<Strength>,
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
            buyers: 4,
            shield: Duration::from_secs(8 * 3600),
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
        assert!(refuses(|config| config.goods.extend([("concrete".into(), Quota::default())])).contains("concrete"));
        assert!(refuses(|config| config.strength[0].soldiers = 17).contains("strength 1"));
        assert!(refuses(|config| config.strength[0].towers = 1).contains("walls"));
        let one = NeighboursConfig { strength: NeighboursConfig::default().strength[..1].into(), ..Default::default() };
        assert_eq!(one.strength(3), &one.strength[0]);
    }
}
