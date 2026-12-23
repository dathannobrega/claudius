//! Goods that do not fit in a city.

use super::scene::{brief, IRON, WHEAT};
use super::Scene;
use crate::economy;
use crate::empire::Outgoing;
use claudius_protocol::kinds::*;
use claudius_protocol::{AccountId, CityId, MissedKind, Notice, Outside, Resource, Side, WorldUpdate};

const TIMBER: Resource = 7;
const MINUTE: i64 = 60;
type Governor = (AccountId, CityId);

impl Scene {
    /// So many loads come from another city, and only some of them fit.
    async fn overflow(&mut self, (_, city): Governor, resource: Resource, loads: i32, stored: i32) {
        let mut unit = self.unit().await;
        let sql = "select id from cities where id <> $1 order by id limit 1";
        let from = unit.db().query_one(sql, &[&city]).await.unwrap().get(0);
        economy::deliver_loot(&mut unit, from, city, &[(resource, loads)], 0).await.unwrap();
        let sql = "update shipments set arrives = $1 where not at_gates";
        unit.db().execute(sql, &[&self.now]).await.unwrap();
        unit.commit().await.unwrap();
        self.after(0).await;
        let import = self.inbox(city).await.pop().unwrap();
        self.answer(city, &import, stored).await;
    }

    async fn is_there(&self, (_, city): Governor, is_there: bool) {
        let sql = "update cities set governor_present = $2 where id = $1";
        self.client.execute(sql, &[&city, &is_there]).await.unwrap();
    }

    /// Minutes go by, and the city never has room.
    async fn minutes(&mut self, city: CityId, minutes: i64) {
        for _ in 0..minutes {
            self.after(MINUTE).await;
            for input in self.inbox(city).await {
                if input.kind == SYS_IMPORT {
                    self.answer(city, &input, 0).await;
                }
            }
        }
    }

    async fn outside(&self, (account, city): Governor, resource: Resource) -> Option<Outside> {
        let updates = economy::snapshot(&self.unit().await, account).await.unwrap();
        updates.into_iter().find_map(|update| match update {
            WorldUpdate::Outside(outside) if (outside.city, outside.resource) == (city, resource) => Some(outside),
            _ => None,
        })
    }

    async fn loads_outside(&self, governor: Governor, resource: Resource) -> i32 {
        self.outside(governor, resource).await.map_or(0, |outside| outside.loads)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn they_get_lost_little_by_little() {
    let mut scene = Scene::new().await;
    let rich = scene.city("Roma", (437, 438), false).await;
    scene.city("Capua", (460, 460), false).await;
    let other = scene.city("Ostia", (430, 440), false).await;
    scene.is_there(rich, true).await;
    scene.overflow(rich, TIMBER, 200, 64).await;
    let start = scene.now;
    let loses_at = Some(start + 60 * MINUTE * 1000);
    let first = Outside { city: rich.1, resource: TIMBER, loads: 136, loses: 7, loses_at };
    assert_eq!(scene.outside(rich, TIMBER).await, Some(first));
    // everybody sees how much is there, and only its governor what it is
    assert_eq!(scene.outside(other, TIMBER).await, None);
    let updates = economy::snapshot(&scene.unit().await, other.0).await.unwrap();
    assert!(updates.contains(&WorldUpdate::OutsideTotal { city: rich.1, loads: 136 }));

    scene.outgoing();
    scene.minutes(rich.1, 59).await;
    assert_eq!(
        scene.loads_outside(rich, TIMBER).await,
        136,
        "half an hour is free, and then comes the first half hour"
    );
    scene.minutes(rich.1, 1).await;
    let lost = |notices: Vec<(AccountId, Notice)>| -> Vec<(i32, i32)> {
        let lost = |(account, notice)| match notice {
            Notice::CargoLost { city, resource: TIMBER, lost, left } if (account, city) == rich => Some((lost, left)),
            _ => None,
        };
        notices.into_iter().filter_map(lost).collect()
    };
    assert_eq!(lost(scene.notices()), [(7, 129)]);
    let loses_at = Some(start + 90 * MINUTE * 1000);
    assert_eq!(scene.outside(rich, TIMBER).await, Some(Outside { loads: 129, loses: 6, loses_at, ..first }));
    scene.minutes(rich.1, 120).await;
    assert_eq!(scene.loads_outside(rich, TIMBER).await, 105);
    scene.check_books().await;

    // without him nothing gets worse, and what is left of the half hour is still there when he comes back
    scene.minutes(rich.1, 20).await;
    scene.is_there(rich, false).await;
    scene.outgoing();
    scene.minutes(rich.1, 600).await;
    let resting = scene.outside(rich, TIMBER).await.unwrap();
    assert_eq!((resting.loads, resting.loses_at), (105, None));
    assert_eq!(lost(scene.notices()), []);
    scene.is_there(rich, true).await;
    scene.minutes(rich.1, 1).await;
    let left = scene.outside(rich, TIMBER).await.unwrap().loses_at.unwrap() - scene.now;
    assert!((9 * MINUTE..=11 * MINUTE).contains(&(left / 1000)), "{left}");
    scene.check_books().await;

    // when everything is inside there is nothing to lose, and the next time begins from the beginning
    scene.after(5 * MINUTE).await;
    let import = scene.inbox(rich.1).await.pop().unwrap();
    assert_eq!(brief(std::slice::from_ref(&import)), [(SYS_IMPORT, TIMBER.into(), 105)]);
    scene.answer(rich.1, &import, 105).await;
    assert_eq!(scene.outside(rich, TIMBER).await, None);
    let updates = economy::snapshot(&scene.unit().await, other.0).await.unwrap();
    assert!(!updates.iter().any(|update| matches!(update, WorldUpdate::OutsideTotal { .. })));
    scene.overflow(rich, TIMBER, 10, 0).await;
    assert_eq!(scene.outside(rich, TIMBER).await.unwrap().loses_at, Some(scene.now + 60 * MINUTE * 1000));
    scene.check_books().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_outside_leaves_first() {
    let mut scene = Scene::new().await;
    let rich = scene.city("Roma", (437, 438), false).await;
    let buyer = scene.city("Capua", (460, 460), false).await;
    scene.overflow(rich, TIMBER, 100, 0).await;
    scene.overflow(rich, IRON, 5, 0).await;

    // to those who want it now, at the price of whoever waits. The city is only asked for the rest
    scene.order(buyer, Side::Buy, TIMBER, 30, 60).await;
    scene.order(buyer, Side::Buy, TIMBER, 20, 40).await;
    scene.outgoing();
    scene.place(rich, Side::Sell, TIMBER, 40, 50).await.unwrap();
    assert_eq!(scene.loads_outside(rich, TIMBER).await, 70);
    assert_eq!(
        brief(&scene.inbox(rich.1).await),
        [(SYS_TREASURY_CREDIT, 0, 30 * 60), (SYS_EXPORT, TIMBER.into(), 10)],
        "in the market nothing that did not fit is safe"
    );
    let done = Notice::TradeDone { city: rich.1, side: Side::Sell, resource: TIMBER, quantity: 30, unit_price: 60 };
    assert!(scene.notices().contains(&(rich.0, done)));
    // nobody pays so much, and so nothing leaves from there
    scene.place(rich, Side::Sell, TIMBER, 40, 90).await.unwrap();
    assert_eq!(scene.loads_outside(rich, TIMBER).await, 70);
    assert_eq!(brief(&scene.inbox(rich.1).await), [(SYS_EXPORT, TIMBER.into(), 40)]);
    scene.check_books().await;

    // all of it for a price that somebody pays
    scene.place(rich, Side::Sell, TIMBER, 20, 40).await.unwrap();
    assert_eq!(scene.loads_outside(rich, TIMBER).await, 50);
    assert_eq!(brief(&scene.inbox(rich.1).await), [(SYS_TREASURY_CREDIT, 0, 20 * 40)]);

    // Rome
    let request = |quantity| claudius_protocol::ClientMessage::TradeWithRome {
        request: 1,
        city: rich.1,
        side: Side::Sell,
        resource: TIMBER,
        quantity,
    };
    scene.request(rich.0, request(10)).await.unwrap();
    assert_eq!(scene.loads_outside(rich, TIMBER).await, 40);
    assert!(matches!(&brief(&scene.inbox(rich.1).await)[..], [(SYS_TREASURY_CREDIT, 0, denarii)] if *denarii > 0));
    // somebody else: 40 from there, and the city is asked for 10
    let mut unit = scene.unit().await;
    economy::send_gift(&mut unit, rich.0, rich.1, buyer.1, TIMBER, 50).await.unwrap().unwrap();
    unit.commit().await.unwrap();
    assert_eq!(scene.outside(rich, TIMBER).await, None);
    assert_eq!(brief(&scene.inbox(rich.1).await), [(SYS_EXPORT, TIMBER.into(), 10)]);
    assert_eq!(scene.loads_outside(rich, IRON).await, 5, "nobody asked for it");
    scene.check_books().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_siege_takes_all_of_it() {
    let mut scene = Scene::new().await;
    let loser = scene.city("Carthago", (300, 700), false).await;
    let winner = scene.city("Roma", (437, 438), false).await;
    scene.overflow(loser, WHEAT, 100, 0).await;
    scene.overflow(loser, IRON, 30, 0).await;
    // Rome asks for 90, so one of both orders is only a warehouse
    let honest = scene.order(loser, Side::Sell, IRON, 50, 80).await;
    scene.order(loser, Side::Sell, IRON, 20, 500).await;
    // it was asked to take them just before the siege, and it will never answer
    scene.after(300).await;
    assert_eq!(scene.audit().await.waiting, 2);
    scene.client.execute("update cities set battle = 1 where id = $1", &[&loser.1]).await.unwrap();
    scene.outgoing();

    // 10 soldiers with 4 loads each and half of the merit: 20 loads, of the best that there is
    let mut unit = scene.unit().await;
    economy::sack(&mut unit, 77, loser.1, winner.1, 10, 50).await.unwrap();
    economy::plunder(&mut unit, loser.1, winner.1, 20, 10).await.unwrap();
    unit.commit().await.unwrap();
    let notices = scene.notices();
    let sacked = Notice::CargoSacked { battle: 77, city: loser.1, lost: 150, taken: 20 };
    assert_eq!(notices, [(loser.0, sacked.clone()), (winner.0, sacked)]);
    assert_eq!(scene.market().await, [(honest, 40, 80)], "an honest offer only loses a share");
    assert_eq!((scene.outside(loser, WHEAT).await, scene.outside(loser, IRON).await), (None, None));
    let sql_travelling = "select sum(quantity) from shipments where destination = $1 and resource = 10";
    let travelling: i64 = scene.client.query_one(sql_travelling, &[&winner.1]).await.unwrap().get(0);
    assert_eq!(travelling, 20 + 10);
    let audit = scene.audit().await;
    assert_eq!((audit.problems, audit.waiting), (vec![], 0));
    assert_eq!((audit.from_rome[&WHEAT], audit.from_rome[&IRON]), (-100, -30), "the rest burned");
    let sql = "select account, kind, quantity from missed where battle = 77 order by kind";
    let missed: Vec<(i64, i16, i64)> =
        scene.client.query(sql, &[]).await.unwrap().iter().map(|row| (row.get(0), row.get(1), row.get(2))).collect();
    assert_eq!(
        missed,
        [(loser.0, MissedKind::CargoSacked as i16, 150), (winner.0, MissedKind::SackedCargo as i16, 20)]
    );
    // nothing is left of what the city was asked for, and the next goods knock again
    scene.client.execute("update cities set battle = null", &[]).await.unwrap();
    assert_eq!(scene.inbox(loser.1).await, []);
    scene.overflow(loser, WHEAT, 10, 10).await;
    scene.check_books().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_sleeping_city_was_not_asked_about_is_safe() {
    let mut scene = Scene::new().await;
    let loser = scene.city("Carthago", (300, 700), false).await;
    let winner = scene.city("Roma", (437, 438), false).await;
    let mut unit = scene.unit().await;
    economy::deliver_loot(&mut unit, winner.1, loser.1, &[(WHEAT, 60)], 0).await.unwrap();
    unit.commit().await.unwrap();
    scene.after(3600).await;
    assert_eq!(scene.outside(loser, WHEAT).await, None);
    scene.outgoing();
    let mut unit = scene.unit().await;
    economy::sack(&mut unit, 78, loser.1, winner.1, 160, 100).await.unwrap();
    unit.commit().await.unwrap();
    assert!(scene.outgoing().iter().all(|outgoing| !matches!(outgoing, Outgoing::Notice(..))));
    // it is asked again when the city goes on
    scene.after(1).await;
    assert_eq!(brief(&scene.inbox(loser.1).await), [(SYS_IMPORT, WHEAT.into(), 60)]);
    scene.check_books().await;
}
