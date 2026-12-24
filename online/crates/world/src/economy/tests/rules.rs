use super::scene::{brief, stock, IRON, WHEAT};
use super::Scene;
use crate::economy::{self, config, Offer};
use crate::empire::Outgoing;
use claudius_protocol::kinds::*;
use claudius_protocol::{
    AccountId, CityId, ClientMessage, MissedKind, Notice, RequestError, Resource, RuleLimits, RuleRequest, RuleState,
    RuleStatus, RuleUpdate, Side, TradeRule, WorldUpdate,
};
use RequestError::{Besieged, Invalid, LimitReached, NotFound, NotYours};
use RuleState::*;
use Side::{Buy, Sell};

type Governor = (AccountId, CityId);

/// What the governor sees of the only rule of his city: state, loads and denarii in the last hour.
fn seen(updates: &[RuleUpdate]) -> (RuleState, i32, i64) {
    match updates[0] {
        RuleUpdate::Rule(RuleStatus { state, loads, denarii, .. }) => (state, loads, denarii),
        ref other => panic!("{other:?}"),
    }
}

fn limits(updates: &[RuleUpdate]) -> RuleLimits {
    match updates.last() {
        Some(RuleUpdate::Limits(limits)) => *limits,
        other => panic!("{other:?}"),
    }
}

/// Everything that the city was asked for it gives.
async fn answer(scene: &mut Scene, city: CityId) {
    for input in scene.inbox(city).await {
        if input.kind != SYS_TREASURY_CREDIT {
            scene.answer(city, &input, *input.args[..].get(3).unwrap_or(&input.args[2])).await;
        }
    }
}

async fn limit(scene: &Scene, (account, city): Governor, budget: i32, is_paused: bool) {
    let what = RuleRequest::Limit { city, budget, is_paused };
    scene.request(account, ClientMessage::TradeRules { request: 1, what }).await.unwrap();
}

async fn missed(scene: &Scene) -> Vec<(AccountId, i16, i32, i64, i64)> {
    let sql = "select account, kind, times, quantity, denarii from missed order by account, kind";
    let rows = scene.client.query(sql, &[]).await.unwrap();
    rows.iter().map(|row| (row.get(0), row.get(1), row.get(2), row.get(3), row.get(4))).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn it_sells_month_after_month() {
    let mut scene = Scene::new().await;
    let seller = scene.city("Ferraria", (300, 300), false).await;
    let buyer = scene.city("Roma", (400, 300), false).await;
    let wanted = scene.order(buyer, Buy, IRON, 32, 75).await;
    scene.rule(seller, Sell, IRON, 60, 10).await.unwrap();
    scene.outgoing();

    // those who want it get it at their price, and one lot waits for whoever comes next
    let known = scene.trade(seller.1, &stock(0, IRON, 100), &[]).await;
    assert_eq!(seen(&known), (Trading, 0, 0));
    let inputs = scene.inbox(seller.1).await;
    assert_eq!(brief(&inputs), [(SYS_EXPORT, 10, 42)]);
    // nobody sees what the city was asked for
    assert!(!scene.outgoing().iter().any(|outgoing| matches!(outgoing, Outgoing::Private(_, WorldUpdate::Order(_)))));
    // it does not ask twice
    let known = scene.trade(seller.1, &stock(0, IRON, 100), &known).await;
    assert_eq!(scene.inbox(seller.1).await, []);
    scene.answer(seller.1, &inputs[0], 42).await;
    let lot = scene.market().await;
    assert!(matches!(lot[..], [(lot, 10, 60)] if lot != wanted), "{lot:?}");
    let outgoing = scene.outgoing();
    let done = Notice::TradeDone { city: buyer.1, side: Buy, resource: IRON, quantity: 32, unit_price: 75 };
    let notices = outgoing.iter().filter(|outgoing| matches!(outgoing, Outgoing::Notice(..))).collect::<Vec<_>>();
    assert_eq!(notices, [&Outgoing::Notice(buyer.0, done)], "a rule says nothing");
    let mine = WorldUpdate::TradeRules(RuleUpdate::Order(lot[0].0));
    assert!(outgoing.contains(&Outgoing::Private(seller.0, mine)));
    assert_eq!(brief(&scene.inbox(seller.1).await), [(SYS_TREASURY_CREDIT, 0, 32 * 75)]);
    // but when he comes back he hears about it, and so does the other one
    let expected =
        [(seller.0, MissedKind::Sold as i16, 1, 32, 2400), (buyer.0, MissedKind::Bought as i16, 1, 32, 2400)];
    assert_eq!(missed(&scene).await, expected);

    let known = scene.trade(seller.1, &stock(0, IRON, 58), &known).await;
    assert_eq!(seen(&known), (Waiting, 32, 2400));
    assert_eq!(scene.inbox(seller.1).await, []);

    // somebody takes a part of the lot. There is still only one of them, filled up
    scene.order(buyer, Buy, IRON, 7, 80).await;
    assert_eq!(scene.market().await, [(lot[0].0, 3, 60)]);
    let known = scene.trade(seller.1, &stock(0, IRON, 58), &known).await;
    assert_eq!(seen(&known), (Waiting, 39, 2400 + 7 * 60));
    let inputs = scene.inbox(seller.1).await;
    assert_eq!(brief(&inputs), [(SYS_TREASURY_CREDIT, 0, 420), (SYS_EXPORT, 10, 7)]);
    scene.answer(seller.1, &inputs[1], 7).await;
    assert!(matches!(scene.market().await[..], [(id, 10, 60)] if id > lot[0].0));
    scene.check_books().await;

    // what it keeps is for the city: a part of the lot comes back
    let known = scene.trade(seller.1, &stock(0, IRON, 6), &known).await;
    assert_eq!(seen(&known).0, Satisfied);
    assert!(matches!(scene.market().await[..], [(_, 6, 60)]));
    assert_eq!(brief(&scene.inbox(seller.1).await), [(SYS_IMPORT, 10, 4)]);
    scene.check_books().await;

    // and an hour later the sums forget
    scene.after(3 * 3600).await;
    let known = scene.trade(seller.1, &stock(0, IRON, 10), &known).await;
    assert_eq!(seen(&known), (Waiting, 0, 0));
    assert_eq!(scene.client.query("select 1 from trade_rule_deals", &[]).await.unwrap().len(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn it_buys_what_is_missing() {
    let mut scene = Scene::new().await;
    let buyer = scene.city("Roma", (400, 300), false).await;
    let seller = scene.city("Ferraria", (300, 300), false).await;
    let dear = scene.order(seller, Sell, IRON, 50, 70).await;
    scene.order(seller, Sell, IRON, 20, 50).await;
    scene.rule(buyer, Buy, IRON, 60, 45).await.unwrap();
    scene.outgoing();

    // it pays what they ask, and leaves an offer of its own
    let known = scene.trade(buyer.1, &stock(9000, IRON, 5), &[]).await;
    assert_eq!(seen(&known), (Trading, 0, 0));
    let inputs = scene.inbox(buyer.1).await;
    assert_eq!(brief(&inputs), [(SYS_TREASURY_DEBIT, 0, 30 * 60)]);
    scene.answer(buyer.1, &inputs[0], 1800).await;
    assert_eq!(brief(&scene.inbox(buyer.1).await), [(SYS_TREASURY_CREDIT, 0, 200)]);
    assert!(matches!(scene.market().await[..], [(id, 50, 70), (_, 10, 60)] if id == dear));

    // 20 are on their way and 10 in the market: 10 more would do, but nobody sells them for so little
    let known = scene.trade(buyer.1, &stock(7400, IRON, 5), &known).await;
    assert_eq!((seen(&known), limits(&known).spent), ((Waiting, 20, 1000), 1000));
    assert_eq!(scene.inbox(buyer.1).await, []);
    // he accepts the price of now: the old offer goes home, and he gets it next month
    scene.rule(buyer, Buy, IRON, 70, 45).await.unwrap();
    assert_eq!(scene.market().await, [(dear, 50, 70)]);
    assert_eq!(brief(&scene.inbox(buyer.1).await), [(SYS_TREASURY_CREDIT, 0, 600)]);
    let known = scene.trade(buyer.1, &stock(8000, IRON, 5), &known).await;
    assert_eq!(seen(&known), (Trading, 20, 1000));
    answer(&mut scene, buyer.1).await;
    assert_eq!(scene.market().await, [(dear, 30, 70)]);
    let known = scene.trade(buyer.1, &stock(6600, IRON, 5), &known).await;
    assert_eq!(seen(&known), (Satisfied, 40, 2400), "everything is on its way");
    scene.check_books().await;

    // no room: it waits until there is some
    scene.after(3600).await;
    let inputs = scene.inbox(buyer.1).await;
    assert_eq!(brief(&inputs), [(SYS_IMPORT, 10, 40)]);
    scene.answer(buyer.1, &inputs[0], 25).await;
    let known = scene.trade(buyer.1, &stock(6600, IRON, 0), &known).await;
    assert_eq!(seen(&known).0, NoRoom);
    assert_eq!(scene.inbox(buyer.1).await, []);
    scene.check_books().await;
}

/// An order by hand is as good as bought only if it pays what the rule would.
#[tokio::test(flavor = "multi_thread")]
async fn a_cheaper_order_by_hand_does_not_stop_it() {
    let mut scene = Scene::new().await;
    let buyer = scene.city("Roma", (400, 300), false).await;
    let seller = scene.city("Ferraria", (300, 300), false).await;
    let by_hand = scene.order(buyer, Buy, IRON, 36, 40).await;
    let offer = scene.order(seller, Sell, IRON, 50, 60).await;
    scene.rule(buyer, Buy, IRON, 60, 36).await.unwrap();
    scene.inbox(buyer.1).await;

    let known = scene.trade(buyer.1, &stock(9000, IRON, 0), &[]).await;
    assert_eq!(seen(&known).0, Trading);
    answer(&mut scene, buyer.1).await;
    assert_eq!(scene.market().await, [(by_hand, 36, 40), (offer, 14, 60)]);
    let known = scene.trade(buyer.1, &stock(6840, IRON, 0), &known).await;
    assert_eq!(seen(&known), (Satisfied, 36, 36 * 60), "everything is on its way");
    scene.check_books().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn it_does_not_buy_what_an_order_by_hand_already_does() {
    let mut scene = Scene::new().await;
    let buyer = scene.city("Roma", (400, 300), false).await;
    scene.order(buyer, Buy, IRON, 26, 60).await;
    scene.order(buyer, Buy, IRON, 10, 75).await;
    scene.rule(buyer, Buy, IRON, 60, 36).await.unwrap();
    scene.inbox(buyer.1).await;
    let known = scene.trade(buyer.1, &stock(9000, IRON, 0), &[]).await;
    assert_eq!(seen(&known), (Satisfied, 0, 0));
    assert_eq!(scene.inbox(buyer.1).await, []);
    // as soon as he wants more than that it buys the rest
    scene.rule(buyer, Buy, IRON, 60, 40).await.unwrap();
    scene.trade(buyer.1, &stock(9000, IRON, 0), &known).await;
    assert_eq!(brief(&scene.inbox(buyer.1).await), [(SYS_TREASURY_DEBIT, 0, 4 * 60)]);
    scene.check_books().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn it_never_makes_debts_nor_noise() {
    let mut scene = Scene::new().await;
    let buyer = scene.city("Roma", (400, 300), false).await;
    let seller = scene.city("Ferraria", (300, 300), false).await;
    scene.order(seller, Sell, IRON, 100, 50).await;
    scene.rule(buyer, Buy, IRON, 50, 100).await.unwrap();
    scene.outgoing();
    let floor = config().rules.treasury;
    for treasury in [-3000, 0, floor, floor + 49] {
        assert_eq!(seen(&scene.trade(buyer.1, &stock(treasury, IRON, 0), &[]).await).0, NoMoney);
        assert_eq!(scene.inbox(buyer.1).await, []);
    }
    scene.trade(buyer.1, &stock(floor + 149, IRON, 0), &[]).await;
    let inputs = scene.inbox(buyer.1).await;
    assert_eq!(brief(&inputs), [(SYS_TREASURY_DEBIT, 0, 100)]);
    // meanwhile the city has spent it. Nobody hears about it, and it tries again
    scene.outgoing();
    scene.answer(buyer.1, &inputs[0], 0).await;
    assert_eq!(scene.outgoing(), []);
    assert_eq!(missed(&scene).await, []);

    // so much in an hour, whatever there is
    limit(&scene, buyer, 1020, false).await;
    let mut known = scene.trade(buyer.1, &stock(50_000, IRON, 0), &[]).await;
    assert_eq!(brief(&scene.inbox(buyer.1).await), [(SYS_TREASURY_DEBIT, 0, 1000)]);
    known = scene.trade(buyer.1, &stock(50_000, IRON, 0), &known).await;
    assert_eq!(limits(&known), RuleLimits { city: buyer.1, budget: 1020, is_paused: false, spent: 0, treasury: floor });
    scene.check_books().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_budget_of_an_hour() {
    let mut scene = Scene::new().await;
    let buyer = scene.city("Roma", (400, 300), false).await;
    let seller = scene.city("Ferraria", (300, 300), false).await;
    scene.order(seller, Sell, IRON, 100, 50).await;
    scene.rule(buyer, Buy, IRON, 60, 90).await.unwrap();
    limit(&scene, buyer, 1230, false).await;
    // for each load it needs what it would pay at the most, and what is left it spends the next month
    let mut known = Vec::new();
    let mut bought = Vec::new();
    for _ in 0..5 {
        known = scene.trade(buyer.1, &stock(50_000, IRON, 0), &known).await;
        let before = scene.market().await[0].1;
        answer(&mut scene, buyer.1).await;
        bought.push(before - scene.market().await[0].1);
    }
    assert_eq!(bought, [20, 3, 1, 0, 0]);
    assert_eq!((seen(&known), limits(&known).spent), ((NoBudget, 24, 1200), 1200));
    scene.after(1800).await;
    known = scene.trade(buyer.1, &stock(50_000, IRON, 0), &known).await;
    assert_eq!(seen(&known).0, NoBudget);
    scene.after(1860).await;
    scene.inbox(buyer.1).await;
    known = scene.trade(buyer.1, &stock(50_000, IRON, 0), &known).await;
    assert_eq!((seen(&known), limits(&known).spent), ((Trading, 0, 0), 0));
    scene.check_books().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rule_that_changes_takes_its_lot_home() {
    let mut scene = Scene::new().await;
    let city = scene.city("Roma", (400, 300), false).await;
    let goods = stock(20_000, IRON, 50);
    let what = RuleRequest::Remove { city: city.1, resource: IRON };
    let remove = ClientMessage::TradeRules { request: 1, what };
    for way in 0..4 {
        for is_answered in [true, false] {
            scene.rule(city, Sell, IRON, 60, 10).await.unwrap();
            scene.trade(city.1, &goods, &[]).await;
            let asked = scene.inbox(city.1).await;
            if is_answered {
                scene.answer(city.1, &asked[0], 10).await;
                assert_eq!(scene.market().await.len(), 1);
            }
            // what it keeps has nothing to do with the lot
            scene.rule(city, Sell, IRON, 60, 20).await.unwrap();
            assert_eq!(scene.market().await.len(), usize::from(is_answered));
            match way {
                0 => drop(scene.rule(city, Sell, IRON, 61, 10).await.unwrap()),
                1 => drop(scene.rule(city, Buy, IRON, 60, 10).await.unwrap()),
                2 => limit(&scene, city, 5000, true).await,
                _ => drop(scene.request(city.0, remove.clone()).await.unwrap()),
            }
            assert_eq!(scene.market().await, []);
            if !is_answered {
                assert_eq!(scene.inbox(city.1).await, []);
                scene.answer(city.1, &asked[0], 10).await;
                assert_eq!(scene.market().await, []);
            }
            let inputs = scene.inbox(city.1).await;
            assert_eq!(brief(&inputs), [(SYS_IMPORT, 10, 10)], "{way} {is_answered}");
            scene.answer(city.1, &inputs[0], 10).await;
            scene.check_books().await;
            scene.client.batch_execute("delete from trade_rules; delete from trade_rule_limits").await.unwrap();
        }
    }
    assert_eq!(scene.request(city.0, remove).await, Err(NotFound));

    // while they rest they do nothing
    scene.rule(city, Sell, IRON, 60, 10).await.unwrap();
    limit(&scene, city, 5000, true).await;
    let known = scene.trade(city.1, &goods, &[]).await;
    assert_eq!((seen(&known).0, limits(&known).is_paused), (New, true));
    assert_eq!(scene.inbox(city.1).await, []);
    limit(&scene, city, 5000, false).await;
    scene.trade(city.1, &goods, &known).await;
    assert_eq!(brief(&scene.inbox(city.1).await), [(SYS_EXPORT, 10, 10)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn those_who_wanted_it_may_be_gone() {
    let mut scene = Scene::new().await;
    let seller = scene.city("Ferraria", (300, 300), false).await;
    let buyer = scene.city("Roma", (400, 300), false).await;
    let wanted = scene.order(buyer, Buy, IRON, 60, 75).await;
    scene.rule(seller, Sell, IRON, 60, 10).await.unwrap();
    scene.trade(seller.1, &stock(0, IRON, 100), &[]).await;
    scene.cancel(buyer.0, wanted).await.unwrap();
    answer(&mut scene, seller.1).await;
    // a small lot is all that somebody could take in a war
    assert!(matches!(scene.market().await[..], [(_, 10, 60)]));
    assert_eq!(brief(&scene.inbox(seller.1).await), [(SYS_IMPORT, 10, 60)]);
    scene.check_books().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_waits_outside_is_sold_before_the_rest() {
    let mut scene = Scene::new().await;
    let seller = scene.city("Ferraria", (300, 300), false).await;
    let buyer = scene.city("Roma", (400, 300), false).await;
    let mut unit = scene.unit().await;
    economy::deliver_loot(&mut unit, buyer.1, seller.1, &[(IRON, 30)], 0).await.unwrap();
    unit.commit().await.unwrap();
    scene.after(3600).await;
    let inputs = scene.inbox(seller.1).await;
    scene.answer(seller.1, &inputs[0], 0).await;
    scene.order(buyer, Buy, IRON, 25, 70).await;
    scene.rule(seller, Sell, IRON, 60, 10).await.unwrap();
    scene.outgoing();

    // 30 outside and 4 inside: 24 are too many
    let known = scene.trade(seller.1, &stock(0, IRON, 4), &[]).await;
    assert_eq!(seen(&known).0, Trading);
    assert_eq!(brief(&scene.inbox(seller.1).await), [(SYS_TREASURY_CREDIT, 0, 24 * 70)]);
    assert_eq!(scene.notices().len(), 1, "only the other one hears about it");
    assert_eq!(seen(&scene.trade(seller.1, &stock(0, IRON, 4), &known).await), (Satisfied, 24, 1680));
    scene.check_books().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_what_makes_sense() {
    let mut scene = Scene::new().await;
    let city = scene.city("Roma", (400, 300), false).await;
    let other = scene.city("Capua", (500, 300), false).await;
    let (lowest, highest) = config().prices(economy::GOODS.iter().find(|good| good.id == IRON).unwrap());
    for (side, resource, price, amount) in [
        (Sell, IRON, lowest - 1, 0),
        (Sell, IRON, highest + 1, 0),
        (Sell, IRON, 60, -1),
        (Buy, IRON, 60, 0),
        (Buy, IRON, 60, 10_001),
        (Buy, 0, 60, 10),
        (Buy, 20, 60, 10),
        (Buy, 255, 60, 10),
    ] {
        assert_eq!(scene.rule(city, side, resource, price, amount).await, Err(Invalid), "{side:?} {resource} {price}");
    }
    assert_eq!(scene.rule((other.0, city.1), Sell, IRON, 60, 10).await, Err(NotYours));
    assert_eq!(scene.rule((city.0, 77), Sell, IRON, 60, 10).await, Err(NotFound));
    let too_much = RuleRequest::Limit { city: city.1, budget: 1_000_001, is_paused: false };
    let too_much = ClientMessage::TradeRules { request: 1, what: too_much };
    assert_eq!(scene.request(city.0, too_much).await, Err(Invalid));

    // only its governor knows about them, and sees the same when he comes back
    scene.outgoing();
    scene.rule(city, Sell, IRON, 60, 10).await.unwrap();
    scene.trade(city.1, &stock(0, IRON, 100), &[]).await;
    answer(&mut scene, city.1).await;
    let about_rules = |update: &WorldUpdate| matches!(update, WorldUpdate::TradeRules(_));
    let outgoing = scene.outgoing();
    assert!(!outgoing.iter().any(|outgoing| matches!(outgoing, Outgoing::World(update) if about_rules(update))));
    let private = outgoing.iter().filter_map(|outgoing| match outgoing {
        Outgoing::Private(account, update) if about_rules(update) => Some(*account),
        _ => None,
    });
    assert!(private.count() >= 4);
    let rule = TradeRule { resource: IRON, side: Sell, unit_price: 60, amount: 10 };
    let status = RuleStatus { city: city.1, rule, state: Waiting, loads: 0, denarii: 0 };
    let (budget, treasury) = (config().rules.budget, config().rules.treasury);
    let limits = |city| RuleLimits { city, budget, is_paused: false, spent: 0, treasury };
    let order = scene.market().await[0].0;
    let snapshot = economy::snapshot(&scene.unit().await, city.0).await.unwrap();
    let mine: Vec<WorldUpdate> = snapshot.into_iter().filter(about_rules).collect();
    let expected = [RuleUpdate::Rule(status), RuleUpdate::Limits(limits(city.1)), RuleUpdate::Order(order)];
    assert_eq!(mine, expected.map(WorldUpdate::TradeRules));
}

#[tokio::test(flavor = "multi_thread")]
async fn during_a_siege_nothing_moves() {
    let mut scene = Scene::new().await;
    let city = scene.city("Roma", (400, 300), false).await;
    scene.rule(city, Sell, IRON, 60, 10).await.unwrap();
    scene.trade(city.1, &stock(0, IRON, 100), &[]).await;
    answer(&mut scene, city.1).await;
    let market = scene.market().await;
    scene.client.batch_execute("update cities set battle = 1").await.unwrap();
    assert_eq!(scene.trade(city.1, &stock(0, IRON, 0), &[]).await, []);
    assert_eq!(scene.rule(city, Sell, IRON, 61, 10).await, Err(Besieged));
    let remove = RuleRequest::Remove { city: city.1, resource: IRON };
    for what in [remove, RuleRequest::Limit { city: city.1, budget: 0, is_paused: true }] {
        let request = ClientMessage::TradeRules { request: 1, what };
        assert_eq!(scene.request(city.0, request).await, Err(Besieged));
    }
    assert_eq!((scene.market().await, scene.inbox(city.1).await), (market, vec![]));
}

#[tokio::test(flavor = "multi_thread")]
async fn there_is_room_for_the_orders_of_the_governor() {
    let mut scene = Scene::new().await;
    let city = scene.city("Roma", (400, 300), false).await;
    let goods: Vec<Resource> = economy::GOODS.iter().map(|good| good.id).collect();
    let mut full = stock(0, IRON, 0);
    for &good in &goods {
        let price = economy::price(good).unwrap();
        scene.rule(city, Sell, good, price, 0).await.unwrap();
        full.stored[usize::from(good)] = 100;
    }
    let known = scene.trade(city.1, &full, &[]).await;
    assert_eq!(known.len(), goods.len() + 1);
    answer(&mut scene, city.1).await;
    assert_eq!(scene.market().await.len(), goods.len());
    for number in 0..=config().max_orders {
        let expected = if number < config().max_orders { Ok(()) } else { Err(LimitReached) };
        assert_eq!(scene.place(city, Buy, WHEAT, 1, 20).await.map(drop), expected);
    }
    // a month of twenty rules is not twenty times a month of one
    full.stored.fill(200);
    scene.client.batch_execute("update orders set remaining = 5 where by_rule").await.unwrap();
    scene.client.batch_execute("update ledger_accounts set balance = 5 where kind = 3").await.unwrap();
    let before = scene.empire.questions();
    scene.trade(city.1, &full, &known).await;
    let questions = scene.empire.questions() - before;
    println!("{questions} questions");
    // twenty of them are the loads that the city is asked for, and go together
    assert!(questions <= 8 + goods.len() as u64, "{questions}");
    assert_eq!(scene.inbox(city.1).await.len(), goods.len() + config().max_orders as usize);
}

/// Makes one of the cities as those of the server are.
async fn neighbour(scene: &Scene, name: &str, position: (i16, i16)) -> Governor {
    let city = scene.city(name, position, false).await;
    scene.client.execute("update cities set neighbour = 1 where id = $1", &[&city.1]).await.unwrap();
    city
}

async fn offer(scene: &Scene, city: Governor, offers: &[Offer]) {
    let mut unit = scene.unit().await;
    economy::offer(&mut unit, city.1, offers).await.unwrap();
    unit.commit().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_neighbour_that_comes_later_pays_its_own_price() {
    let mut scene = Scene::new().await;
    let (roma, capua) = (scene.city("Roma", (400, 300), false).await, scene.city("Capua", (500, 300), false).await);
    let neighbour = neighbour(&scene, "Ostia", (430, 300)).await;
    let waiting = scene.order(roma, Sell, IRON, 30, 40).await;
    scene.order(capua, Sell, IRON, 30, 45).await;
    let far = scene.order(capua, Sell, IRON, 30, 66).await;
    scene.notices();

    // both of them asked for less than it pays. Still the one that asks for less is the first one
    let buys = |quantity, unit_price| Offer { side: Buy, resource: IRON, quantity, unit_price };
    offer(&scene, neighbour, &[buys(20, 63), buys(20, 50)]).await;
    let done = |(account, city), side, resource, quantity, unit_price| {
        (account, Notice::TradeDone { city, side, resource, quantity, unit_price })
    };
    let notices = scene.notices();
    let expected = [done(roma, Sell, IRON, 20, 63), done(roma, Sell, IRON, 10, 50), done(capua, Sell, IRON, 10, 50)];
    assert!(expected.iter().all(|notice| notices.contains(notice)), "{notices:?}");
    assert_eq!(notices.len(), 5);
    assert_eq!(scene.market().await.iter().map(|order| order.1).collect::<Vec<_>>(), [20, 30]);
    assert!(scene.market().await.iter().all(|order| order.0 != waiting));
    let credits = brief(&scene.inbox(roma.1).await);
    assert_eq!(credits, [(SYS_TREASURY_CREDIT, 0, 20 * 63), (SYS_TREASURY_CREDIT, 0, 500)]);
    scene.check_books().await;

    // and who offered more than it asks gets the difference back
    scene.cancel(capua.0, far).await.unwrap();
    scene.order(roma, Buy, WHEAT, 50, 40).await;
    scene.inbox(roma.1).await;
    scene.notices();
    let sells = |quantity, unit_price| Offer { side: Sell, resource: WHEAT, quantity, unit_price };
    offer(&scene, neighbour, &[sells(20, 31), sells(20, 34), sells(20, 42)]).await;
    let notices = scene.notices();
    let expected = [done(roma, Buy, WHEAT, 20, 31), done(roma, Buy, WHEAT, 20, 34)];
    assert!(expected.iter().all(|notice| notices.contains(notice)), "{notices:?}");
    let credits = brief(&scene.inbox(roma.1).await);
    assert_eq!(credits, [(SYS_TREASURY_CREDIT, 0, 20 * 9), (SYS_TREASURY_CREDIT, 0, 20 * 6)]);
    let last = "select unit_price from last_trades where resource = 1";
    assert_eq!(scene.client.query_one(last, &[]).await.unwrap().get::<_, i32>(0), 34);
    scene.check_books().await;

    // between players it is as it was: the one who waited says the price
    scene.order(capua, Sell, WHEAT, 5, 30).await;
    assert_eq!(brief(&scene.inbox(capua.1).await).last(), Some(&(SYS_TREASURY_CREDIT, 0, 200)));
    scene.check_books().await;
}
