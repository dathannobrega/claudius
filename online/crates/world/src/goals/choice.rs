//! What Rome asks for. Only the choice, from what is known of the city: nothing here reads or writes anything.

use super::config::GoalsConfig;
use crate::economy;
use claudius_protocol::{RequestKind, Resource};
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wish {
    /// From 1 on. 0: not one of the first steps.
    pub step: u8,
    pub kind: RequestKind,
    pub resource: Resource,
    pub target: i32,
}

/// The guide of the first hour in its order, from 1 to `FIRST_STEPS`.
pub fn step(config: &GoalsConfig, step: u8) -> Wish {
    let (kind, target) = match step {
        1 => (RequestKind::People, config.first_steps.settlers),
        2 => (RequestKind::Food, 1),
        3 => (RequestKind::Sell, 1),
        4 => (RequestKind::Buy, 1),
        5 => (RequestKind::People, config.first_steps.people),
        6 => (RequestKind::Taxes, config.first_steps.taxed),
        _ => (RequestKind::Legions, 1),
    };
    Wish { step, kind, resource: 0, target }
}

/// What matters of a city and of the empire around it.
#[derive(Clone, Debug, Default)]
pub struct Situation {
    pub population: i32,
    pub best_population: i32,
    pub best_culture: i32,
    pub best_prosperity: i32,
    /// What its land gives, and what the lands of the cities of others give.
    pub own_land: Vec<Resource>,
    pub other_lands: Vec<Resource>,
    pub other_cities: i32,
}

type What = (RequestKind, Resource);

/// Another request besides the `open` ones, if possible of a kind that is neither open nor the `last` one. The same `seed`
/// always gives the same.
pub fn choose(
    config: &GoalsConfig,
    situation: &Situation,
    open: &[What],
    last: Option<What>,
    seed: u64,
) -> Option<Wish> {
    let mut random = StdRng::seed_from_u64(seed);
    let is_open = |wish: &Wish| open.contains(&(wish.kind, wish.resource));
    let mut wishes = wishes(config, situation);
    // a war is never the only thing to do
    wishes.retain(|(_, wish)| !is_open(wish) && (wish.kind != RequestKind::Victory || !open.is_empty()));
    let is_new = |wish: &Wish| {
        let same_kind = |&(kind, _): &What| kind == wish.kind;
        !open.iter().any(same_kind) && !last.iter().any(same_kind)
    };
    let is_other = |wish: &Wish| last != Some((wish.kind, wish.resource));
    for is_good in [&is_new as &dyn Fn(&Wish) -> bool, &is_other, &|_| true] {
        let good: Vec<&(f64, Wish)> = wishes.iter().filter(|(_, wish)| is_good(wish)).collect();
        let total: f64 = good.iter().map(|(weight, _)| weight).sum();
        let mut left = random.random::<f64>() * total;
        for (weight, wish) in &good {
            left -= weight;
            if left < 0.0 {
                return Some(*wish);
            }
        }
        if let Some((_, wish)) = good.last() {
            return Some(*wish);
        }
    }
    None
}

/// Everything that makes sense for this city, and how often it should come.
fn wishes(config: &GoalsConfig, situation: &Situation) -> Vec<(f64, Wish)> {
    let sizes = &config.sizes;
    let mut wishes = Vec::new();
    let mut add = |weight, kind, resource, target| wishes.push((weight, Wish { step: 0, kind, resource, target }));

    let people = i64::from(situation.population.max(0));
    let value = i64::from(sizes.sell) + i64::from(sizes.sell_per_1000) * people / 1000;
    let loads = |value: i64, price: i32| {
        let loads = (value / i64::from(price)).clamp(2, i64::from(sizes.most_loads).max(2)) as i32;
        if loads >= 10 {
            loads / 5 * 5
        } else {
            loads
        }
    };
    let priced = |lands: &[Resource]| -> Vec<(Resource, i32)> {
        lands.iter().filter_map(|&resource| Some((resource, economy::price(resource)?))).collect()
    };
    let own = priced(&situation.own_land);
    for &(resource, price) in &own {
        add(3.0 / own.len() as f64, RequestKind::Sell, resource, loads(value, price));
    }
    let mut lacking = priced(&situation.other_lands);
    lacking.retain(|(resource, _)| !situation.own_land.contains(resource));
    for &(resource, price) in &lacking {
        let value = value * i64::from(sizes.buy_percent) / 100;
        add(3.0 / lacking.len() as f64, RequestKind::Buy, resource, loads(value, price));
    }

    let best = i64::from(situation.best_population.max(0));
    let more = (best * i64::from(sizes.growth_percent) / 100).max(50);
    add(3.0, RequestKind::People, 0, ((best + more + 49) / 50 * 50).min(i32::MAX.into()) as i32);
    for (kind, best) in
        [(RequestKind::Culture, situation.best_culture), (RequestKind::Prosperity, situation.best_prosperity)]
    {
        if best < 100 {
            add(2.0, kind, 0, (best.max(0) + sizes.rating).min(100));
        }
    }
    if situation.other_cities >= 2 {
        let partners = (2 + situation.population / 1500).min(sizes.partners).min(situation.other_cities);
        add(2.0, RequestKind::Partners, 0, partners);
    }
    if situation.population >= sizes.siege_population && situation.other_cities > 0 {
        add(1.0, RequestKind::Victory, 0, 1);
    }
    wishes
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const WHEAT: Resource = 1;
    const CLAY: Resource = 6;
    const IRON: Resource = 10;
    const MARBLE: Resource = 11;

    fn city(population: i32) -> Situation {
        Situation {
            population,
            best_population: population,
            best_culture: 20,
            best_prosperity: 97,
            own_land: vec![WHEAT, CLAY],
            other_lands: vec![WHEAT, IRON, MARBLE],
            other_cities: 5,
        }
    }

    /// What comes in many choices.
    fn all(situation: &Situation, open: &[What], last: Option<What>) -> HashSet<(RequestKind, Resource, i32)> {
        let config = GoalsConfig::default();
        let choose = |seed| choose(&config, situation, open, last, seed);
        (0..500).filter_map(choose).map(|wish| (wish.kind, wish.resource, wish.target)).collect()
    }

    #[test]
    fn everything_fits_the_city() {
        let expected = [
            (RequestKind::Sell, WHEAT, 25),
            (RequestKind::Sell, CLAY, 15),
            (RequestKind::Buy, IRON, 5),
            (RequestKind::Buy, MARBLE, 2),
            (RequestKind::People, 0, 950),
            (RequestKind::Culture, 0, 25),
            (RequestKind::Prosperity, 0, 100),
            (RequestKind::Partners, 0, 2),
        ];
        assert_eq!(all(&city(800), &[], None), expected.into());
        // a small city, or the first request of all, is never sent to war
        assert!(!all(&city(1499), &[(RequestKind::People, 0)], None).contains(&(RequestKind::Victory, 0, 1)));
        assert!(!all(&city(5000), &[], None).contains(&(RequestKind::Victory, 0, 1)));
        assert!(all(&city(1500), &[(RequestKind::People, 0)], None).contains(&(RequestKind::Victory, 0, 1)));
    }

    #[test]
    fn nothing_comes_twice() {
        let (sell, people) = ((RequestKind::Sell, WHEAT), (RequestKind::People, 0));
        let kinds: HashSet<RequestKind> = all(&city(800), &[sell], Some(people)).iter().map(|wish| wish.0).collect();
        assert!(!kinds.contains(&RequestKind::Sell) && !kinds.contains(&RequestKind::People) && kinds.len() == 4);

        // alone in the world, with everything already done: there is always something left
        let alone =
            Situation { best_culture: 100, best_prosperity: 100, own_land: vec![WHEAT, CLAY], ..Default::default() };
        assert_eq!(all(&alone, &[sell, people], None), [(RequestKind::Sell, CLAY, 7)].into());
        assert_eq!(
            all(&alone, &[sell, (RequestKind::Sell, CLAY)], Some(people)),
            [(RequestKind::People, 0, 50)].into()
        );
        assert_eq!(all(&alone, &[sell, (RequestKind::Sell, CLAY), people], None), [].into());
    }

    #[test]
    fn large_and_strange_numbers() {
        let huge = Situation { population: i32::MAX, best_population: i32::MAX, ..city(0) };
        for (kind, _, target) in all(&huge, &[(RequestKind::Culture, 0)], None) {
            assert!(target > 0, "{kind:?} {target}");
        }
        let strange =
            Situation { population: -5, best_population: -5, best_culture: -3, own_land: vec![0, 20, 99], ..city(0) };
        for (kind, _, target) in all(&strange, &[], None) {
            assert!(target > 0 && kind != RequestKind::Sell, "{kind:?} {target}");
        }
    }
}
