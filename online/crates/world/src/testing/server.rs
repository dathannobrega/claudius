use super::{Copy, Player, TestClient, TestDatabase};
use crate::atlas::Place;
use crate::config::{Config, Rate};
use crate::rules::Rules;
use crate::server::Server;
use claudius_protocol::GoodbyeReason;
use claudius_transport::{memory_pair, Connection};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::runtime::{Builder, Runtime};

/// A fast world: 1000 ticks per second, fake cities, and short times for everything.
pub fn fast_config(database: &TestDatabase, fake_worker: &str) -> Config {
    let mut config = Config::default();
    config.server.http = None;
    config.database.url = database.url();
    config.database.connections = 6;
    config.server.shutdown_timeout = Duration::from_secs(20);
    let simulation = &mut config.simulation;
    simulation.worker = PathBuf::from(fake_worker);
    simulation.ticks_per_second = 1000.0;
    simulation.turn = Duration::from_millis(10);
    simulation.snapshot_interval = Duration::from_secs(1);
    simulation.confirm_interval = Duration::from_millis(200);
    simulation.join_snapshot_age = Duration::from_millis(300);
    simulation.idle_grace = Duration::from_secs(600);
    simulation.absence_time = Duration::ZERO;
    simulation.errand_grace = Duration::from_millis(500);
    simulation.control_grace = Duration::from_millis(300);
    simulation.parallel_starts = 3;
    // they only come where there is a lot of room, as in the real atlas
    config.neighbours.settling = Duration::from_secs(2);
    let revenge = &mut config.neighbours.revenge;
    (revenge.chance, revenge.rest) = (100, Duration::ZERO);
    // the winner is at home by then
    (revenge.delay, revenge.warning) = (Duration::from_secs(10), Duration::from_secs(5));
    // the first server of the process decides for the others: `economy::configure`
    let economy = &mut config.economy;
    economy.land_crossing = Duration::from_secs(4);
    economy.sea_crossing = Duration::from_secs(2);
    economy.shortest_trip = Duration::from_millis(300);
    economy.first_retry = Duration::from_secs(1);
    economy.longest_retry = Duration::from_secs(4);
    economy.tribute.convoy_interval = Duration::from_secs(1);
    economy.tribute.percent = 50;
    let war = &mut config.war;
    war.siege_window_minutes = 1440;
    war.window_change_delay = Duration::from_secs(2);
    war.land_crossing = Duration::from_secs(4);
    war.sea_crossing = Duration::from_secs(3);
    war.shortest_march = Duration::from_millis(500);
    war.warning = Duration::from_millis(500);
    war.longest_wait = Duration::from_secs(60);
    // the real engine, at 400 ticks per second, needs up to 12 seconds to walk out of a city
    war.answer_timeout = Duration::from_secs(15);
    war.battle_patience = Duration::from_secs(5);
    // 12,000 ticks, whatever they last
    war.battle_duration = Duration::from_secs(600);
    // a number of this realm, which no copy of the simulation knows until the battle tells it
    war.fights.insert("march_speed".into(), 70);
    war.shield.new_city = Duration::ZERO;
    war.shield.min_population = 0;
    config.panels.file = concat!(env!("CARGO_MANIFEST_DIR"), "/src/testing/panels.toml").into();
    config.panels.shown = crate::panels::read(&config.panels.file).expect("the panels of the tests");
    let plenty = Rate { per_second: 10_000.0, burst: 10_000.0 };
    let limits = &mut config.limits;
    limits.handshakes = plenty;
    limits.commands = plenty;
    limits.requests = plenty;
    limits.messages = plenty;
    config
}

/// The program with the real engine: `CLAUDIUS_SIM_WORKER`, or the last one that was built here.
pub fn real_worker() -> PathBuf {
    if let Some(path) = std::env::var_os("CLAUDIUS_SIM_WORKER") {
        return path.into();
    }
    let target = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    let built = |profile| {
        let path = target.join(profile).join("claudius-sim-worker");
        Some((path.metadata().ok()?.modified().ok()?, path))
    };
    let newest = ["debug", "release"].into_iter().filter_map(built).max();
    newest.expect("this test needs the real worker: cargo build --release -p claudius-sim-worker").1
}

/// Places for the fake cities, whose maps are never read.
pub fn fake_places(count: i32) -> Vec<Place> {
    let place = |id: i32| Place {
        id,
        name: format!("Place {id}"),
        x: (id * 37 % 1000) as u16,
        y: (id * 91 % 1000) as u16,
        map: "Cargo.toml".into(),
        seed: id,
    };
    (1..=count).map(place).collect()
}

/// A server with threads of its own, so that it can be killed.
pub struct TestServer {
    pub server: Arc<Server>,
    runtime: Option<Runtime>,
}

impl TestServer {
    pub async fn start(mut config: Config, rules: Box<dyn Rules>, places: Vec<Place>) -> anyhow::Result<TestServer> {
        if places.iter().any(|place| place.map == "Cargo.toml") {
            config.simulation.maps = env!("CARGO_MANIFEST_DIR").into();
        }
        let runtime = Builder::new_multi_thread().worker_threads(3).thread_name("server").enable_all().build()?;
        let server = runtime.spawn(async move { Server::start(config, rules, &places, [7; 32]).await }).await;
        match server.map_err(anyhow::Error::from).and_then(|server| server) {
            Ok(server) => Ok(TestServer { server, runtime: Some(runtime) }),
            Err(error) => {
                runtime.shutdown_background();
                Err(error)
            }
        }
    }

    fn runtime(&self) -> &Runtime {
        self.runtime.as_ref().expect("alive")
    }

    /// The end of the player. The other end is in the hands of the server.
    pub fn connect(&self) -> Connection {
        let _inside = self.runtime().enter();
        let (ours, theirs) = memory_pair();
        self.server.accept(theirs);
        ours
    }

    pub async fn join(&self, player: &Player) -> Result<TestClient, Option<GoodbyeReason>> {
        player.connect(self.connect(), Copy::Fake(Box::default())).await
    }

    /// Everything stops in the middle of whatever it was doing, and the workers are killed.
    pub fn crash(mut self) {
        self.runtime.take().expect("alive").shutdown_background();
    }

    /// `true` if everything was saved in time.
    pub async fn stop(mut self) -> bool {
        let server = self.server.clone();
        let saved = self.runtime().spawn(async move { server.stop().await }).await.expect("no panic");
        self.runtime.take().expect("alive").shutdown_background();
        saved
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}
