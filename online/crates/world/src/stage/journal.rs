//! What a stage keeps in the database: who owns it, its inputs and its snapshots.
//!
//! Whoever starts a stage raises its `epoch`, and every write checks it. So whatever a dead owner left in flight, or a
//! second server started by mistake, changes nothing.

use super::snapshot::Snapshot;
use super::Backoff;
use crate::db;
use crate::empire::stage_key;
use crate::sensors;
use crate::world::World;
use anyhow::{Context, Result};
use claudius_protocol::{BattleId, CityId, SimInput, StreamKey};
use tokio_postgres::types::ToSql;
use tokio_postgres::{Client, ToStatement};

/// A stage and the right to change it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageId {
    pub key: StreamKey,
    /// The city itself, or the one where the battle takes place.
    pub city: CityId,
    pub epoch: i64,
}

pub const LOCK_STAGE: &str =
    "select confirmed_tick from stages where kind = $1 and id = $2 and epoch = $3 for no key update";

/// Inside a transaction: returns `confirmed_tick`, or `None` if the stage is not ours any more. Nobody else can take it
/// until the transaction ends. It does not wait for the journal nor makes it wait.
///
/// `lock` is [`LOCK_STAGE`], or its statement for whoever does it all the time.
pub async fn lock_stage<S: ToStatement + ?Sized>(
    db: &Client,
    lock: &S,
    stage: &StageId,
) -> Result<Option<u32>, tokio_postgres::Error> {
    let (kind, id) = stage_key(stage.key);
    Ok(db.query_opt(lock, &[&kind, &id, &stage.epoch]).await?.map(|row| row.get::<_, i64>(0) as u32))
}

#[derive(Debug, PartialEq, Eq)]
pub enum Denied {
    NotFound,
    /// The city is frozen by this battle.
    Besieged(BattleId),
    /// A battle that has not started, on a city that was not closed properly: it has to run its journal first.
    CityNotClosed(CityId),
}

/// Takes over a stage. A city that is besieged only opens for the battle that wants its last state.
pub async fn open(
    world: &World,
    key: StreamKey,
    for_battle: Option<BattleId>,
) -> Result<Result<(StageId, u32), Denied>> {
    let (kind, id) = stage_key(key);
    let mut client = world.pool.get().await?;
    let tx = client.transaction().await?;
    // `for update` waits for the last writes of the previous owner, see `Journal::write`
    let sql = "select city, confirmed_tick from stages where kind = $1 and id = $2 for update";
    let Some(row) = tx.query_opt(sql, &[&kind, &id]).await? else { return Ok(Err(Denied::NotFound)) };
    let city: CityId = row.get(0);
    let mut confirmed: i64 = row.get(1);

    match key {
        StreamKey::City(_) => {
            let row = tx.query_one("select battle from cities where id = $1 for share", &[&city]).await?;
            let battle: Option<BattleId> = row.get(0);
            if battle != for_battle {
                return Ok(Err(battle.map_or(Denied::NotFound, Denied::Besieged)));
            }
        }
        StreamKey::Battle(battle) => {
            let sql = "select 1 from snapshots where kind = 1 and stage = $1 limit 1";
            if tx.query_opt(sql, &[&battle]).await?.is_none() {
                let sql = "select tick from snapshots n where kind = 0 and stage = $1
                           and tick = (select max(tick) from snapshots where kind = 0 and stage = $1)
                           and tick >= (select confirmed_tick from stages where kind = 0 and id = $1)
                           and not exists (select 1 from journal j where j.kind = 0 and j.stage = $1 and j.tick > n.tick)";
                let Some(row) = tx.query_opt(sql, &[&city]).await? else { return Ok(Err(Denied::CityNotClosed(city))) };
                confirmed = row.get(0);
                tx.execute(
                    "insert into snapshots (kind, stage, tick, sim_build, data)
                     select 1, $1, tick, sim_build, data from snapshots where kind = 0 and stage = $2 and tick = $3",
                    &[&battle, &city, &confirmed],
                )
                .await?;
            }
        }
    }
    let sql = "update stages set epoch = epoch + 1, confirmed_tick = $3, failure = null, failed_at = null
               where kind = $1 and id = $2 returning epoch";
    let epoch = tx.query_one(sql, &[&kind, &id, &confirmed]).await?.get(0);
    tx.commit().await?;
    Ok(Ok((StageId { key, city, epoch }, confirmed as u32)))
}

/// An input with its place in the history of the stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub tick: u32,
    pub index: u32,
    pub input: SimInput,
}

/// Something that the empire wants applied.
pub struct InboxRow {
    pub id: i64,
    /// `None` if it cannot be read: it has to go, or it would stay there for ever.
    pub input: Option<SimInput>,
}

#[derive(Debug, thiserror::Error)]
pub enum JournalError {
    #[error("somebody else owns the stage now")]
    Fenced,
    #[error(transparent)]
    Failed(#[from] anyhow::Error),
}

/// Reads and writes for one stage. The caller is the owner.
pub struct Journal<'a> {
    pub world: &'a World,
    pub stage: &'a StageId,
}

impl Journal<'_> {
    /// Snapshots from the newest to the oldest, without their data.
    pub async fn snapshots(&self) -> Result<Vec<u32>> {
        let (kind, id) = stage_key(self.stage.key);
        let client = self.world.pool.get().await?;
        let sql = "select tick from snapshots where kind = $1 and stage = $2 order by tick desc";
        let rows = client.query(sql, &[&kind, &id]).await?;
        Ok(rows.iter().map(|row| row.get::<_, i64>(0) as u32).collect())
    }

    pub async fn snapshot(&self, tick: u32) -> Result<Snapshot> {
        let (kind, id) = stage_key(self.stage.key);
        let client = self.world.pool.get().await?;
        let sql = "select sim_build, data from snapshots where kind = $1 and stage = $2 and tick = $3";
        let row = client.query_one(sql, &[&kind, &id, &i64::from(tick)]).await?;
        Ok(Snapshot { tick, sim_build: row.get(0), data: row.get::<_, Vec<u8>>(1).into() })
    }

    /// Inputs after a tick, without the ones in quarantine.
    pub async fn entries_after(&self, tick: u32) -> Result<Vec<Entry>> {
        let (kind, id) = stage_key(self.stage.key);
        let client = self.world.pool.get().await?;
        let sql = "select tick, idx, input from journal
                   where kind = $1 and stage = $2 and tick > $3 and not quarantined order by tick, idx";
        let rows = client.query(sql, &[&kind, &id, &i64::from(tick)]).await?;
        let entry = |row: &tokio_postgres::Row| {
            let input = postcard::from_bytes(row.get(2)).context("unreadable input in the journal")?;
            Ok(Entry { tick: row.get::<_, i64>(0) as u32, index: row.get::<_, i32>(1) as u32, input })
        };
        rows.iter().map(entry).collect()
    }

    pub async fn inbox(&self, limit: usize) -> Result<Vec<InboxRow>> {
        let (kind, id) = stage_key(self.stage.key);
        let client = self.world.pool.get().await?;
        let statement = client
            .prepare_cached("select id, input from inbox where kind = $1 and stage = $2 order by id limit $3")
            .await?;
        let rows = client.query(&statement, &[&kind, &id, &(limit as i64)]).await?;
        Ok(rows.iter().map(|row| InboxRow { id: row.get(0), input: postcard::from_bytes(row.get(1)).ok() }).collect())
    }

    /// Commits the inputs of a turn and removes the rows of the inbox they come from. All of `entries` have the same tick,
    /// and nothing was written for that tick before. Insists while the database is not reachable.
    /// `governor`: one of the inputs tells the city whether he is there, and the empire should know too.
    pub async fn write(&self, entries: &[Entry], taken: &[i64], governor: Option<bool>) -> Result<(), JournalError> {
        let started = std::time::Instant::now();
        let mut backoff = Backoff::default();
        // after an error nobody knows if the previous attempt was committed
        let mut unsure = false;
        loop {
            match self.try_write(entries, taken, governor, unsure).await {
                Ok(true) => {
                    self.world.metrics().journal_seconds.observe(started.elapsed());
                    return Ok(());
                }
                Ok(false) => return Err(JournalError::Fenced),
                Err(error) if db::is_transient(&error) => {
                    tracing::warn!(stage = ?self.stage.key, error = format!("{error:#}"), "cannot write the journal");
                }
                Err(error) => return Err(error.into()),
            }
            unsure = true;
            backoff.wait().await;
        }
    }

    /// `false` if fenced.
    async fn try_write(&self, entries: &[Entry], taken: &[i64], governor: Option<bool>, unsure: bool) -> Result<bool> {
        let (kind, id) = stage_key(self.stage.key);
        let ticks: Vec<i64> = entries.iter().map(|entry| entry.tick.into()).collect();
        let indexes: Vec<i32> = entries.iter().map(|entry| entry.index as i32).collect();
        let inputs: Vec<Vec<u8>> = entries.iter().map(|e| postcard::to_stdvec(&e.input)).collect::<Result<_, _>>()?;

        // a battle has attackers too, and says little about how a city is governed
        let is_city = matches!(self.stage.key, StreamKey::City(_));
        let (commands, times) = sensors::commands(entries.iter().map(|entry| &entry.input).filter(|_| is_city));

        let mut client = self.world.pool.get().await?;
        // one statement is a transaction by itself. `for key share` lets the effects of earlier events commit meanwhile
        let sql = "with owner as materialized
                       (select 1 from stages where kind = $1 and id = $2 and epoch = $3 for key share),
                   taken as (delete from inbox where id = any($4) and exists (select 1 from owner)),
                   written as (
                       insert into journal (kind, stage, tick, idx, input)
                       select $1, $2, t, i, x from unnest($5::bigint[], $6::int[], $7::bytea[]) as u (t, i, x), owner),
                   counted as (
                       insert into city_commands as c (city, day, kind, times)
                       select $8::bigint, floor(extract(epoch from now()) / 86400)::integer, k, n
                       from unnest($9::int[], $10::int[]) as u (k, n), owner
                       on conflict (city, day, kind) do update set times = c.times + excluded.times)
                   select exists (select 1 from owner)";
        let args: [&(dyn ToSql + Sync); 10] =
            [&kind, &id, &self.stage.epoch, &taken, &ticks, &indexes, &inputs, &self.stage.city, &commands, &times];
        if !unsure && governor.is_none() {
            let statement = client.prepare_cached(sql).await?;
            return Ok(client.query_one(&statement, &args).await?.get(0));
        }
        let tx = client.transaction().await?;
        // waits for an attempt that may still be in flight, on a connection that we lost
        let owner = "select 1 from stages where kind = $1 and id = $2 and epoch = $3 for update";
        if tx.query_opt(owner, &[&kind, &id, &self.stage.epoch]).await?.is_none() {
            return Ok(false);
        }
        let written = "select count(*) from journal where kind = $1 and stage = $2 and tick = any($3)";
        let found: i64 = tx.query_one(written, &[&kind, &id, &ticks]).await?.get(0);
        if found == 0 {
            tx.query_one(sql, &args).await?;
            match governor {
                Some(true) => {
                    let sql = "update cities set governor_present = true where id = $1";
                    tx.execute(sql, &[&self.stage.city]).await?;
                    sensors::on_arrival(tx.client(), self.stage.city, entries[0].tick.into()).await?;
                }
                Some(false) => {
                    let sql = "update cities set governor_present = false, governor_left = now(), left_tick = $2,
                                   left_population = population, left_treasury = treasury
                               where id = $1 and governor_present";
                    tx.execute(sql, &[&self.stage.city, &i64::from(entries[0].tick)]).await?;
                    sensors::on_departure(tx.client(), self.stage.city, entries[0].tick.into()).await?;
                }
                None => {}
            }
        }
        tx.commit().await?;
        Ok(true)
    }

    /// Whether the governor was there the last time that anybody looked, and otherwise the seconds since he left.
    pub async fn governor(&self) -> Result<(bool, Option<f64>)> {
        let client = self.world.pool.get().await?;
        let sql =
            "select governor_present, extract(epoch from now() - governor_left)::float8 from cities where id = $1";
        let row = client.query_one(sql, &[&self.stage.city]).await?;
        Ok((row.get(0), row.get(1)))
    }

    /// From now on this input never happened.
    pub async fn quarantine(&self, tick: u32, index: u32) -> Result<()> {
        let (kind, id) = stage_key(self.stage.key);
        let client = self.world.pool.get().await?;
        let sql = "update journal set quarantined = true where kind = $1 and stage = $2 and tick = $3 and idx = $4";
        client.execute(sql, &[&kind, &id, &i64::from(tick), &(index as i32)]).await?;
        Ok(())
    }

    /// For the operator. The stage may be tried again later.
    pub async fn mark_failed(&self, reason: &str) -> Result<()> {
        let (kind, id) = stage_key(self.stage.key);
        let client = self.world.pool.get().await?;
        let sql = "update stages set failure = $4, failed_at = now() where kind = $1 and id = $2 and epoch = $3";
        client.execute(sql, &[&kind, &id, &self.stage.epoch, &reason]).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::rules::EmpireRules;
    use crate::testing::{self, TestDatabase};
    use claudius_protocol::kinds;
    use tokio::sync::Semaphore;

    async fn world(database: &TestDatabase) -> World {
        World {
            config: Config::default(),
            empire: database.empire().await,
            pool: db::pool(&database.url(), 2).unwrap(),
            rules: Box::new(EmpireRules),
            sim_build: String::new(),
            starts: Semaphore::new(1),
        }
    }

    fn entries(tick: u32, kinds: &[u16]) -> Vec<Entry> {
        let input = |&kind| SimInput { kind, faction: 0, args: vec![] };
        kinds.iter().map(input).zip(0..).map(|(input, index)| Entry { tick, index, input }).collect()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn remembers_visits_and_commands_once() {
        let database = TestDatabase::create().await;
        let world = world(&database).await;
        let unit = world.empire.begin().await.unwrap();
        let owner = testing::add_account(&unit, "Lucius").await.unwrap();
        let city = testing::add_city(&unit, owner, "Roma", (500, 500)).await.unwrap();
        unit.commit().await.unwrap();
        let client = database.client().await;
        client.batch_execute("update cities set population = 300, treasury = 7000").await.unwrap();
        let (stage, _) = open(&world, StreamKey::City(city), None).await.unwrap().unwrap();
        let journal = Journal { world: &world, stage: &stage };
        let absence = kinds::SYS_SET_ABSENCE;

        // an errand while nobody is there
        journal.write(&entries(50, &[absence]), &[], Some(false)).await.unwrap();
        journal.write(&entries(100, &[absence, 1]), &[], Some(true)).await.unwrap();
        journal.write(&entries(150, &[1, 0x0200, 1, kinds::SYS_EXPORT]), &[], None).await.unwrap();
        // after an error nobody knows whether it was written, and it was
        assert!(journal.try_write(&entries(150, &[1, 0x0200, 1]), &[], None, true).await.unwrap());
        // the server started again, and he is still there
        journal.write(&entries(200, &[absence]), &[], Some(true)).await.unwrap();
        client.batch_execute("update cities set population = 350, treasury = -20").await.unwrap();
        journal.write(&entries(1300, &[absence]), &[], Some(false)).await.unwrap();
        journal.write(&entries(2000, &[absence, 0x0200]), &[], Some(true)).await.unwrap();

        let old = StageId { epoch: stage.epoch - 1, ..stage.clone() };
        let fenced = Journal { world: &world, stage: &old };
        for governor in [None, Some(false)] {
            let result = fenced.write(&entries(3000, &[1]), &[], governor).await;
            assert!(matches!(result, Err(JournalError::Fenced)));
        }

        let sql = "select came_tick::int, came_population, came_treasury, coalesce(ended_tick, -1)::int,
                       coalesce(ended_population, -1), coalesce(ended_treasury, -1) from visits order by id";
        let rows = client.query(sql, &[]).await.unwrap();
        let visits: Vec<Vec<i32>> = rows.iter().map(|row| (0..6).map(|index| row.get(index)).collect()).collect();
        assert_eq!(visits, [[100, 300, 7000, 1300, 350, -20], [2000, 350, -20, -1, -1, -1]]);
        let sql = "select kind, sum(times)::int from city_commands where city = $1 group by kind order by kind";
        let rows = client.query(sql, &[&city]).await.unwrap();
        let commands: Vec<(i32, i32)> = rows.iter().map(|row| (row.get(0), row.get(1))).collect();
        assert_eq!(commands, [(1, 3), (0x0200, 2)]);
    }
}
