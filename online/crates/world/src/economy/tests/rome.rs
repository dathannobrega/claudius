use super::scene::{brief, IRON, WHEAT};
use super::Scene;
use crate::empire::Outgoing;
use claudius_protocol::kinds::*;
use claudius_protocol::{
    AccountId, CityId, ClientMessage, Notice, ReplyValue, RequestError, RomeQuota, Side, WorldUpdate,
};
use Side::{Buy, Sell};

async fn trade(
    scene: &Scene,
    (account, city): (AccountId, CityId),
    side: Side,
    resource: u8,
    quantity: i32,
) -> Result<ReplyValue, RequestError> {
    scene.request(account, ClientMessage::TradeWithRome { request: 1, city, side, resource, quantity }).await
}

/// The last thing that everybody heard about Rome and a resource.
fn quota(outgoing: &[Outgoing], resource: u8) -> RomeQuota {
    let quota = |outgoing: &Outgoing| match outgoing {
        Outgoing::World(WorldUpdate::Rome(quota)) if quota.resource == resource => Some(quota.clone()),
        _ => None,
    };
    outgoing.iter().rev().find_map(quota).expect("an update about Rome")
}

#[tokio::test(flavor = "multi_thread")]
async fn buying_and_selling() {
    let mut scene = Scene::new().await;
    let city = scene.city("Neapolis", (450, 460), true).await;
    scene.after(0).await;
    // all the help that there is for an empire with a single city
    let all = quota(&scene.outgoing(), IRON);
    assert_eq!((all.buys_at, all.sells_at, all.buys_left, all.sells_left), (32, 90, 32, 32));

    assert_eq!(trade(&scene, city, Buy, IRON, 3).await, Ok(ReplyValue::Done));
    assert_eq!(quota(&scene.outgoing(), IRON).sells_left, 29);
    let inputs = scene.inbox(city.1).await;
    assert_eq!(brief(&inputs), [(SYS_TREASURY_DEBIT, 0, 270)]);
    scene.answer(city.1, &inputs[0], 270).await;
    let done = Notice::TradeDone { city: city.1, side: Buy, resource: IRON, quantity: 3, unit_price: 90 };
    assert_eq!(scene.notices(), [(city.0, done)]);
    scene.after(60).await;
    let inputs = scene.inbox(city.1).await;
    assert_eq!(brief(&inputs), [(SYS_IMPORT, 10, 3)]);
    scene.answer(city.1, &inputs[0], 3).await;

    // it wanted to sell 50 and had 20: the rest of the quota is free again
    assert_eq!(trade(&scene, city, Sell, WHEAT, 50).await, Ok(ReplyValue::Done));
    assert_eq!(quota(&scene.outgoing(), WHEAT).buys_left, 430);
    let inputs = scene.inbox(city.1).await;
    scene.answer(city.1, &inputs[0], 20).await;
    assert_eq!(quota(&scene.outgoing(), WHEAT).buys_left, 460);
    assert_eq!(brief(&scene.inbox(city.1).await), [(SYS_TREASURY_CREDIT, 0, 340)]);
    assert_eq!(trade(&scene, city, Sell, WHEAT, 101).await, Err(RequestError::QuotaExceeded));
    assert_eq!(trade(&scene, city, Sell, WHEAT, 100).await, Ok(ReplyValue::Done));

    let audit = scene.audit().await;
    assert_eq!(audit.problems, [""; 0]);
    assert_eq!((audit.from_rome[&0], audit.from_rome[&IRON], audit.from_rome[&WHEAT]), (340 - 270, 3, -20));
}

#[tokio::test(flavor = "multi_thread")]
async fn quotas_are_of_the_city_and_of_the_empire() {
    let mut scene = Scene::new().await;
    let mut cities = Vec::new();
    for index in 0..5 {
        cities.push(scene.city(&format!("City {index}"), (100 * index + 100, 400), false).await);
    }
    assert_eq!(trade(&scene, cities[0], Buy, IRON, 7).await, Err(RequestError::QuotaExceeded));
    for city in &cities[..4] {
        assert_eq!(trade(&scene, *city, Buy, IRON, 6).await, Ok(ReplyValue::Done));
        assert_eq!(trade(&scene, *city, Buy, IRON, 1).await, Err(RequestError::QuotaExceeded));
    }
    // it has not bought anything, but the others were faster
    assert_eq!(trade(&scene, cities[4], Buy, IRON, 1).await, Err(RequestError::QuotaExceeded));
    // until somebody turns out not to have the denarii
    let inputs = scene.inbox(cities[0].1).await;
    scene.outgoing();
    scene.answer(cities[0].1, &inputs[0], 0).await;
    let failed = Notice::TradeFailed {
        city: cities[0].1,
        side: Buy,
        resource: IRON,
        quantity: 6,
        reason: RequestError::NoMoney,
    };
    assert_eq!(scene.notices(), [(cities[0].0, failed)]);
    assert_eq!(trade(&scene, cities[4], Buy, IRON, 6).await, Ok(ReplyValue::Done));

    // in the next period everything begins again, and what fails now does not count for it
    scene.after(3600).await;
    assert_eq!(quota(&scene.outgoing(), IRON).sells_left, 24);
    assert_eq!(trade(&scene, cities[1], Buy, IRON, 1).await, Ok(ReplyValue::Done));
    let late = scene.inbox(cities[1].1).await;
    scene.answer(cities[1].1, &late[0], 0).await;
    let sold = scene.client.query_one("select sold from rome_quotas where resource = 10", &[]).await.unwrap();
    assert_eq!(sold.get::<_, i32>(0), 1);
    assert_eq!(scene.audit().await.problems, [""; 0]);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_rome_refuses() {
    let scene = Scene::new().await;
    let city = scene.city("Neapolis", (450, 460), true).await;
    let other = scene.city("Capua", (440, 460), true).await;
    assert_eq!(trade(&scene, (other.0, city.1), Buy, IRON, 1).await, Err(RequestError::NotYours));
    assert_eq!(trade(&scene, (city.0, 999), Buy, IRON, 1).await, Err(RequestError::NotFound));
    for (resource, quantity) in [(0, 1), (20, 1), (22, 1), (200, 1), (IRON, 0), (IRON, -4), (IRON, i32::MAX)] {
        assert_eq!(trade(&scene, city, Sell, resource, quantity).await, Err(RequestError::Invalid));
    }
    assert_eq!(scene.inbox(city.1).await, []);
}
