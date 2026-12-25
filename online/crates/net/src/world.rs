//! The empire as the server tells it, in lists for the game to read by index.

use crate::abi::{
    CnAlliance, CnBattle, CnBlockade, CnCity, CnGarrison, CnGovernor, CnHelper, CnLootLeft, CnMarch, CnMessage,
    CnOrder, CnRomePart, CnRomeQuota, CnShipment, CnSlot, CnTitle, CnTribute, MarchStateCode, MissionCode,
    FACTION_ALLY, FACTION_ATTACKER, FACTION_CITY, FACTION_NONE, NAME_SIZE, SIDE_BUY, SIDE_SELL,
};
use crate::client::Event;
use crate::goals::Goals;
use crate::market::Market;
use crate::panels::Panels;
use crate::society::{Governors, Society};
use crate::text::{shorten, to_c};
use crate::trade_rules::TradeRules;
use crate::works::Works;
use claudius_protocol::*;
use std::cmp::Reverse;
use std::collections::BTreeMap;

/// The server is not trusted with our memory. These are far beyond any real empire.
const MAX_PLACES: usize = 20_000;
const MAX_MOVING: usize = 100_000;
const MAX_STRENGTHS: usize = 8;
const MAX_HELPERS: usize = 12;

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
    /// By the own cities.
    rome_used: BTreeMap<(CityId, Resource), RomeUsed>,
    tributes: Table<TributeId, Tribute, CnTribute>,
    blockades: Table<BlockadeId, Blockade, CnBlockade>,
    /// Denarii for each legion: to close a port, and to keep one open.
    fleet_costs: [i32; 2],
    /// Of the cities that the server governs, by strength from 1 on.
    garrisons: Vec<Garrison>,
    /// Of those that the player has beaten.
    loot_left: BTreeMap<CityId, LootLeft>,
    pub market: Market,
    pub trade_rules: TradeRules,
    pub goals: Goals,
    pub society: Society,
    pub works: Works,
    pub panels: Panels,
    /// Made again when they are needed after a change, as the lists of the tables.
    governors: Option<Governors>,
    alliances: Option<Vec<CnAlliance>>,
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
            rome_used: BTreeMap::new(),
            tributes: Table::new(MAX_MOVING),
            blockades: Table::new(MAX_PLACES),
            fleet_costs: [0; 2],
            garrisons: Vec::new(),
            loot_left: BTreeMap::new(),
            market: Market::default(),
            trade_rules: TradeRules::default(),
            goals: Goals::new(account),
            society: Society::new(account),
            works: Works::new(account),
            panels: Panels::default(),
            governors: None,
            alliances: None,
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
                (self.governors, self.alliances) = (None, None);
            }
            WorldUpdate::Order(order) => self.orders.put(order.id, order),
            WorldUpdate::OrderGone(id) => {
                self.orders.remove(&id);
                self.trade_rules.order_gone(id);
            }
            WorldUpdate::Shipment(shipment) => self.shipments.put(shipment.id, shipment),
            WorldUpdate::ShipmentGone(id) => self.shipments.remove(&id),
            WorldUpdate::March(march) => self.marches.put(march.id, march),
            WorldUpdate::MarchGone(id) => self.marches.remove(&id),
            WorldUpdate::Battle(mut battle) => {
                if let Some(outcome) = &mut battle.outcome {
                    outcome.loot.truncate(MAX_RESOURCES);
                    outcome.loot.shrink_to_fit();
                }
                battle.helpers.truncate(MAX_HELPERS);
                battle.helpers.shrink_to_fit();
                self.battles.put(battle.id, battle);
            }
            WorldUpdate::BattleGone(id) => self.battles.remove(&id),
            WorldUpdate::Rome(quota) => {
                self.rome_used.retain(|_, used| used.resource != quota.resource || used.renews == quota.renews);
                self.rome.put(quota.resource, quota);
            }
            WorldUpdate::RomeUsed(used) => {
                let key = (used.city, used.resource);
                if self.rome_used.len() < MAX_MOVING || self.rome_used.contains_key(&key) {
                    self.rome_used.insert(key, used);
                }
            }
            WorldUpdate::Escrow { city, denarii } => {
                if self.escrow.len() < MAX_PLACES || self.escrow.contains_key(&city) {
                    self.escrow.insert(city, denarii);
                    self.cities.list = None;
                }
            }
            WorldUpdate::SyncDone => {}
            WorldUpdate::Tribute(tribute) => self.tributes.put(tribute.id, tribute),
            WorldUpdate::TributeGone(id) => self.tributes.remove(&id),
            WorldUpdate::Blockade(blockade) => self.blockades.put(blockade.id, blockade),
            WorldUpdate::BlockadeGone(id) => self.blockades.remove(&id),
            WorldUpdate::FleetCosts { blockade, escort } => self.fleet_costs = [blockade, escort],
            WorldUpdate::Garrisons(mut garrisons) => {
                garrisons.truncate(MAX_STRENGTHS);
                garrisons.shrink_to_fit();
                self.garrisons = garrisons;
            }
            WorldUpdate::LootLeft(left) => {
                if self.loot_left.len() < MAX_PLACES || self.loot_left.contains_key(&left.city) {
                    self.loot_left.insert(left.city, left);
                }
            }
            WorldUpdate::Price(price) => self.market.price(price),
            WorldUpdate::LastTrade(last) => self.market.last_trade(last),
            WorldUpdate::News(news) => self.market.news_come(news),
            WorldUpdate::NewsGone(id) => self.market.news_go(id),
            WorldUpdate::Outside(outside) => self.market.outside(outside),
            WorldUpdate::OutsideTotal { city, loads } => {
                self.market.total(city, loads);
                self.cities.list = None;
            }
            WorldUpdate::Goals(update) => self.goals.apply(update),
            WorldUpdate::Works(update) => self.works.apply(update),
            WorldUpdate::TradeRules(update) => self.trade_rules.apply(update),
            WorldUpdate::Panel(sealed) => self.panels.apply(&sealed),
            WorldUpdate::Society(update) => {
                self.society.apply(update);
                (self.governors, self.alliances) = (None, None);
            }
        }
    }

    /// The notice of the end of a battle may arrive before the battle itself is updated.
    pub fn battle_over(&mut self, id: BattleId, outcome: &BattleOutcome) {
        if let Some(battle) = self.battles.items.get(&id).filter(|battle| battle.outcome.is_none()) {
            let battle = Battle { outcome: Some(outcome.clone()), ..battle.clone() };
            self.apply(WorldUpdate::Battle(battle));
        }
    }

    /// What everybody sees beside the name of the governor of a city.
    pub fn title_of(&self, city: CityId) -> Option<CnTitle> {
        self.goals.title_of(self.cities.items.get(&city)?.owner)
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
        let (account, escrow, market) = (self.account, &self.escrow, &self.market);
        self.cities.list(|cities| {
            let mut sorted: Vec<&City> = cities.values().collect();
            sorted.sort_by_cached_key(|city| (city.owner != account, city.name.to_lowercase(), city.id));
            sorted.into_iter().map(|city| c_city(city, account, escrow, market.total_of(city.id))).collect()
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

    /// Those who sent legions to the city that defends itself in this battle, in the order in which they fight.
    pub fn helper(&self, battle: BattleId, index: usize) -> Option<CnHelper> {
        let helper = self.battles.items.get(&battle)?.helpers.get(index)?;
        Some(c_helper(helper, self.account))
    }

    pub fn helper_count(&self, battle: BattleId) -> usize {
        self.battles.items.get(&battle).map_or(0, |battle| battle.helpers.len())
    }

    pub fn rome(&mut self) -> &[CnRomeQuota] {
        self.rome.list(|quotas| quotas.values().map(c_quota).collect())
    }

    /// Of a city of the player, or what any city has that has used nothing.
    pub fn rome_part(&self, city: CityId, resource: i32) -> Option<CnRomePart> {
        let resource = Resource::try_from(resource).ok()?;
        let quota = self.rome.items.get(&resource)?;
        let used = self.rome_used.get(&(city, resource)).filter(|used| used.renews == quota.renews);
        let (bought, sold) = used.map_or((0, 0), |used| (used.bought, used.sold));
        let left = |limit: i32, used: i32| limit.saturating_sub(used).max(0);
        let (buys, sells) = (quota.city_buys, quota.city_sells);
        Some(CnRomePart { buys, sells, buys_left: left(buys, bought), sells_left: left(sells, sold) })
    }

    /// The first to end goes first.
    pub fn tributes(&mut self) -> &[CnTribute] {
        self.tributes.list(|tributes| {
            let mut sorted: Vec<&Tribute> = tributes.values().collect();
            sorted.sort_by_key(|tribute| (tribute.until, tribute.id));
            sorted.into_iter().map(c_tribute).collect()
        })
    }

    /// The first to end goes first.
    pub fn blockades(&mut self) -> &[CnBlockade] {
        self.blockades.list(|blockades| {
            let mut sorted: Vec<&Blockade> = blockades.values().collect();
            sorted.sort_by_key(|blockade| (blockade.ends, blockade.id));
            sorted.into_iter().map(c_blockade).collect()
        })
    }

    fn know_governors(&mut self) -> &Governors {
        let (society, cities) = (&self.society, &self.cities.items);
        self.governors.get_or_insert_with(|| society.governors(cities.values()))
    }

    /// The player first, then those who wait for an answer, then the friends.
    pub fn governors(&mut self) -> &[CnGovernor] {
        &self.know_governors().list
    }

    pub fn governor(&mut self, account: AccountId) -> Option<CnGovernor> {
        self.know_governors().get(account).copied()
    }

    pub fn governor_of(&mut self, city: CityId) -> Option<CnGovernor> {
        let owner = self.cities.items.get(&city)?.owner;
        self.governor(owner)
    }

    pub fn alliances(&mut self) -> &[CnAlliance] {
        self.know_governors();
        let (society, governors) = (&self.society, self.governors.as_ref());
        self.alliances.get_or_insert_with(|| governors.map_or(Vec::new(), |governors| society.alliances(governors)))
    }

    pub fn member(&mut self, alliance: AllianceId, index: usize) -> Option<CnGovernor> {
        let account = *self.society.members(alliance).get(index)?;
        self.governor(account)
    }

    pub fn message(&mut self, with: Conversation, index: usize) -> Option<CnMessage> {
        self.know_governors();
        self.society.message(with, index, self.governors.as_ref()?)
    }

    /// The player sees this conversation now.
    pub fn see(&mut self, with: Conversation) {
        if self.society.see(with) {
            self.governors = None;
        }
    }

    pub fn society_event(&mut self, notice: SocietyNotice) -> Event {
        self.know_governors();
        self.society.event(notice, self.governors.as_ref().unwrap_or(&Governors::default()))
    }

    /// For each legion. By land it costs nothing.
    pub fn fleet_cost(&self, mission: Mission) -> i32 {
        match mission {
            Mission::Siege | Mission::Reinforce => 0,
            Mission::Blockade => self.fleet_costs[0],
            Mission::Escort => self.fleet_costs[1],
        }
    }

    /// `None` for the city of a player.
    pub fn garrison(&self, strength: i32) -> Option<CnGarrison> {
        let index = usize::try_from(strength).ok()?.checked_sub(1)?;
        self.garrisons.get(index).map(c_garrison)
    }

    /// What the next victory over this city gives, if that is less than the whole loot.
    pub fn loot_left(&self, city: CityId, now: Millis) -> Option<CnLootLeft> {
        let left = self.loot_left.get(&city).filter(|left| now < left.whole_at)?;
        let whole = self.garrison(self.cities.items.get(&city)?.neighbour.into())?.loot;
        // it grows evenly, and the clock of the player may be a bit behind
        let (time, all) = ((now - left.at).max(0) as f64, (left.whole_at - left.at).max(1) as f64);
        let loot = f64::from(left.loot) + f64::from(whole.saturating_sub(left.loot).max(0)) * time / all;
        Some(CnLootLeft { loot: loot as i32, whole, whole_at: left.whole_at })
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

fn c_city(city: &City, account: AccountId, escrow: &BTreeMap<CityId, i64>, outside: i32) -> CnCity {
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
        truce_until: city.truce_until.unwrap_or(0),
        blockade_soldiers: city.blockade_soldiers,
        neighbour: city.neighbour.into(),
        allied_legions: city.allied_legions,
        allied_soldiers: city.allied_soldiers,
        outside,
        name: to_c(&city.name),
        owner: to_c(&city.owner_name),
    }
}

fn c_garrison(garrison: &Garrison) -> CnGarrison {
    CnGarrison {
        legions: garrison.legions,
        soldiers: garrison.soldiers,
        towers: garrison.towers,
        has_walls: garrison.has_walls.into(),
        loot: garrison.loot,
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
        held_until: shipment.held_until.unwrap_or(0),
    }
}

fn c_march(march: &March, account: AccountId) -> CnMarch {
    let (state, battle) = match march.state {
        MarchState::Mobilizing => (MarchStateCode::Mobilizing, 0),
        MarchState::Marching => (MarchStateCode::Marching, 0),
        MarchState::Waiting => (MarchStateCode::Waiting, 0),
        MarchState::Fighting(battle) => (MarchStateCode::Fighting, battle),
        MarchState::Returning => (MarchStateCode::Returning, 0),
        MarchState::Stationed { .. } => (MarchStateCode::Stationed, 0),
        MarchState::Camped => (MarchStateCode::Camped, 0),
    };
    let until = if let MarchState::Stationed { until } = march.state { until } else { 0 };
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
        mission: MissionCode::from(march.mission) as i32,
        until,
    }
}

fn c_blockade(blockade: &Blockade) -> CnBlockade {
    CnBlockade {
        id: blockade.id,
        port: blockade.port,
        from: blockade.from,
        soldiers: blockade.soldiers,
        started: blockade.started,
        ends: blockade.ends,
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
    } else if battle.helpers.iter().any(|helper| helper.account == account) {
        FACTION_ALLY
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
        ally_losses: 0,
        buildings_destroyed: 0,
        loot: [0; MAX_RESOURCES],
    };
    if let Some(outcome) = &battle.outcome {
        result.attacker_won = outcome.attacker_won.into();
        result.reason = outcome.reason;
        result.attacker_losses = outcome.attacker_losses;
        result.defender_losses = outcome.defender_losses;
        result.ally_losses = outcome.ally_losses;
        result.buildings_destroyed = outcome.buildings_destroyed;
        for &(resource, amount) in &outcome.loot {
            if let Some(total) = result.loot.get_mut(usize::from(resource)) {
                *total = total.saturating_add(amount);
            }
        }
    }
    result
}

fn c_helper(helper: &Helper, account: AccountId) -> CnHelper {
    CnHelper {
        city: helper.from,
        mine: (helper.account == account).into(),
        first_legion: helper.first_slot,
        legions: helper.legions,
        soldiers: helper.soldiers,
        losses: helper.losses,
    }
}

fn c_quota(quota: &RomeQuota) -> CnRomeQuota {
    CnRomeQuota {
        resource: quota.resource.into(),
        buys_at: quota.buys_at,
        sells_at: quota.sells_at,
        buys_left: quota.buys_left,
        sells_left: quota.sells_left,
        lowest_price: quota.lowest_price,
        highest_price: quota.highest_price,
        hidden_above: quota.hidden_above,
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
            truce_until: Some(77),
            blockade_soldiers: 12,
            neighbour: 0,
            allied_legions: 2,
            allied_soldiers: 28,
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
                helpers: Vec::new(),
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
            ally_losses: 4,
            buildings_destroyed: 3,
            loot: vec![(0, 100), (5, 7), (200, 9)],
        };
        world.battle_over(3, &outcome);
        world.battle_over(99, &outcome);
        let last = world.battles()[2];
        assert_eq!((last.id, last.is_over, last.loot[0], last.loot[5], last.ally_losses), (3, 1, 100, 7, 4));
        assert_eq!(world.siege_of(10), Some(2));
        assert_eq!(world.siege_of(11), None);
    }

    #[test]
    fn whoever_helps_is_on_the_side_of_the_city() {
        let mut world = World::new(7);
        let helper =
            |account, from, first_slot| Helper { account, from, first_slot, legions: 2, soldiers: 30, losses: 1 };
        let battle = |id, attacker, helpers| {
            let (march, defender, city, started, ends) = (1, 8, 10, 1, 2);
            let outcome = None;
            WorldUpdate::Battle(Battle { id, march, attacker, defender, city, started, ends, outcome, helpers })
        };
        world.apply(battle(1, 9, vec![helper(6, 12, 0), helper(7, 11, 2)]));
        world.apply(battle(2, 9, vec![helper(6, 12, 0); 1000]));
        // he came into the alliance after he attacked
        world.apply(battle(3, 7, vec![helper(7, 11, 0)]));
        let sides: Vec<_> = world.battles().iter().map(|battle| (battle.id, battle.my_faction)).collect();
        assert_eq!(sides, [(3, FACTION_ATTACKER), (2, FACTION_NONE), (1, FACTION_ALLY)]);
        assert_eq!([1, 2, 99].map(|id| world.helper_count(id)), [2, MAX_HELPERS, 0]);
        let expected = CnHelper { city: 11, mine: 1, first_legion: 2, legions: 2, soldiers: 30, losses: 1 };
        assert_eq!((world.helper(1, 1), world.helper(1, 0).unwrap().mine), (Some(expected), 0));
        assert_eq!((world.helper(1, 2), world.helper(99, 0)), (None, None));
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
    fn fleets_and_what_they_hold() {
        let mut world = World::new(7);
        let march = |id, state, mission| {
            let (from, to, soldiers) = (10, 11, 32);
            let march =
                March { id, owner: 7, from, to, state, soldiers, departed: 1, arrives: id, demand: None, mission };
            WorldUpdate::March(march)
        };
        world.apply(march(1, MarchState::Stationed { until: 900 }, Mission::Blockade));
        world.apply(march(2, MarchState::Marching, Mission::Escort));
        world.apply(march(3, MarchState::Marching, Mission::Siege));
        world.apply(march(4, MarchState::Camped, Mission::Reinforce));
        let seen: Vec<_> = world.marches().iter().map(|march| (march.mission, march.state, march.until)).collect();
        assert_eq!(seen, [(1, MarchStateCode::Stationed as i32, 900), (2, 1, 0), (0, 1, 0), (3, 6, 0)]);

        let blockade = |id, ends| Blockade { id, port: 11, from: 10, soldiers: 32, started: 5, ends };
        world.apply(WorldUpdate::Blockade(blockade(1, 900)));
        world.apply(WorldUpdate::Blockade(blockade(2, 800)));
        world.apply(WorldUpdate::Blockade(Blockade { soldiers: 20, ..blockade(1, 900) }));
        let seen: Vec<_> = world.blockades().iter().map(|blockade| (blockade.id, blockade.soldiers)).collect();
        assert_eq!(seen, [(2, 32), (1, 20)]);
        world.apply(WorldUpdate::BlockadeGone(2));
        let expected = CnBlockade { id: 1, port: 11, from: 10, soldiers: 20, started: 5, ends: 900 };
        assert_eq!(world.blockades(), [expected]);

        let (from, to, by_sea) = (Some(10), Some(11), true);
        let shipment =
            Shipment { id: 1, from, to, resource: 1, quantity: 5, by_sea, departed: 1, arrives: 900, held_until: None };
        world.apply(WorldUpdate::Shipment(shipment.clone()));
        assert_eq!(world.shipments()[0].held_until, 0);
        world.apply(WorldUpdate::Shipment(Shipment { held_until: Some(900), ..shipment }));
        assert_eq!(world.shipments()[0].held_until, 900);
        world.apply(city(11, 8, "Capua"));
        assert_eq!((world.cities()[0].truce_until, world.cities()[0].blockade_soldiers), (77, 12));
        assert_eq!((world.cities()[0].allied_legions, world.cities()[0].allied_soldiers), (2, 28));

        assert_eq!(world.fleet_cost(Mission::Blockade), 0, "before the server says so");
        world.apply(WorldUpdate::FleetCosts { blockade: 250, escort: 100 });
        let costs = [Mission::Siege, Mission::Blockade, Mission::Escort].map(|mission| world.fleet_cost(mission));
        assert_eq!(costs, [0, 250, 100]);

        assert_eq!(world.garrison(1), None, "before the server says so");
        let garrison = |legions| Garrison { legions, soldiers: 16 * legions, towers: 2, has_walls: true, loot: 9000 };
        world.apply(WorldUpdate::Garrisons((1..=100).map(garrison).collect()));
        let expected = CnGarrison { legions: 2, soldiers: 32, towers: 2, has_walls: 1, loot: 9000 };
        assert_eq!(world.garrison(2), Some(expected));
        assert_eq!([i32::MIN, -1, 0, 9, i32::MAX].map(|strength| world.garrison(strength)), [None; 5]);

        assert_eq!(world.loot_left(12, 0), None, "nobody was there");
        let WorldUpdate::City(governed) = city(12, 0, "Tarentum") else { unreachable!() };
        world.apply(WorldUpdate::City(City { neighbour: 2, ..governed }));
        world.apply(WorldUpdate::LootLeft(LootLeft { city: 12, loot: 3000, at: 1000, whole_at: 7000 }));
        let left = |now| world.loot_left(12, now).map(|left| (left.loot, left.whole, left.whole_at));
        assert_eq!([0, 1000, 4000].map(left), [(3000, 9000, 7000), (3000, 9000, 7000), (6000, 9000, 7000)].map(Some));
        assert_eq!([left(7000), world.loot_left(11, 1000).map(|_| (0, 0, 0))], [None; 2]);
    }

    #[test]
    fn a_city_has_its_own_part_of_what_rome_trades() {
        let mut world = World::new(7);
        assert_eq!(world.rome_part(10, 5), None, "before the server says so");
        let quota = |renews, sells_left| {
            WorldUpdate::Rome(RomeQuota {
                resource: 5,
                buys_at: 125,
                sells_at: 500,
                buys_left: 8,
                sells_left,
                renews,
                city_buys: 3,
                city_sells: 2,
                lowest_price: 25,
                highest_price: 2500,
                hidden_above: 500,
            })
        };
        let used =
            |city, bought, sold, renews| WorldUpdate::RomeUsed(RomeUsed { city, resource: 5, bought, sold, renews });
        let left = |world: &World, city| {
            let part = world.rome_part(city, 5).unwrap();
            assert_eq!((part.buys, part.sells), (3, 2));
            (part.buys_left, part.sells_left)
        };
        world.apply(quota(100, 8));
        assert_eq!((world.rome()[0].lowest_price, world.rome()[0].highest_price), (25, 2500));
        assert_eq!(left(&world, 10), (3, 2));
        world.apply(quota(100, 6));
        world.apply(used(10, 1, 2, 100));
        assert_eq!((left(&world, 10), left(&world, 11)), ((2, 0), (3, 2)), "the other city has its own part");
        // a part came back, because the city did not have the denarii
        world.apply(used(10, 1, 1, 100));
        assert_eq!(left(&world, 10), (2, 1));
        // the next period: nobody has to say that everything begins again, and what comes late does not count
        world.apply(quota(200, 8));
        assert_eq!((left(&world, 10), world.rome_used.len()), ((3, 2), 0));
        world.apply(used(10, 3, 2, 100));
        assert_eq!(left(&world, 10), (3, 2));
        // a rule that changed while the city had already used more
        world.apply(used(10, 9, i32::MAX, 200));
        assert_eq!(left(&world, 10), (0, 0));
        assert_eq!([-1, 6, 256, i32::MAX].map(|resource| world.rome_part(10, resource)), [None; 4]);
    }

    #[test]
    fn a_hostile_server_cannot_fill_the_memory() {
        let mut world = World::new(1);
        for id in 0..MAX_PLACES as i64 + 10 {
            world.apply(city(id, 1, "a"));
            world.apply(WorldUpdate::Escrow { city: id, denarii: 1 });
        }
        for city in 0..MAX_MOVING as i64 + 10 {
            world.apply(WorldUpdate::RomeUsed(RomeUsed { city, resource: 1, bought: 0, sold: 0, renews: 0 }));
        }
        assert_eq!(world.rome_used.len(), MAX_MOVING);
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
