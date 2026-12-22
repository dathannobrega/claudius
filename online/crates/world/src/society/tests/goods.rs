use super::Scene;
use crate::empire::Outgoing;
use crate::war::tests::scene::{Governor, DAY, HOUR, MINUTE};
use claudius_protocol::kinds::*;
use claudius_protocol::{MissedKind, Mission, RequestError, SimInput, SocietyNotice, StreamKey, WorldUpdate};

const WHEAT: u8 = 1;
const MARBLE: u8 = 11;

impl Scene {
    /// What a city is asked to give away.
    async fn exports(&self, city: i64) -> Vec<SimInput> {
        let mut inputs = self.inbox(StreamKey::City(city)).await;
        inputs.retain(|input| input.kind == SYS_EXPORT);
        inputs
    }

    /// The city answers with so many loads, or with all of them.
    async fn hand_over(&mut self, city: i64, most: i32) {
        for input in self.exports(city).await {
            let [low, high, resource, amount, _] = input.args[..] else { panic!("{input:?}") };
            let args = [low, high, resource, amount, amount.min(most)];
            self.event(StreamKey::City(city), EVT_EXPORTED, &args).await;
        }
    }

    /// The city takes everything that is at its gates. Returns the resources and loads.
    async fn take_in(&mut self, city: i64) -> Vec<(i32, i32)> {
        let mut taken = Vec::new();
        for input in self.inbox(StreamKey::City(city)).await {
            if input.kind == SYS_IMPORT {
                let [low, high, resource, amount, _] = input.args[..] else { panic!("{input:?}") };
                self.event(StreamKey::City(city), EVT_IMPORTED, &[low, high, resource, amount, amount]).await;
                taken.push((resource, amount));
            }
        }
        taken
    }

    async fn sent_today(&self, account: i64) -> (i32, i32) {
        let (_, loads, to_allies) = self.snapshot(account).await.sent;
        (loads, to_allies)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_load_of_wheat_for_a_friend() {
    let mut scene = Scene::new().await;
    let (a, b): (Governor, Governor) = scene.two_cities().await;
    let [c] = scene.governors().await;
    scene.give(a, b.1, WHEAT, 30).await.unwrap();
    assert_eq!(scene.told(), [], "the city has not given anything yet");
    assert_eq!(scene.sent_today(a.0).await, (30, 0));
    scene.hand_over(a.1, 20).await;
    let arrives = scene.now + 30 * MINUTE * 1000;
    let left = SocietyNotice::GoodsLeft { from: a.1, to: b.1, resource: WHEAT, quantity: 20, arrives };
    assert_eq!(scene.told(), [(a.0, left.clone()), (b.0, left)]);
    assert_eq!(scene.sent_today(a.0).await, (20, 0), "what the city did not have does not count");
    scene.pass(30 * MINUTE - 1).await;
    assert_eq!(scene.told(), []);
    scene.pass(1).await;
    let arrived = SocietyNotice::GoodsArrived { from: a.1, to: b.1, resource: WHEAT, quantity: 20 };
    assert_eq!(scene.told(), [(a.0, arrived.clone()), (b.0, arrived)]);
    assert_eq!(scene.take_in(b.1).await, [(i32::from(WHEAT), 20)]);
    // nobody was connected, and only one of them has got something
    let sql = format!("select account from missed where city = {} and kind = ", a.1);
    assert_eq!(scene.number(&format!("{sql}{}", MissedKind::GoodsReceived as i16)).await, b.0);

    // a city without wheat
    scene.give(a, b.1, WHEAT, 30).await.unwrap();
    scene.hand_over(a.1, 0).await;
    let missing = SocietyNotice::GoodsMissing { from: a.1, to: b.1, resource: WHEAT };
    assert_eq!(scene.told(), [(a.0, missing)]);
    assert_eq!(scene.sent_today(a.0).await, (20, 0));
    scene.check_views(&[a.0, b.0, c.0]).await;
    scene.check().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_cannot_be_sent() {
    let scene = Scene::new().await;
    let [a, b, c] = scene.governors().await;
    for (resource, quantity) in [(0, 10), (20, 10), (99, 10), (255, 10), (WHEAT, 0), (WHEAT, -5), (WHEAT, 201)] {
        assert_eq!(scene.give(a, b.1, resource, quantity).await, Err(RequestError::Invalid), "{resource} {quantity}");
    }
    assert_eq!(scene.give(a, a.1, WHEAT, 10).await, Err(RequestError::Invalid));
    assert_eq!(scene.give(a, 99, WHEAT, 10).await, Err(RequestError::NotFound));
    assert_eq!(scene.give((a.0, 99), b.1, WHEAT, 10).await, Err(RequestError::NotFound));
    // from the warehouses of somebody else
    assert_eq!(scene.give((a.0, b.1), a.1, WHEAT, 10).await, Err(RequestError::NotYours));
    scene.execute(&format!("update cities set neighbour = 1 where id = {}", c.1)).await;
    assert_eq!(scene.give(a, c.1, WHEAT, 10).await, Err(RequestError::Neighbour));
    scene.execute(&format!("update cities set battle = 5 where id = {}", a.1)).await;
    assert_eq!(scene.give(a, b.1, WHEAT, 10).await, Err(RequestError::Besieged));
    // who is besieged can be helped: it waits at the gates
    assert!(scene.give(b, a.1, WHEAT, 10).await.is_ok());
    assert_eq!(scene.exports(a.1).await, []);
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_feeds_a_city_from_many_accounts() {
    let mut scene = Scene::new().await;
    let [a, b, c, d, e] = scene.governors().await;
    scene.give(a, e.1, MARBLE, 60).await.unwrap();
    assert_eq!(scene.give(a, b.1, MARBLE, 41).await, Err(RequestError::LimitReached));
    scene.give(a, b.1, MARBLE, 40).await.unwrap();
    assert_eq!(scene.give(a, c.1, WHEAT, 1).await, Err(RequestError::LimitReached));
    // two hundred for the same one, from everybody together
    scene.give(b, e.1, MARBLE, 100).await.unwrap();
    assert_eq!(scene.give(c, e.1, MARBLE, 41).await, Err(RequestError::LimitReached));
    scene.give(c, e.1, WHEAT, 40).await.unwrap();
    assert_eq!(scene.give(d, e.1, WHEAT, 1).await, Err(RequestError::LimitReached));
    // allies are counted apart, and may do more
    scene.alliance("Pax Romana", &[d.0, e.0, a.0]).await;
    scene.give(d, e.1, MARBLE, 200).await.unwrap();
    assert_eq!(scene.give(d, e.1, MARBLE, 101).await, Err(RequestError::LimitReached));
    scene.give(d, e.1, MARBLE, 100).await.unwrap();
    scene.give(a, e.1, MARBLE, 200).await.unwrap();
    assert_eq!(scene.sent_today(a.0).await, (100, 200));
    assert_eq!(scene.sent_today(d.0).await, (0, 300));
    // the next day everything begins again, at midnight
    let to_midnight = DAY - scene.now / 1000 % DAY;
    scene.pass(to_midnight - 1).await;
    assert_eq!(scene.give(a, b.1, WHEAT, 1).await, Err(RequestError::LimitReached));
    scene.pass(1).await;
    assert_eq!(scene.sent_today(a.0).await, (0, 0));
    for _ in 0..20 {
        scene.give(a, b.1, WHEAT, 1).await.unwrap();
    }
    assert_eq!(scene.give(a, b.1, WHEAT, 1).await, Err(RequestError::LimitReached), "small ones are a nuisance");
    scene.check_views(&[a.0, b.0, c.0, d.0, e.0]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn blockades_stop_help_too() {
    let mut scene = Scene::new().await;
    let [a, b, enemy, inland] = scene.governors().await;
    scene.execute(&format!("update slots set coastal = id <> (select slot from cities where id = {})", inland.1)).await;
    scene.give(a, b.1, WHEAT, 50).await.unwrap();
    scene.fleet(enemy, b.1, Mission::Blockade, 1, &[16]).await;
    while scene.blockades().await.is_empty() {
        scene.after(HOUR).await;
    }
    // not by sea, neither to it nor from it
    assert_eq!(scene.give(a, b.1, WHEAT, 10).await, Err(RequestError::Refused));
    assert_eq!(scene.give(b, a.1, WHEAT, 10).await, Err(RequestError::Refused));
    scene.give(inland, b.1, WHEAT, 10).await.unwrap();
    scene.told();
    // what was asked for before leaves now, and is searched like anything else
    scene.hand_over(a.1, i32::MAX).await;
    scene.after(2 * HOUR).await;
    assert!(!scene.told().iter().any(|(_, notice)| matches!(notice, SocietyNotice::GoodsArrived { .. })));
    scene.peace(b.0, enemy.0).await;
    scene.after(MINUTE).await;
    let captured = scene.number("select captured from blockades").await as i32;
    assert!(captured > 0);
    let arrived = SocietyNotice::GoodsArrived { from: a.1, to: b.1, resource: WHEAT, quantity: 50 - captured };
    assert!(scene.told().contains(&(a.0, arrived)));
    scene.check().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_city_that_answers_late() {
    let mut scene = Scene::new().await;
    let [a, b] = scene.governors().await;
    scene.give(a, b.1, WHEAT, 30).await.unwrap();
    let asked = scene.exports(a.1).await.remove(0);
    scene.pass(10 * DAY).await;
    let [low, high, resource, amount, _] = asked.args[..] else { panic!("{asked:?}") };
    for _ in 0..2 {
        // an event that comes again changes nothing
        scene.event(StreamKey::City(a.1), EVT_EXPORTED, &[low, high, resource, amount, amount]).await;
    }
    assert_eq!(scene.number("select coalesce(sum(quantity), 0)::bigint from shipments").await, 30);
    let is_seen = |outgoing: &Outgoing| match outgoing {
        Outgoing::Private(account, WorldUpdate::Shipment(_)) => *account == b.0,
        _ => false,
    };
    assert!(scene.listen().iter().any(is_seen), "like any other shipment");
    scene.pass(HOUR).await;
    assert_eq!(scene.take_in(b.1).await, [(i32::from(WHEAT), 30)]);
    let arrived = SocietyNotice::GoodsArrived { from: a.1, to: b.1, resource: WHEAT, quantity: 30 };
    assert_eq!(scene.told(), [(a.0, arrived.clone()), (b.0, arrived)]);
    assert_eq!(scene.number("select count(*) from gifts").await, 0, "nobody needs to know it any more");
    scene.check().await;
}
