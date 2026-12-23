//! The rules with a clock of their own. The deeds come from here, and in some tests from the real market.

mod scene;

use super::{config, Deed};
use crate::testing;
use claudius_protocol::kinds::SYS_TREASURY_CREDIT;
use claudius_protocol::*;
use scene::{Scene, DAY, HOUR};
use std::collections::{BTreeMap, HashSet};

const WHEAT: Resource = 1;
const IRON: Resource = 10;
const POTTERY: Resource = 15;

/// The timer that looks for new cities may be late, and then this one has people already.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_city_is_not_one_from_before() {
    let mut scene = Scene::new().await;
    let (owner, city) = scene.city("Roma", 0).await;
    scene.deed(Deed::Founded { city, owner }).await;
    scene.month(city, [60, 0, 0, 2, 0, 0]).await;
    scene.after(1).await;
    assert_eq!(scene.fulfilled(), [(owner, 1, 150), (owner, 2, 150)]);
    let steps: Vec<u8> = scene.requests(city).await.iter().map(|request| request.step).collect();
    assert_eq!(steps, [3, 4, 5]);
    assert_eq!(scene.places(owner).await[&Ranking::People], (1, 60));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_first_steps_guide_a_new_city() {
    let mut scene = Scene::new().await;
    let (owner, city) = scene.city("Roma", 0).await;
    scene.after(1).await;
    let steps = scene.requests(city).await;
    let what: Vec<_> = steps.iter().map(|step| (step.step, step.kind, step.resource, step.target)).collect();
    assert_eq!(what, [(1, RequestKind::People, 0, 50), (2, RequestKind::Food, 0, 1), (3, RequestKind::Sell, 0, 1)]);
    assert!(steps.iter().all(|step| (step.denarii, step.glory, step.progress) == (150, 5, 0)));

    // half way: it is only told
    scene.outgoing();
    scene.month(city, [20, 0, 0, 0, 0, 0]).await;
    assert_eq!(scene.requests(city).await[0].progress, 20);
    assert_eq!(scene.notices(), []);
    assert_eq!(scene.credits(city).await, []);

    // the first two at once, and the first sale to Rome
    scene.month(city, [60, 0, 0, 2, 0, 0]).await;
    assert_eq!(scene.fulfilled(), [(owner, 1, 150), (owner, 2, 150)]);
    scene.trade(Some(city), None, WHEAT, 1, 14).await;
    assert_eq!(scene.fulfilled(), [(owner, 3, 150)]);
    assert_eq!(scene.credits(city).await, [150, 150, 150]);
    let steps: Vec<_> = scene.requests(city).await.iter().map(|step| (step.step, step.progress)).collect();
    assert_eq!(steps, [(4, 0), (5, 60), (6, 0)]);

    // the taxes and a fort before anything else. After the steps Rome asks for whatever fits
    scene.month(city, [60, 0, 0, 2, 0, 49]).await;
    assert_eq!(scene.fulfilled(), []);
    scene.month(city, [60, 0, 0, 2, 0, 50]).await;
    assert_eq!(scene.fulfilled(), [(owner, 6, 150)]);
    let steps: Vec<_> = scene.requests(city).await.iter().map(|step| (step.step, step.progress)).collect();
    assert_eq!(steps, [(4, 0), (5, 60), (7, 0)]);
    scene.month(city, [60, 0, 0, 2, 1, 50]).await;
    scene.trade(None, Some(city), IRON, 1, 120).await;
    scene.month(city, [499, 0, 0, 2, 1, 50]).await;
    assert_eq!(scene.fulfilled(), [(owner, 7, 150), (owner, 4, 150)]);
    scene.month(city, [500, 0, 0, 2, 1, 50]).await;
    assert_eq!(scene.fulfilled(), [(owner, 5, 150)]);
    let requests = scene.requests(city).await;
    assert_eq!(requests.iter().map(|request| request.step).collect::<Vec<_>>(), [0, 0, 0]);
    let kinds: HashSet<RequestKind> = requests.iter().map(|request| request.kind).collect();
    assert_eq!(kinds.len(), 3);
    assert_eq!(scene.credits(city).await, [150; 4]);
    assert_eq!(scene.glory(owner).await, (35, 35));
    scene.check().await;
}

/// What is done before Rome asks for it counts when it does.
#[tokio::test(flavor = "multi_thread")]
async fn a_step_done_early_is_paid_later() {
    let mut scene = Scene::new().await;
    let (owner, city) = scene.city("Roma", 0).await;
    scene.after(1).await;
    scene.trade(None, Some(city), WHEAT, 5, 56).await;
    scene.month(city, [10, 0, 0, 0, 1, 90]).await;
    assert_eq!(scene.fulfilled(), []);
    scene.trade(Some(city), None, WHEAT, 5, 14).await;
    assert_eq!(scene.fulfilled(), [(owner, 3, 150), (owner, 4, 150)]);
    scene.month(city, [60, 0, 0, 0, 1, 90]).await;
    assert_eq!(scene.fulfilled(), [(owner, 1, 150), (owner, 6, 150), (owner, 7, 150)]);
    scene.check().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_event_that_comes_again_counts_once() {
    let mut scene = Scene::new().await;
    let (seller, capua) = scene.city("Capua", 800).await;
    let (buyer, roma) = scene.city("Roma", 800).await;
    scene.after(1).await;
    for city in [roma, capua] {
        scene.month(city, [800, 20, 20, 5, 1, 90]).await;
    }
    scene.want(capua, RequestKind::Sell, IRON, 10).await;
    scene.want(roma, RequestKind::Buy, IRON, 10).await;

    // through the market: each city answers again and again
    let sell = scene.order((seller, capua), Side::Sell, IRON, 6, 50).await;
    let buy = scene.order((buyer, roma), Side::Buy, IRON, 6, 50).await;
    for _ in 0..3 {
        scene.repeat(capua, &sell).await;
        scene.repeat(roma, &buy).await;
    }
    let progress = |requests: Vec<RomanRequest>| {
        let request = requests.into_iter().find(|request| request.resource == IRON).unwrap();
        (request.progress, request.target)
    };
    assert_eq!(progress(scene.requests(capua).await), (6, 10));
    assert_eq!(progress(scene.requests(roma).await), (6, 10));
    assert_eq!(scene.places(seller).await[&Ranking::Trade], (1, 300));
    assert_eq!(scene.places(buyer).await[&Ranking::Trade], (2, 300));

    // the same report again, as after a crash
    scene.credits(roma).await;
    scene.want(roma, RequestKind::People, 0, 850).await;
    for _ in 0..3 {
        scene.month(roma, [860, 20, 20, 5, 1, 90]).await;
    }
    assert_eq!(scene.fulfilled().len(), 1);
    assert_eq!(scene.credits(roma).await.len(), 1);
    scene.check().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_grinds_and_rome_is_not_rich() {
    let mut scene = Scene::new().await;
    let (_, city) = scene.city("Roma", 0).await;
    scene.city("Capua", 0).await;
    scene.city("Ostia", 0).await;
    scene.after(1).await;
    let mut state = [2000, 30, 30, 5, 1, 90];
    scene.trade(Some(city), None, WHEAT, 1, 14).await;
    scene.trade(None, Some(city), WHEAT, 1, 56).await;
    scene.month(city, state).await;
    scene.fulfilled();

    // somebody who does at once whatever is asked for, by day and by night
    let (mut days, mut paid) = (Vec::new(), Vec::new());
    for _ in 0..9 {
        let mut done = 0;
        for _ in 0..6 {
            while let Some(request) = scene.requests(city).await.first().copied() {
                scene.fulfil(city, &mut state, &request).await;
                done += scene.fulfilled().iter().filter(|(_, step, _)| *step == 0).count();
            }
            assert!(scene.next(city).await.is_some());
            scene.after(4 * HOUR).await;
        }
        days.push(done);
        paid.push(scene.credits(city).await.iter().sum::<i32>());
    }
    println!("requests {days:?}, denarii {paid:?}");
    // the last ones that were open come on top of the five
    assert!(days.iter().all(|&done| (4..=7).contains(&done)), "{days:?}");
    let sum = |days: &[i32]| days.iter().sum::<i32>();
    assert!(paid.windows(7).all(|week| sum(week) <= config().weekly_denarii), "{paid:?}");
    assert!(sum(&paid[..7]) > config().weekly_denarii * 9 / 10, "{paid:?}");
    scene.check().await;
}

/// How much it is for somebody who plays for some hours every day. Look at it with `--nocapture`.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_normal_city_gets() {
    let mut scene = Scene::new().await;
    let (_, city) = scene.city("Roma", 0).await;
    let (_, other) = scene.city("Capua", 0).await;
    scene.city("Ostia", 0).await;
    scene.after(1).await;
    let mut state = [0; 6];
    for people in [60, 200, 500, 1000] {
        state = [people, people / 40, people / 50, 3, i32::from(people >= 500), people / 10];
        scene.month(city, state).await;
    }
    scene.trade(Some(city), Some(other), WHEAT, 5, 25).await;
    scene.trade(None, Some(city), WHEAT, 5, 56).await;
    let first_hour: i32 = scene.credits(city).await.iter().sum();
    // it plays for less than 3 hours a day and does one of the requests every 40 minutes
    let mut days = Vec::new();
    for _ in 0..7 {
        for _ in 0..4 {
            if let Some(request) = scene.requests(city).await.first().copied() {
                scene.fulfil(city, &mut state, &request).await;
            }
            scene.after(40 * 60).await;
        }
        scene.after(DAY - 4 * 40 * 60).await;
        days.push(scene.credits(city).await.iter().sum::<i32>());
    }
    println!("first hour {first_hour} Dn, then {days:?} Dn a day");
    // the steps, and maybe something that was done together with them
    assert!((900..=1500).contains(&first_hour), "{first_hour}");
    // every day the same, and little: the wages of 1000 people are some 8000 denarii in an hour
    assert!(days.iter().all(|day| (500..=2500).contains(day)), "{days:?}");
    scene.check().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_can_be_exchanged_now_and_then() {
    let mut scene = Scene::new().await;
    let (owner, city) = scene.city("Roma", 0).await;
    let (stranger, _) = scene.city("Capua", 0).await;
    scene.after(1).await;
    let first = scene.requests(city).await[0];
    assert_eq!(scene.exchange(stranger, first.id).await, Err(RequestError::NotYours));
    assert_eq!(scene.exchange(owner, first.id + 1000).await, Err(RequestError::NotFound));
    assert_eq!(scene.exchange(owner, first.id).await, Ok(ReplyValue::Done));
    let requests = scene.requests(city).await;
    assert_eq!(requests.iter().map(|request| request.step).collect::<Vec<_>>(), [2, 3, 4]);
    assert_eq!(scene.exchange(owner, first.id).await, Err(RequestError::NotFound));
    assert_eq!(scene.exchange(owner, requests[0].id).await, Err(RequestError::Cooldown));
    assert_eq!((scene.fulfilled(), scene.credits(city).await), (vec![], vec![]));
    scene.after(12 * HOUR).await;
    assert_eq!(scene.exchange(owner, requests[0].id).await, Ok(ReplyValue::Done));

    // also when there was enough for today, and it is something else
    let (owner, city) = scene.city("Ostia", 900).await;
    scene.after(1).await;
    let mut state = [900, 10, 10, 5, 1, 90];
    scene.month(city, state).await;
    while scene.next(city).await.is_none() || scene.requests(city).await.len() > 1 {
        let request = scene.requests(city).await[0];
        scene.fulfil(city, &mut state, &request).await;
    }
    let last = scene.requests(city).await[0];
    assert_eq!(scene.exchange(owner, last.id).await, Ok(ReplyValue::Done));
    let requests = scene.requests(city).await;
    assert_eq!(requests.len(), 1);
    assert_ne!((requests[0].kind, requests[0].resource), (last.kind, last.resource));
    scene.check().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn trading_in_circles_is_no_way_to_win() {
    let mut scene = Scene::new().await;
    let (one, roma) = scene.city("Roma", 0).await;
    let (two, capua) = scene.city("Capua", 0).await;
    let (three, ostia) = scene.city("Ostia", 0).await;
    let neighbour = scene.neighbour("Veii", 3).await;
    scene.after(1).await;
    // 180 denarii a load at the most, whatever they say that it costs
    scene.trade(Some(roma), Some(capua), POTTERY, 10, 1800).await;
    assert_eq!(scene.places(one).await[&Ranking::Trade], (1, 1800));
    for _ in 0..20 {
        scene.trade(Some(roma), Some(capua), POTTERY, 10, 180).await;
        scene.trade(Some(capua), Some(roma), POTTERY, 10, 180).await;
    }
    assert_eq!(scene.places(one).await[&Ranking::Trade], (1, 5000));
    assert_eq!(scene.places(two).await[&Ranking::Trade], (2, 5000));
    // the next day it counts again, and so does somebody else. With Rome it never does
    scene.after(DAY).await;
    scene.trade(Some(roma), Some(capua), POTTERY, 10, 180).await;
    scene.trade(Some(ostia), Some(roma), IRON, 10, 60).await;
    scene.trade(Some(ostia), None, IRON, 100, 30).await;
    assert_eq!(scene.places(one).await[&Ranking::Trade], (1, 5000 + 1800 + 600));
    assert_eq!(scene.places(three).await[&Ranking::Trade], (3, 600));
    // half of it with a city that the server governs, which is in no ranking
    scene.trade(Some(neighbour), Some(ostia), IRON, 10, 60).await;
    assert_eq!(scene.places(three).await[&Ranking::Trade], (3, 900));
    // and nothing between two cities of the same governor
    let unit = scene.unit().await;
    let second = testing::add_city(&unit, three, "Ostia Nova", (10, 10)).await.unwrap();
    unit.commit().await.unwrap();
    scene.trade(Some(second), Some(ostia), IRON, 10, 60).await;
    assert_eq!(scene.places(three).await[&Ranking::Trade], (3, 900));
    scene.check().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_war_counts_by_its_merit() {
    let mut scene = Scene::new().await;
    let (roma, roma_city) = scene.city("Roma", 2000).await;
    let (capua, capua_city) = scene.city("Capua", 1000).await;
    let (ostia, ostia_city) = scene.city("Ostia", 4000).await;
    let neighbour = scene.neighbour("Veii", 2000).await;
    scene.after(1).await;
    let war = |rankings: BTreeMap<Ranking, (i32, i64)>| rankings[&Ranking::War].1;

    scene.siege(roma_city, ostia_city, true).await; // a larger one
    assert_eq!(war(scene.places(roma).await), 100);
    scene.siege(roma_city, capua_city, true).await; // half as large
    assert_eq!(war(scene.places(roma).await), 150);
    scene.siege(roma_city, ostia_city, true).await; // again
    assert_eq!(war(scene.places(roma).await), 200);
    scene.siege(roma_city, neighbour, true).await; // of the server
    assert_eq!(war(scene.places(roma).await), 250);
    scene.siege(roma_city, capua_city, false).await; // Capua resisted
    assert_eq!(war(scene.places(roma).await), 250);
    assert_eq!(war(scene.places(capua).await), 60);
    assert_eq!(war(scene.places(ostia).await), 0);
    // a friend who lets himself be beaten for ever gives no more than twice as much as once
    for _ in 0..30 {
        scene.siege(capua_city, roma_city, true).await;
        scene.siege(ostia_city, neighbour, false).await;
    }
    assert!((100..=200).contains(&war(scene.places(capua).await)));
    assert_eq!(war(scene.places(ostia).await), 0);

    // and Rome is pleased with a victory if it asked for one, also at the own walls
    scene.month(roma_city, [2000, 20, 20, 5, 2, 90]).await;
    scene.want(roma_city, RequestKind::Victory, 0, 1).await;
    scene.outgoing();
    scene.siege(capua_city, roma_city, true).await;
    assert_eq!(scene.fulfilled(), []);
    scene.siege(capua_city, roma_city, false).await;
    assert_eq!(scene.fulfilled().len(), 1);
    scene.check().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_season_ends_with_ties() {
    let mut scene = Scene::new().await;
    let (aulus, a) = scene.city("Aulus", 0).await;
    let (brutus, b) = scene.city("Brutus", 0).await;
    let (cato, c) = scene.city("Cato", 0).await;
    let (decimus, d) = scene.city("Decimus", 0).await;
    let (ennius, e) = scene.city("Ennius", 0).await;
    scene.neighbour("Veii", 9000).await;
    scene.after(1).await;
    // the last ones to found a city are the first ones to grow
    for city in [e, d, c, b, a] {
        scene.after(60).await;
        scene.month(city, [1000, 0, 0, 0, 0, 0]).await;
    }
    scene.trade(Some(a), Some(b), IRON, 10, 60).await;
    scene.siege(c, a, true).await;
    scene.outgoing();

    scene.after(28 * DAY).await;
    let titles = scene.titles().await;
    let of = |ranking: Ranking| -> Vec<(u8, AccountId)> {
        titles.iter().filter(|title| title.ranking == ranking).map(|title| (title.place, title.account)).collect()
    };
    // whoever got there first
    assert_eq!(of(Ranking::People), [(1, ennius), (2, decimus), (3, cato)]);
    assert_eq!(of(Ranking::Trade), [(1, aulus), (2, brutus)]);
    assert_eq!(of(Ranking::War), [(1, cato)]);
    assert_eq!(of(Ranking::Culture), []);
    assert_eq!(of(Ranking::Glory).len(), 3);

    // everybody hears of it, and who has a title, of the title
    let notices = scene.notices();
    let over = |account| (account, Notice::Goals(GoalNotice::SeasonOver { number: 1 }));
    assert!([aulus, brutus, cato, decimus, ennius].iter().all(|&account| notices.contains(&over(account))));
    let title = GoalNotice::Title { season: 1, ranking: Ranking::War, place: 1 };
    assert!(notices.contains(&(cato, Notice::Goals(title))));
    assert_eq!(notices.len(), 5 + titles.len());
    let missed = "select quantity, battle from missed where account = $1 and kind = $2 and resource = $3";
    let (kind, war) = (MissedKind::Title as i16, Ranking::War as i16);
    let row = scene.client.query_one(missed, &[&cato, &kind, &war]).await.unwrap();
    assert_eq!((row.get::<_, i64>(0), row.get::<_, i64>(1)), (1, 1));

    // the cities go on, and only the points begin again
    let places = scene.places(aulus).await;
    assert_eq!(places[&Ranking::People], (5, 1000));
    assert_eq!(places[&Ranking::Trade], (0, 0));
    let (season, total) = scene.glory(aulus).await;
    assert!(season == 0 && total > 0);
    assert_eq!(scene.season().await, (2, scene.now + 28 * DAY * 1000));
    // the next one has its own titles, and the first ones stay in the hall of fame
    scene.siege(a, c, true).await;
    scene.after(28 * DAY).await;
    let titles = scene.titles().await;
    let war: Vec<_> = titles.iter().filter(|title| title.ranking == Ranking::War).collect();
    assert_eq!(war.len(), 1);
    assert_eq!((war[0].season, war[0].account, &war[0].name[..]), (2, aulus, "Aulus"));
    let hall = scene.hall_of_fame(ennius).await;
    assert_eq!((hall.first().unwrap().season, hall.last().unwrap().season), (2, 1));
    scene.check().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_season_ends_while_the_server_is_stopped() {
    let mut scene = Scene::new().await;
    let (owner, city) = scene.city("Roma", 0).await;
    scene.after(1).await;
    assert_eq!(scene.season().await, (1, scene.now + 28 * DAY * 1000));
    scene.month(city, [100, 0, 0, 0, 0, 0]).await;
    // three months later
    scene.after(90 * DAY).await;
    assert_eq!(scene.season().await, (2, scene.now + 28 * DAY * 1000));
    let titles = scene.titles().await;
    assert_eq!(titles.len(), 2); // people and glory
    assert!(titles.iter().all(|title| (title.season, title.place, title.account) == (1, 1, owner)));
    scene.after(1).await;
    assert_eq!(scene.season().await.0, 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empire_without_anybody_has_seasons_too() {
    let mut scene = Scene::new().await;
    // somebody connects before the timer has run for the first time
    assert_eq!(scene.snapshot(1).await, [GoalUpdate::Glory { season: 0, total: 0 }]);
    scene.neighbour("Veii", 500).await;
    for number in 1..4 {
        scene.after(28 * DAY).await;
        assert_eq!(scene.season().await.0, number);
        assert_eq!((scene.titles().await, scene.notices()), (vec![], vec![]));
    }
    let count: i64 = scene.client.query_one("select count(*) from goal_cities", &[]).await.unwrap().get(0);
    assert_eq!(count, 0);
    assert!(scene.places(1).await.values().all(|&place| place == (0, 0)));
    // whoever comes later finds nothing odd
    let (owner, city) = scene.city("Roma", 0).await;
    scene.after(1).await;
    assert_eq!(scene.requests(city).await.len(), 3);
    assert_eq!(scene.places(owner).await[&Ranking::People], (0, 0));
}

/// The database of the version before, with cities that have been played for a while.
#[tokio::test(flavor = "multi_thread")]
async fn cities_from_before_skip_what_they_have_done() {
    let mut scene = Scene::before_goals().await;
    let sql = "select id, owner from cities order by id";
    let cities: Vec<(CityId, AccountId)> =
        scene.client.query(sql, &[]).await.unwrap().iter().map(|row| (row.get(0), row.get(1))).collect();
    let [(old, one), (young, _), (asleep, _)] = cities[..] else { panic!("{cities:?}") };
    scene.after(1).await;
    assert_eq!(scene.season().await.0, 1);
    // they are in the rankings at once, but Rome waits for news of them
    assert_eq!(scene.places(one).await[&Ranking::People], (1, 800));
    for city in [old, young, asleep] {
        assert_eq!((scene.requests(city).await, scene.next(city).await), (vec![], None));
    }
    scene.month(old, [810, 30, 25, 4, 0, 0]).await;
    assert_eq!((scene.fulfilled(), scene.credits(old).await), (vec![], vec![]));
    let steps: Vec<u8> = scene.requests(old).await.iter().map(|request| request.step).collect();
    assert_eq!(steps, [6, 7, 0]);
    // this one has never sold nor bought anything, and the ships of its army do not count
    scene.month(young, [120, 0, 0, 0, 0, 0]).await;
    let steps: Vec<u8> = scene.requests(young).await.iter().map(|request| request.step).collect();
    assert_eq!(steps, [2, 3, 4]);
    scene.check().await;
}

/// The fort was the sixth step, and nobody asked for taxes.
#[tokio::test(flavor = "multi_thread")]
async fn the_taxes_come_before_the_fort_in_the_cities_of_before() {
    let mut scene = Scene::new().await;
    let mut cities = Vec::new();
    for name in ["Roma", "Capua", "Ostia", "Veii"] {
        cities.push(scene.city(name, 0).await);
    }
    scene.after(1).await;
    let [(_, done), (_, taxed), (_, asked), (_, young)] = cities[..] else { unreachable!() };
    for city in [done, taxed, asked] {
        scene.trade(Some(city), None, WHEAT, 1, 14).await;
        scene.trade(None, Some(city), WHEAT, 1, 56).await;
        scene.month(city, [600, 20, 20, 5, i32::from(city != asked), 90]).await;
    }
    scene.fulfilled();
    let steps = |requests: Vec<RomanRequest>| requests.iter().map(|request| request.step).collect::<Vec<_>>();
    assert_eq!(steps(scene.requests(asked).await), [7, 0, 0]);
    // so they were in the version before
    scene
        .client
        .batch_execute(
            "alter table goal_cities drop column taxed;
             update goal_requests set step = 6 where step = 7;
             update goal_cities set steps = (steps & 63) | ((steps & 128) >> 1);
             update goal_requests set state = 2, closed = 1 where id = (select max(id) from goal_requests where city = 1 and state = 0);
             update goal_requests set state = 2, closed = 1 where id = (select max(id) from goal_requests where city = 2 and state = 0)",
        )
        .await
        .unwrap();
    assert_eq!((done, taxed), (1, 2));
    // each step is a bit, from 1 on. In PostgreSQL | and << have the same precedence: from left to right
    let given = "select array_agg(steps order by city) from goal_cities";
    let before: Vec<i32> = scene.client.query_one(given, &[]).await.unwrap().get(0);
    assert_eq!(before, [0b111_1110, 0b111_1110, 0b111_1110, 0b1110]);
    scene.client.batch_execute(include_str!("../../migrations/0013_taxes.sql")).await.unwrap();
    let after: Vec<i32> = scene.client.query_one(given, &[]).await.unwrap().get(0);
    assert_eq!(after, [0b1011_1110, 0b1011_1110, 0b1011_1110, 0b1110], "all but the taxes");
    assert_eq!(steps(scene.requests(asked).await), [7, 0, 0]);
    assert_eq!(steps(scene.requests(young).await), [1, 2, 3]);
    // who has room for another one gets it, unless he collects them already
    scene.month(done, [600, 20, 20, 5, 1, 3]).await;
    scene.month(taxed, [600, 20, 20, 5, 1, 90]).await;
    assert_eq!(steps(scene.requests(done).await), [0, 0, 6]);
    assert_eq!(steps(scene.requests(taxed).await), [0, 0, 0]);
    assert_eq!(scene.fulfilled(), []);
    scene.check().await;
}

/// The market does not depend on this.
#[tokio::test(flavor = "multi_thread")]
async fn a_deed_that_fails_breaks_nothing() {
    let mut scene = Scene::new().await;
    let (owner, city) = scene.city("Roma", 0).await;
    scene.after(1).await;
    scene.outgoing();
    scene.client.batch_execute("alter table goal_requests add check (state <> 1)").await.unwrap();
    let mut unit = scene.unit().await;
    unit.db().execute("update cities set treasury = 77 where id = $1", &[&city]).await.unwrap();
    let report = super::Report { population: 60, culture: 0, prosperity: 0, food_months: 0, legions: 0, taxed: 0 };
    super::on_deed(&mut unit, Deed::Month { city, report }).await.unwrap();
    unit.notify(owner, Notice::ServerRestart { at: 1 });
    unit.commit().await.unwrap();
    let treasury: i32 = scene.client.query_one("select treasury from cities", &[]).await.unwrap().get(0);
    assert_eq!(treasury, 77);
    assert_eq!(scene.notices(), [(owner, Notice::ServerRestart { at: 1 })]);
    assert_eq!(scene.requests(city).await[0].progress, 0);
    // a city that is not there any more, or that never was
    scene.trade(Some(999), Some(city), WHEAT, 1, 20).await;
    scene.siege(999, 998, true).await;
    scene.month(999, [1; 6]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn who_was_away_hears_of_it_later() {
    let mut scene = Scene::new().await;
    let (owner, city) = scene.city("Roma", 0).await;
    scene.after(1).await;
    scene.month(city, [60, 0, 0, 1, 0, 0]).await;
    let sql = "select kind, city, times, quantity, denarii from missed where account = $1";
    let rows = scene.client.query(sql, &[&owner]).await.unwrap();
    let missed: Vec<(i16, CityId, i32, i64, i64)> =
        rows.iter().map(|row| (row.get(0), row.get(1), row.get(2), row.get(3), row.get(4))).collect();
    assert_eq!(missed, [(MissedKind::RequestFulfilled as i16, city, 2, 10, 300)]);
    let inputs = scene.inbox(city).await;
    assert!(inputs.len() == 2 && inputs.iter().all(|input| input.kind == SYS_TREASURY_CREDIT));
}

/// What a player gets when he connects is what he would have if he had been there all the time.
#[tokio::test(flavor = "multi_thread")]
async fn the_snapshot_is_what_was_told() {
    let mut scene = Scene::new().await;
    let (owner, city) = scene.city("Roma", 0).await;
    let (_, other) = scene.city("Capua", 0).await;
    scene.after(1).await;
    scene.month(city, [60, 5, 5, 1, 0, 0]).await;
    scene.trade(Some(city), Some(other), WHEAT, 5, 25).await;
    scene.after(28 * DAY).await;
    scene.month(city, [700, 5, 5, 1, 0, 0]).await;
    let key = |update: &GoalUpdate| match update {
        GoalUpdate::Season { .. } => 0,
        GoalUpdate::Titles(_) => 1,
        GoalUpdate::Glory { .. } => 2,
        GoalUpdate::Requests { .. } => 3,
        other => panic!("nobody asked for {other:?}"),
    };
    let told: BTreeMap<_, _> = scene.told_to(owner).into_iter().map(|update| (key(&update), update)).collect();
    let snapshot: BTreeMap<_, _> =
        scene.snapshot(owner).await.into_iter().map(|update| (key(&update), update)).collect();
    assert_eq!(snapshot.len(), 4);
    assert_eq!(told, snapshot);
}

/// Everybody else waits while an order meets the others, so one more of them must cost next to nothing.
#[tokio::test(flavor = "multi_thread")]
async fn many_deals_at_once_are_one_errand() {
    const SELLERS: u64 = 60;
    let mut scene = Scene::new().await;
    let (buyer, roma) = scene.city("Roma", 800).await;
    let mut sellers = Vec::new();
    for index in 0..SELLERS {
        sellers.push(scene.city(&format!("Capua {index}"), 800).await);
    }
    for _ in 0..4 {
        scene.after(1).await;
    }
    for &seller in &sellers {
        scene.order(seller, Side::Sell, IRON, 1, 100).await;
        // the first steps are behind them
        scene.month(seller.1, [800, 0, 0, 3, 1, 90]).await;
        scene.trade(Some(seller.1), None, IRON, 1, 50).await;
        scene.trade(None, Some(seller.1), IRON, 1, 200).await;
    }
    let mut questions = Vec::new();
    for quantity in [1, SELLERS as i32 - 1] {
        let before = scene.empire.questions();
        scene.order((buyer, roma), Side::Buy, IRON, quantity, 100).await;
        questions.push(scene.empire.questions() - before);
    }
    println!("{questions:?} questions for one deal, and for {}", SELLERS - 1);
    assert!((questions[1] - questions[0]) / (SELLERS - 2) <= 3, "{questions:?}");
    scene.check().await;
}

/// An empire as large as it can be, where everybody is in every ranking.
async fn a_large_empire() -> (Scene, Vec<(CityId, AccountId)>) {
    let mut scene = Scene::new().await;
    let sql = "insert into accounts (public_key, name, name_key)
                   select decode(md5(n::text), 'hex'), 'P' || n, 'p' || n from generate_series(1, 1000) n;
               insert into slots (id, name, x, y, map, seed, produces, coastal)
                   select n, 'S' || n, n % 1000, n % 997, 'test.map', 1, '{1, 2, 6}', true
                   from generate_series(1, 1000) n;
               insert into cities (slot, owner, name)
                   select row_number() over (order by id), id, name from accounts where name_key like 'p%';
               insert into stages (kind, id, city) select 0, id, id from cities;
               insert into goal_cities (city, waits_for_report, population, best_population)
                   select id, false, 0, 0 from cities order by id offset 60;
               insert into standings (account, ranking, value, since)
                   select owner, ranking, id * 7919 % 1000 + 1, id from cities, generate_series(0, 4) ranking";
    scene.client.batch_execute(sql).await.unwrap();
    // the last ones are given their requests by the timer, some at a time
    for given in [60, 120, 180, 180] {
        scene.after(1).await;
        let count: i64 = scene.client.query_one("select count(*) from goal_requests", &[]).await.unwrap().get(0);
        assert_eq!(count, given);
    }
    let rows = scene.client.query("select id, owner from cities order by id", &[]).await.unwrap();
    let cities = rows.iter().map(|row| (row.get(0), row.get(1))).collect();
    (scene, cities)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_thousand_cities() {
    let (mut scene, cities) = a_large_empire().await;
    scene.month(cities[0].0, [30, 10, 10, 0, 0, 0]).await;
    assert!(scene.places(cities[500].1).await[&Ranking::People].0 > 10);
    // the end of a season is one unit for all of them
    scene.outgoing();
    let before = scene.empire.questions();
    scene.after(28 * DAY).await;
    let questions = scene.empire.questions() - before;
    assert!(questions < 100, "{questions} questions");
    let over = |(_, notice): &(AccountId, Notice)| matches!(notice, Notice::Goals(GoalNotice::SeasonOver { .. }));
    assert_eq!(scene.notices().iter().filter(|notice| over(notice)).count(), 1000);
}

/// A month of a city is what happens the most: a thousand of them say it every 40 seconds.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement, it needs a computer that does nothing else"]
async fn speed_with_a_thousand_cities() {
    let (mut scene, cities) = a_large_empire().await;
    let timed = std::time::Instant::now();
    for (index, (city, _)) in cities.iter().enumerate().take(60) {
        scene.month(*city, [11 + index as i32 % 30, 10, 10, 0, 0, 0]).await;
    }
    let month = timed.elapsed() / 60;
    let timed = std::time::Instant::now();
    for _ in 0..20 {
        scene.places(cities[500].1).await;
    }
    let rankings = timed.elapsed() / 20;
    println!("a month takes {month:?}, the rankings {rankings:?}");
    assert!(month.as_millis() < 100 && rankings.as_millis() < 200, "{month:?} {rankings:?}");
}
