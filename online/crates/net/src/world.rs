//! The empire as the server tells it, in lists for the game to read by index.

use crate::abi::{
    CnBattle, CnCity, CnMarch, CnOrder, CnRomeQuota, CnShipment, CnSlot, CnTribute, MarchStateCode, FACTION_ATTACKER,
    FACTION_CITY, FACTION_NONE, NAME_SIZE, SIDE_BUY, SIDE_SELL,
};
use crate::text::{shorten, to_c};
use claudius_protocol::*;
use std::cmp::Reverse;
use std::collections::BTreeMap;

/// The server is not trusted with our memory. These are far beyond any real empire.
const MAX_PLACES: usize = 20_000;
const MAX_MOVING: usize = 100_000;

/// Things by id, and a sorted list that is made again when it is needed after a change.
struct Table<K, V, C> {
    items: BTreeMap<K, V>,
    max: usize,
    list: Option<Vec<C>>,
}

impl<K: Ord, V, C> Table<K, V, C> {
    fn new(max: usize) -> Self {
        Table { items: BTreeMap::new(), max, list: None }
    }

    fn put(&mut self, key: K, value: V) {
        if self.items.len() < self.max || self.items.contains_key(&key) {
            self.items.insert(key, value);
            self.list = None;
        }
    }

    fn remove(&mut self, key: &K) {
        self.items.remove(key);
        self.list = None;
    }

    fn list(&mut self, make: impl FnOnce(&BTreeMap<K, V>) -> Vec<C>) -> &[C] {
        self.list.get_or_insert_with(|| make(&self.items))
    }
}

pub struct World {
    account: AccountId,
    slots: Table<SlotId, Slot, CnSlot>,
    cities: Table<CityId, City, CnCity>,
    escrow: BTreeMap<CityId, i64>,
    orders: Table<OrderId, Order, CnOrder>,
    shipments: Table<ShipmentId, Shipment, CnShipment>,
    marches: Table<MarchId, March, CnMarch>,
    battles: Table<BattleId, Battle, CnBattle>,
    rome: Table<Resource, RomeQuota, CnRomeQuota>,
    tributes: Table<TributeId, Tribute, CnTribute>,
}

fn side(side: Side) -> i32 {
    match side {
        Side::Buy => SIDE_BUY,
        Side::Sell => SIDE_SELL,
    }
}

impl World {
    pub fn new(account: AccountId) -> Self {
        World {
            account,
            slots: Table::new(MAX_PLACES),
            cities: Table::new(MAX_PLACES),
            escrow: BTreeMap::new(),
            orders: Table::new(MAX_MOVING),
            shipments: Table::new(MAX_MOVING),
            marches: Table::new(MAX_MOVING),
            battles: Table::new(MAX_MOVING),
            rome: Table::new(MAX_RESOURCES),
            tributes: Table::new(MAX_MOVING),
        }
    }

    /// `SyncDone` means nothing here.
    pub fn apply(&mut self, update: WorldUpdate) {
        match update {
            WorldUpdate::Slot(mut slot) => {
                slot.name = shorten(slot.name, NAME_SIZE - 1);
                slot.produces.truncate(MAX_RESOURCES);
                slot.produces.shrink_to_fit();
                self.slots.put(slot.id, slot);
            }
            WorldUpdate::City(mut city) => {
                city.name = shorten(city.name, NAME_SIZE - 1);
                city.owner_name = shorten(city.owner_name, NAME_SIZE - 1);
                self.cities.put(city.id, city);
                // whether an order is mine depends on the owner of the city
                self.orders.list = None;
            }
            WorldUpdate::Order(order) => self.orders.put(order.id, order),
            WorldUpdate::OrderGone(id) => self.orders.remove(&id),
            WorldUpdate::Shipment(shipment) => self.shipments.put(shipment.id, shipment),
            WorldUpdate::ShipmentGone(id) => self.shipments.remove(&id),
            WorldUpdate::March(march) => self.marches.put(march.id, march),
            WorldUpdate::MarchGone(id) => self.marches.remove(&id),
            WorldUpdate::Battle(mut battle) => {
                if let Some(outcome) = &mut battle.outcome {
                    outcome.loot.truncate(MAX_RESOURCES);
                    outcome.loot.shrink_to_fit();
                }
                self.battles.put(battle.id, battle);
            }
            WorldUpdate::BattleGone(id) => self.battles.remove(&id),
            WorldUpdate::Rome(quota) => self.rome.put(quota.resource, quota),
            WorldUpdate::Escrow { city, denarii } => {
                if self.escrow.len() < MAX_PLACES || self.escrow.contains_key(&city) {
                    self.escrow.insert(city, denarii);
                    self.cities.list = None;
                }
            }
            WorldUpdate::SyncDone => {}
            WorldUpdate::Tribute(tribute) => self.tributes.put(tribute.id, tribute),
            WorldUpdate::TributeGone(id) => self.tributes.remove(&id),
        }
    }

    /// The notice of the end of a battle may arrive before the battle itself is updated.
    pub fn battle_over(&mut self, id: BattleId, outcome: &BattleOutcome) {
        if let Some(battle) = self.battles.items.get(&id).filter(|battle| battle.outcome.is_none()) {
            let battle = Battle { outcome: Some(outcome.clone()), ..battle.clone() };
            self.apply(WorldUpdate::Battle(battle));
        }
    }

    /// The battle being fought in a city, if there is one.
    pub fn siege_of(&self, city: CityId) -> Option<BattleId> {
        self.battles.items.values().rev().find(|battle| battle.city == city && battle.outcome.is_none()).map(|b| b.id)
    }

    pub fn slots(&mut self) -> &[CnSlot] {
        self.slots.list(|slots| slots.values().map(c_slot).collect())
    }

    /// Own cities first, then by name.
    pub fn cities(&mut self) -> &[CnCity] {
        let (account, escrow) = (self.account, &self.escrow);
        self.cities.list(|cities| {
            let mut sorted: Vec<&City> = cities.values().collect();
            sorted.sort_by_cached_key(|city| (city.owner != account, city.name.to_lowercase(), city.id));
            sorted.into_iter().map(|city| c_city(city, account, escrow)).collect()
        })
    }

    /// By resource. Sell orders before buy orders, the best price for the other side first.
    pub fn orders(&mut self) -> &[CnOrder] {
        let (account, cities) = (self.account, &self.cities.items);
        self.orders.list(|orders| {
            let mut sorted: Vec<&Order> = orders.values().collect();
            sorted.sort_by_key(|order| {
                let price = i64::from(order.unit_price);
                let is_buy = order.side == Side::Buy;
                (order.resource, is_buy, if is_buy { -price } else { price }, order.id)
            });
            let is_mine = |city| cities.get(&city).is_some_and(|city| city.owner == account);
            sorted.into_iter().map(|order| c_order(order, is_mine(order.city))).collect()
        })
    }

    /// The first to arrive goes first.
    pub fn shipments(&mut self) -> &[CnShipment] {
        self.shipments.list(|shipments| {
            let mut sorted: Vec<&Shipment> = shipments.values().collect();
            sorted.sort_by_key(|shipment| (shipment.arrives, shipment.id));
            sorted.into_iter().map(c_shipment).collect()
        })
    }

    /// The first to arrive goes first.
    pub fn marches(&mut self) -> &[CnMarch] {
        let account = self.account;
        self.marches.list(|marches| {
            let mut sorted: Vec<&March> = marches.values().collect();
            sorted.sort_by_key(|march| (march.arrives, march.id));
            sorted.into_iter().map(|march| c_march(march, account)).collect()
        })
    }

    /// Those being fought first, then the most recent ones.
    pub fn battles(&mut self) -> &[CnBattle] {
        let account = self.account;
        self.battles.list(|battles| {
            let mut sorted: Vec<&Battle> = battles.values().collect();
            sorted.sort_by_key(|battle| (battle.outcome.is_some(), Reverse(battle.started), Reverse(battle.id)));
            sorted.into_iter().map(|battle| c_battle(battle, account)).collect()
        })
    }

    pub fn rome(&mut self) -> &[CnRomeQuota] {
        self.rome.list(|quotas| quotas.values().map(c_quota).collect())
    }

    /// The first to end goes first.
    pub fn tributes(&mut self) -> &[CnTribute] {
        self.tributes.list(|tributes| {
            let mut sorted: Vec<&Tribute> = tributes.values().collect();
            sorted.sort_by_key(|tribute| (tribute.until, tribute.id));
            sorted.into_iter().map(c_tribute).collect()
        })
    }
}

fn c_slot(slot: &Slot) -> CnSlot {
    CnSlot {
        id: slot.id,
        x: slot.x.into(),
        y: slot.y.into(),
        coastal: slot.coastal.into(),
        city: slot.city.unwrap_or(0),
        produces: slot.produces.iter().filter(|&&r| usize::from(r) < MAX_RESOURCES).fold(0, |set, &r| set | 1 << r),
        name: to_c(&slot.name),
    }
}

fn c_city(city: &City, account: AccountId, escrow: &BTreeMap<CityId, i64>) -> CnCity {
    let is_mine = city.owner == account;
    CnCity {
        id: city.id,
        slot: city.slot,
        mine: is_mine.into(),
        online: city.online.into(),
        population: city.population,
        shield_until: city.shield_until.unwrap_or(0),
        siege_window_start: city.siege_window_start.into(),
        siege_window_minutes: city.siege_window_minutes.into(),
        escrow: if is_mine { escrow.get(&city.id).copied().unwrap_or(0) } else { 0 },
        name: to_c(&city.name),
        owner: to_c(&city.owner_name),
    }
}

fn c_order(order: &Order, is_mine: bool) -> CnOrder {
    CnOrder {
        id: order.id,
        city: order.city,
        mine: is_mine.into(),
        side: side(order.side),
        resource: order.resource.into(),
        remaining: order.remaining,
        unit_price: order.unit_price,
    }
}

fn c_shipment(shipment: &Shipment) -> CnShipment {
    CnShipment {
        id: shipment.id,
        from: shipment.from.unwrap_or(0),
        to: shipment.to.unwrap_or(0),
        resource: shipment.resource.into(),
        quantity: shipment.quantity,
        by_sea: shipment.by_sea.into(),
        departed: shipment.departed,
        arrives: shipment.arrives,
    }
}

fn c_march(march: &March, account: AccountId) -> CnMarch {
    let (state, battle) = match march.state {
        MarchState::Mobilizing => (MarchStateCode::Mobilizing, 0),
        MarchState::Marching => (MarchStateCode::Marching, 0),
        MarchState::Waiting => (MarchStateCode::Waiting, 0),
        MarchState::Fighting(battle) => (MarchStateCode::Fighting, battle),
        MarchState::Returning => (MarchStateCode::Returning, 0),
    };
    CnMarch {
        id: march.id,
        from: march.from,
        to: march.to,
        mine: (march.owner == account).into(),
        state: state as i32,
        soldiers: march.soldiers,
        battle,
        departed: march.departed,
        arrives: march.arrives,
        demand: march.demand.unwrap_or(0).into(),
    }
}

fn c_tribute(tribute: &Tribute) -> CnTribute {
    CnTribute {
        id: tribute.id,
        from: tribute.from,
        to: tribute.to,
        resource: tribute.resource.into(),
        percent: tribute.percent,
        months: tribute.months,
        until: tribute.until,
    }
}

fn c_battle(battle: &Battle, account: AccountId) -> CnBattle {
    let my_faction = if battle.defender == account {
        FACTION_CITY
    } else if battle.attacker == account {
        FACTION_ATTACKER
    } else {
        FACTION_NONE
    };
    let mut result = CnBattle {
        id: battle.id,
        city: battle.city,
        march: battle.march,
        my_faction,
        is_over: battle.outcome.is_some().into(),
        started: battle.started,
        ends: battle.ends,
        attacker_won: 0,
        reason: 0,
        attacker_losses: 0,
        defender_losses: 0,
        buildings_destroyed: 0,
        loot: [0; MAX_RESOURCES],
    };
    if let Some(outcome) = &battle.outcome {
        result.attacker_won = outcome.attacker_won.into();
        result.reason = outcome.reason;
        result.attacker_losses = outcome.attacker_losses;
        result.defender_losses = outcome.defender_losses;
        result.buildings_destroyed = outcome.buildings_destroyed;
        for &(resource, amount) in &outcome.loot {
            if let Some(total) = result.loot.get_mut(usize::from(resource)) {
                *total = total.saturating_add(amount);
            }
        }
    }
    result
}

fn c_quota(quota: &RomeQuota) -> CnRomeQuota {
    CnRomeQuota {
        resource: quota.resource.into(),
        buys_at: quota.buys_at,
        sells_at: quota.sells_at,
        buys_left: quota.buys_left,
        sells_left: quota.sells_left,
        renews: quota.renews,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn city(id: CityId, owner: AccountId, name: &str) -> WorldUpdate {
        WorldUpdate::City(City {
            id,
            slot: id as SlotId,
            name: name.into(),
            owner,
            owner_name: "x".repeat(500),
            population: 100,
            online: true,
            shield_until: None,
            siege_window_start: 60,
            siege_window_minutes: 120,
        })
    }

    fn order(id: OrderId, city: CityId, side: Side, resource: Resource, unit_price: i32) -> WorldUpdate {
        WorldUpdate::Order(Order { id, city, side, resource, remaining: 5, unit_price })
    }

    #[test]
    fn lists_are_sorted_and_know_what_is_mine() {
        let mut world = World::new(7);
        // the order arrives before its city
        for update in [
            order(1, 10, Side::Buy, 4, 20),
            order(2, 11, Side::Buy, 4, 30),
            order(3, 11, Side::Sell, 4, 50),
            order(4, 10, Side::Sell, 4, 40),
            order(5, 10, Side::Sell, 2, i32::MIN),
            order(6, 10, Side::Buy, 2, i32::MIN),
        ] {
            world.apply(update);
        }
        assert!(world.orders().iter().all(|order| order.mine == 0));
        world.apply(city(11, 8, "Capua"));
        world.apply(city(10, 7, "Roma"));
        world.apply(WorldUpdate::Escrow { city: 10, denarii: 300 });
        world.apply(WorldUpdate::Escrow { city: 11, denarii: 400 });
        let orders: Vec<_> = world.orders().iter().map(|order| (order.id, order.mine)).collect();
        assert_eq!(orders, [(5, 1), (6, 1), (4, 1), (3, 0), (2, 0), (1, 1)]);
        let cities: Vec<_> = world.cities().iter().map(|city| (city.id, city.mine, city.escrow)).collect();
        assert_eq!(cities, [(10, 1, 300), (11, 0, 0)]);
        assert_eq!(world.cities()[0].owner[NAME_SIZE - 1], 0);

        world.apply(WorldUpdate::OrderGone(4));
        world.apply(WorldUpdate::OrderGone(99));
        world.apply(order(3, 11, Side::Sell, 4, 55));
        assert_eq!(world.orders().len(), 5);
        assert_eq!(world.orders().iter().find(|order| order.id == 3).unwrap().unit_price, 55);
    }

    #[test]
    fn battles_have_a_side_and_an_end() {
        let mut world = World::new(7);
        let battle = |id, attacker, defender| {
            WorldUpdate::Battle(Battle {
                id,
                march: 1,
                attacker,
                defender,
                city: 10,
                started: id * 100,
                ends: 1000,
                outcome: None,
            })
        };
        world.apply(battle(1, 7, 8));
        world.apply(battle(2, 8, 7));
        world.apply(battle(3, 8, 9));
        let sides: Vec<_> = world.battles().iter().map(|battle| (battle.id, battle.my_faction)).collect();
        assert_eq!(sides, [(3, 0), (2, 1), (1, 2)]);
        assert_eq!(world.siege_of(10), Some(3));
        let outcome = BattleOutcome {
            attacker_won: true,
            reason: 3,
            attacker_losses: 1,
            defender_losses: 2,
            buildings_destroyed: 3,
            loot: vec![(0, 100), (5, 7), (200, 9)],
        };
        world.battle_over(3, &outcome);
        world.battle_over(99, &outcome);
        let last = world.battles()[2];
        assert_eq!((last.id, last.is_over, last.loot[0], last.loot[5]), (3, 1, 100, 7));
        assert_eq!(world.siege_of(10), Some(2));
        assert_eq!(world.siege_of(11), None);
    }

    #[test]
    fn tributes_come_and_go() {
        let mut world = World::new(7);
        let tribute = |id, until| Tribute { id, from: 10, to: 11, resource: 10, percent: 20, months: 30, until };
        for (id, until) in [(1, 500), (2, 300), (3, 400)] {
            world.apply(WorldUpdate::Tribute(tribute(id, until)));
        }
        let ids: Vec<_> = world.tributes().iter().map(|tribute| tribute.id).collect();
        assert_eq!(ids, [2, 3, 1]);
        world.apply(WorldUpdate::TributeGone(2));
        world.apply(WorldUpdate::Tribute(tribute(3, 900)));
        let expected = CnTribute { id: 1, from: 10, to: 11, resource: 10, percent: 20, months: 30, until: 500 };
        assert_eq!((world.tributes().len(), world.tributes()[0]), (2, expected));
    }

    #[test]
    fn a_hostile_server_cannot_fill_the_memory() {
        let mut world = World::new(1);
        for id in 0..MAX_PLACES as i64 + 10 {
            world.apply(city(id, 1, "a"));
            world.apply(WorldUpdate::Escrow { city: id, denarii: 1 });
        }
        assert_eq!(world.cities().len(), MAX_PLACES);
        assert_eq!(world.escrow.len(), MAX_PLACES);
        world.apply(WorldUpdate::Slot(Slot {
            id: 1,
            name: "ñ".repeat(100_000),
            x: 1,
            y: 2,
            produces: (0..=255).collect(),
            coastal: true,
            city: None,
        }));
        assert_eq!(world.slots()[0].produces, -1);
        assert_eq!(world.slots.items[&1].name.len(), 130);
    }
}
