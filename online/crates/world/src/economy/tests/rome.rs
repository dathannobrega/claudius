use super::scene::{brief, IRON, WHEAT};
use super::Scene;
use crate::economy;
use crate::empire::Outgoing;
use claudius_protocol::kinds::*;
use claudius_protocol::{
    AccountId, CityId, ClientMessage, Notice, ReplyValue, RequestError, RomeQuota, RomeUsed, Side, WorldUpdate,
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

/// What the players heard about what each city has used: bought by Rome and sold by it. Nobody else may hear it.
fn used(outgoing: &[Outgoing], owners: &[(AccountId, CityId)]) -> Vec<(CityId, i32, i32)> {
    let used = |outgoing: &Outgoing| match outgoing {
        Outgoing::Private(account, WorldUpdate::RomeUsed(used)) => {
            assert!(owners.contains(&(*account, used.city)), "{account} hears about {}", used.city);
            Some((used.city, used.bought, used.sold))
        }
        Outgoing::World(WorldUpdate::RomeUsed(_)) => panic!("it is private"),
        _ => None,
    };
    outgoing.iter().filter_map(used).collect()
}

/// The same for who connects now.
async fn used_when_connecting(scene: &Scene, account: AccountId) -> Vec<RomeUsed> {
    let updates = economy::snapshot(&scene.unit().await, account).await.unwrap();
    let mut quotas = Vec::new();
    let mut result = Vec::new();
    for update in updates {
        match update {
            WorldUpdate::Rome(quota) => quotas.push((quota.resource, quota.renews)),
            WorldUpdate::RomeUsed(used) => {
                assert!(quotas.contains(&(used.resource, used.renews)), "of another period, or before the quota");
                result.push(used);
            }
            _ => {}
        }
    }
    result
}

#[tokio::test(flavor = "multi_thread")]
async fn buying_and_selling() {
    let mut scene = Scene::new().await;
    let city = scene.city("Neapolis", (450, 460), true).await;
    scene.after(0).await;
    // all the help that there is for an empire with a single city
    let all = quota(&scene.outgoing(), IRON);
    assert_eq!((all.buys_at, all.sells_at, all.buys_left, all.sells_left), (32, 90, 32, 32));
    assert_eq!((all.city_buys, all.city_sells), (8, 8));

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

/// Nobody has to find out by trying which prices the market refuses.
#[tokio::test(flavor = "multi_thread")]
async fn everybody_knows_the_limits_of_a_price() {
    let mut scene = Scene::new().await;
    let city = scene.city("Neapolis", (450, 460), true).await;
    scene.after(0).await;
    let outgoing = scene.outgoing();
    for resource in [WHEAT, IRON, 12, 21] {
        let quota = quota(&outgoing, resource);
        let prices = [quota.lowest_price - 1, quota.lowest_price, quota.highest_price, quota.highest_price + 1];
        for (price, is_allowed) in prices.into_iter().zip([false, true, true, false]) {
            let answer = scene.place(city, Sell, resource, 1, price).await;
            match answer {
                Ok(order) => assert_eq!((is_allowed, scene.cancel(city.0, order).await), (true, Ok(ReplyValue::Done))),
                Err(refusal) => assert_eq!((is_allowed, refusal), (false, RequestError::Invalid), "{price}"),
            }
        }
    }
    assert_eq!(quota(&outgoing, IRON).lowest_price, 6);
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
    assert_eq!(trade(&scene, cities[4], Buy, IRON, 1).await, Err(RequestError::EmpireQuotaExceeded));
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
async fn a_governor_knows_what_his_city_may_still_trade() {
    let mut scene = Scene::new().await;
    let one = scene.city("Neapolis", (450, 460), true).await;
    let two = scene.city("Capua", (440, 460), true).await;
    scene.after(0).await;
    let quota_of = |outgoing: &[Outgoing]| {
        let quota = quota(outgoing, IRON);
        (quota.city_buys, quota.city_sells, quota.sells_left)
    };
    let (buys, sells, all) = quota_of(&scene.outgoing());
    assert!(sells > 3 && all > 2 * sells, "{sells} of {all}");
    assert_eq!(used_when_connecting(&scene, one.0).await, []);

    // the part of a city goes down with each trade, and only its owner hears it
    assert_eq!(trade(&scene, one, Buy, IRON, 3).await, Ok(ReplyValue::Done));
    let heard = scene.outgoing();
    assert_eq!(used(&heard, &[one, two]), [(one.1, 0, 3)]);
    assert_eq!(quota_of(&heard), (buys, sells, all - 3), "the part is what each city has at most, not what is left");
    assert_eq!(trade(&scene, one, Buy, IRON, sells - 2).await, Err(RequestError::QuotaExceeded));
    assert_eq!(scene.outgoing(), []);
    assert_eq!(trade(&scene, one, Buy, IRON, sells - 3).await, Ok(ReplyValue::Done));
    assert_eq!(used(&scene.outgoing(), &[one, two]), [(one.1, 0, sells)]);
    assert_eq!(trade(&scene, one, Buy, IRON, 1).await, Err(RequestError::QuotaExceeded));

    // it is not that of the other city, and buying is not selling
    assert_eq!(trade(&scene, two, Buy, IRON, sells).await, Ok(ReplyValue::Done));
    assert_eq!(trade(&scene, one, Sell, IRON, buys).await, Ok(ReplyValue::Done));
    assert_eq!(used(&scene.outgoing(), &[one, two]), [(two.1, 0, sells), (one.1, buys, sells)]);

    // a purchase that was not paid, and a sale of which there was only a part: the rest is free again
    let inputs = scene.inbox(one.1).await;
    assert_eq!(inputs.len(), 3);
    scene.answer(one.1, &inputs[0], 0).await;
    scene.answer(one.1, &inputs[2], 1).await;
    assert_eq!(used(&scene.outgoing(), &[one, two]), [(one.1, buys, sells - 3), (one.1, 1, sells - 3)]);
    assert_eq!(trade(&scene, one, Buy, IRON, 4).await, Err(RequestError::QuotaExceeded));
    assert_eq!(trade(&scene, one, Buy, IRON, 3).await, Ok(ReplyValue::Done));
    assert_eq!(used(&scene.outgoing(), &[one, two]), [(one.1, 1, sells)]);

    // whoever connects now hears the same, and nothing about the others
    let [seen] = &used_when_connecting(&scene, one.0).await[..] else { panic!("one city, one resource") };
    assert_eq!((seen.city, seen.resource, seen.bought, seen.sold), (one.1, IRON, 1, sells));
    let period = seen.renews;

    // the next hour: a quota of another period says that everything begins again
    scene.after(3600).await;
    let heard = scene.outgoing();
    assert_eq!((used(&heard, &[one, two]), quota_of(&heard)), (vec![], (buys, sells, all)));
    assert!(quota(&heard, IRON).renews > period);
    assert_eq!(used_when_connecting(&scene, one.0).await, []);
    // what is answered now belongs to the hour before, and takes nothing from this one
    scene.answer(one.1, &inputs[1], 0).await;
    assert_eq!(used(&scene.outgoing(), &[one, two]), []);
    assert_eq!(trade(&scene, one, Buy, IRON, sells).await, Ok(ReplyValue::Done));
    assert_eq!(used(&scene.outgoing(), &[one, two]), [(one.1, 0, sells)]);
    assert_eq!(scene.audit().await.problems, [""; 0]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_says_whose_limit_it_is() {
    let mut scene = Scene::new().await;
    let mut cities = Vec::new();
    for index in 0..5 {
        cities.push(scene.city(&format!("City {index}"), (100 * index + 100, 400), false).await);
    }
    let own = Err(RequestError::QuotaExceeded);
    let of_all = Err(RequestError::EmpireQuotaExceeded);
    // 6 for each city, 24 for all: the fifth finds 1 left, with its own part untouched
    for (city, quantity) in cities[..4].iter().zip([6, 6, 6, 5]) {
        assert_eq!(trade(&scene, *city, Buy, IRON, quantity).await, Ok(ReplyValue::Done));
    }
    assert_eq!(quota(&scene.outgoing(), IRON).sells_left, 1);
    assert_eq!(trade(&scene, cities[4], Buy, IRON, 7).await, of_all, "the smaller one of both");
    assert_eq!(trade(&scene, cities[4], Buy, IRON, 2).await, of_all);
    assert_eq!(trade(&scene, cities[0], Buy, IRON, 1).await, own, "waiting for the others would not help it");
    assert_eq!(trade(&scene, cities[3], Buy, IRON, 2).await, own, "both have 1 left");
    assert_eq!(trade(&scene, cities[4], Buy, IRON, 1).await, Ok(ReplyValue::Done));
    assert_eq!(trade(&scene, cities[4], Buy, IRON, 1).await, of_all);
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
