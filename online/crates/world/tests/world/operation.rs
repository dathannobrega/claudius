use crate::Game;
use anyhow::Result;
use claudius_protocol::StreamKey;
use claudius_world::db;
use claudius_world::empire::Empire;
use claudius_world::testing::{add_account, TestDatabase};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

async fn get(address: std::net::SocketAddr, request: &str) -> Result<String> {
    let mut stream = TcpStream::connect(address).await?;
    stream.write_all(request.as_bytes()).await?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await?;
    Ok(answer)
}

#[tokio::test(flavor = "multi_thread")]
async fn metrics_and_health() -> Result<()> {
    let game = Game::start(|config| config.server.http = Some(([127, 0, 0, 1], 0).into())).await;
    let (_, mut client, city) = game.settle("Lucius", 1).await?;
    client.follow(500).await?;
    let address = game.server(|server| server.http).await.unwrap();
    let metrics = get(address, "GET /metrics HTTP/1.1\r\nHost: x\r\n\r\n").await?;
    assert!(metrics.starts_with("HTTP/1.1 200 OK\r\n"));
    for line in ["claudius_players_online 1", "claudius_cities_active 1", "claudius_desyncs_total 0"] {
        assert!(metrics.lines().any(|l| l == line), "{line} is missing in {metrics}");
    }
    assert!(metrics.contains("claudius_tick_lag_seconds_bucket{le=\"+Inf\"}"));
    assert!(get(address, "GET /healthz HTTP/1.1\r\n\r\n").await?.ends_with("\r\n\r\nok\n"));
    assert!(get(address, "GET /secret HTTP/1.1\r\n\r\n").await?.starts_with("HTTP/1.1 404"));
    assert!(get(address, "POST /metrics HTTP/1.1\r\n\r\n").await?.starts_with("HTTP/1.1 404"));
    assert_eq!(get(address, &"x".repeat(20_000)).await.unwrap_or_default(), "");

    // the empire is stuck when a unit never ends
    let stuck = game.world().await.empire.begin().await?;
    assert!(get(address, "GET /healthz HTTP/1.1\r\n\r\n").await?.starts_with("HTTP/1.1 503"));
    drop(stuck);
    assert!(get(address, "GET /healthz HTTP/1.1\r\n\r\n").await?.starts_with("HTTP/1.1 200"));
    client.follow(100).await?;
    assert!(game.saved(StreamKey::City(city)).await.is_ok());
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn one_server_per_database() -> Result<()> {
    let game = Game::start(|_| {}).await;
    let other = game.database.client().await;
    assert!(!db::lock_server(&other).await?);
    game.crash().await;
    for _ in 0..100 {
        if db::lock_server(&other).await? {
            return Ok(());
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    anyhow::bail!("the lock was not released")
}

/// Also when there is no runtime to wait for the rollback, like in a server that is going down.
#[tokio::test(flavor = "multi_thread")]
async fn a_dropped_unit_never_happened() -> Result<()> {
    let database = TestDatabase::create().await;
    let empire = Empire::connect(&database.url()).await?;
    let unit = empire.begin().await?;
    add_account(&unit, "Lucius").await?;
    drop(unit);
    let unit = empire.begin().await?;
    add_account(&unit, "Marcus").await?;
    std::thread::spawn(move || drop(unit)).join().unwrap();
    let unit = empire.begin().await?;
    add_account(&unit, "Gaius").await?;
    unit.commit().await?;
    let rows = database.client().await.query("select name from accounts", &[]).await?;
    let names: Vec<String> = rows.iter().map(|row| row.get(0)).collect();
    assert_eq!(names, ["Gaius"]);
    Ok(())
}

/// A server that wakes up after a long pause, when another one already took its cities, must not touch anything.
#[tokio::test(flavor = "multi_thread")]
async fn whoever_lost_the_stage_stops() -> Result<()> {
    let game = Game::start(|_| {}).await;
    let (_, mut client, city) = game.settle("Lucius", 1).await?;
    client.follow(100).await?;
    game.db.execute("update stages set epoch = epoch + 1 where id = $1", &[&city]).await?;
    client.command(1, [1]);
    client.until("the end of the stream", |client| !client.closed.is_empty()).await?;
    assert_eq!(game.count("select count(*) from journal").await, 0);
    Ok(())
}
