//! Changes to the shared state of the empire.
//!
//! Market, ledger and war change through a [`Unit`]: one database transaction whose messages to the players go out only
//! after the commit. There is one unit at a time, so the rules never see each other's half-done work and messages leave in
//! the order of the commits. The simulation and its journal do not go through here.
//!
//! Tests: see [`crate::testing`] for a temporary database with accounts and cities, and [`Unit::set_now`] for the time.

use crate::metrics::Metrics;
use crate::missed;
use anyhow::{Context, Result};
use claudius_protocol::{
    AccountId, BattleId, City, CityId, Millis, Missed, Notice, ServerMessage, SimInput, StreamKey, WorldUpdate,
};
use futures_util::FutureExt;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{broadcast, Mutex, OwnedMutexGuard};
use tokio_postgres::{Client, Statement};

/// What goes out to the players after a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outgoing {
    /// For everybody.
    World(WorldUpdate),
    /// For one player only: escrow, own marches...
    Private(AccountId, WorldUpdate),
    Notice(AccountId, Notice),
    /// A line in the chat of the empire, for everybody.
    Chat(ServerMessage),
    /// The connection broke during a commit and nobody knows if it happened: every player must read the world again.
    Unknown,
}

/// Whether an input may wait until the governor comes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// Applied when the city is awake for some other reason.
    WhenAwake,
    /// Wakes up a hibernated city.
    WakeUp,
}

/// Players that are connected now.
#[derive(Clone, Default)]
pub struct Online(Arc<StdMutex<HashSet<AccountId>>>);

impl Online {
    pub fn set(&self, account: AccountId, online: bool) {
        let mut accounts = self.0.lock().expect("no panics while locked");
        if online {
            accounts.insert(account);
        } else {
            accounts.remove(&account);
        }
    }

    pub fn contains(&self, account: AccountId) -> bool {
        self.0.lock().expect("no panics while locked").contains(&account)
    }
}

/// The connection of the units, with its prepared statements.
struct Connection {
    client: Client,
    statements: StdMutex<HashMap<String, Statement>>,
}

impl Connection {
    async fn open(url: &str) -> Result<Connection> {
        Ok(Connection { client: crate::db::connect(url).await?, statements: Default::default() })
    }
}

#[derive(Clone)]
pub struct Empire {
    url: Arc<str>,
    connection: Arc<Mutex<Connection>>,
    outgoing: broadcast::Sender<Arc<Vec<Outgoing>>>,
    online: Online,
    metrics: Arc<Metrics>,
    #[cfg(test)]
    questions: Arc<std::sync::atomic::AtomicU64>,
}

impl Empire {
    pub async fn connect(url: &str) -> Result<Empire> {
        let mut connection = Connection::open(url).await?;
        crate::db::migrate(&mut connection.client).await?;
        let (outgoing, _) = broadcast::channel(4096);
        Ok(Empire {
            url: url.into(),
            connection: Arc::new(Mutex::new(connection)),
            outgoing,
            online: Online::default(),
            metrics: Arc::default(),
            #[cfg(test)]
            questions: Arc::default(),
        })
    }

    /// How often all the units asked the database for something. It does not depend on the computer, as the time does.
    #[cfg(test)]
    pub fn questions(&self) -> u64 {
        self.questions.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Arc<Vec<Outgoing>>> {
        self.outgoing.subscribe()
    }

    pub fn online(&self) -> &Online {
        &self.online
    }

    pub fn metrics(&self) -> &Arc<Metrics> {
        &self.metrics
    }

    /// Waits for its turn. Dropping the unit without [`Unit::commit`] undoes everything.
    pub async fn begin(&self) -> Result<Unit> {
        let mut connection = self.connection.clone().lock_owned().await;
        if connection.client.is_closed() {
            *connection = Connection::open(&self.url).await?;
        }
        // from here on, dropping it leaves the connection clean, also when `begin` itself is cancelled
        let unit = Unit {
            connection: Some(connection),
            empire: self.clone(),
            outgoing: Vec::new(),
            missed: Vec::new(),
            now: now(),
            started: Instant::now(),
        };
        unit.db().batch_execute("begin").await?;
        Ok(unit)
    }
}

/// One atomic change of the empire.
pub struct Unit {
    connection: Option<OwnedMutexGuard<Connection>>,
    empire: Empire,
    outgoing: Vec<Outgoing>,
    /// For those who are not connected when it ends.
    missed: Vec<(AccountId, Missed)>,
    now: Millis,
    started: Instant,
}

/// A place in a [`Unit`] where one can go back to.
#[must_use]
pub struct Mark {
    outgoing: usize,
    missed: usize,
}

impl Unit {
    fn connection(&self) -> &Connection {
        self.connection.as_deref().expect("the unit is open")
    }

    /// Queries run inside the transaction.
    pub fn db(&self) -> &Client {
        #[cfg(test)]
        self.empire.questions.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        &self.connection().client
    }

    /// Prepares a statement once per connection. For the queries that run all the time: `db().query(&statement, ..)`.
    pub async fn prepare(&self, sql: &str) -> Result<Statement> {
        let connection = self.connection();
        let known = connection.statements.lock().expect("no panics while locked").get(sql).cloned();
        if let Some(statement) = known {
            return Ok(statement);
        }
        let statement = connection.client.prepare(sql).await?;
        connection.statements.lock().expect("no panics while locked").insert(sql.into(), statement.clone());
        Ok(statement)
    }

    /// The time of the whole unit. Rules must use this, never the clock, so tests can choose it.
    pub fn now(&self) -> Millis {
        self.now
    }

    pub fn set_now(&mut self, now: Millis) {
        self.now = now;
    }

    pub fn publish(&mut self, update: WorldUpdate) {
        self.outgoing.push(Outgoing::World(update));
    }

    pub fn publish_to(&mut self, account: AccountId, update: WorldUpdate) {
        self.outgoing.push(Outgoing::Private(account, update));
    }

    /// If the player is not connected he hears a summary of it when he comes back.
    pub fn notify(&mut self, account: AccountId, notice: Notice) {
        if let Some(missed) = missed::of(&notice) {
            self.remember(account, missed);
        }
        self.outgoing.push(Outgoing::Notice(account, notice));
    }

    pub fn say(&mut self, line: ServerMessage) {
        self.outgoing.push(Outgoing::Chat(line));
    }

    /// Something that only matters to a player who is not connected.
    pub fn remember(&mut self, account: AccountId, missed: Missed) {
        self.missed.push((account, missed));
    }

    /// Unique number for whatever crosses between a city and the empire.
    pub async fn next_ref(&self) -> Result<i64> {
        Ok(self.db().query_one("select nextval('refs')", &[]).await?.get(0))
    }

    /// A city as the players see it, with what this unit has already changed.
    pub async fn city(&self, id: CityId) -> Result<Option<City>> {
        Ok(self.select_cities("where c.id = $1", &[&id]).await?.pop())
    }

    pub async fn cities(&self) -> Result<Vec<City>> {
        self.select_cities("order by c.id", &[]).await
    }

    pub async fn cities_of(&self, owner: AccountId) -> Result<Vec<City>> {
        self.select_cities("where c.owner = $1 order by c.id", &[&owner]).await
    }

    async fn select_cities(
        &self,
        filter: &str,
        args: &[&(dyn tokio_postgres::types::ToSql + Sync)],
    ) -> Result<Vec<City>> {
        let sql = format!(
            "select c.id, c.slot, c.name, c.owner, a.name, c.population, c.siege_window_start,
                 (extract(epoch from c.shield_until) * 1000)::bigint, c.sea_truce_until, c.neighbour,
                 allies.legions, allies.soldiers
             from cities c join accounts a on a.id = c.owner
             cross join lateral (select count(*)::int as legions, coalesce(sum(l.alive), 0)::int as soldiers
                 from marches m join legions l on l.march = m.id
                 where m.target = c.id and m.state = 7 and l.state = 1 and l.alive > 0) allies
             {filter}"
        );
        let statement = self.prepare(&sql).await?;
        let rows = self.db().query(&statement, args).await?;
        let war = crate::war::config();
        let city = |row: &tokio_postgres::Row| City {
            id: row.get(0),
            slot: row.get(1),
            name: row.get(2),
            owner: row.get(3),
            owner_name: row.get(4),
            population: row.get(5),
            online: self.empire.online.contains(row.get(3)),
            shield_until: row.get(7),
            siege_window_start: row.get::<_, i16>(6) as u16,
            siege_window_minutes: crate::war::window_minutes(row.get::<_, i16>(9) > 0),
            truce_until: row.get(8),
            blockade_soldiers: war.sea.soldiers_to_close(row.get(5)),
            neighbour: row.get::<_, i16>(9) as u8,
            allied_legions: row.get(10),
            allied_soldiers: row.get(11),
        };
        Ok(rows.iter().map(city).collect())
    }

    /// Tells everybody how a city is now. To be called after changing its row.
    pub async fn publish_city(&mut self, id: CityId) -> Result<()> {
        let city = self.city(id).await?.with_context(|| format!("city {id} does not exist"))?;
        self.publish(WorldUpdate::City(city));
        Ok(())
    }

    /// Hands an input to a stage. It is applied exactly once; what happened comes back as events.
    pub async fn push_input(&self, stage: StreamKey, input: &SimInput, delivery: Delivery) -> Result<()> {
        let (kind, id) = stage_key(stage);
        let wake = delivery == Delivery::WakeUp;
        let input = postcard::to_stdvec(input)?;
        let statement = self.prepare("insert into inbox (kind, stage, input, wake) values ($1, $2, $3, $4)").await?;
        self.db().execute(&statement, &[&kind, &id, &input, &wake]).await?;
        Ok(())
    }

    /// Freezes a city and starts a battle on a copy of it. The inputs pushed to the battle wait until it is ready.
    pub async fn open_battle(&self, battle: BattleId, city: CityId) -> Result<()> {
        let frozen = self
            .db()
            .execute("update cities set battle = $1 where id = $2 and battle is null", &[&battle, &city])
            .await?;
        anyhow::ensure!(frozen == 1, "city {city} is already besieged");
        self.db().execute("insert into stages (kind, id, city) values (1, $1, $2)", &[&battle, &city]).await?;
        self.db().execute("select pg_notify('battle', $1)", &[&format!("{battle}:{city}")]).await?;
        Ok(())
    }

    /// From here on the unit can be undone in parts: something that fails does not take with it what is already done.
    pub async fn mark(&self) -> Result<Mark> {
        // The first poll sends it. If it fails, so does whatever comes next in the transaction
        let _ = self.db().batch_execute("savepoint mark").now_or_never();
        Ok(Mark { outgoing: self.outgoing.len(), missed: self.missed.len() })
    }

    /// Undoes everything since the mark, also after an error of the database.
    pub async fn undo_to(&mut self, mark: Mark) -> Result<()> {
        self.db().batch_execute("rollback to savepoint mark; release savepoint mark").await?;
        self.outgoing.truncate(mark.outgoing);
        self.missed.truncate(mark.missed);
        Ok(())
    }

    /// What was done since the mark stays, if the unit is committed.
    pub async fn keep(&self, _mark: Mark) -> Result<()> {
        self.db().batch_execute("release savepoint mark").await?;
        Ok(())
    }

    /// Goes on to the end even if the caller is cancelled: a commit is never left without its messages.
    pub async fn commit(self) -> Result<()> {
        tokio::spawn(self.finish()).await.context("the commit was interrupted")?
    }

    async fn finish(mut self) -> Result<()> {
        let mut missed = std::mem::take(&mut self.missed);
        missed.retain(|(account, _)| !self.empire.online.contains(*account));
        missed::store(&self, &missed).await.context("what players missed")?;
        if let Err(error) = self.db().batch_execute("commit").await {
            if error.code().is_none() && !self.outgoing.is_empty() {
                let _ = self.empire.outgoing.send(Arc::new(vec![Outgoing::Unknown]));
            }
            return Err(error).context("commit");
        }
        if !self.outgoing.is_empty() {
            // still holding the lock: messages leave in the order of the commits. Fails only when nobody listens
            let _ = self.empire.outgoing.send(Arc::new(std::mem::take(&mut self.outgoing)));
        }
        self.empire.metrics.unit_seconds.observe(self.started.elapsed());
        self.connection = None;
        Ok(())
    }

    /// The same as dropping it, for those who want to know that it is done.
    pub async fn rollback(mut self) -> Result<()> {
        self.db().batch_execute("rollback").await?;
        self.connection = None;
        Ok(())
    }
}

impl Drop for Unit {
    fn drop(&mut self) {
        // The first poll sends it, and the connection keeps the order: the next unit starts after the rollback, even if
        // nobody is there to wait for the answer. It fails only if the connection is gone, and the transaction with it.
        if let Some(connection) = self.connection.take() {
            let _ = connection.client.batch_execute("rollback").now_or_never();
        }
    }
}

/// How a stage is identified in the database.
pub fn stage_key(stage: StreamKey) -> (i16, i64) {
    match stage {
        StreamKey::City(id) => (0, id),
        StreamKey::Battle(id) => (1, id),
    }
}

pub fn stream_key(kind: i16, id: i64) -> StreamKey {
    match kind {
        0 => StreamKey::City(id),
        _ => StreamKey::Battle(id),
    }
}

pub fn now() -> Millis {
    SystemTime::now().duration_since(UNIX_EPOCH).expect("clock after 1970").as_millis() as Millis
}
