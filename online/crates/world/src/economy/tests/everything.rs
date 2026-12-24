//! Some cities, thousands of random things, crashes in the middle of them, and at the end not a load nor a denarius missing.
//!
//! `CLAUDIUS_FUZZ_SEED` repeats one run and `CLAUDIUS_FUZZ_STEPS` makes it longer.

use super::scene::{self, Scene};
use crate::economy::{self, config, goods, Stock};
use crate::empire::{Outgoing, Unit};
use claudius_protocol::kinds::*;
use claudius_protocol::{
    ref_args, ref_from_args, AccountId, CityId, ClientMessage, LastTrade, Notice, Order, OrderId, Outside, Resource,
    RomeQuota, RomeUsed, RuleLimits, RuleRequest, RuleStatus, RuleUpdate, Shipment, ShipmentId, Side, SimEvent,
    SimInput, SocietyNotice, SocietyUpdate, StreamKey, TradeRule, Tribute, TributeId, WorldUpdate,
};
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::time::Duration;

/// Few, so that the orders meet: wheat, iron, marble, oil.
const TRADED: [Resource; 4] = [1, 10, 11, 17];
const LAND: [Resource; 3] = [1, 10, 11];
const CITIES: usize = 8;

/// What the simulation does with what the empire asks, without its city.
struct City {
    id: CityId,
    owner: AccountId,
    treasury: i64,
    stored: BTreeMap<Resource, i64>,
    /// Of each resource.
    capacity: i64,
    asleep: bool,
    besieged: bool,
    tributes: BTreeMap<Resource, (TributeId, i32)>,
    refs: HashSet<i64>,
    /// What the empire has not heard yet, in order.
    events: VecDeque<SimEvent>,
    tick: u32,
}

impl City {
    fn tell(&mut self, kind: u16, args: &[i32]) {
        self.tick += 1;
        self.events.push_back(SimEvent { tick: self.tick, seq: 0, kind, args: args.into() });
    }

    fn apply(&mut self, input: &SimInput, random: &mut StdRng) {
        let args = &input.args;
        let reference = ref_from_args(args[0], args[1]);
        if input.kind != SYS_TRIBUTE {
            assert!(self.refs.insert(reference), "the reference {reference} came twice");
            let amount = if args.len() == 3 { args[2] } else { args[3] };
            assert!((1..=1_000_000).contains(&amount), "the simulation refuses {input:?}");
        }
        match input.kind {
            SYS_TREASURY_CREDIT => self.treasury += i64::from(args[2]),
            SYS_TREASURY_DEBIT => {
                let taken = if self.treasury >= args[2].into() { args[2] } else { 0 };
                self.treasury -= i64::from(taken);
                self.tell(EVT_TREASURY_DEBITED, &[args[0], args[1], args[2], taken]);
            }
            SYS_EXPORT => {
                let stored = self.stored.entry(args[2] as Resource).or_default();
                let taken = (*stored).min(args[3].into()) as i32;
                *stored -= i64::from(taken);
                self.tell(EVT_EXPORTED, &[args[0], args[1], args[2], args[3], taken]);
            }
            SYS_IMPORT => {
                let stored = self.stored.entry(args[2] as Resource).or_default();
                let mut room = (self.capacity - *stored).clamp(0, args[3].into()) as i32;
                // the free places of the warehouses may be of other goods
                if room > 0 && random.random_ratio(1, 4) {
                    room = random.random_range(0..=room);
                }
                *stored += i64::from(room);
                self.tell(EVT_IMPORTED, &[args[0], args[1], args[2], args[3], room]);
            }
            SYS_TRIBUTE => {
                let resource = args[2] as Resource;
                if args[3] > 0 {
                    self.tributes.insert(resource, (reference, args[3]));
                } else if self.tributes.get(&resource).is_some_and(|(id, _)| *id == reference) {
                    self.tributes.remove(&resource);
                }
            }
            other => panic!("the economy does not send {other:x}"),
        }
    }

    /// The land gives some loads, and the winner of the last war gets his part at the source.
    fn produce(&mut self, resource: Resource, loads: i32) {
        let mut kept = loads;
        if let Some(&(id, percent)) = self.tributes.get(&resource) {
            let taken = loads * percent / 100;
            kept -= taken;
            if taken > 0 {
                let [low, high] = ref_args(id);
                self.tell(EVT_TRIBUTE, &[low, high, resource.into(), taken]);
            }
        }
        *self.stored.entry(resource).or_default() += i64::from(kept);
    }
}

/// What a player knows from the updates.
#[derive(Clone, Debug, Default, PartialEq)]
struct View {
    orders: BTreeMap<OrderId, Order>,
    escrow: BTreeMap<CityId, i64>,
    shipments: BTreeMap<ShipmentId, Shipment>,
    rome: BTreeMap<Resource, RomeQuota>,
    rome_used: BTreeMap<(CityId, Resource), RomeUsed>,
    tributes: BTreeMap<TributeId, Tribute>,
    last_trades: BTreeMap<Resource, LastTrade>,
    outside: BTreeMap<(CityId, Resource), Outside>,
    outside_of: BTreeMap<CityId, i32>,
    /// Without the sums of the last hour: nobody is told when that hour is over.
    rules: BTreeMap<(CityId, Resource), RuleStatus>,
    limits: BTreeMap<CityId, RuleLimits>,
    /// Orders of his rules in the market.
    by_rule: BTreeSet<OrderId>,
}

impl View {
    fn apply(&mut self, update: &WorldUpdate) {
        match update.clone() {
            WorldUpdate::Order(order) => drop(self.orders.insert(order.id, order)),
            WorldUpdate::OrderGone(id) => {
                self.orders.remove(&id).unwrap_or_else(|| panic!("nobody told about the order {id}"));
                self.by_rule.remove(&id);
            }
            WorldUpdate::Escrow { city, denarii: 0 } => drop(self.escrow.remove(&city)),
            WorldUpdate::Escrow { city, denarii } => drop(self.escrow.insert(city, denarii)),
            WorldUpdate::Shipment(shipment) => drop(self.shipments.insert(shipment.id, shipment)),
            WorldUpdate::ShipmentGone(id) => {
                self.shipments.remove(&id).unwrap_or_else(|| panic!("nobody told about the shipment {id}"));
            }
            WorldUpdate::Rome(quota) => {
                self.rome_used.retain(|_, used| used.resource != quota.resource || used.renews == quota.renews);
                self.rome.insert(quota.resource, quota);
            }
            WorldUpdate::RomeUsed(used) => drop(self.rome_used.insert((used.city, used.resource), used)),
            WorldUpdate::Tribute(tribute) => drop(self.tributes.insert(tribute.id, tribute)),
            WorldUpdate::TributeGone(id) => {
                self.tributes.remove(&id).unwrap_or_else(|| panic!("nobody told about the tribute {id}"));
            }
            WorldUpdate::LastTrade(last) => drop(self.last_trades.insert(last.resource, last)),
            WorldUpdate::Outside(outside) => match outside.loads {
                0 => drop(self.outside.remove(&(outside.city, outside.resource))),
                _ => drop(self.outside.insert((outside.city, outside.resource), outside)),
            },
            WorldUpdate::OutsideTotal { city, loads: 0 } => drop(self.outside_of.remove(&city)),
            WorldUpdate::OutsideTotal { city, loads } => drop(self.outside_of.insert(city, loads)),
            WorldUpdate::TradeRules(RuleUpdate::Rule(rule)) => {
                let rule = RuleStatus { loads: 0, denarii: 0, ..rule };
                self.rules.insert((rule.city, rule.rule.resource), rule);
            }
            WorldUpdate::TradeRules(RuleUpdate::Gone { city, resource }) => {
                self.rules.remove(&(city, resource)).expect("nobody told about the rule");
            }
            WorldUpdate::TradeRules(RuleUpdate::Limits(limits)) => {
                self.limits.insert(limits.city, RuleLimits { spent: 0, ..limits });
            }
            WorldUpdate::TradeRules(RuleUpdate::Order(id)) => {
                assert!(self.orders.contains_key(&id), "the order {id} of a rule comes from nowhere");
                self.by_rule.insert(id);
            }
            // what a player has given today, see src/society/tests
            WorldUpdate::Society(SocietyUpdate::GoodsSent { .. }) => {}
            other => panic!("the economy does not publish {other:?}"),
        }
    }
}

#[derive(Debug, Default)]
struct Count {
    requests: u32,
    refused: u32,
    trades: u32,
    failed: u32,
    crashes: u32,
    repeated: u32,
    wars: u32,
    blockades: u32,
    /// Trades when a port was open again.
    late_trades: u32,
    captured: i64,
    held: u32,
    /// That left, and that arrived.
    gifts: [u32; 2],
    /// Months in which the rules of a city did something, orders of rules that entered the market, and what they traded.
    rules: u32,
    lots: u32,
    ruled: i64,
    /// Loads that waited outside: those that were lost, those of a siege, and those that the winner could carry.
    spoiled: i32,
    sacked: [i32; 2],
}

struct World {
    scene: Scene,
    random: StdRng,
    cities: Vec<City>,
    views: HashMap<AccountId, View>,
    /// Loads and denarii that came from nowhere: those of the beginning, and those that the land gave.
    given: BTreeMap<(CityId, Resource), i64>,
    is_coastal: HashMap<CityId, bool>,
    /// Closed ports.
    closed: BTreeSet<CityId>,
    /// Of every tribute that there ever was.
    collectors: HashMap<TributeId, CityId>,
    count: Count,
}

enum End {
    Commit,
    Crash,
}

impl World {
    async fn new(seed: u64) -> World {
        let scene = Scene::new().await;
        let mut random = StdRng::seed_from_u64(seed);
        let mut cities = Vec::new();
        let mut coasts = HashMap::new();
        for index in 0..CITIES {
            let position = (random.random_range(0..=1000), random.random_range(0..=1000));
            // with few ports there would be nothing to close, and without any other city no trade by land
            let is_coastal = index > 0 && random.random_ratio(3, 4);
            let (mut owner, mut id) = (0, 0);
            if index < CITIES - 2 {
                (owner, id) = scene.city(&format!("City {index}"), position, is_coastal).await;
            } else {
                // two players have two cities
                owner = cities.get(index - 2).map_or(owner, |city: &City| city.owner);
                let unit = scene.unit().await;
                let name = format!("City {index}");
                let slot = crate::testing::add_slot(&unit, &name, position, is_coastal).await.unwrap();
                id = crate::testing::add_city_on(&unit, owner, &name, slot).await.unwrap().max(id);
                unit.commit().await.unwrap();
            }
            coasts.insert(id, is_coastal);
            cities.push(City {
                id,
                owner,
                treasury: random.random_range(0..40_000),
                stored: TRADED.iter().map(|&resource| (resource, random.random_range(0..400))).collect(),
                capacity: random.random_range(50..600),
                asleep: false,
                besieged: false,
                tributes: BTreeMap::new(),
                refs: HashSet::new(),
                events: VecDeque::new(),
                tick: 0,
            });
        }
        let mut given = BTreeMap::new();
        // everybody knows this about his cities since he connected
        let mut views: HashMap<AccountId, View> = cities.iter().map(|city| (city.owner, View::default())).collect();
        let unit = scene.unit().await;
        for (&account, view) in &mut views {
            economy::snapshot(&unit, account).await.unwrap().iter().for_each(|update| view.apply(update));
        }
        drop(unit);
        for city in &cities {
            given.insert((city.id, goods::DENARII), city.treasury);
            given.extend(city.stored.iter().map(|(resource, loads)| ((city.id, *resource), *loads)));
        }
        World {
            scene,
            random,
            cities,
            views,
            given,
            is_coastal: coasts,
            closed: BTreeSet::new(),
            collectors: HashMap::new(),
            count: Count::default(),
        }
    }

    fn any_city(&mut self) -> usize {
        self.random.random_range(0..self.cities.len())
    }

    /// Whether the server crashes during the next unit.
    fn fate(&mut self) -> End {
        if self.random.random_ratio(1, 12) {
            self.count.crashes += 1;
            End::Crash
        } else {
            End::Commit
        }
    }

    /// Runs one unit up to its end, or lets it fall somewhere in the middle.
    async fn unit<T>(&mut self, end: &End, work: impl AsyncFnOnce(&mut Unit) -> anyhow::Result<T>) -> Option<T> {
        let mut unit = self.scene.unit().await;
        match end {
            End::Commit => {
                let result = work(&mut unit).await.unwrap();
                unit.commit().await.unwrap();
                Some(result)
            }
            End::Crash => {
                let limit = Duration::from_micros(self.random.random_range(0..20_000));
                let _ = tokio::time::timeout(limit, work(&mut unit)).await;
                None
            }
        }
    }

    /// Gives to every player what was sent since the last time.
    fn listen(&mut self) -> Vec<(AccountId, Notice)> {
        let mut notices = Vec::new();
        for outgoing in self.scene.outgoing() {
            match outgoing {
                Outgoing::World(update) => {
                    if let WorldUpdate::Tribute(tribute) = &update {
                        self.collectors.insert(tribute.id, tribute.to);
                    }
                    self.views.values_mut().for_each(|view| view.apply(&update));
                }
                Outgoing::Private(account, update) => self.views.get_mut(&account).unwrap().apply(&update),
                Outgoing::Notice(account, notice) => {
                    match notice {
                        Notice::TradeDone { .. } => self.count.trades += 1,
                        Notice::TradeFailed { .. } => self.count.failed += 1,
                        Notice::CargoHeld { port, held, captured, .. } => {
                            assert!(self.closed.contains(&port), "{notice:?} in an open port");
                            assert!(held >= 0 && captured >= 0 && held + captured > 0, "{notice:?}");
                            self.count.held += 1;
                        }
                        Notice::CargoLost { lost, left, .. } => {
                            assert!(lost > 0 && left >= 0, "{notice:?}");
                            self.count.spoiled += lost;
                        }
                        Notice::CargoSacked { lost, taken, .. } => {
                            assert!(lost > 0 && (0..=lost).contains(&taken), "{notice:?}");
                            self.count.sacked[0] += lost;
                            self.count.sacked[1] += taken;
                        }
                        Notice::Society(SocietyNotice::GoodsLeft { .. }) => self.count.gifts[0] += 1,
                        Notice::Society(SocietyNotice::GoodsArrived { .. }) => self.count.gifts[1] += 1,
                        _ => {}
                    }
                    notices.push((account, notice));
                }
                Outgoing::Chat(line) => panic!("nobody said {line:?}"),
                Outgoing::Unknown => panic!("the connection broke"),
            }
        }
        notices
    }

    async fn request(&mut self) {
        let index = self.any_city();
        let (city, mut account) = (self.cities[index].id, self.cities[index].owner);
        if self.random.random_ratio(1, 30) {
            let other = self.any_city();
            account = self.cities[other].owner;
        }
        let side = if self.random.random() { Side::Sell } else { Side::Buy };
        let mut resource = TRADED[self.random.random_range(0..TRADED.len())];
        if self.random.random_ratio(1, 40) {
            resource = self.random.random();
        }
        let price = goods::find(resource).map_or(10, |good| good.price);
        let message = match self.random.random_range(0..13) {
            10.. => {
                let unit_price = price * self.random.random_range(60..=140) / 100;
                let rule = TradeRule { resource, side, unit_price, amount: self.random.random_range(0..150) };
                let what = match self.random.random_range(0..12) {
                    0 => RuleRequest::Remove { city, resource },
                    1..=2 => {
                        let (budget, is_paused) = (self.random.random_range(0..20_000), self.random.random_ratio(1, 3));
                        RuleRequest::Limit { city, budget, is_paused }
                    }
                    _ => RuleRequest::Set { city, rule },
                };
                ClientMessage::TradeRules { request: 1, what }
            }
            0..6 => ClientMessage::PlaceOrder {
                request: 1,
                city,
                side,
                resource,
                quantity: self.random.random_range(0..=60),
                unit_price: match self.random.random_range(0..12) {
                    // more than Rome asks: whoever wins a siege knows what that means
                    0 => price * 5,
                    _ => price * self.random.random_range(70..=130) / 100,
                },
            },
            6..8 => {
                let is_mine = |city: CityId| self.cities.iter().any(|known| known.id == city && known.owner == account);
                let any = self.random.random_ratio(1, 10);
                let seen = self.views[&account].orders.values();
                let orders: Vec<OrderId> =
                    seen.filter(|order| any || is_mine(order.city)).map(|order| order.id).collect();
                let order = match orders.len() {
                    0 => 1,
                    count => orders[self.random.random_range(0..count)],
                };
                ClientMessage::CancelOrder { request: 1, order }
            }
            _ => {
                let quantity = self.random.random_range(0..=if resource == 1 { 60 } else { 5 });
                ClientMessage::TradeWithRome { request: 1, city, side, resource, quantity }
            }
        };
        self.count.requests += 1;
        // as the server does: a refusal drops the unit
        let end = self.fate();
        let mut unit = self.scene.unit().await;
        match economy::handle_request(&mut unit, account, &message).await.unwrap() {
            Ok(_) if matches!(end, End::Commit) => unit.commit().await.unwrap(),
            Ok(_) => {}
            Err(_) => self.count.refused += 1,
        }
    }

    /// A month ends in a city: it says what it has, after everything that happened before.
    async fn month(&mut self, index: usize) {
        while !self.cities[index].events.is_empty() {
            self.hear(index).await;
        }
        self.listen();
        let city = &self.cities[index];
        let (id, owner) = (city.id, city.owner);
        if city.asleep {
            return;
        }
        let mut stored = vec![0; 22];
        for (&resource, &loads) in &city.stored {
            stored[usize::from(resource)] = loads as i32;
        }
        let stock = Stock { treasury: city.treasury as i32, stored };
        let asked = "select coalesce(max(id), 0) from orders";
        let last: OrderId = self.scene.client.query_one(asked, &[]).await.unwrap().get(0);
        let end = self.fate();
        let known = self.unit(&end, async |unit: &mut Unit| economy::follow_rules(unit, id, &stock, &[]).await).await;
        let Some(known) = known else { return assert_eq!(self.listen(), [], "nothing was committed") };
        let notices = self.listen();
        // another city of the same governor may have ordered it by hand
        let is_noise = |notice: &Notice| matches!(notice, Notice::TradeDone { city, .. } if *city == id);
        assert!(!notices.iter().any(|(_, notice)| is_noise(notice)), "a rule makes noise: {notices:?}");
        for update in known {
            if let RuleUpdate::Rule(status) = update {
                self.count.ruled += i64::from(status.loads);
            }
        }
        // it only asked for what the city can give, and what it may spend
        let sql = "select o.is_sell, o.resource, o.remaining, r.amount,
                       (select coalesce(sum(amount), 0) from crossings c
                        where c.city = $1 and c.resource = o.resource and c.purpose <> 2)::bigint,
                       (select coalesce(sum(quantity), 0) from shipments s
                        where s.destination = $1 and s.resource = o.resource)::bigint
                           + (select coalesce(sum(remaining), 0) from orders b
                              where b.city = $1 and b.resource = o.resource and not b.is_sell and not b.is_cancelled
                                  and b.unit_price >= r.unit_price)
                   from orders o join trade_rules r on r.city = o.city and r.resource = o.resource
                   where o.city = $1 and o.id > $2 and o.by_rule and not o.is_open and not o.is_cancelled";
        let rows = self.scene.client.query(sql, &[&id, &last]).await.unwrap();
        self.count.rules += u32::from(!rows.is_empty());
        let mut buys = false;
        for row in &rows {
            let (resource, quantity, amount): (i16, i32, i32) = (row.get(1), row.get(2), row.get(3));
            let (leaving, coming): (i64, i64) = (row.get(4), row.get(5));
            let inside = i64::from(stock.stored[resource as usize]) - leaving;
            if row.get(0) {
                assert!(inside >= amount.into(), "it sells what it keeps: {quantity} of {resource}");
            } else {
                buys = true;
                assert!(inside + coming <= amount.into(), "it buys too much: {quantity} of {resource}");
            }
        }
        if buys {
            let sql = "select (select coalesce(sum(amount), 0) from crossings
                               where city = $1 and resource = 0 and purpose <> 2)::bigint,
                           (select coalesce(sum(denarii), 0) from trade_rule_deals
                            where city = $1 and not is_sell and at > $2)::bigint
                               + (select coalesce(sum(remaining::bigint * unit_price), 0) from orders
                                  where city = $1 and by_rule and not is_sell and not is_cancelled)::bigint";
            let row = self.scene.client.query_one(sql, &[&id, &(self.scene.now - 3_600_000)]).await.unwrap();
            let (owed, spent): (i64, i64) = (row.get(0), row.get(1));
            assert!(owed + i64::from(config().rules.treasury) <= stock.treasury.into(), "a rule makes debts");
            assert!(spent <= self.views[&owner].limits[&id].budget.into(), "a rule spends too much");
        }
    }

    /// Somebody helps somebody else.
    async fn give(&mut self) {
        let (from, to) = (self.any_city(), self.any_city());
        let (account, from, to) = (self.cities[from].owner, self.cities[from].id, self.cities[to].id);
        let resource = TRADED[self.random.random_range(0..TRADED.len())];
        let quantity = self.random.random_range(1..=30);
        let end = self.fate();
        let mut unit = self.scene.unit().await;
        let is_given = economy::send_gift(&mut unit, account, from, to, resource, quantity).await.unwrap().is_ok();
        if is_given && matches!(end, End::Commit) {
            unit.commit().await.unwrap();
        }
    }

    /// The city does what it was asked since the last time.
    async fn simulate(&mut self, index: usize) {
        let City { id, besieged, asleep, .. } = self.cities[index];
        if besieged {
            return;
        }
        let unit = self.scene.unit().await;
        let sql = "select 1 from inbox where kind = 0 and stage = $1 and wake limit 1";
        let is_called = !unit.db().query(sql, &[&id]).await.unwrap().is_empty();
        if asleep && !is_called {
            return;
        }
        let inputs = crate::testing::take_inbox(&unit, StreamKey::City(id)).await.unwrap();
        unit.commit().await.unwrap();
        let city = &mut self.cities[index];
        for input in &inputs {
            city.apply(input, &mut self.random);
        }
        if self.random.random_ratio(1, 2) {
            let resource = LAND[self.random.random_range(0..LAND.len())];
            let loads = self.random.random_range(1..40);
            city.produce(resource, loads);
            *self.given.entry((id, resource)).or_default() += i64::from(loads);
        }
        if self.random.random_ratio(1, 3) {
            // taxes and wages. Not even the simulation takes denarii that a city does not have
            let denarii = self.random.random_range(-200..600).max(-city.treasury);
            city.treasury += denarii;
            *self.given.entry((id, goods::DENARII)).or_default() += denarii;
        }
    }

    /// The empire hears one event of a city. After a crash it hears it again.
    async fn hear(&mut self, index: usize) {
        let id = self.cities[index].id;
        let Some(event) = self.cities[index].events.front().cloned() else { return };
        let end = self.fate();
        let mut book = self.book();
        let ruled: BTreeSet<OrderId> = self.views.values().flat_map(|view| view.by_rule.iter().copied()).collect();
        let incoming = self.incoming(id, &event, &mut book).await;
        let rome = self.rome_after(&event).await;
        if self.unit(&end, async |unit: &mut Unit| economy::on_event(unit, id, &event).await).await.is_none() {
            assert_eq!(self.listen(), [], "nothing was committed");
            return;
        }
        self.cities[index].events.pop_front();
        let notices = self.listen();
        if let Some(incoming) = incoming {
            self.count.lots += u32::from(incoming.1);
            self.check_trades(book, incoming, &ruled, &notices);
        }
        if let Some(expected) = rome {
            let seen = self.views.values().map(|view| &view.rome[&expected.resource]);
            seen.for_each(|quota| assert_eq!(quota, &expected, "after {event:?}"));
        }
        if event.kind == EVT_TRIBUTE {
            // even if somebody else collects it now
            let collector = self.collectors[&ref_from_args(event.args[0], event.args[1])];
            let sql =
                "select to_city, amount from ledger_entries where operation like 'tribute%' order by id desc limit 1";
            let row = self.scene.client.query_one(sql, &[]).await.unwrap();
            assert_eq!((row.get(0), row.get(1)), (collector, i64::from(event.args[3])), "{event:?}");
        }
        if self.random.random_ratio(1, 10) {
            self.count.repeated += 1;
            self.unit(&End::Commit, async |unit: &mut Unit| economy::on_event(unit, id, &event).await).await;
            assert_eq!(self.scene.outgoing(), [], "an old event changed something: {event:?}");
        }
    }

    /// The market as everybody sees it.
    fn book(&self) -> BTreeMap<OrderId, Order> {
        let (_, first) = self.views.iter().next().unwrap();
        let is_public = |id: &OrderId| self.views.values().all(|view| view.orders.contains_key(id));
        first.orders.iter().filter(|(id, _)| is_public(id)).map(|(id, order)| (*id, order.clone())).collect()
    }

    /// The order that enters the market with this event, if any, and whether it is of a rule. In that case it takes with it
    /// what the rule had there.
    async fn incoming(
        &self,
        city: CityId,
        event: &SimEvent,
        book: &mut BTreeMap<OrderId, Order>,
    ) -> Option<(Order, bool)> {
        let given = match event.kind {
            EVT_TREASURY_DEBITED => event.args[3],
            EVT_EXPORTED => event.args[4],
            _ => return None,
        };
        let sql = "select o.id, o.by_rule, o.is_sell, o.resource, o.remaining, o.unit_price
                   from crossings c join orders o on o.id = c.subject
                   where c.ref = $1 and c.purpose = 0 and not o.is_cancelled";
        let reference = ref_from_args(event.args[0], event.args[1]);
        let row = self.scene.client.query_opt(sql, &[&reference]).await.unwrap()?;
        let (id, by_rule): (OrderId, bool) = (row.get(0), row.get(1));
        let owner = self.cities.iter().find(|known| known.id == city)?.owner;
        let side = if row.get(2) { Side::Sell } else { Side::Buy };
        let resource = row.get::<_, i16>(3) as Resource;
        let mut order = Order { id, city, side, resource, remaining: row.get(4), unit_price: row.get(5) };
        assert_eq!(self.views[&owner].orders.get(&id), (!by_rule).then_some(&order), "who knows about it");
        if side == Side::Sell {
            order.remaining = given;
        }
        if given == 0 {
            return None;
        }
        if by_rule {
            let known = &self.views[&owner].by_rule;
            let lot = book
                .values()
                .find(|lot| (lot.city, lot.side, lot.resource) == (city, side, resource) && known.contains(&lot.id));
            if let Some(lot) = lot.map(|lot| lot.id).and_then(|id| book.remove(&id)) {
                assert_eq!(lot.unit_price, order.unit_price);
                order.remaining += lot.remaining;
            }
        }
        Some((order, by_rule))
    }

    /// What Rome has left after the answer of a city: what it did not trade is free again, but only in the same period.
    async fn rome_after(&self, event: &SimEvent) -> Option<RomeQuota> {
        if !matches!(event.kind, EVT_TREASURY_DEBITED | EVT_EXPORTED) {
            return None;
        }
        let sql = "select t.is_sell, t.resource, t.quantity, t.unit_price, t.renews
                   from crossings c join rome_trades t on t.id = c.subject where c.ref = $1 and c.purpose = 1";
        let reference = ref_from_args(event.args[0], event.args[1]);
        let row = self.scene.client.query_opt(sql, &[&reference]).await.unwrap()?;
        let (is_sell, resource): (bool, i16) = (row.get(0), row.get(1));
        let (quantity, unit_price): (i32, i32) = (row.get(2), row.get(3));
        let unsold = quantity - event.args.last().unwrap() / if is_sell { 1 } else { unit_price };
        let mut quota = self.views.values().next().unwrap().rome[&(resource as Resource)].clone();
        if quota.renews == row.get::<_, i64>(4) {
            *(if is_sell { &mut quota.buys_left } else { &mut quota.sells_left }) += unsold;
        }
        Some(quota)
    }

    /// Two coasts trade by sea, and then both ports have to be open.
    fn can_trade(&self, one: CityId, other: CityId) -> bool {
        let is_by_sea = self.is_coastal[&one] && self.is_coastal[&other];
        !is_by_sea || !(self.closed.contains(&one) || self.closed.contains(&other))
    }

    /// The same rules, load by load and without any cleverness.
    fn check_trades(
        &self,
        mut book: BTreeMap<OrderId, Order>,
        (mut incoming, by_rule): (Order, bool),
        ruled: &BTreeSet<OrderId>,
        notices: &[(AccountId, Notice)],
    ) {
        let mut expected: BTreeMap<(CityId, bool, i32), i32> = BTreeMap::new();
        while incoming.remaining > 0 {
            let is_buy = incoming.side == Side::Buy;
            let limit = incoming.unit_price;
            let acceptable = |order: &&Order| {
                let is_good = if is_buy { order.unit_price <= limit } else { order.unit_price >= limit };
                order.resource == incoming.resource
                    && order.side != incoming.side
                    && order.city != incoming.city
                    && is_good
                    && self.can_trade(order.city, incoming.city)
            };
            let rank = |order: &&Order| (if is_buy { order.unit_price } else { -order.unit_price }, order.id);
            let Some(best) = book.values().filter(acceptable).min_by_key(rank).cloned() else { break };
            incoming.remaining -= 1;
            // nobody hears what a rule does
            if !ruled.contains(&best.id) {
                *expected.entry((best.city, !is_buy, best.unit_price)).or_default() += 1;
            }
            if !by_rule {
                *expected.entry((incoming.city, is_buy, best.unit_price)).or_default() += 1;
            }
            let left = book.get_mut(&best.id).unwrap();
            left.remaining -= 1;
            if left.remaining == 0 {
                book.remove(&best.id);
            }
        }
        if by_rule {
            incoming.remaining = incoming.remaining.min(config().rules.lot);
        }
        if incoming.remaining > 0 {
            book.insert(incoming.id, incoming.clone());
        }
        assert_eq!(self.book(), book, "after {incoming:?}");
        let mut told = BTreeMap::new();
        for (account, notice) in notices {
            let &Notice::TradeDone { city, side, resource, quantity, unit_price } = notice else { continue };
            assert_eq!(resource, incoming.resource);
            assert!(self.cities.iter().any(|known| known.id == city && known.owner == *account));
            assert_eq!(told.insert((city, side == Side::Buy, unit_price), quantity), None, "told twice");
        }
        assert_eq!(told, expected, "after {incoming:?}");
    }

    async fn war(&mut self) {
        let (mut from, to) = (self.any_city(), self.any_city());
        // sieges are short
        if let Some(besieged) = self.cities.iter().position(|city| city.besieged) {
            from = besieged;
        }
        if from == to {
            return;
        }
        self.count.wars += 1;
        let (loser, winner) = (self.cities[from].id, self.cities[to].id);
        let is_over = self.cities[from].besieged;
        if !is_over {
            let sql = "update cities set battle = 1 where id = $1";
            self.scene.client.execute(sql, &[&loser]).await.unwrap();
            self.cities[from].besieged = true;
            return;
        }
        let end = self.fate();
        let is_defeat = self.random.random_ratio(3, 4);
        let resource = LAND[self.random.random_range(0..LAND.len())];
        let mut loot: Vec<(Resource, i32)> = Vec::new();
        let mut denarii = 0;
        if is_defeat {
            for (&resource, &stored) in &self.cities[from].stored {
                loot.push((resource, self.random.random_range(0..=stored / 4) as i32));
            }
            denarii = self.random.random_range(0..=self.cities[from].treasury / 4) as i32;
        }
        let taken = loot.clone();
        let percent = self.random.random_range(0..=100);
        let (battle, soldiers) = (i64::from(self.count.wars), self.random.random_range(0..40));
        let done = self
            .unit(&end, async |unit: &mut Unit| {
                unit.db().execute("update cities set battle = null where id = $1", &[&loser]).await?;
                if is_defeat {
                    economy::deliver_loot(unit, loser, winner, &taken, denarii).await?;
                    economy::sack(unit, battle, loser, winner, soldiers, percent).await?;
                    economy::plunder(unit, loser, winner, percent, percent / 2).await?;
                    economy::start_tribute(unit, loser, winner, resource).await
                } else {
                    economy::end_tributes(unit, loser, winner).await
                }
            })
            .await;
        if done.is_some() {
            let city = &mut self.cities[from];
            city.besieged = false;
            city.treasury -= i64::from(denarii);
            for (resource, loads) in loot {
                *city.stored.get_mut(&resource).unwrap() -= i64::from(loads);
            }
        }
    }

    /// A fleet comes or goes.
    async fn blockade(&mut self) {
        let mut port = self.any_city();
        // most of them where there is something to take
        let goods = self.views.values().flat_map(|view| view.shipments.values());
        let mut wanted: Vec<CityId> = goods.filter(|goods| goods.by_sea).filter_map(|goods| goods.to).collect();
        wanted.retain(|port| !self.closed.contains(port));
        if !wanted.is_empty() && self.random.random_ratio(3, 4) {
            wanted.sort();
            let id = wanted[self.random.random_range(0..wanted.len())];
            port = self.cities.iter().position(|city| city.id == id).expect("a city");
        }
        let port = &self.cities[port];
        if self.closed.contains(&port.id) {
            let id = port.id;
            return self.open(id).await;
        }
        let enemies = self.cities.iter().filter(|city| self.is_coastal[&city.id] && city.owner != port.owner);
        let enemies: Vec<&City> = enemies.collect();
        if !self.is_coastal[&port.id] || enemies.is_empty() {
            return;
        }
        let by = enemies[self.random.random_range(0..enemies.len())];
        let seconds = 6 * 3600;
        self.scene.close(port.id, (by.owner, by.id), self.random.random_range(0..=20), seconds).await;
        self.closed.insert(port.id);
        self.count.blockades += 1;
    }

    async fn open(&mut self, port: CityId) {
        let end = self.fate();
        self.listen();
        if self.unit(&end, async |unit: &mut Unit| scene::open(unit, port).await).await.is_none() {
            assert_eq!(self.listen(), [], "nothing was committed");
            return;
        }
        self.closed.remove(&port);
        let notices = self.listen();
        let is_trade = |(_, notice): &&(AccountId, Notice)| matches!(notice, Notice::TradeDone { .. });
        self.count.late_trades += notices.iter().filter(is_trade).count() as u32;
        // everybody who agreed with somebody from there has traded now, and nobody else: see the audit
        assert_eq!(self.scene.audit().await.problems, [""; 0]);
    }

    /// As the timer of the war does.
    async fn open_those_that_are_due(&mut self) {
        let sql = "select port from blockades where finished is null and ends <= $1 order by ends";
        for row in self.scene.client.query(sql, &[&self.scene.now]).await.unwrap() {
            self.open(row.get(0)).await;
        }
    }

    async fn wait(&mut self, seconds: i64) {
        self.scene.now += seconds * 1000;
        let end = self.fate();
        self.unit(&end, economy::on_timer).await;
        // sometimes it is late
        if !self.random.random_ratio(1, 4) {
            self.open_those_that_are_due().await;
        }
    }

    /// A player who connects now sees the same as those who have been here since the beginning, and the books are right.
    async fn look(&mut self) {
        self.listen();
        let audit = self.scene.audit().await;
        assert_eq!(audit.problems, [""; 0]);
        let unit = self.scene.unit().await;
        for (&account, view) in &self.views {
            let mut fresh = View::default();
            for update in economy::snapshot(&unit, account).await.unwrap() {
                fresh.apply(&update);
            }
            assert_eq!(fresh.shipments, view.shipments, "player {account}");
            assert_eq!(&fresh, view, "player {account}");
            let owned = |city: &CityId| self.cities.iter().any(|known| known.id == *city && known.owner == account);
            assert!(view.outside.keys().all(|(city, _)| owned(city)), "a secret of somebody else");
            for (city, total) in view.outside_of.iter().filter(|(city, _)| owned(city)) {
                let goods = view.outside.values().filter(|outside| outside.city == *city);
                assert_eq!(goods.map(|outside| outside.loads).sum::<i32>(), *total, "outside of the city {city}");
            }
            assert!(view.rules.keys().all(|(city, _)| owned(city)), "a rule of somebody else");
            assert!(view.limits.keys().all(owned), "limits of somebody else");
            assert!(view.by_rule.iter().all(|id| owned(&view.orders[id].city)), "an order of a rule of somebody else");
            for city in self.cities.iter().filter(|city| city.owner != account) {
                assert!(!view.escrow.contains_key(&city.id), "a secret of {}", city.id);
                assert!(view.rome_used.values().all(|used| used.city != city.id), "a secret of {}", city.id);
            }
        }
    }

    async fn step(&mut self) {
        let index = self.any_city();
        match self.random.random_range(0..100) {
            0..30 => self.request().await,
            30..33 => self.give().await,
            33..43 => self.month(index).await,
            43..55 => self.simulate(index).await,
            55..85 => {
                for _ in 0..self.random.random_range(1..4) {
                    self.hear(index).await;
                }
            }
            85..94 => {
                let longest = if self.random.random_ratio(1, 20) { 2 * 24 * 3600 } else { 1200 };
                let seconds = self.random.random_range(0..longest);
                self.wait(seconds).await;
            }
            94..96 => self.war().await,
            96..99 => self.blockade().await,
            99 if self.random.random_ratio(1, 2) => self.cities[index].capacity = self.random.random_range(0..1000),
            _ => {
                self.cities[index].asleep = self.random.random_ratio(1, 3);
                let is_there = !self.cities[index].asleep && self.random.random_ratio(3, 4);
                let sql = "update cities set governor_present = $2 where id = $1";
                self.scene.client.execute(sql, &[&self.cities[index].id, &is_there]).await.unwrap();
                // what waits outside is only lost while he is there, and a long pause does not count
                for _ in 0..if is_there { 70 } else { 0 } {
                    self.wait(60).await;
                }
            }
        }
        self.listen();
    }

    /// Peace, large warehouses, and everybody goes home.
    async fn settle(&mut self) {
        self.scene.client.batch_execute("update cities set battle = null").await.unwrap();
        while let Some(&port) = self.closed.first() {
            self.open(port).await;
        }
        let sql = "select coalesce(sum(captured), 0)::bigint from blockades";
        self.count.captured = self.scene.client.query_one(sql, &[]).await.unwrap().get(0);
        for city in &mut self.cities {
            (city.capacity, city.asleep, city.besieged) = (i64::MAX, false, false);
        }
        for city in &self.cities {
            let rules = self.views[&city.owner].rules.keys().filter(|(id, _)| *id == city.id);
            for &(city_id, resource) in rules {
                let what = RuleRequest::Remove { city: city_id, resource };
                let request = ClientMessage::TradeRules { request: 1, what };
                assert!(self.scene.request(city.owner, request).await.is_ok());
            }
        }
        self.listen();
        for round in 0.. {
            let sql = "select (select count(*) from orders) + (select count(*) from shipments)
                           + (select count(*) from crossings) + (select count(*) from gates)
                           + (select count(*) from rome_trades) + (select count(*) from inbox)
                           + (select count(*) from tributes where ended is null or loads > 0 or convoy_at is not null)";
            let left: i64 = self.scene.client.query_one(sql, &[]).await.unwrap().get(0);
            if left == 0 && self.cities.iter().all(|city| city.events.is_empty()) {
                break;
            }
            assert!(round < 100, "{left} things never end");
            for index in 0..self.cities.len() {
                self.simulate(index).await;
                while !self.cities[index].events.is_empty() {
                    self.hear(index).await;
                }
            }
            self.wait(6 * 3600).await;
            self.listen();
        }
    }

    async fn check_conservation(&mut self) {
        self.look().await;
        let audit = self.scene.audit().await;
        assert_eq!((audit.waiting, audit.oldest), (0, None));
        assert!(audit.held.values().all(|held| *held == 0), "{:?}", audit.held);
        let mut total: BTreeMap<Resource, i64> = BTreeMap::new();
        let books: BTreeMap<(CityId, Resource), i64> = (self.scene.balances().await.into_iter())
            .filter(|(kind, ..)| *kind == 0)
            .map(|(_, city, commodity, balance)| ((city, commodity as Resource), balance))
            .collect();
        for city in &self.cities {
            let all = city.stored.iter().map(|(resource, loads)| (*resource, *loads));
            for (commodity, has) in all.chain([(goods::DENARII, city.treasury)]) {
                let key = (city.id, commodity);
                let given = self.given.get(&key).copied().unwrap_or(0);
                let traded = books.get(&key).copied().unwrap_or(0);
                assert_eq!(has, given + traded, "commodity {commodity} of the city {}", city.id);
                *total.entry(commodity).or_default() += has - given;
            }
        }
        for (commodity, more) in total {
            assert_eq!(more, audit.from_rome.get(&commodity).copied().unwrap_or(0), "commodity {commodity}");
        }
    }
}

async fn run(default_seed: u64) {
    let number = |name: &str| std::env::var(name).ok().map(|text| text.parse::<u64>().expect("a number"));
    let seed = number("CLAUDIUS_FUZZ_SEED").unwrap_or(default_seed);
    let steps = number("CLAUDIUS_FUZZ_STEPS").unwrap_or(4000);
    println!("seed {seed}, {steps} steps");
    let mut world = World::new(seed).await;
    for step in 0..steps {
        world.step().await;
        if step % 200 == 0 {
            world.look().await;
        }
    }
    world.look().await;
    world.settle().await;
    world.check_conservation().await;
    println!("{:?}", world.count);
    // otherwise it proves nothing
    if steps >= 4000 {
        let Count { requests, refused, trades, failed, crashes, repeated, wars, .. } = world.count;
        assert!(requests > 1000 && refused < requests / 2 && trades > 300, "nothing happened");
        assert!(failed > 5 && crashes > 100 && repeated > 50 && wars > 30, "everything went well");
        let Count { blockades, late_trades, captured, held, gifts, .. } = world.count;
        let Count { rules, lots, ruled, .. } = world.count;
        assert!(rules > 30 && lots > 30 && ruled > 100, "the rules did nothing");
        assert!(blockades > 10 && late_trades > 0 && captured > 0 && held > 5, "the sea was calm");
        assert!(gifts[0] > 20 && gifts[1] > 20 && gifts[1] <= gifts[0], "nobody helps anybody");
        let Count { spoiled, sacked, .. } = world.count;
        // how much of it depends on the clock too, and not only on the seed
        assert!(spoiled > 0 && sacked[0] > sacked[1] && sacked[1] > 0, "everything fitted");
        assert!(config().max_orders < 100);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_lost_1() {
    run(1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_lost_2() {
    run(2).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_lost_3() {
    run(3).await;
}
