//! The rules with which the cities of the player buy and sell by themselves, as the server tells them.

use crate::abi::{CnRuleLimits, CnTradeRule, SIDE_BUY, SIDE_SELL};
use claudius_protocol::{CityId, OrderId, Resource, RuleLimits, RuleStatus, RuleUpdate, Side, MAX_RESOURCES};
use std::collections::BTreeSet;

// A server could try to fill the memory. These are more than a good one ever sends
const MAX_CITIES: usize = 200;
const MAX_RULES: usize = MAX_CITIES * MAX_RESOURCES;

#[derive(Default)]
pub struct TradeRules {
    /// By city and resource.
    rules: Vec<CnTradeRule>,
    limits: Vec<CnRuleLimits>,
    orders: BTreeSet<OrderId>,
}

impl TradeRules {
    pub fn apply(&mut self, update: RuleUpdate) {
        match update {
            RuleUpdate::Rule(status) => {
                self.remove(status.city, status.rule.resource);
                if usize::from(status.rule.resource) < MAX_RESOURCES && self.rules.len() < MAX_RULES {
                    self.rules.push(c_rule(&status));
                    self.rules.sort_by_key(|rule| (rule.city, rule.resource));
                }
            }
            RuleUpdate::Gone { city, resource } => self.remove(city, resource),
            RuleUpdate::Limits(limits) => {
                self.limits.retain(|old| old.city != limits.city);
                if self.limits.len() < MAX_CITIES {
                    self.limits.push(c_limits(&limits));
                }
            }
            RuleUpdate::Order(id) => {
                if self.orders.len() < MAX_RULES {
                    self.orders.insert(id);
                }
            }
        }
    }

    fn remove(&mut self, city: CityId, resource: Resource) {
        self.rules.retain(|old| (old.city, old.resource) != (city, resource.into()));
    }

    pub fn order_gone(&mut self, id: OrderId) {
        self.orders.remove(&id);
    }

    pub fn rules(&self) -> &[CnTradeRule] {
        &self.rules
    }

    pub fn limits_of(&self, city: CityId) -> Option<CnRuleLimits> {
        self.limits.iter().find(|limits| limits.city == city).copied()
    }

    pub fn placed(&self, order: OrderId) -> bool {
        self.orders.contains(&order)
    }
}

fn c_rule(status: &RuleStatus) -> CnTradeRule {
    CnTradeRule {
        city: status.city,
        resource: status.rule.resource.into(),
        side: match status.rule.side {
            Side::Buy => SIDE_BUY,
            Side::Sell => SIDE_SELL,
        },
        unit_price: status.rule.unit_price,
        amount: status.rule.amount,
        state: status.state as i32,
        loads: status.loads,
        denarii: status.denarii,
    }
}

fn c_limits(limits: &RuleLimits) -> CnRuleLimits {
    CnRuleLimits {
        city: limits.city,
        budget: limits.budget,
        is_paused: limits.is_paused.into(),
        spent: limits.spent,
        treasury: limits.treasury,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use claudius_protocol::{RuleState, TradeRule};

    fn status(city: CityId, resource: Resource, unit_price: i32) -> RuleUpdate {
        let rule = TradeRule { resource, side: Side::Sell, unit_price, amount: 10 };
        RuleUpdate::Rule(RuleStatus { city, rule, state: RuleState::Waiting, loads: 3, denarii: 210 })
    }

    #[test]
    fn a_good_of_a_city_has_one_rule() {
        let mut rules = TradeRules::default();
        for update in [status(5, 7, 70), status(5, 1, 30), status(4, 7, 60), status(5, 7, 75)] {
            rules.apply(update);
        }
        let known: Vec<_> = rules.rules().iter().map(|rule| (rule.city, rule.resource, rule.unit_price)).collect();
        assert_eq!(known, [(4, 7, 60), (5, 1, 30), (5, 7, 75)]);
        rules.apply(RuleUpdate::Gone { city: 5, resource: 7 });
        rules.apply(RuleUpdate::Gone { city: 5, resource: 7 });
        assert_eq!(rules.rules().len(), 2);

        let limits = RuleLimits { city: 5, budget: 6000, is_paused: false, spent: 0, treasury: 500 };
        rules.apply(RuleUpdate::Limits(limits));
        rules.apply(RuleUpdate::Limits(RuleLimits { is_paused: true, ..limits }));
        assert_eq!(rules.limits_of(5).map(|limits| (limits.budget, limits.is_paused)), Some((6000, 1)));
        assert_eq!(rules.limits_of(4), None);

        rules.apply(RuleUpdate::Order(77));
        assert!(rules.placed(77) && !rules.placed(76));
        rules.order_gone(77);
        assert!(!rules.placed(77));
    }

    #[test]
    fn a_server_cannot_fill_the_memory() {
        let mut rules = TradeRules::default();
        rules.apply(status(1, 255, 70));
        assert_eq!(rules.rules(), []);
        for city in 0..1000 {
            for resource in 0..20 {
                rules.apply(status(city, resource, 70));
                rules.apply(RuleUpdate::Order(city * 100 + i64::from(resource)));
            }
            rules.apply(RuleUpdate::Limits(RuleLimits { city, budget: 1, is_paused: false, spent: 0, treasury: 0 }));
        }
        assert_eq!((rules.rules.len(), rules.limits.len(), rules.orders.len()), (MAX_RULES, MAX_CITIES, MAX_RULES));
    }
}
