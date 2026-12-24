//! A player who makes war without a reason: against anybody, and he commands without a plan.

use crate::governor::Random;
use claudius_net::abi::{CnBattle, EventType, MissionCode, ReplyCode};
use claudius_net::{Client, Event};
use claudius_protocol::kinds::{
    CMD_LEGION_LAYOUT, CMD_LEGION_MOVE, CMD_LEGION_RALLY, CMD_LEGION_RETURN, CMD_LEGION_STANCE, CMD_LEGION_WITHDRAW,
    FACTION_ATTACKER, FACTION_CITY,
};
use claudius_protocol::{BattleId, CityId, SimInput, StreamKey};
use std::collections::{HashMap, HashSet};

/// The first forts of a grown city, see `citygen --garrison`.
const FORMATIONS: [i32; 5] = [1, 2, 3, 4, 5];
/// Formations of a battle: those of the city, and then the invaders.
const FORMATIONS_IN_BATTLE: i32 = 16;
const LAYOUTS: i32 = 7;

#[derive(Clone, Debug, Default)]
pub struct Wars {
    pub asked: u64,
    pub sent: u64,
    /// By the rules of the war, with the reason.
    pub refused: HashMap<i32, u64>,
    pub approaching: u64,
    /// Sieges of this player, on one side or the other.
    pub sieges: u64,
    /// Those that he came to play.
    pub played: u64,
    pub over: u64,
    pub won: u64,
    /// On one side or the other.
    pub blockades: u64,
    pub sea_battles: u64,
}

pub struct Warrior {
    random: Random,
    waiting: HashSet<i32>,
    played: HashSet<BattleId>,
    pub wars: Wars,
}

impl Warrior {
    pub fn new(number: u64) -> Warrior {
        let random = Random::new(number ^ 0x3a55);
        Warrior { random, waiting: HashSet::new(), played: HashSet::new(), wars: Wars::default() }
    }

    pub fn attack(&mut self, client: &mut Client, city: CityId) {
        let others: Vec<_> =
            client.cities().iter().filter(|other| other.mine == 0).map(|c| (c.id, c.slot, c.neighbour > 0)).collect();
        if others.is_empty() {
            return;
        }
        let (target, slot, is_neighbour) = others[self.random.below(others.len() as i32) as usize];
        let land = client.slots().iter().find(|place| place.id == slot).map_or(0, |place| place.produces);
        // something that the land gives, or nothing but the loot. The market also has goods that cannot be a tribute
        let goods: Vec<i32> = (1..63).filter(|resource| land >> resource & 1 != 0).collect();
        let demand = match self.random.below(goods.len() as i32 + 1) {
            0 => 0,
            _ if is_neighbour => 0,
            n => goods[n as usize - 1],
        };
        let legions = &FORMATIONS[self.random.below(3) as usize..];
        self.wars.asked += 1;
        // some of them go to a port, to close it or to keep it open
        let home = client.cities().iter().find(|known| known.id == city).map_or(0, |known| known.slot);
        let has_ships = client.slots().iter().filter(|place| [home, slot].contains(&place.id) && place.coastal != 0);
        let request = match self.random.below(8) {
            0 if has_ships.count() == 2 => client.send_fleet(city, target, legions, MissionCode::Escort as i32),
            1 | 2 if client.slots().iter().any(|place| place.id == slot && place.coastal != 0) => {
                client.send_fleet(city, target, legions, MissionCode::Blockade as i32)
            }
            _ => client.send_march(city, target, legions, demand),
        };
        self.waiting.insert(request);
    }

    /// The siege that this player should be playing now. Whoever is attacked always comes, the attacker half of the times.
    pub fn battle(&mut self, client: &mut Client) -> Option<CnBattle> {
        let mine = |battle: &&CnBattle| match battle.my_faction as u8 {
            _ if battle.is_over != 0 => false,
            FACTION_CITY => true,
            FACTION_ATTACKER => battle.id % 2 == 0,
            _ => false,
        };
        // the own city first
        client.battles().iter().filter(mine).min_by_key(|battle| (battle.my_faction, battle.id)).copied()
    }

    pub fn entered(&mut self, place: StreamKey) {
        if let StreamKey::Battle(battle) = place {
            self.wars.played += u64::from(self.played.insert(battle));
        }
    }

    /// Without a simulation nobody knows where the legions are, so many orders are refused. That is part of the test.
    pub fn next_order(&mut self, faction: u8) -> SimInput {
        let legion = 1 + self.random.below(FORMATIONS_IN_BATTLE);
        let (x, y) = (self.random.below(120), self.random.below(120));
        let (kind, args) = match self.random.below(10) {
            0 => (CMD_LEGION_RETURN, vec![legion]),
            1..=2 => (CMD_LEGION_LAYOUT, vec![legion, self.random.below(LAYOUTS)]),
            3 => (CMD_LEGION_RALLY, vec![legion, x, y, self.random.below(LAYOUTS)]),
            4 => (CMD_LEGION_WITHDRAW, vec![legion, x, y]),
            5 => (CMD_LEGION_STANCE, vec![legion, self.random.below(2)]),
            _ => (CMD_LEGION_MOVE, vec![legion, x, y]),
        };
        SimInput::new(kind, faction, args)
    }

    pub fn on_event(&mut self, client: &mut Client, event: &Event) {
        match event.kind {
            EventType::Reply if self.waiting.remove(&event.request) => {
                if event.value == ReplyCode::Ok as i32 {
                    self.wars.sent += 1;
                } else {
                    *self.wars.refused.entry(event.value).or_default() += 1;
                }
            }
            EventType::ArmyApproaching | EventType::FleetApproaching => self.wars.approaching += 1,
            EventType::BlockadeStarted => self.wars.blockades += 1,
            EventType::SeaBattle => self.wars.sea_battles += 1,
            EventType::SiegeStarted => self.wars.sieges += 1,
            EventType::BattleOver => {
                let battle = client.battles().iter().find(|battle| battle.id == event.id);
                let has_won =
                    battle.is_some_and(|b| (b.my_faction == FACTION_ATTACKER.into()) == (b.attacker_won != 0));
                self.wars.over += 1;
                self.wars.won += u64::from(has_won);
            }
            _ => {}
        }
    }
}
