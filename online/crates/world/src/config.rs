//! The configuration file, TOML. Everything has a default. Times are in seconds, fractions are fine.

use crate::economy::EconomyConfig;
use crate::goals::GoalsConfig;
use crate::neighbours::NeighboursConfig;
use crate::panels::PanelsConfig;
use crate::society::SocietyConfig;
use crate::war::WarConfig;
use crate::works::WorksConfig;
use anyhow::{ensure, Context, Result};
use claudius_protocol::Dialect;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Replaces `database.url`, so that the password does not have to be in the file.
pub const DATABASE_URL_VARIABLE: &str = "CLAUDIUS_DATABASE_URL";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub server: ServerConfig,
    pub database: DatabaseConfig,
    pub simulation: SimulationConfig,
    pub limits: LimitsConfig,
    /// Rules of the new cities, see `src/online/sim_rules.h`. A city keeps those it was founded with.
    pub rules: BTreeMap<String, Rule>,
    pub economy: EconomyConfig,
    pub war: WarConfig,
    pub neighbours: NeighboursConfig,
    pub goals: GoalsConfig,
    pub society: SocietyConfig,
    pub works: WorksConfig,
    pub panels: PanelsConfig,
    /// Not in the file. The tests pretend that the server is newer than a game.
    #[serde(skip)]
    pub dialect: Dialect,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Rule {
    Switch(bool),
    Number(i32),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ServerConfig {
    pub name: String,
    /// QUIC on UDP and TLS on TCP.
    pub listen: SocketAddr,
    /// `/metrics` and `/healthz`, without any protection: never on a public address. Empty turns it off.
    #[serde(with = "optional_address")]
    pub http: Option<SocketAddr>,
    /// The identity of the server lives here. Players trust it from their first visit, so keep a copy.
    pub data_dir: PathBuf,
    pub max_players: usize,
    pub cities_per_account: usize,
    /// Time to save every city when stopping.
    #[serde(with = "seconds")]
    pub shutdown_timeout: Duration,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DatabaseConfig {
    pub url: String,
    pub connections: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SimulationConfig {
    /// `claudius-sim-worker`. Empty: next to this program.
    pub worker: PathBuf,
    pub maps: PathBuf,
    pub atlas: PathBuf,
    /// Real time is 20. Anything else is for tests.
    pub ticks_per_second: f64,
    /// How often the clients get permission to go on, and the longest that a command waits.
    #[serde(with = "seconds")]
    pub turn: Duration,
    /// After a stall a city goes at most this many times faster than normal...
    pub catch_up_speed: f64,
    /// ...and what it lost beyond this is given up.
    #[serde(with = "seconds")]
    pub catch_up_limit: Duration,
    /// How often the clients can check their copies, in multiples of 100 ticks.
    pub hash_every: u32,
    #[serde(with = "seconds")]
    pub snapshot_interval: Duration,
    /// The most that a crash of the server can take back from what the players saw.
    #[serde(with = "seconds")]
    pub confirm_interval: Duration,
    /// Whoever joins gets the last snapshot if it is not older than this, and simulates the rest.
    #[serde(with = "seconds")]
    pub join_snapshot_age: Duration,
    /// Whoever is in a city and does not give any order for this time leaves it: nobody earns money with a game that was left
    /// open. 0: never.
    #[serde(with = "seconds")]
    pub attention_time: Duration,
    /// A city goes on as always for this time after its governor leaves: he may only have lost the connection.
    #[serde(with = "seconds")]
    pub idle_grace: Duration,
    /// After that nothing gets worse in it, see `src/online/absence.h`, and its time goes slower, by this factor...
    pub absence_speed: f64,
    /// ...until this much later it goes to sleep. 0: at once.
    #[serde(with = "seconds")]
    pub absence_time: Duration,
    /// A city that woke up only to receive something goes to sleep again after this time.
    #[serde(with = "seconds")]
    pub errand_grace: Duration,
    /// The longest that legions on their way through a city keep it awake.
    #[serde(with = "seconds")]
    pub errand_limit: Duration,
    /// Tolerance before the AI takes over the side of a player who left a battle.
    #[serde(with = "seconds")]
    pub control_grace: Duration,
    /// A worker that does not answer in this time is hung.
    #[serde(with = "seconds")]
    pub worker_timeout: Duration,
    /// Failures in a row, without going on in between, before a stage is given up.
    pub max_failures: u32,
    /// Time before trying again a stage that was given up.
    #[serde(with = "seconds")]
    pub failed_retry: Duration,
    /// Crashes while applying the same input before it is skipped.
    pub poison_crashes: u32,
    pub max_active_cities: usize,
    pub parallel_starts: usize,
    /// Priority of the workers, 0 to 19. Unix only.
    pub worker_nice: i32,
    /// Largest address space of a worker. 0: no limit. Linux only.
    pub worker_memory_mb: u64,
    pub replay_days: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LimitsConfig {
    #[serde(with = "seconds")]
    pub handshake_timeout: Duration,
    /// Clients send a `Ping` well before this.
    #[serde(with = "seconds")]
    pub idle_timeout: Duration,
    pub max_connections: usize,
    pub max_connections_per_address: usize,
    pub handshakes: Rate,
    pub commands: Rate,
    pub requests: Rate,
    pub chat: Rate,
    /// Any message. Going over this one ends the connection.
    pub messages: Rate,
}

/// Token bucket.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rate {
    pub per_second: f64,
    pub burst: f64,
}

impl Default for ServerConfig {
    fn default() -> Self {
        ServerConfig {
            name: "Claudius Online".into(),
            listen: SocketAddr::from(([0, 0, 0, 0], claudius_protocol::DEFAULT_PORT)),
            http: Some(SocketAddr::from(([127, 0, 0, 1], 29080))),
            data_dir: "data".into(),
            max_players: 1000,
            cities_per_account: 1,
            shutdown_timeout: Duration::from_secs(30),
        }
    }
}

impl Default for DatabaseConfig {
    fn default() -> Self {
        DatabaseConfig { url: "postgres://postgres@127.0.0.1:5432/claudius".into(), connections: 16 }
    }
}

impl Default for SimulationConfig {
    fn default() -> Self {
        let seconds = Duration::from_secs_f64;
        SimulationConfig {
            worker: PathBuf::new(),
            maps: "res/maps".into(),
            atlas: "online/config/atlas.toml".into(),
            ticks_per_second: claudius_protocol::TICKS_PER_SECOND.into(),
            turn: seconds(0.1),
            catch_up_speed: 3.0,
            catch_up_limit: seconds(10.0),
            hash_every: 1,
            snapshot_interval: seconds(60.0),
            confirm_interval: seconds(3.0),
            join_snapshot_age: seconds(15.0),
            attention_time: seconds(3600.0),
            idle_grace: seconds(60.0),
            absence_speed: 0.1,
            absence_time: seconds(86_400.0),
            errand_grace: seconds(30.0),
            errand_limit: seconds(600.0),
            control_grace: seconds(10.0),
            worker_timeout: seconds(10.0),
            max_failures: 8,
            failed_retry: seconds(600.0),
            poison_crashes: 3,
            max_active_cities: 300,
            parallel_starts: 4,
            worker_nice: 5,
            worker_memory_mb: 0,
            replay_days: 30,
        }
    }
}

impl Default for LimitsConfig {
    fn default() -> Self {
        let rate = |per_second, burst| Rate { per_second, burst };
        LimitsConfig {
            handshake_timeout: Duration::from_secs(10),
            idle_timeout: Duration::from_secs(30),
            max_connections: 2000,
            max_connections_per_address: 32,
            handshakes: rate(1.0, 20.0),
            commands: rate(30.0, 120.0),
            requests: rate(4.0, 20.0),
            chat: rate(0.5, 5.0),
            messages: rate(100.0, 500.0),
        }
    }
}

impl Config {
    /// Relative paths in the file are relative to the current directory.
    pub fn load(path: Option<&Path>) -> Result<Config> {
        let mut config = match path {
            Some(path) => {
                let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
                toml::from_str(&text).with_context(|| format!("in {}", path.display()))?
            }
            None => Config::default(),
        };
        if let Ok(url) = std::env::var(DATABASE_URL_VARIABLE) {
            config.database.url = url;
        }
        if config.simulation.worker.as_os_str().is_empty() {
            let name = format!("claudius-sim-worker{}", std::env::consts::EXE_SUFFIX);
            config.simulation.worker = std::env::current_exe()?.with_file_name(name);
        }
        config.check()?;
        Ok(config)
    }

    pub fn check(&self) -> Result<()> {
        let simulation = &self.simulation;
        ensure!(!self.server.name.is_empty(), "server.name is empty");
        ensure!(self.server.cities_per_account > 0, "server.cities_per_account must be at least 1");
        ensure!(self.database.connections >= 2, "database.connections must be at least 2");
        ensure!(simulation.ticks_per_second > 0.0, "simulation.ticks_per_second must be positive");
        ensure!(simulation.turn >= Duration::from_millis(1), "simulation.turn is too short");
        ensure!(simulation.catch_up_speed > 1.0, "simulation.catch_up_speed must be greater than 1");
        let speed = simulation.absence_speed;
        ensure!(speed > 0.0 && speed <= 1.0, "simulation.absence_speed must be more than 0 and at most 1");
        ensure!(simulation.parallel_starts > 0, "simulation.parallel_starts must be at least 1");
        ensure!(simulation.hash_every > 0, "simulation.hash_every must be at least 1");
        ensure!(simulation.poison_crashes > 0, "simulation.poison_crashes must be at least 1");
        ensure!((0..20).contains(&simulation.worker_nice), "simulation.worker_nice must be from 0 to 19");
        let limits = &self.limits;
        for (name, rate) in [
            ("handshakes", limits.handshakes),
            ("commands", limits.commands),
            ("requests", limits.requests),
            ("chat", limits.chat),
            ("messages", limits.messages),
        ] {
            ensure!(rate.per_second > 0.0 && rate.burst >= 1.0, "limits.{name} lets nothing through");
        }
        self.economy.check()?;
        self.war.check()?;
        self.neighbours.check()?;
        self.neighbours.prices.check_with(&self.economy.rome)?;
        self.neighbours.revenge.check_with(&self.war)?;
        self.goals.check()?;
        self.society.check()?;
        self.works.check()?;
        for name in self.rules.keys() {
            let valid = name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
            ensure!(valid && !name.is_empty(), "rules: `{name}` is not the name of a rule");
        }
        Ok(())
    }

    /// The rules as the simulation reads them.
    pub fn rules_text(&self) -> String {
        self.rules.iter().fold(String::new(), |mut text, (name, rule)| {
            let value = match *rule {
                Rule::Switch(on) => on.into(),
                Rule::Number(number) => number,
            };
            let _ = writeln!(text, "{name}={value}");
            text
        })
    }
}

pub(crate) mod seconds {
    use serde::{de::Error, Deserialize, Deserializer, Serializer};
    use std::time::Duration;

    pub fn serialize<S: Serializer>(duration: &Duration, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_f64(duration.as_secs_f64())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Duration, D::Error> {
        Duration::try_from_secs_f64(f64::deserialize(deserializer)?).map_err(D::Error::custom)
    }
}

mod optional_address {
    use serde::{de::Error, Deserialize, Deserializer, Serializer};
    use std::net::SocketAddr;

    pub fn serialize<S: Serializer>(address: &Option<SocketAddr>, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&address.map(|address| address.to_string()).unwrap_or_default())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<SocketAddr>, D::Error> {
        let text = String::deserialize(deserializer)?;
        if text.is_empty() {
            return Ok(None);
        }
        text.parse().map(Some).map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_file() {
        let config: Config = toml::from_str(
            "[server]\nhttp = ''\n[simulation]\nturn = 0.05\nidle_grace = 5\n[limits]\nchat = { per_second = 1, burst = 2 }
             [rules]\ndifficulty = 3\ngods_enabled = false\n[war]\nsiege_window_minutes = 60",
        )
        .unwrap();
        config.check().unwrap();
        assert_eq!(config.server.http, None);
        assert_eq!(config.simulation.turn, Duration::from_millis(50));
        assert_eq!(config.simulation.idle_grace, Duration::from_secs(5));
        assert_eq!(config.limits.chat, Rate { per_second: 1.0, burst: 2.0 });
        assert_eq!(config.war.siege_window_minutes, 60);
        assert_eq!(config.rules_text(), "difficulty=3\ngods_enabled=0\n");
    }

    #[test]
    fn refuses_what_it_does_not_know() {
        assert!(toml::from_str::<Config>("[simulation]\nturms = 1").is_err());
        assert!(toml::from_str::<Config>("[simulation]\nturn = -1").is_err());
        let config: Config = toml::from_str("[rules]\n\"x=1\\ny\" = 2").unwrap();
        assert!(config.check().is_err());
    }

    #[test]
    fn the_example_is_good() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../config/world.toml");
        let text = std::fs::read_to_string(path).unwrap();
        let config: Config = toml::from_str(&text).unwrap();
        config.check().unwrap();
        assert_eq!(config, Config { rules: config.rules.clone(), ..Config::default() }, "it shows the default values");
        // the lines that are commented out are good too
        let everything: String =
            text.lines().map(|line| line.strip_prefix("#: ").unwrap_or(line).to_owned() + "\n").collect();
        toml::from_str::<Config>(&everything).unwrap().check().unwrap();
    }

    /// Whoever updates a realm does not have to touch its file.
    #[test]
    fn a_file_of_before_is_good_too() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../config/world.toml");
        let mut old = String::new();
        let mut is_new = false;
        for line in std::fs::read_to_string(path).unwrap().lines() {
            if line.starts_with('[') {
                let name = line.trim_start_matches('[');
                is_new = ["neighbours", "goals", "society", "works", "panels", "economy.outside"]
                    .iter()
                    .any(|new| name.starts_with(new));
            }
            if !is_new {
                old += line;
                old += "\n";
            }
        }
        assert!(old.contains("[war") && !old.contains("[neighbours") && !old.contains("[goals"));
        let config: Config = toml::from_str(&old).unwrap();
        config.check().unwrap();
        assert_eq!(config, Config { rules: config.rules.clone(), ..Config::default() });
    }

    #[test]
    fn defaults_survive_the_trip() {
        let config = Config::default();
        config.check().unwrap();
        assert_eq!(toml::from_str::<Config>(&toml::to_string(&config).unwrap()).unwrap(), config);
    }
}
