//! The whole server with fake cities, against a real Postgres (see `claudius_world::testing`).
//! `RUST_LOG=claudius_world=debug cargo test -p claudius-world --test world NAME -- --nocapture` shows what it does.

mod abuse;
mod cities;
mod crashes;
mod economy;
mod goals;
mod lockstep;
mod login;
mod measure;
mod operation;
mod panels;
mod program;
mod real;
mod real_allies;
mod real_neighbours;
mod real_war;
mod sieges;
mod society;
mod versions;
mod war;
mod works;

use anyhow::{ensure, Context, Result};
use claudius_protocol::kinds::SYS_SET_ABSENCE;
use claudius_protocol::{CityId, SimInput, SlotId, StreamKey};
use claudius_world::atlas::Place;
use claudius_world::config::Config;
use claudius_world::empire::stage_key;
use claudius_world::rules::{EmpireRules, Rules};
use claudius_world::testing::{
    fake_places, fast_config, Copy, FakeCity, Player, RecordingRules, TestClient, TestDatabase, TestServer,
};
use std::path::Path;
use std::time::{Duration, Instant};
use tokio_postgres::Client;

const PLACES: i32 = 8;

/// Cities whose last state is not in a snapshot yet: it is what their journal says.
const UNSAVED: &str = "select count(distinct stage) from journal j where kind = 0 and not quarantined
    and tick > (select max(tick) from snapshots n where n.kind = 0 and n.stage = j.stage)";

/// A server that can be stopped, killed and started again on the same database.
pub struct Game {
    // before the database, so that it dies first
    server: tokio::sync::RwLock<Option<TestServer>>,
    pub config: Config,
    pub places: Vec<Place>,
    pub db: Client,
    /// The real market and war, instead of rules that only write down what happens.
    has_empire_rules: bool,
    /// A directory of its own for the program of the workers tells them apart from those of other tests.
    programs: tempfile::TempDir,
    pub database: TestDatabase,
}

impl Game {
    pub async fn start(change: impl FnOnce(&mut Config)) -> Game {
        Game::start_with(env!("CARGO_BIN_EXE_claudius-fake-worker").as_ref(), fake_places(PLACES), change).await
    }

    pub async fn start_with(program: &Path, places: Vec<Place>, change: impl FnOnce(&mut Config)) -> Game {
        Game::start_as(false, program, places, change).await
    }

    pub async fn start_as(
        has_empire_rules: bool,
        program: &Path,
        places: Vec<Place>,
        change: impl FnOnce(&mut Config),
    ) -> Game {
        let _ = tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
            .with_test_writer()
            .try_init();
        let database = TestDatabase::create().await;
        let programs = tempfile::tempdir().unwrap();
        let worker = programs.path().join("worker");
        std::os::unix::fs::symlink(std::path::absolute(program).unwrap(), &worker).unwrap();
        let mut config = fast_config(&database, worker.to_str().unwrap());
        change(&mut config);
        let db = database.client().await;
        let game = Game { server: Default::default(), config, places, db, has_empire_rules, programs, database };
        game.start_again().await;
        game
    }

    pub async fn start_again(&self) {
        let rules: Box<dyn Rules> = match self.has_empire_rules {
            true => Box::new(EmpireRules),
            false => RecordingRules::new(&self.database).await,
        };
        let server = TestServer::start(self.config.clone(), rules, self.places.clone()).await.expect("server");
        *self.server.write().await = Some(server);
    }

    pub async fn crash(&self) {
        self.server.write().await.take().expect("running").crash();
    }

    /// Everything must be saved in time.
    pub async fn stop(&self) {
        let server = self.server.write().await.take().expect("running");
        assert!(server.stop().await, "not everything was saved in time");
    }

    /// `None` while there is no server.
    pub async fn connect(&self) -> Option<claudius_transport::Connection> {
        self.server.read().await.as_ref().map(TestServer::connect)
    }

    pub async fn join(&self, player: &Player) -> TestClient {
        let connection = self.connect().await.expect("running");
        let copy = Copy::Fake(Box::default());
        player.connect(connection, copy).await.unwrap_or_else(|reason| panic!("refused: {reason:?}"))
    }

    /// A new player inside of a new city.
    pub async fn settle(&self, name: &str, slot: SlotId) -> Result<(Player, TestClient, CityId)> {
        let player = Player::new(name);
        let mut client = self.join(&player).await;
        let city = client.found_city(slot, &format!("City of {name}")).await?;
        client.enter(StreamKey::City(city)).await?;
        Ok((player, client, city))
    }

    pub async fn server<T>(&self, look: impl FnOnce(&claudius_world::server::Server) -> T) -> T {
        look(&self.server.read().await.as_ref().expect("running").server)
    }

    pub async fn world(&self) -> std::sync::Arc<claudius_world::world::World> {
        self.server(|server| server.world.clone()).await
    }

    /// Process numbers of the workers of this server.
    pub fn workers(&self) -> Vec<i32> {
        let output = std::process::Command::new("pgrep").arg("-f").arg(self.programs.path()).output().expect("pgrep");
        String::from_utf8_lossy(&output.stdout).lines().filter_map(|line| line.parse().ok()).collect()
    }

    /// The number in the first column of the first row.
    pub async fn count(&self, sql: &str) -> i64 {
        self.db.query_one(sql, &[]).await.unwrap().get(0)
    }

    /// What the journals have, without what the server says to the cities about their governors.
    pub async fn journal(&self) -> Result<Vec<SimInput>> {
        let rows = self.db.query("select input from journal order by kind, stage, tick, idx", &[]).await?;
        let inputs: Result<Vec<SimInput>, _> = rows.iter().map(|row| postcard::from_bytes(row.get(0))).collect();
        Ok(inputs?.into_iter().filter(|input| input.kind != SYS_SET_ABSENCE).collect())
    }

    /// Asks the database until the number is the expected one.
    pub async fn eventually(&self, sql: &str, expected: i64) -> Result<()> {
        let started = Instant::now();
        loop {
            let found = self.count(sql).await;
            if found == expected {
                return Ok(());
            }
            ensure!(started.elapsed() < Duration::from_secs(60), "{sql}: {found} instead of {expected}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// The last snapshot of a stage.
    pub async fn saved(&self, stage: StreamKey) -> Result<FakeCity> {
        let (kind, id) = stage_key(stage);
        let sql = "select data from snapshots where kind = $1 and stage = $2 order by tick desc limit 1";
        decode(self.db.query_opt(sql, &[&kind, &id]).await?.context("no snapshot")?.get(0))
    }
}

/// A snapshot from the database.
pub fn decode(snapshot: &[u8]) -> Result<FakeCity> {
    let mut city = FakeCity::default();
    claudius_ipc::Engine::load(&mut city, &zstd::decode_all(snapshot)?)
        .map_err(|refusal| anyhow::anyhow!(refusal.message))?;
    Ok(city)
}

pub fn kill(process: i32) {
    signal(process, libc::SIGKILL);
}

pub fn signal(process: i32, signal: i32) {
    // SAFETY: no memory involved
    unsafe { libc::kill(process, signal) };
}
