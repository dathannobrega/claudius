//! What the empire does about the events of one stage, in order and exactly once.
//!
//! Runs next to the clock of the stage and never delays it. A batch of events is one unit: the rules, `seen_events` and
//! `confirmed_tick` are committed together. After a crash the simulation produces the same events again; those that are
//! already there are skipped.

use super::journal::{lock_stage, StageId, LOCK_STAGE};
use super::snapshot::Snapshot;
use crate::empire::{stage_key, Unit};
use crate::goals::{self, Deed};
use crate::sensors::{self, Month};
use crate::world::World;
use crate::{db, economy, stage::Backoff};
use anyhow::{anyhow, Context, Result};
use claudius_protocol::{kinds, BattleId, SimEvent, StreamKey, WorldUpdate};
use futures_util::FutureExt;
use std::collections::{HashMap, HashSet};
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

/// Events per unit, more or less: everybody else waits meanwhile.
const MAX_BATCH: usize = 200;
/// Attempts before an event is put aside in `failed_events`.
const MAX_ATTEMPTS: u32 = 5;

pub enum Job {
    /// Everything that happened after the previous job, up to and including this tick.
    Events { up_to: u32, events: Vec<SimEvent> },
    /// Allowed only now: the effects of everything before are committed.
    Store(Arc<Snapshot>),
    /// The battle is over: its last events, and the state that the city goes on with.
    CloseBattle { snapshot: Arc<Snapshot>, events: Vec<SimEvent>, hash: u64 },
}

#[derive(Debug, PartialEq, Eq)]
pub enum Report {
    Stored {
        tick: u32,
    },
    BattleClosed,
    /// Somebody else owns the stage now: stop at once.
    Fenced,
}

/// Dropping it stops the work; what was not committed will be done after the next recovery.
pub struct Effects {
    jobs: mpsc::UnboundedSender<Job>,
    reports: mpsc::UnboundedReceiver<Report>,
    confirmed: watch::Receiver<u32>,
    task: JoinHandle<()>,
}

impl Effects {
    pub fn start(world: Arc<World>, stage: StageId, confirmed: u32) -> Effects {
        let (jobs, jobs_rx) = mpsc::unbounded_channel();
        let (reports_tx, reports) = mpsc::unbounded_channel();
        let (confirmed_tx, confirmed) = watch::channel(confirmed);
        let work = Work { world, stage, reports: reports_tx, confirmed: confirmed_tx };
        Effects { jobs, reports, confirmed, task: tokio::spawn(work.run(jobs_rx)) }
    }

    pub fn push(&self, job: Job) {
        // fails only after a report that ends the stage anyway
        let _ = self.jobs.send(job);
    }

    /// `None` if the task died.
    pub async fn report(&mut self) -> Option<Report> {
        self.reports.recv().await
    }

    pub fn confirmed(&self) -> u32 {
        *self.confirmed.borrow()
    }
}

impl Drop for Effects {
    fn drop(&mut self) {
        self.task.abort();
    }
}

enum Failure {
    Fenced,
    Event { index: usize, error: anyhow::Error },
    Other(anyhow::Error),
}

impl<E: Into<anyhow::Error>> From<E> for Failure {
    fn from(error: E) -> Self {
        Failure::Other(error.into())
    }
}

struct Work {
    world: Arc<World>,
    stage: StageId,
    reports: mpsc::UnboundedSender<Report>,
    confirmed: watch::Sender<u32>,
}

impl Work {
    async fn run(self, mut jobs: mpsc::UnboundedReceiver<Job>) {
        let interval = self.world.config.simulation.confirm_interval;
        // simulated without events, not yet written
        let mut quiet_until = None;
        let mut last_write = Instant::now();
        let mut next: Option<Job> = None;
        loop {
            let job = match next.take() {
                Some(job) => Some(job),
                None => tokio::select! {
                    job = jobs.recv() => match job {
                        Some(job) => Some(job),
                        None => return,
                    },
                    _ = tokio::time::sleep_until((last_write + interval).into()), if quiet_until.is_some() => None,
                },
            };
            let done = match job {
                Some(Job::Events { up_to, events }) if events.is_empty() => {
                    quiet_until = Some(up_to);
                    if last_write.elapsed() < interval {
                        continue;
                    }
                    self.confirm(up_to).await
                }
                Some(Job::Events { mut up_to, mut events }) => {
                    while events.len() < MAX_BATCH {
                        match jobs.try_recv() {
                            Ok(Job::Events { up_to: later, events: more }) => {
                                up_to = later;
                                events.extend(more);
                            }
                            Ok(other) => {
                                next = Some(other);
                                break;
                            }
                            Err(_) => break,
                        }
                    }
                    self.apply(&events, up_to, None).await
                }
                Some(Job::Store(snapshot)) => self.store(&snapshot).await,
                Some(Job::CloseBattle { snapshot, events, hash }) => {
                    self.apply(&events, snapshot.tick, Some((&snapshot, hash))).await
                }
                None => self.confirm(quiet_until.unwrap_or_default()).await,
            };
            if !done {
                let _ = self.reports.send(Report::Fenced);
                return;
            }
            quiet_until = None;
            last_write = Instant::now();
        }
    }

    fn set_confirmed(&self, tick: u32) {
        self.confirmed.send_if_modified(|confirmed| {
            let grows = tick > *confirmed;
            *confirmed = tick.max(*confirmed);
            grows
        });
    }

    /// `false` if fenced. Does not give up: without its effects the city cannot be saved either.
    async fn apply(&self, events: &[SimEvent], up_to: u32, closing: Option<(&Snapshot, u64)>) -> bool {
        self.world.metrics().effects_waiting.add(1);
        let mut attempts: HashMap<usize, u32> = HashMap::new();
        let mut put_aside: HashMap<usize, String> = HashMap::new();
        let mut backoff = Backoff::default();
        let done = loop {
            match self.attempt(events, up_to, closing, &put_aside).await {
                Ok(()) => break true,
                Err(Failure::Fenced) => break false,
                Err(Failure::Event { index, error }) if !db::is_transient(&error) => {
                    let event = &events[index];
                    let count = attempts.entry(index).or_default();
                    *count += 1;
                    tracing::error!(stage = ?self.stage.key, ?event, attempt = *count, error = format!("{error:#}"),
                        "the rules failed on an event");
                    if *count >= MAX_ATTEMPTS {
                        self.world.metrics().events_failed_total.inc();
                        put_aside.insert(index, format!("{error:#}"));
                        continue;
                    }
                }
                Err(Failure::Event { error, .. } | Failure::Other(error)) => {
                    tracing::warn!(stage = ?self.stage.key, error = format!("{error:#}"), "effects are waiting");
                }
            }
            backoff.wait().await;
        };
        self.world.metrics().effects_waiting.add(-1);
        if done {
            self.world.metrics().events_total.add(events.len() as u64);
            self.set_confirmed(up_to);
            if closing.is_some() {
                let _ = self.reports.send(Report::BattleClosed);
            }
        }
        done
    }

    async fn attempt(
        &self,
        events: &[SimEvent],
        up_to: u32,
        closing: Option<(&Snapshot, u64)>,
        put_aside: &HashMap<usize, String>,
    ) -> Result<(), Failure> {
        let mut unit = self.world.empire.begin().await?;
        let (kind, id) = stage_key(self.stage.key);
        let lock = unit.prepare(LOCK_STAGE).await?;
        let Some(confirmed) = lock_stage(unit.db(), &lock, &self.stage).await? else { return Err(Failure::Fenced) };

        let new: Vec<_> = events.iter().filter(|event| event.tick > confirmed).collect();
        let ticks: Vec<i64> = new.iter().map(|event| event.tick.into()).collect();
        let seqs: Vec<i32> = new.iter().map(|event| event.seq as i32).collect();
        let statement = unit
            .prepare(
                "insert into seen_events (kind, stage, tick, seq)
                 select $1, $2, t, s from unnest($3::bigint[], $4::int[]) as u (t, s)
                 on conflict do nothing returning tick, seq",
            )
            .await?;
        let rows = unit.db().query(&statement, &[&kind, &id, &ticks, &seqs]).await?;
        let unseen: HashSet<(i64, i32)> = rows.iter().map(|row| (row.get(0), row.get(1))).collect();

        for (index, event) in events.iter().enumerate() {
            if !unseen.contains(&(event.tick.into(), event.seq as i32)) {
                continue;
            }
            if let Some(error) = put_aside.get(&index) {
                self.put_aside(&unit, event, error).await?;
                continue;
            }
            let effects = AssertUnwindSafe(self.on_event(&mut unit, event)).catch_unwind();
            let result = effects.await.unwrap_or_else(|_| Err(anyhow!("the rule panicked")));
            result.map_err(|error| Failure::Event { index, error })?;
        }

        match closing {
            Some((snapshot, hash)) => self.close_battle(&unit, snapshot, hash).await?,
            None => {
                let statement =
                    unit.prepare("update stages set confirmed_tick = $3 where kind = $1 and id = $2").await?;
                unit.db().execute(&statement, &[&kind, &id, &i64::from(up_to.max(confirmed))]).await?;
            }
        }
        unit.commit().await?;
        Ok(())
    }

    async fn on_event(&self, unit: &mut Unit, event: &SimEvent) -> Result<()> {
        let city = self.stage.city;
        match event.kind {
            kinds::EVT_CITY_REPORT => {
                let [_, _, population, treasury, culture, prosperity, _peace, _favor, unemployment, food_months, wages, legions, tax_rate, taxed, happiness, owed] =
                    event.args[..]
                else {
                    return Err(anyhow!("a report of {} numbers", event.args.len()));
                };
                let month = Month {
                    population,
                    treasury,
                    culture,
                    prosperity,
                    unemployment,
                    food_months,
                    wages,
                    legions,
                    tax_rate,
                    taxed,
                    happiness,
                    owed,
                };
                sensors::ready(unit).await?;
                let shared: &Unit = unit;
                // they leave together and in this order: everybody else waits, and this happens more than anything else
                let (is_of_a_player, seen) =
                    tokio::try_join!(sensors::on_month(shared, city, &month), shared.city(city))?;
                if !is_of_a_player {
                    // the server governs it, and only lends it a town for the battle
                    return Ok(());
                }
                unit.publish(WorldUpdate::City(seen.with_context(|| format!("city {city} does not exist"))?));
                economy::on_month(unit, city).await?;
                let report = goals::Report { population, culture, prosperity, food_months, legions, taxed };
                goals::on_deed(unit, Deed::Month { city, report }).await
            }
            kinds::EVT_CITY_LOST => {
                tracing::warn!(city, args = ?event.args, "the scenario would have ended here");
                Ok(())
            }
            0x100.. => self.world.rules.on_event(unit, self.stage.key, city, event).await,
            _ => Ok(()),
        }
    }

    async fn put_aside(&self, unit: &Unit, event: &SimEvent, error: &str) -> Result<()> {
        let (kind, id) = stage_key(self.stage.key);
        let sql = "insert into failed_events (kind, stage, city, tick, seq, event, error)
                   values ($1, $2, $3, $4, $5, $6, $7)";
        let (tick, seq, bytes) = (i64::from(event.tick), event.seq as i32, postcard::to_stdvec(event)?);
        unit.db().execute(sql, &[&kind, &id, &self.stage.city, &tick, &seq, &bytes, &error]).await?;
        Ok(())
    }

    /// Nothing happened for a while: a crash must not take this time back from the players.
    async fn confirm(&self, up_to: u32) -> bool {
        let (kind, id) = stage_key(self.stage.key);
        let mut backoff = Backoff::default();
        loop {
            let write = async {
                let client = self.world.pool.get().await?;
                let sql = "update stages set confirmed_tick = greatest(confirmed_tick, $4)
                           where kind = $1 and id = $2 and epoch = $3";
                let statement = client.prepare_cached(sql).await?;
                anyhow::Ok(client.execute(&statement, &[&kind, &id, &self.stage.epoch, &i64::from(up_to)]).await?)
            };
            match write.await {
                Ok(rows) => {
                    self.set_confirmed(up_to);
                    return rows == 1;
                }
                Err(error) => {
                    tracing::warn!(stage = ?self.stage.key, error = format!("{error:#}"), "cannot confirm a tick");
                }
            }
            backoff.wait().await;
        }
    }

    async fn store(&self, snapshot: &Snapshot) -> bool {
        let mut backoff = Backoff::default();
        loop {
            match self.try_store(snapshot).await {
                Ok(true) => {
                    self.set_confirmed(snapshot.tick);
                    let _ = self.reports.send(Report::Stored { tick: snapshot.tick });
                    return true;
                }
                Ok(false) => return false,
                Err(error) => {
                    tracing::warn!(stage = ?self.stage.key, error = format!("{error:#}"), "cannot store a snapshot");
                }
            }
            backoff.wait().await;
        }
    }

    async fn try_store(&self, snapshot: &Snapshot) -> Result<bool> {
        let (kind, id) = stage_key(self.stage.key);
        let tick = i64::from(snapshot.tick);
        let mut client = self.world.pool.get().await?;
        let tx = client.transaction().await?;
        if lock_stage(tx.client(), LOCK_STAGE, &self.stage).await?.is_none() {
            return Ok(false);
        }
        tx.execute(
            "insert into snapshots (kind, stage, tick, sim_build, data) values ($1, $2, $3, $4, $5)
             on conflict (kind, stage, tick)
             do update set sim_build = excluded.sim_build, data = excluded.data, created_at = now()",
            &[&kind, &id, &tick, &snapshot.sim_build, &&snapshot.data[..]],
        )
        .await?;
        // the one before stays, in case this one turns out to be unreadable
        let sql = "select coalesce(min(tick), 0) from (select tick from snapshots where kind = $1 and stage = $2
                   order by tick desc limit 2) as last";
        let oldest: i64 = tx.query_one(sql, &[&kind, &id]).await?.get(0);
        match self.stage.key {
            StreamKey::City(_) => {
                tx.execute(
                    "delete from snapshots where kind = $1 and stage = $2 and tick < $3",
                    &[&kind, &id, &oldest],
                )
                .await?;
                // what is in quarantine stays, for whoever has to find out why
                let sql = "delete from journal where kind = $1 and stage = $2 and tick <= $3 and not quarantined";
                tx.execute(sql, &[&kind, &id, &oldest]).await?;
            }
            // the first snapshot and the whole journal of a battle are its replay
            StreamKey::Battle(_) => {
                let sql = "delete from snapshots where kind = $1 and stage = $2 and tick < $3
                           and tick > (select min(tick) from snapshots where kind = $1 and stage = $2)";
                tx.execute(sql, &[&kind, &id, &oldest]).await?;
            }
        }
        tx.execute("delete from seen_events where kind = $1 and stage = $2 and tick <= $3", &[&kind, &id, &tick])
            .await?;
        tx.execute(
            "update stages set confirmed_tick = greatest(confirmed_tick, $3) where kind = $1 and id = $2",
            &[&kind, &id, &tick],
        )
        .await?;
        tx.commit().await?;
        Ok(true)
    }

    /// The state after the battle becomes the state of the city, and the battle leaves only its replay.
    async fn close_battle(&self, unit: &Unit, snapshot: &Snapshot, hash: u64) -> Result<()> {
        let StreamKey::Battle(battle) = self.stage.key else { return Err(anyhow!("only battles end")) };
        let city = self.stage.city;
        let tick = i64::from(snapshot.tick);
        let db = unit.db();

        let sql =
            "select tick, input from journal where kind = 1 and stage = $1 and not quarantined order by tick, idx";
        let inputs: Vec<(u32, claudius_protocol::SimInput)> = db
            .query(sql, &[&battle])
            .await?
            .iter()
            .map(|row| Ok((row.get::<_, i64>(0) as u32, postcard::from_bytes(row.get(1))?)))
            .collect::<Result<_>>()?;
        let inputs = zstd::encode_all(&postcard::to_stdvec(&inputs)?[..], 3)?;
        db.execute(
            "insert into battle_replays (battle, city, sim_build, base_tick, base, inputs, final_tick, final_hash)
             select stage, $2, sim_build, tick, data, $3, $4, $5 from snapshots
             where kind = 1 and stage = $1 order by tick limit 1",
            &[&battle, &city, &inputs, &tick, &(hash as i64)],
        )
        .await?;

        let sql =
            "delete from stages s using cities c where s.kind = 0 and s.id = $1 and c.id = $1 and c.neighbour > 0";
        if db.execute(sql, &[&city]).await? > 0 {
            // it comes back whole, when somebody attacks it again
            return self.end_battle(unit, battle).await;
        }
        for old in ["snapshots where true", "journal where not quarantined", "seen_events where true"] {
            db.execute(&format!("delete from {old} and kind = 0 and stage = $1"), &[&city]).await?;
        }
        db.execute(
            "update stages set epoch = epoch + 1, confirmed_tick = $2, failure = null, failed_at = null
             where kind = 0 and id = $1",
            &[&city, &tick],
        )
        .await?;
        db.execute(
            "insert into snapshots (kind, stage, tick, sim_build, data) values (0, $1, $2, $3, $4)",
            &[&city, &tick, &snapshot.sim_build, &&snapshot.data[..]],
        )
        .await
        .context("handing the city back")?;
        self.end_battle(unit, battle).await
    }

    async fn end_battle(&self, unit: &Unit, battle: BattleId) -> Result<()> {
        let (db, city) = (unit.db(), self.stage.city);
        let freed =
            db.execute("update cities set battle = null where id = $1 and battle = $2", &[&city, &battle]).await?;
        anyhow::ensure!(freed == 1, "city {city} was not in battle {battle}");
        let late = db.execute("delete from inbox where kind = 1 and stage = $1", &[&battle]).await?;
        if late > 0 {
            tracing::warn!(battle, late, "inputs for a battle that was already over");
        }
        db.execute("delete from stages where kind = 1 and id = $1", &[&battle]).await?;
        Ok(())
    }
}

/// `cargo test --release -p claudius-world --lib stage::effects -- --ignored --nocapture`
#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::rules::EmpireRules;
    use crate::testing::TestDatabase;
    use std::time::Duration;
    use tokio::sync::Semaphore;

    const CITIES: i64 = 1000;

    /// An empire as large as it can be, where every city has its requests.
    async fn full_empire(database: &TestDatabase) -> Arc<World> {
        let empire = database.empire().await;
        let sql = "insert into accounts (public_key, name, name_key)
                       select sha256(n::text::bytea), 'P' || n, 'p' || n from generate_series(1, 1000) n;
                   insert into slots (id, name, x, y, map, seed, produces, coastal)
                       select n, 'S' || n, n % 1000, n % 997, 'test.map', 1, '{1, 2, 6}', true
                       from generate_series(1, 1000) n;
                   insert into cities (slot, owner, name, population)
                       select n, (select id from accounts where name = 'P' || n), 'C' || n, 800
                       from generate_series(1, 1000) n;
                   insert into stages (kind, id, city, epoch) select 0, id, id, 1 from cities;
                   analyze";
        database.client().await.batch_execute(sql).await.unwrap();
        let world = World {
            config: Config::default(),
            empire,
            pool: db::pool(&database.url(), 4).unwrap(),
            rules: Box::new(EmpireRules),
            sim_build: String::new(),
            starts: Semaphore::new(1),
        };
        for _ in 0..CITIES / 20 {
            let mut unit = world.empire.begin().await.unwrap();
            goals::on_timer(&mut unit).await.unwrap();
            unit.commit().await.unwrap();
        }
        Arc::new(world)
    }

    /// What a city says every 40 seconds.
    async fn month(world: &Arc<World>, city: i64, number: i32) {
        let (reports, _) = mpsc::unbounded_channel();
        let (confirmed, _) = watch::channel(0);
        let stage = StageId { key: StreamKey::City(city), city, epoch: 1 };
        let work = Work { world: world.clone(), stage, reports, confirmed };
        let (people, culture) = (800 + number * 3, 10 + number / 6);
        let args = vec![number, 0, people, 5000, culture, 20, 50, 50, 5, 6, 30, 2, 9, 80, 60, 0];
        let tick = number as u32 * 800;
        let event = SimEvent { tick, seq: 0, kind: kinds::EVT_CITY_REPORT, args };
        assert!(work.apply(&[event], tick, None).await);
    }

    /// The most frequent thing in the empire: with 1000 cities 25 of them in each second, one after another.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_month_asks_for_little() {
        let database = TestDatabase::create().await;
        let world = full_empire(&database).await;
        // the first one ends the steps that the city has done before
        for number in 1..=2 {
            month(&world, 7, number).await;
        }
        let before = world.empire.questions();
        month(&world, 7, 3).await;
        let questions = world.empire.questions() - before;
        println!("{questions} questions");
        let sql = "select population from goal_cities where city = 7";
        let people: i32 = database.client().await.query_one(sql, &[]).await.unwrap().get(0);
        assert_eq!(people, 809);
        // those that need no answer travel together
        assert!(questions <= 14, "{questions}");
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "a measurement, it needs a computer that does nothing else"]
    async fn speed_of_a_month() {
        let database = TestDatabase::create().await;
        let world = full_empire(&database).await;
        let client = database.client().await;
        let statement = client.prepare("select 1").await.unwrap();
        let mut times: [Vec<Duration>; 2] = Default::default();
        for number in 1..=3 {
            for city in 1..=CITIES {
                let started = Instant::now();
                month(&world, city, number).await;
                let done = Instant::now();
                client.query(&statement, &[]).await.unwrap();
                if number > 1 {
                    times[0].push(done - started);
                    times[1].push(done.elapsed());
                }
            }
        }
        for (what, times) in ["a month of a city", "a trip to the database"].iter().zip(&mut times) {
            times.sort();
            let at = |part: usize| times[(times.len() - 1) * part / 100];
            let mean = times.iter().sum::<Duration>() / times.len() as u32;
            println!("{what}: mean {mean:.2?}, median {:.2?}, p99 {:.2?}", at(50), at(99));
        }
    }
}
