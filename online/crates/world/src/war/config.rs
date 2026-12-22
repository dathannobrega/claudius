use crate::config::seconds;
use anyhow::{ensure, Result};
use claudius_protocol::{Millis, TICKS_PER_SECOND};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// `[war]` in the configuration file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WarConfig {
    /// Of each day, from the minute that the governor chose. A siege may begin only then, and lasts what it has to.
    pub siege_window_minutes: u16,
    /// Between one change of those hours and the next.
    #[serde(with = "seconds")]
    pub window_change_interval: Duration,
    /// Until a change takes effect, always: a shorter time would tell the governor that no army is coming.
    #[serde(with = "seconds")]
    pub window_change_delay: Duration,
    /// Time of an army to cross the whole width of the map of the empire.
    #[serde(with = "seconds")]
    pub land_crossing: Duration,
    /// The same by ship, between two coastal cities.
    #[serde(with = "seconds")]
    pub sea_crossing: Duration,
    /// However close the cities are.
    #[serde(with = "seconds")]
    pub shortest_march: Duration,
    /// The scouts of a city see an army so long before it arrives, but never before half of its way.
    #[serde(with = "seconds")]
    pub warning: Duration,
    /// Armies of one city that are out at once.
    pub max_marches: u32,
    /// An army that could not begin its siege in this time goes home.
    #[serde(with = "seconds")]
    pub longest_wait: Duration,
    /// Of a battle, at the speed of the simulation. If nobody has won by then, the city has.
    #[serde(with = "seconds")]
    pub battle_duration: Duration,
    /// Buildings that a siege may destroy.
    pub damage_cap_percent: i32,
    /// How long everybody still sees the outcome of a battle.
    #[serde(with = "seconds")]
    pub news: Duration,
    /// After this time without an answer from a city, somebody looks whether its input was lost.
    #[serde(with = "seconds")]
    pub answer_timeout: Duration,
    /// The same for a battle, once its time is over.
    #[serde(with = "seconds")]
    pub battle_patience: Duration,
    pub shield: ShieldConfig,
    pub loot: LootConfig,
}

/// `[war.shield]`: when a city cannot be attacked. Whoever sends an army loses it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ShieldConfig {
    /// Since its foundation.
    #[serde(with = "seconds")]
    pub new_city: Duration,
    /// With fewer people a city is left in peace, unless it has ever attacked somebody.
    pub min_population: i32,
    /// After losing a siege.
    #[serde(with = "seconds")]
    pub defeat: Duration,
    /// After winning one: so much for each soldier that the attacker lost, or else a friend could protect a city with an
    /// attack that is none...
    #[serde(with = "seconds")]
    pub victory_per_fallen: Duration,
    /// ...up to this.
    #[serde(with = "seconds")]
    pub victory: Duration,
}

/// `[war.loot]`: what the winner of a siege takes at once, as percentages of what the city has.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LootConfig {
    pub goods_percent: i32,
    pub denarii_percent: i32,
    /// Of the above, when the winner also gets a tribute: that is the prize, and the loot only pays the expenses.
    pub with_tribute_percent: i32,
    /// Of the above, for each time that the same player beat the same city lately.
    pub repeated_percent: i32,
    #[serde(with = "seconds")]
    pub repeated_within: Duration,
    /// Against a city with fewer people the loot is reduced in the same proportion, but never to less than this.
    pub weakest_percent: i32,
}

const DAY: u64 = 24 * 3600;

impl Default for WarConfig {
    fn default() -> Self {
        let seconds = Duration::from_secs;
        WarConfig {
            siege_window_minutes: 240,
            window_change_interval: seconds(7 * DAY),
            window_change_delay: seconds(2 * DAY),
            // twice what a merchant needs
            land_crossing: seconds(7200),
            sea_crossing: seconds(3600),
            shortest_march: seconds(300),
            warning: seconds(900),
            max_marches: 3,
            longest_wait: seconds(DAY + DAY / 2),
            battle_duration: seconds(900),
            damage_cap_percent: 20,
            news: seconds(DAY),
            answer_timeout: seconds(600),
            battle_patience: seconds(900),
            shield: ShieldConfig::default(),
            loot: LootConfig::default(),
        }
    }
}

impl Default for ShieldConfig {
    fn default() -> Self {
        let seconds = Duration::from_secs;
        ShieldConfig {
            new_city: seconds(5 * DAY),
            min_population: 500,
            defeat: seconds(2 * DAY),
            victory_per_fallen: seconds(300),
            victory: seconds(8 * 3600),
        }
    }
}

impl Default for LootConfig {
    fn default() -> Self {
        LootConfig {
            goods_percent: 20,
            denarii_percent: 10,
            with_tribute_percent: 25,
            repeated_percent: 50,
            repeated_within: Duration::from_secs(7 * DAY),
            weakest_percent: 25,
        }
    }
}

pub fn millis(duration: Duration) -> Millis {
    duration.as_millis() as Millis
}

/// `MAX_DURATION` in `src/online/war_battle.c`.
const MAX_TICKS: f64 = 1_000_000.0;
/// Of one army, see `WAR_MAX_ATTACKERS` in `src/online/war_internal.h`: the engine takes twice as many.
pub const MAX_LEGIONS: usize = 6;
/// Legions of one city that can be out, `WAR_MAX_MARCHES` in `src/online/war_internal.h`.
const MAX_LEGIONS_OUT: u32 = 32;

impl WarConfig {
    pub fn battle_ticks(&self) -> i32 {
        (self.battle_duration.as_secs_f64() * f64::from(TICKS_PER_SECOND)) as i32
    }

    pub fn check(&self) -> Result<()> {
        let day = Duration::from_secs(DAY);
        let window = Duration::from_secs(60 * u64::from(self.siege_window_minutes));
        ensure!((1..=1440).contains(&self.siege_window_minutes), "war.siege_window_minutes must be from 1 to 1440");
        ensure!(
            self.longest_wait + window >= day,
            "war.longest_wait: an army that arrives when the window has just closed would never fight"
        );
        ensure!(
            window == day || self.window_change_delay >= day,
            "war.window_change_delay: with less than a day a city could close its window to an army that has arrived"
        );
        ensure!(self.max_marches > 0, "war.max_marches must be at least 1");
        ensure!(
            self.max_marches <= MAX_LEGIONS_OUT / MAX_LEGIONS as u32,
            "war.max_marches: the simulation follows {MAX_LEGIONS_OUT} legions"
        );
        let ticks = self.battle_duration.as_secs_f64() * f64::from(TICKS_PER_SECOND);
        ensure!((1.0..=MAX_TICKS).contains(&ticks), "war.battle_duration: too short or too long");
        ensure!(self.answer_timeout >= Duration::from_secs(1), "war.answer_timeout must be at least 1 second");
        ensure!(self.battle_patience >= Duration::from_secs(1), "war.battle_patience must be at least 1 second");
        let loot = &self.loot;
        for (name, percent) in [
            ("war.damage_cap_percent", self.damage_cap_percent),
            ("war.loot.with_tribute_percent", loot.with_tribute_percent),
            ("war.loot.repeated_percent", loot.repeated_percent),
            ("war.loot.weakest_percent", loot.weakest_percent),
        ] {
            ensure!((0..=100).contains(&percent), "{name} is not a percentage");
        }
        // whoever loses must be able to go on
        for (name, percent) in
            [("war.loot.goods_percent", loot.goods_percent), ("war.loot.denarii_percent", loot.denarii_percent)]
        {
            ensure!((0..=50).contains(&percent), "{name}: the most is 50");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn impossible_wars_are_refused() {
        let refuses = |change: fn(&mut WarConfig)| {
            let mut config = WarConfig::default();
            config.check().unwrap();
            change(&mut config);
            config.check().unwrap_err().to_string()
        };
        assert!(refuses(|config| config.siege_window_minutes = 1441).contains("1440"));
        assert!(refuses(|config| config.longest_wait = Duration::from_secs(3600)).contains("never fight"));
        assert!(refuses(|config| config.window_change_delay = Duration::from_secs(3600)).contains("less than a day"));
        assert!(refuses(|config| config.max_marches = 6).contains("32 legions"));
        assert!(refuses(|config| config.battle_duration = Duration::from_secs(60_000)).contains("too long"));
        assert!(refuses(|config| config.loot.goods_percent = 51).contains("the most is 50"));
        assert!(refuses(|config| config.loot.weakest_percent = -1).contains("weakest"));
        // a demonstration: always open, marches of seconds
        let fast = WarConfig {
            siege_window_minutes: 1440,
            window_change_delay: Duration::ZERO,
            longest_wait: Duration::ZERO,
            shortest_march: Duration::from_millis(200),
            ..WarConfig::default()
        };
        fast.check().unwrap();
    }

    #[test]
    fn legions_are_slower_than_merchants() {
        let (war, economy) = (WarConfig::default(), crate::economy::EconomyConfig::default());
        assert!(war.land_crossing > economy.land_crossing && war.sea_crossing > economy.sea_crossing);
        assert!(war.shortest_march > economy.shortest_trip);
    }
}
