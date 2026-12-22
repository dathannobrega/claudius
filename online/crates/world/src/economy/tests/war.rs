use super::scene::{brief, IRON, WHEAT};
use super::Scene;
use crate::economy::{self, config};
use crate::empire::Outgoing;
use claudius_protocol::kinds::*;
use claudius_protocol::{ref_from_args, Shipment, SimInput, WorldUpdate};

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
    let until = scene.now + 3 * DAY * 1000;
    let updates = scene.outgoing();
    assert!(matches!(updates.last(), Some(Outgoing::World(WorldUpdate::Tribute(tribute)))
        if tribute.id == old && tribute.until == until && tribute.to == first));

    // a few loads wait for others, and leave together
    let report = |tribute: i64, loads: i32| [tribute as i32, (tribute >> 32) as i32, IRON.into(), loads];
    scene.event(payer, EVT_TRIBUTE, &report(old, 3)).await;
    scene.after(HOUR / 2).await;
    scene.event(payer, EVT_TRIBUTE, &report(old, 4)).await;
    assert_eq!(shipments(&scene.outgoing()), []);
    scene.after(HOUR / 2).await;
    let convoy = shipments(&scene.outgoing());
    assert_eq!((convoy.len(), convoy[0].1.quantity, convoy[0].1.to), (2, 7, Some(first)));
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

    // the payer wins, and then the term is over
    let mut unit = scene.unit().await;
    economy::end_tributes(&mut unit, payer, second).await.unwrap();
    unit.commit().await.unwrap();
    assert_eq!(scene.inbox(payer).await, []);
    scene.outgoing();
    scene.after(3 * DAY).await;
    let mut ends = brief(&scene.inbox(payer).await);
    ends.sort();
    assert_eq!(ends, [(SYS_TRIBUTE, 1, 0), (SYS_TRIBUTE, 6, 0)]);
    let gone = |outgoing: &&Outgoing| matches!(outgoing, Outgoing::World(WorldUpdate::TributeGone(_)));
    assert_eq!(scene.outgoing().iter().filter(gone).count(), 2);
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

    let client = scene.database.client().await;
    let remove = format!("delete from stages where id = {collector}; delete from cities where id = {collector}");
    client.batch_execute(&remove).await.unwrap();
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
