//! Which stages exist: wakes cities up, opens battles, starts again what failed, and stops everything at the end.
//!
//! It is an actor and never waits for a stage or for the database. Its state can always be rebuilt from the tables, which
//! is what [`scan`] does at the start, when notifications may have been lost, and from time to time.

use crate::db::Notification;
use crate::stage::journal::Denied;
use crate::stage::{self, ConnectionId, Ended, Outcome, StageMessage, StartReason, Status, Watcher};
use crate::world::World;
use anyhow::Result;
use claudius_protocol::{BattleId, CityId, CloseReason, RequestError, StreamKey};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

const SCAN_INTERVAL: Duration = Duration::from_secs(60);
const MAILBOX: usize = 1024;

/// Where a player is. Filled in by the supervisor, and again if the stage had to be started again meanwhile.
#[derive(Clone, Default)]
pub struct Seat(Arc<Mutex<Place>>);

#[derive(Default)]
struct Place {
    /// Changes whenever the player goes somewhere else.
    ticket: u64,
    stage: Option<mpsc::Sender<StageMessage>>,
    is_city: bool,
}

impl Place {
    fn leave(&mut self, connection: ConnectionId, reason: CloseReason) {
        self.ticket += 1;
        if let Some(stage) = self.stage.take() {
            post(&stage, StageMessage::Leave { connection, reason });
        }
    }
}

impl Seat {
    fn place(&self) -> MutexGuard<'_, Place> {
        self.0.lock().expect("no panics while locked")
    }

    /// Before asking to enter somewhere. Until then the player is nowhere.
    pub fn reserve(&self) -> u64 {
        let mut place = self.place();
        place.ticket += 1;
        place.stage = None;
        place.ticket
    }

    /// `false` if the player changed their mind meanwhile.
    fn assign(&self, ticket: u64, key: StreamKey, mailbox: &mpsc::Sender<StageMessage>) -> bool {
        let mut place = self.place();
        if place.ticket == ticket {
            place.stage = Some(mailbox.clone());
            place.is_city = matches!(key, StreamKey::City(_));
        }
        place.ticket == ticket
    }

    /// Hands a message to the stage without waiting. `false` if there is none, or it has too much to do.
    pub fn send(&self, message: StageMessage) -> bool {
        self.place().stage.as_ref().is_some_and(|stage| stage.try_send(message).is_ok())
    }

    /// The stage always hears about this, even if its mailbox is full.
    pub fn leave(&self, connection: ConnectionId) {
        self.place().leave(connection, CloseReason::Left);
    }

    /// The same for a player who does nothing. Battles do not last long, and there it can be on purpose.
    pub fn leave_idle(&self, connection: ConnectionId) {
        let mut place = self.place();
        if place.is_city {
            place.leave(connection, CloseReason::Idle);
        }
    }
}

fn post(mailbox: &mpsc::Sender<StageMessage>, message: StageMessage) {
    if let Err(mpsc::error::TrySendError::Full(message)) = mailbox.try_send(message) {
        let mailbox = mailbox.clone();
        tokio::spawn(async move { mailbox.send(message).await });
    }
}

enum Order {
    Enter { key: StreamKey, watcher: Watcher },
    Ended(Ended),
    Found(Found),
    Retry(StreamKey),
    Stop(oneshot::Sender<()>),
}

/// Work that the tables say is pending.
#[derive(Default)]
struct Found {
    battles: Vec<(BattleId, CityId)>,
    errands: Vec<CityId>,
    /// Cities that go on without their governor.
    resting: Vec<CityId>,
}

#[derive(Clone)]
pub struct Supervisor(mpsc::UnboundedSender<Order>);

impl Supervisor {
    pub fn start(world: Arc<World>, notifications: mpsc::UnboundedReceiver<Notification>) -> Supervisor {
        let (orders, orders_rx) = mpsc::unbounded_channel();
        let state = State {
            world,
            orders: orders.clone(),
            stages: HashMap::new(),
            waiting: VecDeque::new(),
            late: HashMap::new(),
            sieges: HashMap::new(),
            failed: HashSet::new(),
            stopping: None,
        };
        tokio::spawn(state.run(orders_rx, notifications));
        Supervisor(orders)
    }

    /// Whether the player may enter was checked before. The answer goes to the player, with the number in the watcher.
    pub fn enter(&self, key: StreamKey, watcher: Watcher) {
        let _ = self.0.send(Order::Enter { key, watcher });
    }

    /// Returns when every stage is saved.
    pub async fn stop(&self) {
        let (done, stopped) = oneshot::channel();
        let _ = self.0.send(Order::Stop(done));
        let _ = stopped.await;
    }
}

struct Handle {
    mailbox: mpsc::Sender<StageMessage>,
    status: Arc<Status>,
}

/// A city that cannot start until another one goes to sleep.
struct Waiting {
    city: CityId,
    reason: StartReason,
    /// Some other city is making room for it.
    asked: bool,
}

struct State {
    world: Arc<World>,
    orders: mpsc::UnboundedSender<Order>,
    stages: HashMap<StreamKey, Handle>,
    waiting: VecDeque<Waiting>,
    /// Players who want to enter a stage that is ending or cannot start yet.
    late: HashMap<StreamKey, Vec<Watcher>>,
    /// Battles that wait for their city to be saved.
    sieges: HashMap<CityId, BattleId>,
    failed: HashSet<StreamKey>,
    stopping: Option<oneshot::Sender<()>>,
}

impl State {
    async fn run(
        mut self,
        mut orders: mpsc::UnboundedReceiver<Order>,
        mut notifications: mpsc::UnboundedReceiver<Notification>,
    ) {
        let mut scans = tokio::time::interval(SCAN_INTERVAL);
        loop {
            tokio::select! {
                order = orders.recv() => match order {
                    Some(order) => self.on_order(order),
                    None => return,
                },
                Some(notification) = notifications.recv() => self.on_notification(notification),
                _ = scans.tick() => self.scan(),
            }
            self.world.metrics().stages_waiting.set(self.waiting.len() as i64);
            if self.stages.is_empty() {
                if let Some(done) = self.stopping.take() {
                    let _ = done.send(());
                    return;
                }
            }
        }
    }

    fn on_order(&mut self, order: Order) {
        match order {
            Order::Enter { key, watcher } => self.on_enter(key, watcher),
            Order::Ended(ended) => self.on_ended(ended),
            Order::Found(found) => {
                for (battle, city) in found.battles {
                    self.open_battle(battle, city);
                }
                for city in found.errands {
                    self.wake(city, StartReason::Errand);
                }
                for city in found.resting {
                    self.wake(city, StartReason::GoOn);
                }
            }
            Order::Retry(key) => {
                self.failed.remove(&key);
                self.scan();
            }
            Order::Stop(done) => {
                self.stopping = Some(done);
                self.waiting.clear();
                for watcher in self.late.drain().flat_map(|(_, watchers)| watchers) {
                    watcher.refuse(RequestError::Internal);
                }
                for stage in self.stages.values() {
                    post(&stage.mailbox, StageMessage::Shutdown);
                }
            }
        }
    }

    fn on_notification(&mut self, notification: Notification) {
        let Notification::Message { channel, payload } = notification else { return self.scan() };
        let numbers: Vec<i64> = payload.split(':').filter_map(|part| part.parse().ok()).collect();
        match (&channel[..], &numbers[..]) {
            ("inbox", &[kind, id, wake]) => {
                let key = crate::empire::stream_key(kind as i16, id);
                if let Some(stage) = self.stages.get(&key) {
                    stage.status.inbox.store(true, Ordering::Release);
                } else if let (StreamKey::City(city), 1) = (key, wake) {
                    self.wake(city, StartReason::Errand);
                }
            }
            ("battle", &[battle, city]) => self.open_battle(battle, city),
            _ => tracing::error!(channel, payload, "unknown notification"),
        }
    }

    /// Looks at the tables, for whatever was not announced.
    fn scan(&self) {
        if self.stopping.is_some() {
            return;
        }
        let (world, orders) = (self.world.clone(), self.orders.clone());
        tokio::spawn(async move {
            match scan(&world, None).await {
                Ok(found) => drop(orders.send(Order::Found(found))),
                Err(error) => tracing::warn!(error = format!("{error:#}"), "cannot look for pending work"),
            }
        });
    }

    fn on_enter(&mut self, key: StreamKey, watcher: Watcher) {
        if self.stopping.is_some() || self.failed.contains(&key) {
            return watcher.refuse(RequestError::Internal);
        }
        if let Some(stage) = self.stages.get(&key) {
            if !watcher.seat.assign(watcher.ticket, key, &stage.mailbox) {
                return watcher.refuse(RequestError::NotInCity);
            }
            match stage.mailbox.try_send(StageMessage::Join(watcher)) {
                Ok(()) => {}
                Err(mpsc::error::TrySendError::Closed(StageMessage::Join(watcher))) => {
                    self.late.entry(key).or_default().push(watcher);
                }
                Err(mpsc::error::TrySendError::Full(StageMessage::Join(watcher))) => {
                    watcher.refuse(RequestError::RateLimited);
                }
                Err(_) => unreachable!("it returns what it was given"),
            }
            return;
        }
        match key {
            StreamKey::City(city) => {
                self.late.entry(key).or_default().push(watcher);
                self.wake(city, StartReason::Player);
            }
            StreamKey::Battle(battle) if self.sieges.values().any(|&waiting| waiting == battle) => {
                self.late.entry(key).or_default().push(watcher);
            }
            StreamKey::Battle(_) => watcher.refuse(RequestError::NotFound),
        }
    }

    fn wake(&mut self, city: CityId, reason: StartReason) {
        let key = StreamKey::City(city);
        if self.stopping.is_some() || self.stages.contains_key(&key) || self.failed.contains(&key) {
            return;
        }
        if self.active_cities() < self.world.config.simulation.max_active_cities {
            return self.start(key, reason);
        }
        if reason == StartReason::GoOn {
            // when there is room again
            return;
        }
        let asked = self.waiting.iter().filter(|waiting| waiting.asked && waiting.city != city).count();
        // first those that only go on without their governor. For an errand, no other
        let resting = self.idle_cities(true);
        let others = self.idle_cities(false).filter(|_| reason == StartReason::Player);
        let idle = resting.chain(others).nth(asked);
        match (idle, reason) {
            (Some(stage), _) => post(&stage.mailbox, StageMessage::MakeRoom),
            (None, StartReason::Player) => {
                for watcher in self.late.remove(&key).unwrap_or_default() {
                    watcher.refuse(RequestError::LimitReached);
                }
                return;
            }
            _ => {}
        }
        let asked = idle.is_some();
        match self.waiting.iter_mut().find(|waiting| waiting.city == city) {
            Some(waiting) => {
                waiting.asked |= asked;
                if reason == StartReason::Player {
                    waiting.reason = reason;
                }
            }
            None => self.waiting.push_back(Waiting { city, reason, asked }),
        }
    }

    fn idle_cities(&self, resting: bool) -> impl Iterator<Item = &Handle> {
        let cities = self.stages.iter().filter(|(key, _)| matches!(key, StreamKey::City(_)));
        cities.map(|(_, stage)| stage).filter(move |stage| {
            stage.status.watchers.load(Ordering::Relaxed) == 0
                && stage.status.resting.load(Ordering::Relaxed) == resting
        })
    }

    fn active_cities(&self) -> usize {
        self.stages.keys().filter(|key| matches!(key, StreamKey::City(_))).count()
    }

    fn start(&mut self, key: StreamKey, reason: StartReason) {
        let (mailbox, mailbox_rx) = mpsc::channel(MAILBOX);
        let status = Arc::new(Status::default());
        let (world, orders) = (self.world.clone(), self.orders.clone());
        let stage = tokio::spawn(stage::run(world, key, reason, mailbox_rx, status.clone()));
        tokio::spawn(async move {
            let ended = stage.await.unwrap_or_else(|error| {
                tracing::error!(stage = ?key, %error, "a stage panicked");
                Ended { key, outcome: Outcome::Failed(error.to_string()), late: Vec::new() }
            });
            let _ = orders.send(Order::Ended(ended));
        });
        for watcher in self.late.remove(&key).unwrap_or_default() {
            if watcher.seat.assign(watcher.ticket, key, &mailbox) {
                post(&mailbox, StageMessage::Join(watcher));
            } else {
                watcher.refuse(RequestError::NotInCity);
            }
        }
        self.stages.insert(key, Handle { mailbox, status });
    }

    fn open_battle(&mut self, battle: BattleId, city: CityId) {
        let key = StreamKey::Battle(battle);
        if self.stopping.is_some() || self.stages.contains_key(&key) || self.failed.contains(&key) {
            return;
        }
        match self.stages.get(&StreamKey::City(city)) {
            Some(stage) => {
                if self.sieges.insert(city, battle) != Some(battle) {
                    post(&stage.mailbox, StageMessage::Freeze(battle));
                }
            }
            None => self.start(key, StartReason::Battle),
        }
    }

    fn on_ended(&mut self, ended: Ended) {
        let Ended { key, outcome, mut late } = ended;
        self.stages.remove(&key);
        late.extend(self.late.remove(&key).unwrap_or_default());
        let refuse = |late: Vec<Watcher>, error| late.into_iter().for_each(|watcher| watcher.refuse(error));

        if let Outcome::Failed(_) | Outcome::Fenced = outcome {
            self.failed.insert(key);
            let (orders, delay) = (self.orders.clone(), self.world.config.simulation.failed_retry);
            tokio::spawn(async move {
                tokio::time::sleep(delay).await;
                let _ = orders.send(Order::Retry(key));
            });
        }
        if self.stopping.is_some() {
            return refuse(late, RequestError::Internal);
        }
        match key {
            StreamKey::City(city) => {
                let siege = self.sieges.remove(&city);
                let besieged = siege.is_some() || matches!(outcome, Outcome::Denied(Denied::Besieged(_)));
                match outcome {
                    _ if besieged => refuse(late, RequestError::Besieged),
                    Outcome::Denied(_) => refuse(late, RequestError::NotFound),
                    Outcome::Failed(_) | Outcome::Fenced => refuse(late, RequestError::Internal),
                    _ if !late.is_empty() => {
                        self.late.insert(key, late);
                        self.wake(city, StartReason::Player);
                    }
                    _ => self.check_errands(city),
                }
                match (siege, self.failed.contains(&key)) {
                    (Some(battle), false) => self.start(StreamKey::Battle(battle), StartReason::Battle),
                    // tried again together with its city
                    (Some(battle), true) => {
                        let late = self.late.remove(&StreamKey::Battle(battle)).unwrap_or_default();
                        refuse(late, RequestError::Internal);
                    }
                    _ => {}
                }
            }
            StreamKey::Battle(battle) => match outcome {
                Outcome::Denied(Denied::CityNotClosed(city)) => {
                    self.late.insert(key, late);
                    self.close_city_for(battle, city);
                }
                Outcome::Failed(_) | Outcome::Fenced => refuse(late, RequestError::Internal),
                _ => {
                    refuse(late, RequestError::NotFound);
                    self.scan();
                }
            },
        }
        while self.active_cities() < self.world.config.simulation.max_active_cities {
            let Some(Waiting { city, reason, .. }) = self.waiting.pop_front() else { break };
            self.wake(city, reason);
        }
        if self.waiting.is_empty() && self.active_cities() + 1 == self.world.config.simulation.max_active_cities {
            // maybe for one that had to make room
            self.scan();
        }
    }

    /// The server crashed before the city was saved for its battle.
    fn close_city_for(&mut self, battle: BattleId, city: CityId) {
        let key = StreamKey::City(city);
        if self.failed.contains(&key) {
            for watcher in self.late.remove(&StreamKey::Battle(battle)).unwrap_or_default() {
                watcher.refuse(RequestError::Internal);
            }
            return;
        }
        self.sieges.insert(city, battle);
        if !self.stages.contains_key(&key) {
            self.start(key, StartReason::Freeze(battle));
        }
    }

    /// Its last seconds may have crossed with a notification.
    fn check_errands(&self, city: CityId) {
        let (world, orders) = (self.world.clone(), self.orders.clone());
        tokio::spawn(async move {
            match scan(&world, Some(city)).await {
                Ok(found) => drop(orders.send(Order::Found(found))),
                Err(error) => tracing::warn!(city, error = format!("{error:#}"), "cannot look for pending work"),
            }
        });
    }
}

async fn scan(world: &World, only: Option<CityId>) -> Result<Found> {
    let client = world.pool.get().await?;
    let mut found = Found::default();
    if only.is_none() {
        let sql = "delete from inbox i where kind = 1
                   and not exists (select 1 from stages s where s.kind = 1 and s.id = i.stage)";
        client.execute(sql, &[]).await?;
        let rows = client.query("select id, city from stages where kind = 1 order by id", &[]).await?;
        found.battles = rows.iter().map(|row| (row.get(0), row.get(1))).collect();
        // those that a governor left a moment ago first
        let sql = "select id from cities where battle is null and neighbour = 0 and $1::float8 > 0
                   and (governor_present or governor_left > now() - make_interval(secs => $1))
                   order by governor_present desc, governor_left desc, id";
        let absence_time = world.config.simulation.absence_time.as_secs_f64();
        found.resting = client.query(sql, &[&absence_time]).await?.iter().map(|row| row.get(0)).collect();
    }
    // inputs that must not wait, and inputs that were applied but whose effects were lost in a crash
    let sql = "select c.id from cities c where c.battle is null and ($1::bigint is null or c.id = $1) and (
                   exists (select 1 from inbox i where i.kind = 0 and i.stage = c.id and i.wake)
                   or exists (
                       select 1 from journal j where j.kind = 0 and j.stage = c.id and not j.quarantined
                       and j.tick > (select max(tick) from snapshots s where s.kind = 0 and s.stage = c.id)))
               order by c.id";
    found.errands = client.query(sql, &[&only]).await?.iter().map(|row| row.get(0)).collect();
    Ok(found)
}
