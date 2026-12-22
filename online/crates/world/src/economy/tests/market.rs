use super::scene::{brief, IRON, WHEAT};
use super::Scene;
use crate::economy::{self, config};
use crate::empire::Outgoing;
use claudius_protocol::kinds::*;
use claudius_protocol::{Notice, ReplyValue, RequestError, Side, WorldUpdate};
use RequestError::*;
use Side::{Buy, Sell};

const DAY: i64 = 24 * 3600;

#[tokio::test(flavor = "multi_thread")]
async fn a_trade_from_beginning_to_end() {
    let mut scene = Scene::new().await;
    let seller = scene.city("Ferraria", (300, 300), false).await;
    let buyer = scene.city("Roma", (400, 300), true).await;

    // the warehouses had only 8 of the 10 loads
    let sell = scene.place(seller, Sell, IRON, 10, 50).await.unwrap();
    let private = scene.outgoing();
    assert!(matches!(&private[..], [Outgoing::Private(account, WorldUpdate::Order(order))]
        if *account == seller.0 && order.id == sell && order.remaining == 10));
    let inputs = scene.inbox(seller.1).await;
    assert_eq!(brief(&inputs), [(SYS_EXPORT, 10, 10)]);
    scene.answer(seller.1, &inputs[0], 8).await;
    assert!(matches!(&scene.outgoing()[..], [Outgoing::World(WorldUpdate::Order(order))] if order.remaining == 8));

    // the buyer offers more than needed for 5 loads
    let buy = scene.place(buyer, Buy, IRON, 5, 70).await.unwrap();
    let inputs = scene.inbox(buyer.1).await;
    assert_eq!(brief(&inputs), [(SYS_TREASURY_DEBIT, 0, 350)]);
    scene.outgoing();
    scene.answer(buyer.1, &inputs[0], 350).await;
    assert_eq!(scene.market().await, [(sell, 3, 50)]);
    assert_eq!(brief(&scene.inbox(buyer.1).await), [(SYS_TREASURY_CREDIT, 0, 100)]);
    assert_eq!(brief(&scene.inbox(seller.1).await), [(SYS_TREASURY_CREDIT, 0, 250)]);
    let outgoing = scene.outgoing();
    let done = |(account, city): (i64, i64), side| {
        Outgoing::Notice(account, Notice::TradeDone { city, side, resource: IRON, quantity: 5, unit_price: 50 })
    };
    assert!(outgoing.contains(&done(seller, Sell)) && outgoing.contains(&done(buyer, Buy)), "{outgoing:?}");
    assert!(outgoing.contains(&Outgoing::Private(buyer.0, WorldUpdate::OrderGone(buy))));
    assert!(outgoing.contains(&Outgoing::Private(buyer.0, WorldUpdate::Escrow { city: buyer.1, denarii: 0 })));

    // by land, because only one of them has a coast: 100 thousandths of the map
    scene.after(359).await;
    assert_eq!(scene.inbox(buyer.1).await, []);
    scene.after(1).await;
    let inputs = scene.inbox(buyer.1).await;
    assert_eq!(brief(&inputs), [(SYS_IMPORT, 10, 5)]);
    scene.answer(buyer.1, &inputs[0], 5).await;
    assert_eq!(
        scene.balances().await,
        [
            (0, seller.1, 0, 250),
            (0, seller.1, 10, -8),
            (0, buyer.1, 0, -250),
            (0, buyer.1, 10, 5),
            (3, seller.1, 10, 3)
        ]
    );
    assert_eq!(scene.audit().await.problems, [""; 0]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_best_price_first_and_then_the_first_that_came() {
    let mut scene = Scene::new().await;
    let buyer = scene.city("Roma", (400, 300), true).await;
    let one = scene.city("Ferraria", (300, 300), false).await;
    let two = scene.city("Populonia", (350, 300), false).await;
    let dear = scene.order(one, Sell, IRON, 5, 60).await;
    let first = scene.order(two, Sell, IRON, 5, 50).await;
    let second = scene.order(one, Sell, IRON, 5, 50).await;
    let cheap = scene.order(two, Sell, IRON, 5, 40).await;
    // its own offer is the best one, but it does not trade with itself
    let own = scene.order(buyer, Sell, IRON, 5, 30).await;
    // another good
    let wheat = scene.order(two, Sell, WHEAT, 5, 10).await;
    assert_eq!(scene.market().await.len(), 6);
    scene.outgoing();

    scene.order(buyer, Buy, IRON, 12, 55).await;
    assert_eq!(scene.market().await, [(dear, 5, 60), (second, 3, 50), (own, 5, 30), (wheat, 5, 10)]);
    let notices = scene.notices();
    let trade = |(account, city): (i64, i64), side, quantity, unit_price| {
        (account, Notice::TradeDone { city, side, resource: IRON, quantity, unit_price })
    };
    let expected = [
        trade(one, Sell, 2, 50),
        trade(two, Sell, 5, 40),
        trade(two, Sell, 5, 50),
        trade(buyer, Buy, 5, 40),
        trade(buyer, Buy, 7, 50),
    ];
    assert_eq!(notices.len(), expected.len(), "{notices:?}");
    assert!(expected.iter().all(|notice| notices.contains(notice)), "{notices:?}");
    let _ = (first, cheap);

    // what does not find a seller waits, and then the price is that of the buyer
    let waiting = scene.order(buyer, Buy, IRON, 10, 55).await;
    assert_eq!(scene.market().await, [(dear, 5, 60), (own, 5, 30), (wheat, 5, 10), (waiting, 7, 55)]);
    scene.inbox(one.1).await;
    scene.order(one, Sell, IRON, 4, 20).await;
    assert_eq!(brief(&scene.inbox(one.1).await), [(SYS_TREASURY_CREDIT, 0, 220)]);
    assert_eq!(scene.market().await, [(dear, 5, 60), (own, 5, 30), (wheat, 5, 10), (waiting, 3, 55)]);
    assert_eq!(scene.audit().await.problems, [""; 0]);
}

#[tokio::test(flavor = "multi_thread")]
async fn cities_without_goods_or_denarii() {
    let mut scene = Scene::new().await;
    let city = scene.city("Roma", (400, 300), true).await;
    for (side, reason) in [(Sell, NoGoods), (Buy, NoMoney)] {
        let order = scene.place(city, side, IRON, 6, 50).await.unwrap();
        let inputs = scene.inbox(city.1).await;
        scene.outgoing();
        scene.answer(city.1, &inputs[0], 0).await;
        let failed = Notice::TradeFailed { city: city.1, side, resource: IRON, quantity: 6, reason };
        let expected = [Outgoing::Private(city.0, WorldUpdate::OrderGone(order)), Outgoing::Notice(city.0, failed)];
        assert_eq!(scene.outgoing(), expected);
        assert_eq!(scene.cancel(city.0, order).await, Err(NotFound));
        // the same event again, as after a crash
        scene.answer(city.1, &inputs[0], 0).await;
        assert_eq!(scene.outgoing(), []);
    }
    assert_eq!(scene.balances().await, []);
    assert_eq!(scene.audit().await.waiting, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_returns_everything() {
    let mut scene = Scene::new().await;
    let city = scene.city("Roma", (400, 300), true).await;
    let other = scene.city("Capua", (420, 300), true).await;
    for is_answered_before in [true, false] {
        let sell = scene.place(city, Sell, IRON, 6, 50).await.unwrap();
        let buy = scene.place(city, Buy, IRON, 6, 40).await.unwrap();
        let inputs = scene.inbox(city.1).await;
        if is_answered_before {
            scene.answer(city.1, &inputs[0], 6).await;
            scene.answer(city.1, &inputs[1], 240).await;
        }
        for order in [sell, buy] {
            assert_eq!(scene.cancel(other.0, order).await, Err(NotYours));
            scene.outgoing();
            assert_eq!(scene.cancel(city.0, order).await, Ok(ReplyValue::Done));
            let gone = WorldUpdate::OrderGone(order);
            let expected = if is_answered_before { Outgoing::World(gone) } else { Outgoing::Private(city.0, gone) };
            assert!(scene.outgoing().contains(&expected));
            assert_eq!(scene.cancel(city.0, order).await, Err(NotFound));
        }
        if !is_answered_before {
            // nobody can buy it meanwhile
            assert_eq!(scene.inbox(city.1).await, []);
            scene.answer(city.1, &inputs[0], 4).await;
            scene.answer(city.1, &inputs[1], 240).await;
        }
        assert_eq!(scene.market().await, []);
        let returned = scene.inbox(city.1).await;
        let loads = if is_answered_before { 6 } else { 4 };
        assert_eq!(brief(&returned), [(SYS_IMPORT, 10, loads), (SYS_TREASURY_CREDIT, 0, 240)]);
        scene.answer(city.1, &returned[0], loads).await;
        assert_eq!(scene.balances().await, []);
    }
    let audit = scene.audit().await;
    assert_eq!((audit.problems, audit.waiting), (vec![], 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_order_that_nobody_wants_expires() {
    let mut scene = Scene::new().await;
    let city = scene.city("Roma", (400, 300), true).await;
    let sell = scene.order(city, Sell, IRON, 6, 50).await;
    scene.after(3 * DAY - 1).await;
    assert_eq!(scene.market().await, [(sell, 6, 50)]);
    scene.outgoing();
    scene.after(1).await;
    assert_eq!(scene.market().await, []);
    assert!(scene.outgoing().contains(&Outgoing::World(WorldUpdate::OrderGone(sell))));
    assert_eq!(brief(&scene.inbox(city.1).await), [(SYS_IMPORT, 10, 6)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_market_refuses() {
    let mut scene = Scene::new().await;
    let city = scene.city("Roma", (400, 300), true).await;
    let (stranger, _) = scene.city("Capua", (420, 300), true).await;
    assert_eq!(scene.place((city.0, 999), Buy, IRON, 1, 50).await, Err(NotFound));
    assert_eq!(scene.place((stranger, city.1), Buy, IRON, 1, 50).await, Err(NotYours));
    // nothing, concrete, denarii, troops, and what does not exist
    for resource in [0, 20, 22, 23, 24, 63, 255] {
        assert_eq!(scene.place(city, Buy, resource, 1, 50).await, Err(Invalid), "{resource}");
    }
    for quantity in [i32::MIN, -1, 0, config().max_quantity + 1, i32::MAX] {
        assert_eq!(scene.place(city, Sell, IRON, quantity, 50).await, Err(Invalid), "{quantity}");
    }
    // the price of iron is 60
    for price in [i32::MIN, -1, 0, 5, 601, i32::MAX] {
        assert_eq!(scene.place(city, Sell, IRON, 1, price).await, Err(Invalid), "{price}");
    }
    for price in [6, 600] {
        assert!(scene.place(city, Sell, IRON, config().max_quantity, price).await.is_ok());
    }
    let mut placed = Vec::new();
    while placed.len() + 2 < config().max_orders as usize {
        placed.push(scene.place(city, Buy, IRON, 1, 6).await.unwrap());
    }
    assert_eq!(scene.place(city, Buy, IRON, 1, 6).await, Err(LimitReached));
    // what the city has not answered yet counts, or it could be asked for ever
    scene.cancel(city.0, placed[0]).await.unwrap();
    assert_eq!(scene.place(city, Buy, IRON, 1, 6).await, Err(LimitReached));

    let client = scene.database.client().await;
    client.execute("update cities set battle = 1 where id = $1", &[&city.1]).await.unwrap();
    assert_eq!(scene.place(city, Buy, IRON, 1, 50).await, Err(Besieged));
    assert_eq!(scene.cancel(city.0, placed[1]).await, Ok(ReplyValue::Done));
    assert_eq!(scene.inbox(city.1).await.len(), config().max_orders as usize);
    assert_eq!(scene.audit().await.problems, [""; 0]);
    scene.outgoing();
}

#[tokio::test(flavor = "multi_thread")]
async fn full_warehouses_are_not_asked_all_the_time() {
    let mut scene = Scene::new().await;
    let city = scene.city("Roma", (400, 300), true).await;
    let send = |loads: i32| vec![(IRON, loads)];
    let from = scene.city("Capua", (401, 300), true).await;
    let mut unit = scene.unit().await;
    economy::deliver_loot(&mut unit, from.1, city.1, &send(30), 0).await.unwrap();
    unit.commit().await.unwrap();
    scene.after(60).await;
    let full = |waiting| (city.0, Notice::WarehousesFull { city: city.1, resource: IRON, waiting });

    // 10 fit, and then nothing for an hour
    let inputs = scene.inbox(city.1).await;
    scene.answer(city.1, &inputs[0], 10).await;
    assert_eq!(scene.notices(), [full(20)]);
    let mut asked = 0;
    for _ in 0..3600 / 10 {
        scene.after(10).await;
        for input in scene.inbox(city.1).await {
            assert_eq!(brief(std::slice::from_ref(&input)), [(SYS_IMPORT, 10, 20)]);
            asked += 1;
            scene.answer(city.1, &input, 0).await;
        }
    }
    assert!((12..=16).contains(&asked), "asked {asked} times in an hour");
    assert_eq!(scene.notices(), []);

    // something else arrives: the city is asked at once, for everything together, and the governor hears the new amount
    let mut unit = scene.unit().await;
    economy::deliver_loot(&mut unit, from.1, city.1, &send(5), 0).await.unwrap();
    economy::deliver_loot(&mut unit, from.1, city.1, &send(6), 0).await.unwrap();
    unit.commit().await.unwrap();
    scene.after(60).await;
    let inputs = scene.inbox(city.1).await;
    assert_eq!(brief(&inputs), [(SYS_IMPORT, 10, 31)]);
    // and more arrives before it answers: it is not asked twice at once
    let mut unit = scene.unit().await;
    economy::deliver_loot(&mut unit, from.1, city.1, &send(7), 0).await.unwrap();
    unit.commit().await.unwrap();
    scene.after(60).await;
    assert_eq!(scene.inbox(city.1).await, []);
    scene.outgoing();
    scene.answer(city.1, &inputs[0], 31).await;
    assert_eq!(scene.notices(), []);
    let inputs = scene.inbox(city.1).await;
    assert_eq!(brief(&inputs), [(SYS_IMPORT, 10, 7)]);
    scene.answer(city.1, &inputs[0], 7).await;
    let audit = scene.audit().await;
    assert_eq!((audit.problems, audit.waiting, audit.held[&IRON]), (vec![], 0, 0));
}
