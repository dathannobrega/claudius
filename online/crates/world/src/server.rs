//! Puts the parts together, and takes them apart in order.

use crate::atlas::{self, Place};
use crate::config::Config;
use crate::empire::{Empire, Unit};
use crate::limits::AddressLimits;
use crate::players::Players;
use crate::rules::{Rules, Timer};
use crate::stage::Backoff;
use crate::supervisor::Supervisor;
use crate::worker::Worker;
use crate::world::World;
use crate::{db, economy, empire, goals, http, neighbours, panels, session, society, war, works};
use anyhow::{bail, ensure, Context, Result};
use claudius_ipc::{Request, Response};
use claudius_protocol::{encode, GoodbyeReason, Notice, ServerMessage};
use claudius_transport::Connection;
use futures_util::FutureExt;
use std::net::SocketAddr;
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch, Semaphore};

/// Time for the connection of a server that crashed to disappear from the database.
const LOCK_PATIENCE: Duration = Duration::from_secs(60);

pub struct Server {
    pub world: Arc<World>,
    pub(crate) players: Players,
    pub(crate) supervisor: Supervisor,
    /// SHA-256 of the public key of the server, part of what the players sign.
    pub(crate) identity: [u8; 32],
    pub(crate) stopping: watch::Sender<bool>,
    addresses: Mutex<AddressLimits>,
    /// Why the server cannot go on.
    broken: watch::Receiver<Option<String>>,
    /// Address of `/metrics`.
    pub http: Option<SocketAddr>,
}

impl Server {
    /// Everything is ready when it returns: connections can be given to [`Server::accept`].
    pub async fn start(
        config: Config,
        rules: Box<dyn Rules>,
        places: &[Place],
        identity: [u8; 32],
    ) -> Result<Arc<Server>> {
        config.check()?;
        economy::configure(config.economy.clone());
        war::configure(config.war.clone());
        neighbours::configure(config.neighbours.clone());
        goals::configure(config.goals.clone());
        society::configure(config.society.clone());
        works::configure(config.works.clone());
        panels::configure(config.panels.clone());
        let (broken_tx, broken) = watch::channel(None);
        let url = config.database.url.clone();
        hold_lock(url.clone(), broken_tx).await?;
        let empire = Empire::connect(&url).await?;
        let pool = db::pool(&url, config.database.connections)?;
        let sim_build = identify(&config).await?;
        tracing::info!(sim_build, "simulation");
        let starts = Semaphore::new(config.simulation.parallel_starts);
        let world = Arc::new(World { config, empire, pool, rules, sim_build, starts });
        atlas::load(&world, places).await?;

        let (notifications_tx, notifications) = mpsc::unbounded_channel();
        tokio::spawn(db::listen(url, &["inbox", "battle"], notifications_tx));
        let supervisor = Supervisor::start(world.clone(), notifications);
        let (stopping, stopped) = watch::channel(false);
        for timer in world.rules.timers() {
            tokio::spawn(run_timer(world.clone(), timer, stopped.clone()));
        }
        tokio::spawn(forget_old_replays(world.clone()));
        let http = match world.config.server.http {
            Some(address) => Some(http::serve(address, world.clone()).await?),
            None => None,
        };
        Ok(Arc::new(Server {
            players: Players::new(world.empire.online().clone(), world.config.server.max_players),
            supervisor,
            identity,
            stopping,
            addresses: Mutex::new(AddressLimits::new(world.config.limits.handshakes)),
            broken,
            http,
            world,
        }))
    }

    /// Attends a new connection until it ends.
    pub fn accept(self: &Arc<Self>, connection: Connection) {
        let address = connection.peer.ip();
        if !self.addresses.lock().expect("no panics while locked").take(address, Instant::now()) {
            self.world.metrics().rate_limited_total.inc();
            return connection.sender.close();
        }
        let connections = self.world.metrics().connections.get();
        let refusal = if *self.stopping.borrow() {
            Some(GoodbyeReason::ShuttingDown)
        } else if connections >= self.world.config.limits.max_connections as i64 {
            Some(GoodbyeReason::ServerFull)
        } else {
            None
        };
        match refusal {
            Some(reason) => {
                let _ = connection.sender.send(encode(&ServerMessage::Goodbye { reason, detail: String::new() }));
                connection.sender.close();
            }
            None => drop(tokio::spawn(session::serve(self.clone(), connection))),
        }
    }

    /// Returns the reason when the server cannot go on.
    pub async fn broken(&self) -> String {
        let mut broken = self.broken.clone();
        let reason = broken.wait_for(Option::is_some).await.map(|reason| reason.clone());
        reason.ok().flatten().unwrap_or_else(|| "the lock of the database was abandoned".into())
    }

    /// Saves every city. `false` if some could not be saved in time: their journals will bring them back.
    pub async fn stop(&self) -> bool {
        let timeout = self.world.config.server.shutdown_timeout;
        tracing::info!(players = self.players.count(), "stopping");
        self.players.announce(Notice::ServerRestart { at: empire::now() });
        let saved = tokio::time::timeout(timeout, self.supervisor.stop()).await.is_ok();
        if !saved {
            tracing::error!(?timeout, "some cities were not saved in time");
        }
        self.stopping.send_replace(true);
        let deadline = Instant::now() + Duration::from_secs(2);
        while self.world.metrics().connections.get() > 0 && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        saved
    }
}

/// Keeps other servers away from this database. Without the lock there is no server.
async fn hold_lock(url: String, broken: watch::Sender<Option<String>>) -> Result<()> {
    let mut client = Some(take_lock(&url).await?);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let check = async {
                match &client {
                    Some(client) => Ok(client.batch_execute("select 1").await?),
                    None => anyhow::Ok(()),
                }
            };
            if matches!(tokio::time::timeout(Duration::from_secs(10), check).await, Ok(Ok(()))) {
                continue;
            }
            tracing::warn!("the lock of the database was lost, taking it again");
            drop(client.take());
            match take_lock(&url).await {
                Ok(again) => client = Some(again),
                Err(error) => {
                    broken.send_replace(Some(format!("{error:#}")));
                    return;
                }
            }
        }
    });
    Ok(())
}

async fn take_lock(url: &str) -> Result<tokio_postgres::Client> {
    let deadline = Instant::now() + LOCK_PATIENCE;
    let mut backoff = Backoff::default();
    loop {
        let attempt = async {
            let client = db::connect(url).await?;
            ensure!(db::lock_server(&client).await?, "another server is using this database");
            Ok(client)
        };
        match attempt.await {
            Ok(client) => return Ok(client),
            Err(error) if Instant::now() > deadline => return Err(error),
            Err(error) => tracing::info!(error = format!("{error:#}"), "waiting for the database"),
        }
        backoff.wait().await;
    }
}

/// Asks a worker which simulation it is.
pub async fn identify(config: &Config) -> Result<String> {
    let mut worker = Worker::spawn(&config.simulation, "identity")?;
    match worker.call(&Request::Identify, Duration::from_secs(60)).await.context("asking the worker who it is")? {
        Response::Identity { sim_build } => Ok(sim_build),
        _ => bail!("the worker does not know who it is: was it built from another version?"),
    }
}

async fn run_timer(world: Arc<World>, timer: &'static Timer, mut stopping: watch::Receiver<bool>) {
    let mut interval = tokio::time::interval(Duration::from_secs(1));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut backoff = Backoff::default();
    loop {
        tokio::select! {
            _ = interval.tick() => {}
            _ = stopping.wait_for(|stopping| *stopping) => return,
        }
        let run = async {
            let mut unit: Unit = world.empire.begin().await?;
            (timer.run)(&mut unit).await?;
            unit.commit().await
        };
        let result = AssertUnwindSafe(run).catch_unwind().await;
        match result.unwrap_or_else(|_| Err(anyhow::anyhow!("the rule panicked"))) {
            Ok(()) => backoff = Backoff::default(),
            Err(error) => {
                tracing::error!(timer = timer.name, error = format!("{error:#}"), "a timer failed");
                backoff.wait().await;
            }
        }
    }
}

async fn forget_old_replays(world: Arc<World>) {
    let mut interval = tokio::time::interval(Duration::from_secs(3600));
    loop {
        interval.tick().await;
        let days = world.config.simulation.replay_days as i32;
        let delete = async {
            let client = world.pool.get().await?;
            let sql = "delete from battle_replays where finished_at < now() - make_interval(days => $1)";
            anyhow::Ok(client.execute(sql, &[&days]).await?)
        };
        match delete.await {
            Ok(0) => {}
            Ok(count) => tracing::info!(count, "old replays removed"),
            Err(error) => tracing::warn!(error = format!("{error:#}"), "cannot remove old replays"),
        }
    }
}
