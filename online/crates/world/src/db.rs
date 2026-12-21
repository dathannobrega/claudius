use anyhow::{Context, Result};
use tokio_postgres::{Client, NoTls};

const MIGRATIONS: &[(&str, &str)] = &[
    ("0001_core", include_str!("../migrations/0001_core.sql")),
    ("0002_economy", include_str!("../migrations/0002_economy.sql")),
    ("0003_war", include_str!("../migrations/0003_war.sql")),
];

pub async fn connect(url: &str) -> Result<Client> {
    let (client, connection) = tokio_postgres::connect(url, NoTls).await.context("connecting to the database")?;
    tokio::spawn(async move {
        if let Err(error) = connection.await {
            tracing::error!(%error, "database connection lost");
        }
    });
    Ok(client)
}

/// Brings the schema up to date. Safe to run from several processes at once.
pub async fn migrate(client: &mut Client) -> Result<()> {
    let tx = client.transaction().await?;
    tx.batch_execute(
        "select pg_advisory_xact_lock(29073);
         create table if not exists migrations (name text primary key, applied_at timestamptz not null default now());",
    )
    .await?;
    for (name, sql) in MIGRATIONS {
        if tx.query_opt("select 1 from migrations where name = $1", &[name]).await?.is_none() {
            tx.batch_execute(sql).await.with_context(|| format!("migration {name}"))?;
            tx.execute("insert into migrations (name) values ($1)", &[name]).await?;
        }
    }
    Ok(tx.commit().await?)
}
