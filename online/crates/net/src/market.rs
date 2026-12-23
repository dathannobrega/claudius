//! What goods cost, what will change it, and what did not fit in a city, as the server tells it.

use crate::abi::{CnNews, CnOutside, CnPrice, CnPricePoint, EventType};
use crate::client::Event;
use claudius_protocol::{CityId, LastTrade, News, NewsId, Outside, Price, PricePoint, Resource, MAX_RESOURCES};
use std::collections::BTreeMap;

// A server could try to fill the memory. These are more than a good one ever sends
const MAX_POINTS: usize = 512;
const MAX_NEWS: usize = 32;
const MAX_CITIES: usize = 20_000;
const MAX_OUTSIDE: usize = 1000;

#[derive(Default)]
pub struct Market {
    points: BTreeMap<Resource, Vec<CnPricePoint>>,
    last: BTreeMap<Resource, LastTrade>,
    /// Of both of them, sorted by resource.
    prices: Vec<CnPrice>,
    /// The first to begin goes first.
    news: Vec<CnNews>,
    outside: Vec<CnOutside>,
    /// Loads outside of any city.
    totals: BTreeMap<CityId, i32>,
}

impl Market {
    /// The whole graph when the player comes, and later only what is new.
    pub fn price(&mut self, price: Price) {
        if usize::from(price.resource) >= MAX_RESOURCES || price.points.is_empty() {
            return;
        }
        let points = self.points.entry(price.resource).or_default();
        if price.points.len() > 1 {
            points.clear();
        }
        points.extend(price.points.iter().take(MAX_POINTS).map(c_point));
        let too_many = points.len().saturating_sub(MAX_POINTS);
        points.drain(..too_many);
        self.sort();
    }

    pub fn last_trade(&mut self, last: LastTrade) {
        if usize::from(last.resource) < MAX_RESOURCES {
            self.last.insert(last.resource, last);
            self.sort();
        }
    }

    fn sort(&mut self) {
        let mut resources: Vec<Resource> = self.points.keys().chain(self.last.keys()).copied().collect();
        resources.sort_unstable();
        resources.dedup();
        let price = |&resource: &Resource| {
            let points = self.points.get(&resource).map_or(&[][..], |points| points);
            let now = points.last();
            let last = self.last.get(&resource);
            CnPrice {
                resource: resource.into(),
                sells_at: now.map_or(0, |point| point.sells_at),
                buys_at: now.map_or(0, |point| point.buys_at),
                last_price: last.map_or(0, |last| last.unit_price),
                last_at: last.map_or(0, |last| last.at),
                points: points.len() as i32,
            }
        };
        self.prices = resources.iter().map(price).collect();
    }

    pub fn news_come(&mut self, news: News) {
        self.news_go(news.id);
        if self.news.len() < MAX_NEWS {
            self.news.push(CnNews {
                id: news.id,
                resource: news.resource.into(),
                percent: news.percent,
                starts: news.starts,
                ends: news.ends,
            });
            self.news.sort_by_key(|news| (news.starts, news.id));
        }
    }

    pub fn news_go(&mut self, id: NewsId) {
        self.news.retain(|news| news.id != id);
    }

    pub fn outside(&mut self, outside: Outside) {
        let resource = i32::from(outside.resource);
        self.outside.retain(|old| (old.city, old.resource) != (outside.city, resource));
        if outside.loads > 0 && self.outside.len() < MAX_OUTSIDE {
            self.outside.push(CnOutside {
                city: outside.city,
                resource,
                loads: outside.loads,
                loses: outside.loses,
                loses_at: outside.loses_at.unwrap_or(0),
            });
            self.outside.sort_by_key(|outside| (outside.city, outside.resource));
        }
    }

    pub fn total(&mut self, city: CityId, loads: i32) {
        if loads <= 0 {
            self.totals.remove(&city);
        } else if self.totals.len() < MAX_CITIES || self.totals.contains_key(&city) {
            self.totals.insert(city, loads);
        }
    }

    pub fn total_of(&self, city: CityId) -> i32 {
        self.totals.get(&city).copied().unwrap_or(0)
    }

    pub fn prices(&self) -> &[CnPrice] {
        &self.prices
    }

    /// The oldest one is the first.
    pub fn point(&self, resource: Resource, index: usize) -> Option<CnPricePoint> {
        self.points.get(&resource)?.get(index).copied()
    }

    pub fn news(&self) -> &[CnNews] {
        &self.news
    }

    pub fn goods_outside(&self) -> &[CnOutside] {
        &self.outside
    }
}

fn c_point(point: &PricePoint) -> CnPricePoint {
    CnPricePoint { at: point.at, sells_at: point.sells_at, buys_at: point.buys_at }
}

/// Only while the player is there: what happened before is in the list.
pub fn news_event(news: &News) -> Event {
    Event {
        id: news.id,
        resource: news.resource.into(),
        value: news.percent,
        time: news.starts,
        ..Event::new(EventType::News)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(at: i64) -> PricePoint {
        PricePoint { at, sells_at: 50, buys_at: 40 }
    }

    #[test]
    fn the_graph_grows() {
        let mut market = Market::default();
        market.price(Price { resource: 7, points: vec![point(1), point(2)] });
        market.price(Price { resource: 7, points: vec![PricePoint { sells_at: 62, ..point(3) }] });
        market.last_trade(LastTrade { resource: 7, unit_price: 55, at: 9 });
        market.last_trade(LastTrade { resource: 10, unit_price: 90, at: 8 });
        let timber = CnPrice { resource: 7, sells_at: 62, buys_at: 40, last_price: 55, last_at: 9, points: 3 };
        let iron = CnPrice { resource: 10, sells_at: 0, buys_at: 0, last_price: 90, last_at: 8, points: 0 };
        assert_eq!(market.prices(), [timber, iron]);
        assert_eq!([0, 2, 3].map(|index| market.point(7, index).map(|point| point.at)), [Some(1), Some(3), None]);
        // the player comes back
        market.price(Price { resource: 7, points: vec![point(5), point(6)] });
        assert_eq!(market.prices()[0].points, 2);
    }

    #[test]
    fn a_hostile_server_cannot_fill_the_memory() {
        let mut market = Market::default();
        for at in 0..2000 {
            market.price(Price { resource: 7, points: vec![point(at)] });
            market.news_come(News { id: at, resource: 7, percent: 140, starts: -at, ends: 0 });
            market.outside(Outside { city: at, resource: 7, loads: 1, loses: 1, loses_at: None });
        }
        market.price(Price { resource: 7, points: Vec::new() });
        market.price(Price { resource: 200, points: vec![point(1)] });
        assert_eq!((market.prices().len(), market.prices()[0].points as usize), (1, MAX_POINTS));
        assert_eq!(market.point(7, MAX_POINTS - 1).unwrap().at, 1999, "the present price is always there");
        assert_eq!((market.news().len(), market.goods_outside().len()), (MAX_NEWS, MAX_OUTSIDE));
    }

    #[test]
    fn what_is_outside_comes_and_goes() {
        let mut market = Market::default();
        let some = Outside { city: 5, resource: 7, loads: 30, loses: 2, loses_at: Some(99) };
        market.outside(some);
        market.outside(Outside { resource: 6, loses_at: None, ..some });
        market.total(5, 60);
        market.total(6, 10);
        let expected = CnOutside { city: 5, resource: 6, loads: 30, loses: 2, loses_at: 0 };
        assert_eq!(market.goods_outside(), [expected, CnOutside { resource: 7, loses_at: 99, ..expected }]);
        market.outside(Outside { loads: 0, ..some });
        market.total(6, 0);
        assert_eq!(market.goods_outside(), [expected]);
        assert_eq!([5, 6, 7].map(|city| market.total_of(city)), [60, 0, 0]);
    }
}
