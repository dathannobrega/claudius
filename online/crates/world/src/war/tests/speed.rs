//! `cargo test --release -p claudius-world --lib war::tests::speed -- --ignored --nocapture`

use super::{Governor, Scene};
use crate::war;
use claudius_protocol::kinds::*;
use claudius_protocol::{ref_args, ClientMessage, SimEvent, StreamKey};
use std::time::{Duration, Instant};

const CITIES: i32 = 500;
/// Wars that are over, each with three legions and a battle.
const HISTORY: i32 = 100_000;
const TIMES: usize = 200;

fn report(what: &str, mut times: Vec<Duration>) {
    times.sort();
    let at = |part: usize| times[(times.len() - 1) * part / 100];
    println!("{what}: median {:.2?}, p99 {:.2?}, {} times", at(50), at(99), times.len());
    // the limit is for a machine that does nothing else, this is only against something absurd
    assert!(at(50) < Duration::from_millis(250), "{what}");
}

async fn empire(scene: &Scene) -> Vec<Governor> {
    let unit = scene.unit().await;
    let sql = "with accounts as (
                   insert into accounts (public_key, name, name_key)
                   select sha256(n::text::bytea), 'Player ' || n, 'player ' || n from generate_series(1, $1) n
                   returning id),
               slots as (
                   insert into slots (id, name, x, y, map, seed, produces, coastal)
                   select n, 'Place ' || n, n * 37 % 1000, n * 91 % 1000, 'test.map', 1, '{1, 2, 6}', n % 2 = 0
                   from generate_series(1, $1) n returning id)
               select a.id, s.id from (select id, row_number() over (order by id) as n from accounts) a
               join (select id, row_number() over (order by id) as n from slots) s using (n) order by n";
    let mut cities = Vec::new();
    for row in unit.db().query(sql, &[&CITIES]).await.unwrap() {
        let owner = row.get(0);
        cities.push((owner, crate::testing::add_city_on(&unit, owner, "City", row.get(1)).await.unwrap()));
    }
    unit.db().batch_execute("update cities set population = 1000").await.unwrap();
    let (first, start) = (cities[0], scene.now - 90 * 86_400_000);
    let history = format!(
        "insert into marches (owner, origin, target, state, journey, departed, arrives)
         select {0} + n % {CITIES}, {1} + n % {CITIES}, {1} + (n + 7) % {CITIES}, 5, 3600000, {start} + n, {start} + n
         from generate_series(1, {HISTORY}) n;
         insert into legions (ref, march, slot, formation, state, departed, alive, home)
         select nextval('refs'), id, slot, slot + 1, 3, 16, 9, 9 from marches, generate_series(0, 2) slot;
         insert into battles (id, march, city, origin, attacker, defender, state, started, ends, attacker_won, finished,
                              is_news)
         select nextval('refs'), id, target, origin, owner, owner, 2, arrives, arrives, id % 2 = 0, arrives, false
         from marches;
         insert into battle_legions select b.id, 2, slot, 13, 16, 9, 50 from battles b, generate_series(0, 2) slot;",
        first.0, first.1
    );
    unit.db().batch_execute(&history).await.unwrap();
    unit.commit().await.unwrap();
    scene.execute("analyze").await;
    cities
}

async fn event(scene: &Scene, stage: StreamKey, kind: u16, args: Vec<i32>) -> Duration {
    let started = Instant::now();
    let mut unit = scene.unit().await;
    war::on_event(&mut unit, stage, &SimEvent { tick: 1, seq: 0, kind, args }).await.unwrap();
    unit.commit().await.unwrap();
    started.elapsed()
}

async fn timer(scene: &Scene) -> Duration {
    let started = Instant::now();
    let mut unit = scene.unit().await;
    war::on_timer(&mut unit).await.unwrap();
    unit.commit().await.unwrap();
    started.elapsed()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement, it takes half a minute"]
async fn everybody_at_war() {
    let mut scene = Scene::new().await;
    let cities = empire(&scene).await;
    println!("{CITIES} cities, {HISTORY} old wars");
    let statement = scene.client.prepare("select 1").await.unwrap();
    let mut times = Vec::new();
    for _ in 0..TIMES {
        let started = Instant::now();
        scene.client.query(&statement, &[]).await.unwrap();
        times.push(started.elapsed());
    }
    report("a trip to the database and back", times);
    let mut times = Vec::new();
    for _ in 0..TIMES {
        times.push(timer(&scene).await);
    }
    report("timer with nothing to do", times);

    // everybody attacks a neighbour with three legions
    let (mut sending, mut leaving) = (Vec::new(), Vec::new());
    for (index, &(account, from)) in cities.iter().enumerate() {
        let to = cities[(index + 1) % cities.len()].1;
        let request = ClientMessage::SendMarch { request: 1, from, to, formations: vec![1, 2, 3], demand: Some(1) };
        let started = Instant::now();
        let mut unit = scene.unit().await;
        war::handle_request(&mut unit, account, &request).await.unwrap().unwrap();
        unit.commit().await.unwrap();
        sending.push(started.elapsed());
        for input in scene.inbox(StreamKey::City(from)).await {
            let [low, high, formation] = input.args[..] else { panic!("{input:?}") };
            let args = vec![low, high, formation, 13, 16, 16, 80, 1];
            leaving.push(event(&scene, StreamKey::City(from), EVT_LEGION_DEPARTED, args).await);
        }
    }
    report("an army is sent", sending);
    report("a legion leaves its city", leaving);

    // they all wait for 19:00
    for _ in 0..13 {
        scene.now += 30 * 60_000;
        for _ in 0..60 {
            timer(&scene).await;
        }
    }
    let waiting = scene.number("select count(*) from marches where state = 2").await;
    scene.now += 45 * 60_000;
    let (started, mut times) = (Instant::now(), Vec::new());
    while scene.number("select count(*) from marches where state in (1, 2)").await > 0 {
        times.push(timer(&scene).await);
        assert!(times.len() < 1000, "they do not begin");
    }
    println!("{waiting} armies wait for the same moment: all fight after {:.2?} of units", started.elapsed());
    report("ten sieges begin", times);

    let started = Instant::now();
    let unit = scene.unit().await;
    let seen = war::snapshot(&unit, cities[0].0).await.unwrap().len();
    drop(unit);
    println!("{seen} updates for a player who connects, in {:.2?}", started.elapsed());

    let mut times = Vec::new();
    for battle in scene.battles().await.iter().map(|battle| battle.id) {
        let ([low, high], stage) = (ref_args(battle), StreamKey::Battle(battle));
        for slot in 0..3 {
            event(&scene, stage, EVT_BATTLE_LEGION, vec![low, high, 2, slot, 13, 16, 9, 60]).await;
        }
        event(&scene, stage, EVT_BATTLE_ENDED, vec![low, high, FACTION_ATTACKER.into(), 3, 4, 80]).await;
        event(&scene, stage, EVT_BATTLE_LOOT, vec![low, high, 0, 100]).await;
        event(&scene, stage, EVT_BATTLE_LOOT, vec![low, high, 1, 5]).await;
        times.push(event(&scene, stage, EVT_BATTLE_FINISHED, vec![low, high]).await);
    }
    report("a siege ends, with loot and tribute", times);
}
