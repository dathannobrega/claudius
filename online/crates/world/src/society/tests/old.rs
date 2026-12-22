//! A realm from before the society: what its players had goes on, and they can use everything that is new.

use super::Scene;
use crate::db;
use crate::testing::TestDatabase;
use crate::war::tests::scene::{Scene as War, DAY};
use claudius_protocol::{Conversation, RequestError};

#[tokio::test(flavor = "multi_thread")]
async fn a_database_of_before() {
    let database = TestDatabase::create().await;
    let mut client = database.client().await;
    db::migrate_until(&mut client, "0006_absence").await.unwrap();
    // two players at war, with an army on its way, goods on the road and a tribute
    client
        .batch_execute(
            "insert into accounts (public_key, name, name_key)
                 values ('\\x01', 'Lucius', 'lucius'), ('\\x02', 'Marcus', 'marcus');
             insert into slots (id, name, x, y, map, seed, produces, coastal)
                 values (1, 'Roma', 100, 100, 'a.map', 1, '{1}', true), (2, 'Capua', 600, 100, 'a.map', 2, '{2}', true);
             insert into cities (slot, owner, name, population) values (1, 1, 'Roma', 3000), (2, 2, 'Capua', 2000);
             insert into stages (kind, id, city) values (0, 1, 1), (0, 2, 2);
             insert into marches (owner, origin, target, state, journey, departed, arrives, due)
                 values (1, 1, 2, 1, 3600000, 1699963200000, 1699966800000, 1699966800000);
             insert into legions (ref, march, slot, formation, state, figure_type, departed, alive, max, morale, training)
                 values (nextval('refs'), 1, 0, 1, 1, 11, 16, 16, 16, 80, 1);
             insert into ledger_entries (operation, line, at, commodity, amount, from_kind, from_city, to_kind, to_city)
                 values ('order 1', 0, 1699963200000, 1, 12, 0, 1, 4, 2);
             insert into shipments (origin, destination, resource, quantity, by_sea, distance, departed, arrives)
                 values (1, 2, 1, 12, true, 500, 1699963200000, 1699964100000);
             insert into tributes (payer, collector, resource, percent, started, until)
                 values (2, 1, 2, 20, 1699963200000, 1799963200000);",
        )
        .await
        .unwrap();
    let count = "select (select count(*) from marches where state = 1) + (select count(*) from shipments)
                     + (select count(*) from tributes where ended is null) + (select count(*) from cities)";
    let before: i64 = client.query_one(count, &[]).await.unwrap().get(0);
    drop(client);

    // the new server comes, twice
    drop(database.empire().await);
    let mut scene = Scene::of(War::on(database).await);
    assert_eq!((scene.number(count).await, before), (5, 5));
    assert!(!scene.are_at_peace(1, 2).await);
    let seen = scene.snapshot(1).await;
    assert!(seen.pacts.is_empty() && seen.alliances.is_empty() && seen.conversations.is_empty());

    scene.write(1, Conversation::Player(2), "enough of war").await.unwrap();
    scene.peace(1, 2).await;
    scene.alliance("Pax Romana", &[1, 2]).await;
    scene.give((2, 2), 1, 2, 10).await.unwrap();
    assert_eq!(scene.send((1, 1), 2, &[2], None).await, Err(RequestError::AtPeace));
    scene.pass(DAY).await;
    assert_eq!(scene.number("select count(*) from battles").await, 0, "the army went home");
    assert_eq!(scene.number("select count(*) from tributes where ended is null").await, 1, "a tribute goes on");
    let waiting = "select quantity::bigint from shipments where at_gates and destination = 2";
    assert_eq!(scene.number(waiting).await, 12);
    scene.check_views(&[1, 2]).await;
    scene.check().await;
}
