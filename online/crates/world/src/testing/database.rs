use crate::empire::{stage_key, Empire, Unit};
use anyhow::Result;
use claudius_protocol::{AccountId, CityId, SimInput, SlotId, StreamKey};
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::Client;

const PREFIX: &str = "claudius_test_";

/// A new database on the server of `CLAUDIUS_TEST_DATABASE_URL`, dropped together with this.
pub struct TestDatabase {
    server: String,
    name: String,
}

impl TestDatabase {
    pub async fn create() -> TestDatabase {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let server = std::env::var("CLAUDIUS_TEST_DATABASE_URL")
            .unwrap_or_else(|_| "postgres://postgres:claudius@127.0.0.1:29432/postgres".into());
        let client = crate::db::connect(&server)
            .await
            .expect("tests need the Postgres of CLAUDIUS_TEST_DATABASE_URL, see docs/online/ARCHITECTURE.md");
        if NEXT.load(Ordering::Relaxed) == 0 {
            drop_abandoned(&client).await;
        }
        let name = format!("{PREFIX}{}_{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        client.batch_execute(&format!("drop database if exists {name} with (force)")).await.expect("drop");
        client.batch_execute(&format!("create database {name}")).await.expect("create database");
        TestDatabase { server, name }
    }

    pub fn url(&self) -> String {
        let (base, _) = self.server.rsplit_once('/').expect("address with a database");
        format!("{base}/{}", self.name)
    }

    /// A new connection for units. Several of them behave like several servers: only for tests about crashes.
    pub async fn empire(&self) -> Empire {
        Empire::connect(&self.url()).await.expect("migrated database")
    }

    /// To look at the tables without disturbing anybody.
    pub async fn client(&self) -> Client {
        crate::db::connect(&self.url()).await.expect("connection")
    }
}

impl Drop for TestDatabase {
    fn drop(&mut self) {
        let (server, name) = (self.server.clone(), self.name.clone());
        // a runtime of its own: the one of the test may be ending
        let dropping = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
            runtime.block_on(async {
                let client = crate::db::connect(&server).await?;
                client.batch_execute(&format!("drop database if exists {name} with (force)")).await?;
                anyhow::Ok(())
            })
        });
        if !matches!(dropping.join(), Ok(Ok(()))) {
            eprintln!("could not drop the database {}", self.name);
        }
    }
}

/// Databases of test processes that were killed.
async fn drop_abandoned(client: &Client) {
    let rows = client.query("select datname::text from pg_database", &[]).await.expect("list of databases");
    for row in rows {
        let name: String = row.get(0);
        let process = name.strip_prefix(PREFIX).and_then(|rest| rest.split('_').next()?.parse::<i32>().ok());
        if process.is_some_and(|id| !is_running(id)) {
            // another test process may be doing the same
            let _ = client.batch_execute(&format!("drop database if exists {name} with (force)")).await;
        }
    }
}

fn is_running(process: i32) -> bool {
    // SAFETY: signal 0 only asks if the process exists
    let result = unsafe { libc::kill(process, 0) };
    result == 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
}

pub async fn add_account(unit: &Unit, name: &str) -> Result<AccountId> {
    let key: [u8; 32] = rand::random();
    let sql = "insert into accounts (public_key, name, name_key) values ($1, $2, lower($2)) returning id";
    Ok(unit.db().query_one(sql, &[&&key[..], &name]).await?.get(0))
}

/// A free place at `(x, y)`, in thousandths of the map.
pub async fn add_slot(unit: &Unit, name: &str, (x, y): (i16, i16), coastal: bool) -> Result<SlotId> {
    let sql = "insert into slots (id, name, x, y, map, seed, produces, coastal)
               select coalesce(max(id), 0) + 1, $1, $2, $3, 'test.map', 1, '{1, 2, 6}', $4 from slots returning id";
    Ok(unit.db().query_one(sql, &[&name, &x, &y, &coastal]).await?.get(0))
}

/// A city as it is right after being founded, on a new inland slot. It has no snapshot, so no stage can simulate it.
pub async fn add_city(unit: &Unit, owner: AccountId, name: &str, position: (i16, i16)) -> Result<CityId> {
    let slot = add_slot(unit, name, position, false).await?;
    add_city_on(unit, owner, name, slot).await
}

pub async fn add_city_on(unit: &Unit, owner: AccountId, name: &str, slot: SlotId) -> Result<CityId> {
    let sql = "insert into cities (slot, owner, name) values ($1, $2, $3) returning id";
    let city: CityId = unit.db().query_one(sql, &[&slot, &owner, &name]).await?.get(0);
    unit.db().execute("insert into stages (kind, id, city) values (0, $1, $1)", &[&city]).await?;
    Ok(city)
}

/// Removes and returns what the empire wants applied to a stage, in order.
pub async fn take_inbox(unit: &Unit, stage: StreamKey) -> Result<Vec<SimInput>> {
    let (kind, id) = stage_key(stage);
    let sql = "with taken as (delete from inbox where kind = $1 and stage = $2 returning id, input)
               select input from taken order by id";
    let rows = unit.db().query(sql, &[&kind, &id]).await?;
    rows.iter().map(|row| Ok(postcard::from_bytes(row.get(0))?)).collect()
}
