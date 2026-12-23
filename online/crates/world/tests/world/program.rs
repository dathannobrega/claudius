//! The program itself, as a process of its own, with the real network.

use crate::real::repository;
use anyhow::{ensure, Context, Result};
use claudius_protocol::{Notice, StreamKey};
use claudius_transport::{connect_with, ConnectOptions, Kind, Trust};
use claudius_world::testing::{Copy, Player, TestClient, TestDatabase};
use std::net::SocketAddr;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

struct Program {
    process: Child,
    address: SocketAddr,
}

impl Program {
    async fn start(config: &std::path::Path) -> Result<Program> {
        let mut process = Command::new(env!("CARGO_BIN_EXE_claudius-world"))
            .arg("--config")
            .arg(config)
            .arg("run")
            .env("RUST_LOG", "info")
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let mut lines = BufReader::new(process.stderr.take().unwrap()).lines();
        let found = async {
            loop {
                let line = lines.next_line().await?.context("the server ended")?;
                if let Some((_, rest)) = line.split_once("\"address\":\"") {
                    break anyhow::Ok(rest.split('"').next().unwrap().parse()?);
                }
            }
        };
        let address =
            tokio::time::timeout(Duration::from_secs(60), found).await.context("the server does not start")??;
        tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
        Ok(Program { process, address })
    }

    fn signal(&self, signal: i32) {
        // SAFETY: no memory involved
        unsafe { libc::kill(self.process.id().expect("running") as i32, signal) };
    }

    async fn login(&self, player: &mut Player, kind: Kind) -> Result<TestClient> {
        let options = ConnectOptions { only: Some(kind), ..Default::default() };
        let connected = connect_with("127.0.0.1", self.address.port(), Trust::FirstUse, options).await?;
        ensure!(connected.connection.kind == kind);
        player.identity = connected.server_spki_sha256;
        let copy = Copy::Fake(Default::default());
        player.connect(connected.connection, copy).await.map_err(|reason| anyhow::anyhow!("refused: {reason:?}"))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn runs_saves_and_stops() -> Result<()> {
    let database = TestDatabase::create().await;
    let directory = tempfile::tempdir()?;
    let config = directory.path().join("world.toml");
    let (url, data) = (database.url(), directory.path().join("data"));
    let worker = directory.path().join("worker");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_claudius-fake-worker"), &worker)?;
    let text = format!(
        "[server]\nlisten = '127.0.0.1:0'\nhttp = ''\ndata_dir = {data:?}\n[database]\nurl = '{url}'\n
         [simulation]\nworker = {worker:?}\nmaps = {:?}\natlas = {:?}\nticks_per_second = 400",
        repository().join("res/maps"),
        repository().join("online/config/atlas.toml"),
    );
    std::fs::write(&config, text)?;

    let mut program = Program::start(&config).await?;
    let mut player = Player::new("Lucius");
    let mut client = program.login(&mut player, Kind::Quic).await?;
    let identity = player.identity;
    let city = client.found_city(1, "Ostia Nova").await?;
    client.enter(StreamKey::City(city)).await?;
    client.command(3, [100]);
    client.follow(1000).await?;
    ensure!(client.mirror.matched > 5 && client.mirror.mismatched.is_empty());

    program.signal(libc::SIGTERM);
    ensure!(client.end().await? == Some(claudius_protocol::GoodbyeReason::ShuttingDown));
    // besides what Rome says about its requests
    client.notices.retain(|notice| !matches!(notice, Notice::Goals(_) | Notice::Works(_)));
    ensure!(client.notices.len() == 1, "{:?}", client.notices);
    let status = tokio::time::timeout(Duration::from_secs(20), program.process.wait()).await??;
    ensure!(status.code() == Some(0), "{status}");
    let db = database.client().await;
    let pending = "select count(*) from journal where tick > (select max(tick) from snapshots)";
    ensure!(db.query_one(pending, &[]).await?.get::<_, i64>(0) == 0);

    // the same key, the other transport, and this time it is killed
    let mut program = Program::start(&config).await?;
    let mut client = program.login(&mut player, Kind::Tls).await?;
    ensure!(player.identity == identity && client.cities == [city]);
    client.enter(StreamKey::City(city)).await?;
    client.command(3, [100]);
    client.follow(500).await?;
    program.signal(libc::SIGKILL);
    program.process.wait().await?;
    client.end().await?;
    // the workers notice that nobody is there
    let mut waited = 0;
    while std::process::Command::new("pgrep").arg("-f").arg(&worker).output()?.status.success() {
        waited += 1;
        ensure!(waited < 100, "the workers outlive their server");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let program = Program::start(&config).await?;
    let mut client = program.login(&mut player, Kind::Quic).await?;
    client.enter(StreamKey::City(city)).await?;
    client.follow(500).await?;
    ensure!(client.mirror.mismatched.is_empty());

    // he never left for longer than a moment, and neither the stop nor the crash made anything count twice
    let visits = "select count(*) from visits where city = $1 and ended is null";
    ensure!(db.query_one(visits, &[&city]).await?.get::<_, i64>(0) == 1);
    let sensors = Command::new(env!("CARGO_BIN_EXE_claudius-world"))
        .arg("--config")
        .arg(&config)
        .args(["sensors", "1"])
        .output()
        .await?;
    let text = String::from_utf8(sensors.stdout)?;
    ensure!(sensors.status.success() && text.contains("building: 2 times in 1 of 1 cities"), "{text}");
    ensure!(!text.contains("Lucius") && !text.contains("Ostia"), "{text}");
    Ok(())
}
