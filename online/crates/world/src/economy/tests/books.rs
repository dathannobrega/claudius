use super::scene::IRON;
use super::Scene;
use crate::economy::ledger::{post, post_once, Account, Posting};
use claudius_protocol::Side;

#[tokio::test(flavor = "multi_thread")]
async fn the_ledger_defends_itself() {
    let scene = Scene::new().await;
    let give = |name: &str, amount| Posting::new(name.into()).with(IRON, amount, Account::City(1), Account::Market(1));
    let unit = scene.unit().await;
    post(&unit, &[give("a", 5), give("b", 6)]).await.unwrap();
    assert!(!post_once(&unit, &give("a", 5)).await.unwrap());
    assert!(post_once(&unit, &give("c", 5)).await.unwrap());
    unit.commit().await.unwrap();

    // twice the same, more than there is, less than nothing
    let take = |amount| Posting::new("d".into()).with(IRON, amount, Account::Market(1), Account::Transit(2));
    for bad in [give("a", 5), take(17), give("e", -5)] {
        let unit = scene.unit().await;
        assert!(post(&unit, &[bad]).await.is_err());
    }
    let client = scene.database.client().await;
    for bad in [
        "update ledger_entries set amount = 1",
        "delete from ledger_entries",
        "truncate ledger_entries",
        "update ledger_accounts set balance = -1 where kind = 3",
    ] {
        assert!(client.batch_execute(bad).await.is_err(), "{bad}");
    }
    assert_eq!(scene.balances().await, [(0, 1, 10, -16), (3, 1, 10, 16)]);
}

/// Every check of the audit notices what it is for.
#[tokio::test(flavor = "multi_thread")]
async fn the_audit_finds_what_was_touched() {
    let mut scene = Scene::new().await;
    let one = scene.city("Roma", (400, 300), true).await;
    let two = scene.city("Capua", (420, 300), true).await;
    scene.order(one, Side::Sell, IRON, 10, 50).await;
    scene.order(two, Side::Buy, IRON, 4, 50).await;
    scene.order(two, Side::Buy, IRON, 4, 40).await;
    scene.place(two, Side::Buy, IRON, 4, 30).await.unwrap();
    scene.after(60).await;
    let audit = scene.audit().await;
    assert_eq!((audit.problems, audit.waiting), (vec![], 2));
    assert_eq!((audit.held[&0], audit.held[&IRON]), (160, 10));

    let mut client = scene.database.client().await;
    for (touch, problem) in [
        ("update ledger_accounts set balance = balance + 1 where kind = 0 and commodity = 10", "add up to 0"),
        ("update ledger_accounts set balance = balance + 1 where kind = 3", "not the sum of its entries"),
        ("update orders set remaining = remaining - 1 where not is_sell", "the escrow"),
        ("update orders set remaining = remaining + 1 where is_sell", "the market does not hold"),
        ("delete from shipments", "in transit"),
        ("delete from crossings where purpose = 0", "an order waits"),
        ("delete from crossings where purpose = 2", "at the gates"),
        ("delete from gates", "at the gates"),
        ("update orders set unit_price = 60 where is_open and not is_sell", "agree on a price"),
        ("update rome_quotas set sold = 1 where resource = 10", "the quota of Rome"),
        (
            "insert into rome_trades (city, is_sell, resource, quantity, unit_price, renews)
          select id, true, 1, 1, 1, 1 from cities limit 1",
            "a trade with Rome waits",
        ),
    ] {
        // tampering is undone by loading a copy of the tables
        client.batch_execute("create schema copy").await.unwrap();
        let tables = ["ledger_accounts", "orders", "shipments", "crossings", "gates", "rome_quotas", "rome_trades"];
        for table in tables {
            client.batch_execute(&format!("create table copy.{table} as table {table}")).await.unwrap();
        }
        client.batch_execute(touch).await.unwrap();
        let problems = crate::economy::audit(&mut client).await.unwrap().problems;
        assert!(problems.iter().any(|found| found.contains(problem)), "{touch}: {problems:?}");
        for table in tables {
            let restore =
                format!("delete from {table}; insert into {table} overriding system value table copy.{table}");
            client.batch_execute(&restore).await.unwrap();
        }
        client.batch_execute("drop schema copy cascade").await.unwrap();
        assert_eq!(scene.audit().await.problems, [""; 0]);
    }
}
