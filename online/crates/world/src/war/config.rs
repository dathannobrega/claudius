use crate::config::seconds;
use anyhow::{ensure, Context, Result};
use claudius_protocol::kinds::{FACTION_CITY, SYS_BATTLE_NUMBERS};
use claudius_protocol::{
    ref_args, BattleId, Millis, SimInput, MIN_ARMY_SOLDIERS, TICKS_PER_SECOND, WAR_NUMBERS, WAR_NUMBERS_IN_INPUT,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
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
    pub sea: SeaConfig,
    pub reinforcements: ReinforcementsConfig,
    /// `[war.fights]`: numbers of the fights that are not the usual ones, by their names in `WAR_NUMBERS`. Each battle takes
    /// with it those of the moment in which it begins.
    pub fights: BTreeMap<String, i32>,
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

/// `[war.sea]`: fleets that close the port of a city, and those that keep one open.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SeaConfig {
    /// Denarii for each legion, for the ships. Rome gets them, and gives nothing back.
    pub blockade_cost: i32,
    pub escort_cost: i32,
    /// A port is closed for so long at the most...
    #[serde(with = "seconds")]
    pub blockade_duration: Duration,
    /// ...and then nobody can close it for this percentage of the time that it was closed.
    pub truce_percent: i32,
    /// An escort stays for so long.
    #[serde(with = "seconds")]
    pub escort_duration: Duration,
    /// To close a port a fleet needs a soldier for so many people of the city...
    pub people_per_soldier: i32,
    /// ...but never more than this, nor fewer than any army.
    pub most_soldiers: i32,
    /// Of the goods that arrive in the port, for the fleet. The others wait until the blockade is over.
    pub capture_percent: i32,
    /// Against a city with fewer people that part is reduced in the same proportion, but never to less than this.
    pub weakest_percent: i32,
    /// Soldiers that the loser loses when two fleets meet. The winner loses fewer, the more so the larger it is.
    pub defeat_percent: i32,
}

/// `[war.reinforcements]`: legions that help to defend the city of an ally.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReinforcementsConfig {
    /// In one city, from all its allies, and never more than one above those that the city has itself. With 0 nobody helps.
    pub max_legions: i32,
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
            battle_duration: seconds(1200),
            damage_cap_percent: 20,
            news: seconds(DAY),
            answer_timeout: seconds(600),
            battle_patience: seconds(900),
            shield: ShieldConfig::default(),
            loot: LootConfig::default(),
            sea: SeaConfig::default(),
            reinforcements: ReinforcementsConfig::default(),
            fights: BTreeMap::new(),
        }
    }
}

impl Default for ReinforcementsConfig {
    fn default() -> Self {
        ReinforcementsConfig { max_legions: 3 }
    }
}

impl Default for SeaConfig {
    fn default() -> Self {
        SeaConfig {
            blockade_cost: 250,
            escort_cost: 100,
            blockade_duration: Duration::from_secs(6 * 3600),
            // closed for a fourth of the time at the most
            truce_percent: 300,
            escort_duration: Duration::from_secs(6 * 3600),
            people_per_soldier: 150,
            most_soldiers: 48,
            capture_percent: 20,
            weakest_percent: 25,
            defeat_percent: 50,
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
/// Legions of allies in one battle, `WAR_MAX_ALLIES` in the same file.
pub const MAX_ALLIES: usize = 12;
/// Of a legion, `MAX_FORMATION_FIGURES` in `src/figure/formation.h`.
const MAX_SOLDIERS: i32 = 16;
/// Legions of one city that can be out, `WAR_MAX_MARCHES` in `src/online/war_internal.h`.
const MAX_LEGIONS_OUT: u32 = 32;

/// Of the simulation.
pub fn ticks(time: Duration) -> i32 {
    (time.as_secs_f64() * f64::from(TICKS_PER_SECOND)) as i32
}

impl WarConfig {
    pub fn battle_ticks(&self) -> i32 {
        ticks(self.battle_duration)
    }

    /// What a battle has to know before its first legion. Nothing if all the numbers are the usual ones.
    pub fn numbers_of(&self, battle: BattleId) -> Vec<SimInput> {
        let pairs: Vec<[i32; 2]> = (0..)
            .zip(&WAR_NUMBERS)
            .filter_map(|(id, (name, ..))| self.fights.get(*name).map(|value| [id, *value]))
            .collect();
        let input = |pairs: &[[i32; 2]]| {
            SimInput::new(SYS_BATTLE_NUMBERS, FACTION_CITY, [&ref_args(battle), pairs.as_flattened()].concat())
        };
        pairs.chunks(WAR_NUMBERS_IN_INPUT).map(input).collect()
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
        ensure!(
            (0..=MAX_ALLIES as i32).contains(&self.reinforcements.max_legions),
            "war.reinforcements.max_legions must be from 0 to {MAX_ALLIES}"
        );
        for (name, value) in &self.fights {
            let number = WAR_NUMBERS.iter().find(|(known, ..)| known == name);
            let (_, min, max) = number.with_context(|| format!("war.fights.{name}: there is no such number"))?;
            ensure!((min..=max).contains(&value), "war.fights.{name} must be from {min} to {max}");
        }
        self.sea.check()
    }
}

impl SeaConfig {
    /// More people, more ships to stop.
    pub fn soldiers_to_close(&self, population: i32) -> i32 {
        (population / self.people_per_soldier).clamp(MIN_ARMY_SOLDIERS, self.most_soldiers)
    }

    fn check(&self) -> Result<()> {
        let costs = [("war.sea.blockade_cost", self.blockade_cost), ("war.sea.escort_cost", self.escort_cost)];
        for (name, cost) in costs {
            ensure!((0..=100_000).contains(&cost), "{name} must be from 0 to 100000");
        }
        let minute = Duration::from_secs(60);
        ensure!(self.blockade_duration >= minute, "war.sea.blockade_duration must be at least a minute");
        ensure!(self.escort_duration >= minute, "war.sea.escort_duration must be at least a minute");
        ensure!(
            (100..=10_000).contains(&self.truce_percent),
            "war.sea.truce_percent: with less than 100 a port could be closed for more than half of the time"
        );
        ensure!(self.people_per_soldier > 0, "war.sea.people_per_soldier must be at least 1");
        let largest = MAX_LEGIONS as i32 * MAX_SOLDIERS;
        ensure!(
            (MIN_ARMY_SOLDIERS..=largest).contains(&self.most_soldiers),
            "war.sea.most_soldiers: an army has from {MIN_ARMY_SOLDIERS} to {largest} soldiers"
        );
        ensure!((0..=50).contains(&self.capture_percent), "war.sea.capture_percent: the most is 50");
        ensure!((0..=100).contains(&self.weakest_percent), "war.sea.weakest_percent is not a percentage");
        ensure!((0..=100).contains(&self.defeat_percent), "war.sea.defeat_percent is not a percentage");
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
        assert!(refuses(|config| config.sea.truce_percent = 99).contains("half of the time"));
        assert!(refuses(|config| config.sea.most_soldiers = 97).contains("from 10 to 96"));
        assert!(refuses(|config| config.sea.capture_percent = 51).contains("the most is 50"));
        assert!(refuses(|config| config.sea.blockade_duration = Duration::ZERO).contains("a minute"));
        assert!(refuses(|config| config.reinforcements.max_legions = 13).contains("from 0 to 12"));
        assert!(refuses(|config| config.fights = [("march_sped".into(), 60)].into()).contains("no such number"));
        assert!(refuses(|config| config.fights = [("march_speed".into(), 101)].into()).contains("from 10 to 100"));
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

    #[test]
    fn a_battle_takes_the_numbers_of_the_file() {
        const BATTLE: BattleId = (5 << 32) | 9;
        let numbers = |text: &str| {
            let config: WarConfig = toml::from_str(text).unwrap();
            config.check().unwrap();
            let inputs = config.numbers_of(BATTLE);
            assert!(inputs.iter().all(|input| input.kind == SYS_BATTLE_NUMBERS && input.args[..2] == [9, 5]));
            inputs.into_iter().map(|input| input.args[2..].to_vec()).collect::<Vec<_>>()
        };
        assert!(numbers("max_marches = 2").is_empty(), "the usual ones are not told");
        assert_eq!(numbers("[fights]\ntower_strength = 200\nmarch_speed = 70"), [[1, 70, 8, 200]]);
        // all of them do not fit in one input
        let all: String = WAR_NUMBERS.iter().map(|(name, _, max)| format!("{name} = {max}\n")).collect();
        let expected: Vec<i32> = (0..).zip(&WAR_NUMBERS).flat_map(|(id, (_, _, max))| [id, *max]).collect();
        let inputs = numbers(&format!("[fights]\n{all}"));
        assert_eq!((inputs.len(), inputs.concat()), (WAR_NUMBERS.len().div_ceil(WAR_NUMBERS_IN_INPUT), expected));
    }
}
