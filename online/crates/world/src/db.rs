//! Connections to Postgres, migrations and notifications.

use anyhow::{Context, Result};
use deadpool_postgres::{Manager, ManagerConfig, Pool, RecyclingMethod};
use std::future::poll_fn;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_postgres::error::SqlState;
use tokio_postgres::{AsyncMessage, Client, Config, NoTls};

const MIGRATIONS: &[(&str, &str)] = &[
    ("0001_core", include_str!("../migrations/0001_core.sql")),
    ("0002_economy", include_str!("../migrations/0002_economy.sql")),
    ("0003_war", include_str!("../migrations/0003_war.sql")),
    ("0004_world", include_str!("../migrations/0004_world.sql")),
    ("0005_sea", include_str!("../migrations/0005_sea.sql")),
    ("0006_absence", include_str!("../migrations/0006_absence.sql")),
    ("0007_neighbours", include_str!("../migrations/0007_neighbours.sql")),
    ("0008_goals", include_str!("../migrations/0008_goals.sql")),
    ("0009_society", include_str!("../migrations/0009_society.sql")),
    ("0010_reinforcements", include_str!("../migrations/0010_reinforcements.sql")),
    ("0011_works", include_str!("../migrations/0011_works.sql")),
    ("0012_sensors", include_str!("../migrations/0012_sensors.sql")),
    ("0013_taxes", include_str!("../migrations/0013_taxes.sql")),
    ("0014_stock", include_str!("../migrations/0014_stock.sql")),
    ("0015_trade_rules", include_str!("../migrations/0015_trade_rules.sql")),
    ("0016_revenge", include_str!("../migrations/0016_revenge.sql")),
];

/// Nothing that the server does takes this long. Something is wrong and it is better to know.
const STATEMENT_TIMEOUT: &str = "-c statement_timeout=30000 -c idle_in_transaction_session_timeout=60000";

/// Held by the running server, so that two servers never simulate the same empire.
const SERVER_LOCK: i64 = 29074;

fn config(url: &str) -> Result<Config> {
    let mut config: Config = url.parse().context("address of the database")?;
    config.application_name("claudius-world").connect_timeout(Duration::from_secs(5));
    config.keepalives_idle(Duration::from_secs(30)).tcp_user_timeout(Duration::from_secs(30));
    if config.get_options().is_none() {
        config.options(STATEMENT_TIMEOUT);
    }
    Ok(config)
}

pub async fn connect(url: &str) -> Result<Client> {
    let (client, connection) = config(url)?.connect(NoTls).await.context("connecting to the database")?;
    tokio::spawn(async move {
        if let Err(error) = connection.await {
            tracing::error!(%error, "database connection lost");
        }
    });
    Ok(client)
}

/// Connections for everything that is not a unit: journals, snapshots, logins.
pub fn pool(url: &str, size: usize) -> Result<Pool> {
    let manager = Manager::from_config(config(url)?, NoTls, ManagerConfig { recycling_method: RecyclingMethod::Fast });
    Ok(Pool::builder(manager).max_size(size).build()?)
}

/// Brings the schema up to date. Safe to run from several processes at once.
pub async fn migrate(client: &mut Client) -> Result<()> {
    apply(client, MIGRATIONS).await
}

/// The schema of an old server, whose last migration was this one.
#[cfg(test)]
pub async fn migrate_until(client: &mut Client, last: &str) -> Result<()> {
    let count = MIGRATIONS.iter().position(|(name, _)| *name == last).context("no such migration")? + 1;
    apply(client, &MIGRATIONS[..count]).await
}

async fn apply(client: &mut Client, migrations: &[(&str, &str)]) -> Result<()> {
    let tx = client.transaction().await?;
    tx.batch_execute(
        "select pg_advisory_xact_lock(29073);
         create table if not exists migrations (name text primary key, applied_at timestamptz not null default now());",
    )
    .await?;
    for (name, sql) in migrations {
        if tx.query_opt("select 1 from migrations where name = $1", &[name]).await?.is_none() {
            tx.batch_execute(sql).await.with_context(|| format!("migration {name}"))?;
            tx.execute("insert into migrations (name) values ($1)", &[name]).await?;
        }
    }
    Ok(tx.commit().await?)
}

/// `true` if this connection is now the only one that runs the empire, until it is closed.
pub async fn lock_server(client: &Client) -> Result<bool> {
    Ok(client.query_one("select pg_try_advisory_lock($1)", &[&SERVER_LOCK]).await?.get(0))
}

/// The database was not reachable or refused for a moment: the same thing may work later. Anything else is a bug or bad
/// data, and trying again gives the same error.
pub fn is_transient(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        if let Some(error) = cause.downcast_ref::<tokio_postgres::Error>() {
            return error.is_closed() || error.code().is_some_and(is_transient_state);
        }
        cause.is::<std::io::Error>()
            || cause.is::<deadpool_postgres::PoolError>()
            || cause.is::<tokio::time::error::Elapsed>()
    })
}

fn is_transient_state(state: &SqlState) -> bool {
    // connection, rollback by the database, out of resources, operator intervention, system error
    ["08", "40", "53", "57", "58"].iter().any(|class| state.code().starts_with(class))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notification {
    /// Listening (again). Whatever was sent before is lost: look at the tables.
    Connected,
    Message {
        channel: String,
        payload: String,
    },
}

/// Listens for ever, connecting again when needed. Ends when the receiver is dropped.
pub async fn listen(url: String, channels: &'static [&'static str], to: mpsc::UnboundedSender<Notification>) {
    while !to.is_closed() {
        if let Err(error) = listen_once(&url, channels, &to).await {
            tracing::warn!(error = format!("{error:#}"), "not listening to the database, trying again");
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

async fn listen_once(url: &str, channels: &[&str], to: &mpsc::UnboundedSender<Notification>) -> Result<()> {
    let (client, mut connection) = config(url)?.connect(NoTls).await?;
    let forward = async {
        while let Some(message) = poll_fn(|cx| connection.poll_message(cx)).await {
            if let AsyncMessage::Notification(n) = message? {
                let message = Notification::Message { channel: n.channel().into(), payload: n.payload().into() };
                if to.send(message).is_err() {
                    break;
                }
            }
        }
        anyhow::Ok(())
    };
    let subscribe = async {
        let commands: String = channels.iter().map(|channel| format!("listen {channel};")).collect();
        client.batch_execute(&commands).await?;
        let _ = to.send(Notification::Connected);
        // a connection that died without a word is noticed here
        loop {
            tokio::select! {
                _ = to.closed() => return anyhow::Ok(()),
                _ = tokio::time::sleep(Duration::from_secs(15)) => {}
            }
            tokio::time::timeout(Duration::from_secs(10), client.batch_execute("")).await??;
        }
    };
    tokio::select! {
        result = forward => result,
        result = subscribe => result,
    }
}
