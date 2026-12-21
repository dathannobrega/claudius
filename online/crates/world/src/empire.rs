//! Changes to the shared state of the empire.
//!
//! Market, ledger and war change through a [`Unit`]: one database transaction whose messages to the players go out only
//! after the commit. There is one unit at a time, so the rules never see each other's half-done work and messages leave in
//! the order of the commits. The simulation and its journal do not go through here.

use anyhow::Result;
use claudius_protocol::{AccountId, BattleId, CityId, Millis, Notice, SimInput, StreamKey, WorldUpdate};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::{broadcast, Mutex, OwnedMutexGuard};
use tokio_postgres::Client;

/// What goes out to the players after a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outgoing {
    /// For everybody.
    World(WorldUpdate),
    /// For one player only: escrow, own marches...
    Private(AccountId, WorldUpdate),
    Notice(AccountId, Notice),
}

/// Whether an input may wait until the governor comes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// Applied when the city is awake for some other reason.
    WhenAwake,
    /// Wakes up a hibernated city.
    WakeUp,
}

#[derive(Clone)]
pub struct Empire {
    url: Arc<str>,
    client: Arc<Mutex<Client>>,
    outgoing: broadcast::Sender<Arc<Vec<Outgoing>>>,
}

impl Empire {
    pub async fn connect(url: &str) -> Result<Empire> {
        let mut client = crate::db::connect(url).await?;
        crate::db::migrate(&mut client).await?;
        let (outgoing, _) = broadcast::channel(4096);
        Ok(Empire { url: url.into(), client: Arc::new(Mutex::new(client)), outgoing })
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Arc<Vec<Outgoing>>> {
        self.outgoing.subscribe()
    }

    /// Waits for its turn. Dropping the unit without [`Unit::commit`] undoes everything.
    pub async fn begin(&self) -> Result<Unit> {
        let mut client = self.client.clone().lock_owned().await;
        if client.is_closed() {
            *client = crate::db::connect(&self.url).await?;
        }
        client.batch_execute("begin").await?;
        Ok(Unit { client: Some(client), empire: self.clone(), outgoing: Vec::new(), now: now() })
    }
}

/// One atomic change of the empire.
pub struct Unit {
    client: Option<OwnedMutexGuard<Client>>,
    empire: Empire,
    outgoing: Vec<Outgoing>,
    now: Millis,
}

impl Unit {
    /// Queries run inside the transaction.
    pub fn db(&self) -> &Client {
        self.client.as_deref().expect("the unit is open")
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

    pub fn notify(&mut self, account: AccountId, notice: Notice) {
        self.outgoing.push(Outgoing::Notice(account, notice));
    }

    /// Unique number for whatever crosses between a city and the empire.
    pub async fn next_ref(&self) -> Result<i64> {
        Ok(self.db().query_one("select nextval('refs')", &[]).await?.get(0))
    }

    /// Hands an input to a stage. It is applied exactly once; what happened comes back as events.
    pub async fn push_input(&self, stage: StreamKey, input: &SimInput, delivery: Delivery) -> Result<()> {
        let (kind, id) = stage_key(stage);
        let wake = delivery == Delivery::WakeUp;
        let input = postcard::to_stdvec(input)?;
        self.db()
            .execute(
                "insert into inbox (kind, stage, input, wake) values ($1, $2, $3, $4)",
                &[&kind, &id, &input, &wake],
            )
            .await?;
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

    pub async fn commit(mut self) -> Result<()> {
        self.db().batch_execute("commit").await?;
        if !self.outgoing.is_empty() {
            // still holding the lock: messages leave in the order of the commits. Fails only when nobody listens
            let _ = self.empire.outgoing.send(Arc::new(std::mem::take(&mut self.outgoing)));
        }
        self.client = None;
        Ok(())
    }
}

impl Drop for Unit {
    fn drop(&mut self) {
        if let Some(client) = self.client.take() {
            tokio::spawn(async move { client.batch_execute("rollback").await });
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

pub fn now() -> Millis {
    SystemTime::now().duration_since(UNIX_EPOCH).expect("clock after 1970").as_millis() as Millis
}
