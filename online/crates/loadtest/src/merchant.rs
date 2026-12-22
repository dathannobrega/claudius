//! A player who trades without thinking: with other players, and sometimes with Rome.

use claudius_net::abi::{ReplyCode, SIDE_BUY, SIDE_SELL};
use claudius_net::{Client, Event};
use claudius_protocol::CityId;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// What everybody sells and buys, few goods so that the orders meet, and what a load costs in the original game: wheat,
/// iron, marble, pottery, oil.
const GOODS: [(i32, i32); 5] = [(1, 28), (10, 60), (11, 200), (15, 180), (17, 180)];

#[derive(Clone, Debug, Default)]
pub struct Trades {
    pub asked: u64,
    pub accepted: u64,
    /// By the rules of the market, with the reason.
    pub refused: HashMap<i32, u64>,
    pub done: u64,
    pub failed: u64,
    /// From each request to its answer.
    pub waits: Vec<Duration>,
}

pub struct Merchant {
    random: crate::governor::Random,
    waiting: HashMap<i32, Instant>,
    pub trades: Trades,
}

impl Merchant {
    pub fn new(number: u64) -> Merchant {
        let random = crate::governor::Random::new(number ^ 0x5eed);
        Merchant { random, waiting: HashMap::new(), trades: Trades::default() }
    }

    pub fn trade(&mut self, client: &mut Client, city: CityId) {
        let (resource, price) = GOODS[self.random.below(GOODS.len() as i32) as usize];
        let side = if self.random.below(2) == 0 { SIDE_BUY } else { SIDE_SELL };
        let quantity = 1 + self.random.below(8);
        let mine = client.orders().iter().filter(|order| order.mine != 0).map(|order| order.id).next();
        let request = match (self.random.below(10), mine) {
            (0, _) => client.trade_with_rome(city, side, resource, 1 + quantity / 4),
            (1..=3, Some(order)) => client.cancel_order(order),
            _ => client.place_order(city, side, resource, quantity, price * (80 + self.random.below(41)) / 100),
        };
        self.trades.asked += 1;
        self.waiting.insert(request, Instant::now());
    }

    /// `EventType::Reply`, maybe of a request of somebody else.
    pub fn on_reply(&mut self, event: &Event) {
        let Some(asked) = self.waiting.remove(&event.request) else { return };
        self.trades.waits.push(asked.elapsed());
        if event.value == ReplyCode::Ok as i32 {
            self.trades.accepted += 1;
        } else {
            *self.trades.refused.entry(event.value).or_default() += 1;
        }
    }
}
