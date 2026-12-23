//! A player who helps with the great work: he buys from Rome what it needs, and gives it.

use crate::governor::Random;
use claudius_net::abi::{ReplyCode, WorkEvent, SIDE_BUY};
use claudius_net::{Client, Event};
use claudius_protocol::CityId;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, Default)]
pub struct Gifts {
    pub asked: u64,
    pub accepted: u64,
    pub refused: HashMap<i32, u64>,
    /// What the cities answered: gifts, and that there was nothing to give.
    pub given: u64,
    pub missing: u64,
    /// Notices of stages that are ready.
    pub stages: u64,
}

pub struct Builder {
    random: Random,
    waiting: HashSet<i32>,
    pub gifts: Gifts,
}

impl Builder {
    pub fn new(number: u64) -> Builder {
        Builder { random: Random::new(number ^ 0xb01d), waiting: HashSet::new(), gifts: Gifts::default() }
    }

    pub fn give(&mut self, client: &mut Client, city: CityId) {
        let is_wanted = |need: &&claudius_net::abi::CnWorkNeed| need.given < need.asked;
        let needs: Vec<i32> = client.work_needs().iter().filter(is_wanted).map(|need| need.resource).collect();
        if needs.is_empty() {
            return;
        }
        let resource = needs[self.random.below(needs.len() as i32) as usize];
        if resource != 0 && self.random.below(2) == 0 {
            client.trade_with_rome(city, SIDE_BUY, resource, 1 + self.random.below(5));
            return;
        }
        let quantity = if resource == 0 { 100 + self.random.below(400) } else { 1 + self.random.below(10) };
        self.gifts.asked += 1;
        self.waiting.insert(client.give_to_work(city, resource, quantity));
    }

    /// `EventType::Reply`, maybe of a request of somebody else.
    pub fn on_reply(&mut self, event: &Event) {
        if !self.waiting.remove(&event.request) {
            return;
        }
        if event.value == ReplyCode::Ok as i32 {
            self.gifts.accepted += 1;
        } else {
            *self.gifts.refused.entry(event.value).or_default() += 1;
        }
    }

    /// `EventType::Works`
    pub fn on_event(&mut self, event: &Event) {
        let gifts = &mut self.gifts;
        for (what, count) in [
            (WorkEvent::Given, &mut gifts.given),
            (WorkEvent::Missing, &mut gifts.missing),
            (WorkEvent::StageDone, &mut gifts.stages),
        ] {
            *count += u64::from(event.side == what as i32);
        }
    }
}
