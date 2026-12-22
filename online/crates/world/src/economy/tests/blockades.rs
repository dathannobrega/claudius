use super::scene::{brief, IRON, WHEAT};
use super::Scene;
use crate::economy;
use crate::empire::Outgoing;
use claudius_protocol::kinds::*;
use claudius_protocol::{AccountId, CityId, MissedKind, Notice, Resource, Shipment, Side, WorldUpdate};
use std::collections::BTreeSet;
use Side::{Buy, Sell};

const HOUR: i64 = 3600;
const MINUTE: i64 = 60;

type Governor = (AccountId, CityId);

impl Scene {
    /// Three ports, with 9 minutes between Roma and Ostia, and one city without a coast.
    async fn four_cities(&self) -> [Governor; 4] {
        [
            self.city("Roma", (200, 500), true).await,
            self.city("Ostia", (500, 500), true).await,
            self.city("Carthago", (300, 700), true).await,
            self.city("Capua", (400, 500), false).await,
        ]
    }

    async fn deliver(&self, from: CityId, to: CityId, goods: &[(Resource, i32)]) {
        let mut unit = self.unit().await;
        economy::deliver_loot(&mut unit, from, to, goods, 0).await.unwrap();
        unit.commit().await.unwrap();
    }

    /// What a player sees on the sea and the roads.
    async fn shipments(&self, account: AccountId) -> Vec<Shipment> {
        let shipment = |update| match update {
            WorldUpdate::Shipment(shipment) => Some(shipment),
            _ => None,
        };
        let seen = economy::snapshot(&self.unit().await, account).await.unwrap();
        seen.into_iter().filter_map(shipment).collect()
    }

    /// The goods that arrive in a city now, which all fit in its warehouses.
    async fn unload(&mut self, city: CityId) -> Vec<(i32, i32)> {
        self.after(0).await;
        let mut arrived = Vec::new();
        for input in self.inbox(city).await {
            if input.kind == SYS_IMPORT {
                self.answer(city, &input, input.args[3]).await;
                arrived.push((input.args[2], input.args[3]));
            }
        }
        arrived.sort();
        arrived
    }

    async fn check_books(&self) {
        assert_eq!(self.audit().await.problems, [""; 0]);
    }
}

fn held(shipments: &[Shipment]) -> Vec<(i32, Option<i64>)> {
    shipments.iter().map(|shipment| (shipment.quantity, shipment.held_until)).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fleet_takes_its_part_and_holds_the_rest() {
    let mut scene = Scene::new().await;
    let [roma, ostia, carthago, _] = scene.four_cities().await;
    scene.deliver(roma.1, ostia.1, &[(WHEAT, 50), (IRON, 4)]).await;
    let ends = scene.now + 6 * HOUR * 1000;
    scene.close(ostia.1, carthago, 20, 6 * HOUR).await;
    // Rome says what it has today
    scene.after(0).await;
    scene.outgoing();
    scene.after(9 * MINUTE - 1).await;
    assert_eq!(scene.outgoing(), []);
    scene.after(1).await;

    // of 50 and 4 loads together the fifth part is 10
    let notices = scene.notices();
    let port = ostia.1;
    let stopped =
        |resource, held, captured| (ostia.0, Notice::CargoHeld { port, resource, held, captured, until: ends });
    assert_eq!(notices, [stopped(WHEAT, 40, 10), stopped(IRON, 4, 0)]);
    let sql = "select format('%s %s', searched, captured) from blockades";
    let row = scene.client.query_one(sql, &[]).await.unwrap();
    assert_eq!(row.get::<_, String>(0), "54 10");
    // whoever is away only hears later what is gone for good
    let sql = "select format('%s %s %s %s %s', account, kind, city, resource, quantity) from missed";
    let rows = scene.client.query(sql, &[]).await.unwrap();
    let missed: Vec<String> = rows.iter().map(|row| row.get(0)).collect();
    assert_eq!(missed, [format!("{} {} {port} {WHEAT} 10", ostia.0, MissedKind::CargoTaken as i16)]);
    // both players know where the goods are, and the fleet sends its prize home at once
    for player in [roma.0, ostia.0] {
        let seen = scene.shipments(player).await;
        let mut waiting = seen.clone();
        waiting.retain(|shipment| shipment.held_until.is_some());
        assert_eq!(held(&waiting), [(40, Some(ends)), (4, Some(ends))]);
        assert!(waiting.iter().all(|shipment| shipment.arrives == ends));
    }
    let prize = scene.shipments(carthago.0).await;
    assert_eq!(held(&prize), [(10, None)], "its own ships pass");
    assert_eq!((prize[0].from, prize[0].to, prize[0].by_sea), (Some(ostia.1), Some(carthago.1), true));
    scene.check_books().await;
    scene.now = prize[0].arrives;
    assert_eq!(scene.unload(carthago.1).await, [(1, 10)]);
    assert_eq!(scene.unload(ostia.1).await, []);

    // the port is open before its time, and the same goods are not searched twice
    assert_eq!(scene.open(ostia.1).await, BTreeSet::from([ostia.0]));
    let seen = scene.shipments(ostia.0).await;
    assert_eq!(held(&seen), [(40, None), (4, None)]);
    scene.close(ostia.1, carthago, 20, HOUR).await;
    assert_eq!(scene.unload(ostia.1).await, [(1, 40), (10, 4)]);
    assert_eq!(scene.notices().iter().filter(|(_, n)| matches!(n, Notice::CargoHeld { .. })).count(), 0);
    let stays = scene.shipments(ostia.0).await;
    assert_eq!(stays, []);
    scene.check_books().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_leaves_a_closed_port_only_waits() {
    let mut scene = Scene::new().await;
    let [roma, ostia, carthago, capua] = scene.four_cities().await;
    let started = scene.now;
    let ends = started + 6 * HOUR * 1000;
    scene.close(ostia.1, carthago, 20, 6 * HOUR).await;
    scene.outgoing();
    scene.deliver(ostia.1, roma.1, &[(WHEAT, 50)]).await;
    let until = Notice::CargoHeld { port: ostia.1, resource: WHEAT, held: 50, captured: 0, until: ends };
    assert_eq!(scene.notices(), [(roma.0, until)], "whoever waits for it hears it");
    let seen = scene.shipments(roma.0).await;
    // with the whole way to go
    assert_eq!((held(&seen), seen[0].arrives), (vec![(50, Some(ends))], ends + 9 * MINUTE * 1000));
    // the road is open, and so is the sea for whoever closed the port
    scene.deliver(ostia.1, capua.1, &[(WHEAT, 7)]).await;
    scene.deliver(ostia.1, carthago.1, &[(WHEAT, 8)]).await;
    assert_eq!(held(&scene.shipments(capua.0).await), [(7, None)]);
    assert_eq!(held(&scene.shipments(carthago.0).await), [(8, None)]);
    scene.check_books().await;

    scene.after(HOUR).await;
    assert_eq!(scene.unload(capua.1).await, [(1, 7)]);
    assert_eq!(scene.unload(carthago.1).await, [(1, 8)]);
    assert_eq!(scene.open(ostia.1).await, BTreeSet::from([roma.0]));
    let seen = scene.shipments(roma.0).await;
    assert_eq!((seen[0].departed, seen[0].arrives), (scene.now, scene.now + 9 * MINUTE * 1000));
    scene.after(9 * MINUTE - 1).await;
    assert_eq!(scene.unload(roma.1).await, []);
    scene.after(1).await;
    assert_eq!(scene.unload(roma.1).await, [(1, 50)], "nobody else has taken anything");
    scene.check_books().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_waits_for_ever() {
    let mut scene = Scene::new().await;
    let [roma, ostia, carthago, _] = scene.four_cities().await;
    scene.deliver(roma.1, ostia.1, &[(WHEAT, 10)]).await;
    scene.close(ostia.1, carthago, 0, HOUR).await;
    scene.deliver(ostia.1, roma.1, &[(IRON, 10)]).await;
    scene.after(10 * MINUTE).await;
    assert_eq!(scene.unload(ostia.1).await, []);
    // the time of the blockade is over, but nobody has said so yet
    scene.after(50 * MINUTE).await;
    assert_eq!(scene.unload(ostia.1).await, [(1, 10)]);
    scene.after(9 * MINUTE).await;
    assert_eq!(scene.unload(roma.1).await, [(10, 10)]);
    scene.check_books().await;
    assert_eq!(scene.open(ostia.1).await, BTreeSet::new());
    scene.check_books().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_closed_port_is_not_in_the_market_of_the_sea() {
    let mut scene = Scene::new().await;
    let [roma, ostia, carthago, capua] = scene.four_cities().await;
    let waiting = scene.order(ostia, Sell, IRON, 10, 50).await;
    scene.close(ostia.1, carthago, 20, 6 * HOUR).await;
    // it is the best offer, but nobody can fetch it
    let dear = scene.order(carthago, Sell, IRON, 3, 60).await;
    let buy = scene.order(roma, Buy, IRON, 5, 70).await;
    assert_eq!(scene.market().await, [(waiting, 10, 50), (buy, 2, 70)]);
    let _ = dear;
    // by land it is as before
    scene.order(capua, Buy, IRON, 4, 55).await;
    assert_eq!(scene.market().await, [(waiting, 6, 50), (buy, 2, 70)]);
    // and nobody from another coast sells to it
    let wanted = scene.order(ostia, Buy, WHEAT, 5, 40).await;
    let wheat = scene.order(roma, Sell, WHEAT, 5, 30).await;
    let later = scene.order(carthago, Sell, WHEAT, 5, 28).await;
    assert_eq!(scene.market().await, [(waiting, 6, 50), (buy, 2, 70), (wanted, 5, 40), (wheat, 5, 30), (later, 5, 28)]);
    scene.check_books().await;

    // when it opens its orders meet the others, each with the price of whoever has been in the market
    scene.inbox(ostia.1).await;
    scene.outgoing();
    scene.open(ostia.1).await;
    assert_eq!(scene.market().await, [(waiting, 4, 50), (wheat, 5, 30)]);
    let mut paid = brief(&scene.inbox(ostia.1).await);
    paid.sort();
    // 2 loads of iron for 70 each, and what the wheat has cost less than offered
    assert_eq!(paid, [(SYS_TREASURY_CREDIT, 0, 60), (SYS_TREASURY_CREDIT, 0, 140)]);
    let outgoing = scene.outgoing();
    for gone in [buy, wanted, later] {
        assert!(outgoing.contains(&Outgoing::World(WorldUpdate::OrderGone(gone))), "{gone} in {outgoing:?}");
    }
    scene.check_books().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn rome_always_comes_through() {
    let mut scene = Scene::new().await;
    let [_, ostia, carthago, _] = scene.four_cities().await;
    scene.close(ostia.1, carthago, 20, 6 * HOUR).await;
    let request = claudius_protocol::ClientMessage::TradeWithRome {
        request: 1,
        city: ostia.1,
        side: Buy,
        resource: WHEAT,
        quantity: 5,
    };
    scene.request(ostia.0, request).await.unwrap();
    let bill = scene.inbox(ostia.1).await.remove(0);
    scene.answer(ostia.1, &bill, bill.args[2]).await;
    let seen = scene.shipments(ostia.0).await;
    assert_eq!((held(&seen), seen[0].by_sea), (vec![(5, None)], true));
    scene.now = seen[0].arrives;
    assert_eq!(scene.unload(ostia.1).await, [(1, 5)]);
    scene.check_books().await;
}
