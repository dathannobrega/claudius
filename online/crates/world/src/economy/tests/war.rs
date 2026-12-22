use super::scene::{brief, IRON, WHEAT};
use super::Scene;
use crate::economy::{self, config};
use crate::empire::Outgoing;
use claudius_protocol::kinds::*;
use claudius_protocol::{ref_from_args, MissedKind, RequestError, Shipment, Side, SimInput, WorldUpdate};

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;

fn tribute_of(input: &SimInput) -> i64 {
    assert_eq!(input.kind, SYS_TRIBUTE);
    ref_from_args(input.args[0], input.args[1])
}

fn shipments(outgoing: &[Outgoing]) -> Vec<(i64, Shipment)> {
    let shipment = |outgoing: &Outgoing| match outgoing {
        Outgoing::Private(account, WorldUpdate::Shipment(shipment)) => Some((*account, shipment.clone())),
        _ => None,
    };
    outgoing.iter().filter_map(shipment).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn loot_travels_as_a_shipment() {
    let mut scene = Scene::new().await;
    let (loser, from) = scene.city("Carthago", (300, 700), true).await;
    let (winner, to) = scene.city("Roma", (437, 438), true).await;
    let mut unit = scene.unit().await;
    // the last ones are nonsense and must not stop the end of a battle
    let goods = [(IRON, 7), (WHEAT, 30), (0, 5), (20, 5), (WHEAT, -1), (99, 5)];
    economy::deliver_loot(&mut unit, from, to, &goods, 450).await.unwrap();
    unit.commit().await.unwrap();

    assert_eq!(brief(&scene.inbox(to).await), [(SYS_TREASURY_CREDIT, 0, 450)]);
    let sent = shipments(&scene.outgoing());
    assert_eq!(sent.len(), 4, "both players see both: {sent:?}");
    assert!([loser, winner].iter().all(|player| sent.iter().filter(|(account, _)| account == player).count() == 2));
    let first = &sent[0].1;
    assert!(first.by_sea && first.from == Some(from) && first.to == Some(to));
    // 296 thousandths of the map
    assert_eq!(first.arrives - first.departed, 1800 * 296);
    assert_eq!(
        scene.balances().await,
        [(0, from, 0, -450), (0, from, 1, -30), (0, from, 10, -7), (0, to, 0, 450), (4, to, 1, 30), (4, to, 10, 7)]
    );

    scene.after(532).await;
    assert_eq!(scene.inbox(to).await, []);
    scene.after(1).await;
    let mut imports = scene.inbox(to).await;
    imports.sort_by_key(|input| input.args[2]);
    assert_eq!(brief(&imports), [(SYS_IMPORT, 1, 30), (SYS_IMPORT, 10, 7)]);
    for input in &imports {
        scene.answer(to, input, input.args[3]).await;
    }
    assert_eq!(
        scene.balances().await,
        [(0, from, 0, -450), (0, from, 1, -30), (0, from, 10, -7), (0, to, 0, 450), (0, to, 1, 30), (0, to, 10, 7)]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_hides_his_goods_in_the_market() {
    let mut scene = Scene::new().await;
    let loser = scene.city("Carthago", (300, 700), true).await;
    let winner = scene.city("Roma", (437, 438), true).await;
    let other = scene.city("Syracusae", (480, 560), true).await;
    let (from, to) = (loser.1, winner.1);
    // 9 loads in each order, so that a tenth of each one would be nothing
    let mut iron = Vec::new();
    for _ in 0..3 {
        iron.push(scene.order(loser, Side::Sell, IRON, 9, 500).await);
    }
    let wheat = scene.order(loser, Side::Buy, WHEAT, 40, 20).await;
    let foreign = scene.order(other, Side::Sell, IRON, 50, 500).await;
    // the city has not given these yet
    let waiting = scene.place(loser, Side::Sell, WHEAT, 100, 200).await.unwrap();
    scene.inbox(from).await;

    scene.client.execute("update cities set battle = 1 where id = $1", &[&from]).await.unwrap();
    assert_eq!(scene.cancel(loser.0, iron[0]).await, Err(RequestError::Besieged));
    assert_eq!(scene.cancel(winner.0, iron[0]).await, Err(RequestError::NotYours));
    scene.outgoing();

    let mut unit = scene.unit().await;
    // 13 of 27 loads, and 200 of 800 denarii
    economy::plunder(&mut unit, from, to, 50, 25).await.unwrap();
    economy::plunder(&mut unit, from, from, 50, 25).await.unwrap();
    unit.commit().await.unwrap();
    assert_eq!(scene.market().await, [(iron[1], 5, 500), (iron[2], 9, 500), (wheat, 30, 20), (foreign, 50, 500)]);
    assert_eq!(brief(&scene.inbox(to).await), [(SYS_TREASURY_CREDIT, 0, 200)]);
    let updates = scene.outgoing();
    let sent = shipments(&updates);
    assert_eq!((sent.len(), sent[0].1.quantity, sent[0].1.to), (2, 13, Some(to)));
    let has = |wanted: &Outgoing| updates.iter().any(|update| format!("{update:?}") == format!("{wanted:?}"));
    assert!(has(&Outgoing::World(WorldUpdate::OrderGone(iron[0]))));
    assert!(has(&Outgoing::Private(loser.0, WorldUpdate::Escrow { city: from, denarii: 600 })));
    let audit = scene.audit().await;
    assert_eq!((audit.problems, audit.waiting), (vec![], 1), "the order {waiting} still waits");

    // everything, and then there is nothing left to take
    for _ in 0..2 {
        let mut unit = scene.unit().await;
        economy::plunder(&mut unit, from, to, 100, 100).await.unwrap();
        unit.commit().await.unwrap();
    }
    assert_eq!(scene.market().await, [(foreign, 50, 500)]);
    assert_eq!(scene.audit().await.problems, [""; 0]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tribute_from_beginning_to_end() {
    let mut scene = Scene::new().await;
    let (_, payer) = scene.city("Carthago", (300, 700), false).await;
    let (_, first) = scene.city("Roma", (437, 438), false).await;
    let (_, second) = scene.city("Syracusae", (480, 560), false).await;

    let mut unit = scene.unit().await;
    economy::start_tribute(&mut unit, payer, first, IRON).await.unwrap();
    // not from the land, and not from oneself
    economy::start_tribute(&mut unit, payer, first, 19).await.unwrap();
    economy::start_tribute(&mut unit, payer, payer, WHEAT).await.unwrap();
    unit.commit().await.unwrap();
    let inputs = scene.inbox(payer).await;
    assert_eq!(brief(&inputs), [(SYS_TRIBUTE, 10, config().tribute.percent)]);
    let old = tribute_of(&inputs[0]);

    // the same winner again: only the term changes
    scene.now += DAY * 1000;
    let mut unit = scene.unit().await;
    economy::start_tribute(&mut unit, payer, first, IRON).await.unwrap();
    unit.commit().await.unwrap();
    assert_eq!(scene.inbox(payer).await, []);
    let until = scene.now + 14 * DAY * 1000;
    let updates = scene.outgoing();
    assert!(matches!(updates.last(), Some(Outgoing::World(WorldUpdate::Tribute(tribute)))
        if tribute.id == old && tribute.until == until && tribute.months == 720 && tribute.to == first));

    // a few loads wait for others, and leave together
    let report = |tribute: i64, loads: i32| [tribute as i32, (tribute >> 32) as i32, IRON.into(), loads];
    scene.event(payer, EVT_TRIBUTE, &report(old, 3)).await;
    scene.after(HOUR / 2).await;
    scene.event(payer, EVT_TRIBUTE, &report(old, 4)).await;
    assert_eq!(shipments(&scene.outgoing()), []);
    scene.after(HOUR / 2).await;
    let convoy = shipments(&scene.outgoing());
    assert_eq!((convoy.len(), convoy[0].1.quantity, convoy[0].1.to), (2, 7, Some(first)));
    let sql = "select kind, city, quantity from missed order by kind";
    let rows = scene.client.query(sql, &[]).await.unwrap();
    let missed: Vec<(i16, i64, i64)> = rows.iter().map(|row| (row.get(0), row.get(1), row.get(2))).collect();
    let (paid, received) = (MissedKind::TributePaid as i16, MissedKind::TributeReceived as i16);
    assert_eq!(missed, [(paid, payer, 7), (received, first, 7)]);
    // unless there are enough
    scene.event(payer, EVT_TRIBUTE, &report(old, 25)).await;
    assert_eq!(shipments(&scene.outgoing())[0].1.quantity, 25);

    // somebody else takes it over, and what the city had not told yet is still of the first one
    let mut unit = scene.unit().await;
    economy::start_tribute(&mut unit, payer, second, IRON).await.unwrap();
    unit.commit().await.unwrap();
    let inputs = scene.inbox(payer).await;
    assert_eq!(brief(&inputs), [(SYS_TRIBUTE, 10, 20)]);
    let new = tribute_of(&inputs[0]);
    assert_ne!(new, old);
    scene.event(payer, EVT_TRIBUTE, &report(old, 1)).await;
    scene.event(payer, EVT_TRIBUTE, &report(new, 2)).await;
    let transit: Vec<_> = scene.balances().await.into_iter().filter(|(kind, ..)| *kind == 4).collect();
    assert_eq!(transit, [(4, first, 10, 33), (4, second, 10, 2)]);

    // a third one ends the oldest
    let mut unit = scene.unit().await;
    economy::start_tribute(&mut unit, payer, first, WHEAT).await.unwrap();
    unit.commit().await.unwrap();
    scene.now += 1000;
    let mut unit = scene.unit().await;
    economy::start_tribute(&mut unit, payer, first, 6).await.unwrap();
    unit.commit().await.unwrap();
    assert_eq!(brief(&scene.inbox(payer).await), [(SYS_TRIBUTE, 1, 20), (SYS_TRIBUTE, 10, 0), (SYS_TRIBUTE, 6, 20)]);

    // years go by in the life of the payer, and only then
    let update = |outgoing: Vec<Outgoing>| -> Vec<(i64, i32)> {
        let months = |outgoing| match outgoing {
            Outgoing::World(WorldUpdate::Tribute(tribute)) => Some((tribute.id, tribute.months)),
            _ => None,
        };
        outgoing.into_iter().filter_map(months).collect()
    };
    scene.outgoing();
    scene.months(first, 5).await;
    scene.months(payer, 11).await;
    assert_eq!(update(scene.outgoing()), []);
    scene.months(payer, 1).await;
    let left = update(scene.outgoing());
    assert_eq!(left.iter().map(|(_, months)| *months).collect::<Vec<_>>(), [708, 708]);

    // the payer wins, and then the term is over
    let mut unit = scene.unit().await;
    economy::end_tributes(&mut unit, payer, second).await.unwrap();
    unit.commit().await.unwrap();
    assert_eq!(scene.inbox(payer).await, []);
    scene.outgoing();
    scene.after(14 * DAY).await;
    let mut ends = brief(&scene.inbox(payer).await);
    ends.sort();
    assert_eq!(ends, [(SYS_TRIBUTE, 1, 0), (SYS_TRIBUTE, 6, 0)]);
    let gone = |outgoing: &&Outgoing| matches!(outgoing, Outgoing::World(WorldUpdate::TributeGone(_)));
    assert_eq!(scene.outgoing().iter().filter(gone).count(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tribute_ends_after_its_years() {
    let mut scene = Scene::new().await;
    let (_, payer) = scene.city("Carthago", (300, 700), false).await;
    let (_, collector) = scene.city("Roma", (437, 438), false).await;
    let mut unit = scene.unit().await;
    economy::start_tribute(&mut unit, payer, collector, IRON).await.unwrap();
    unit.commit().await.unwrap();
    scene.inbox(payer).await;
    scene.client.batch_execute("update tributes set months_left = 2").await.unwrap();
    scene.months(payer, 1).await;
    assert_eq!(scene.inbox(payer).await, []);
    scene.months(payer, 1).await;
    assert_eq!(brief(&scene.inbox(payer).await), [(SYS_TRIBUTE, 10, 0)]);
    let gone = |outgoing: &Outgoing| matches!(outgoing, Outgoing::World(WorldUpdate::TributeGone(_)));
    assert!(scene.outgoing().iter().any(gone));
    // nothing more to end
    scene.months(payer, 1).await;
    assert_eq!(scene.inbox(payer).await, []);
}

#[tokio::test(flavor = "multi_thread")]
async fn goods_for_a_city_that_is_gone_come_back() {
    let mut scene = Scene::new().await;
    let (owner, payer) = scene.city("Carthago", (300, 700), false).await;
    let (_, collector) = scene.city("Roma", (437, 438), false).await;
    let mut unit = scene.unit().await;
    economy::start_tribute(&mut unit, payer, collector, IRON).await.unwrap();
    unit.commit().await.unwrap();
    let tribute = tribute_of(&scene.inbox(payer).await[0]);
    let [low, high] = claudius_protocol::ref_args(tribute);
    scene.event(payer, EVT_TRIBUTE, &[low, high, IRON.into(), 30]).await;

    let remove = format!("delete from stages where id = {collector}; delete from cities where id = {collector}");
    scene.client.batch_execute(&remove).await.unwrap();
    scene.outgoing();
    scene.after(HOUR).await;
    let back = shipments(&scene.outgoing());
    assert_eq!((back.len(), back[0].0, back[0].1.to), (1, owner, Some(payer)));
    // a tribute that nobody knows, and one whose collector is already gone
    scene.event(payer, EVT_TRIBUTE, &[77, 77, IRON.into(), 2]).await;
    scene.event(payer, EVT_TRIBUTE, &[low, high, IRON.into(), 40]).await;
    scene.after(HOUR).await;
    let mut loads = 0;
    for _ in 0..5 {
        for input in scene.inbox(payer).await.iter().filter(|input| input.kind == SYS_IMPORT) {
            loads += input.args[3];
            scene.answer(payer, input, input.args[3]).await;
        }
        scene.after(HOUR).await;
    }
    assert_eq!(loads, 72);
    assert_eq!(scene.balances().await, []);
}
