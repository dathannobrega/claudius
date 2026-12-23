//! The rules with a clock of their own, and cities that answer what the test says.

mod everything;
mod months;
mod scene;

use crate::economy;
use crate::testing::TestDatabase;
use claudius_protocol::*;
use scene::{Mine, Scene, DAY, DENARII, HOUR};

const TIMBER: Resource = 7;
const SAND: Resource = 13;
const STONE: Resource = 14;
const MARBLE: Resource = 11;
const OIL: Resource = 17;
const BRICKS: Resource = 21;
const WHEAT: Resource = 1;

fn asked(work: &Work) -> Vec<(Resource, i32, i32)> {
    work.needs.iter().map(|need| (need.resource, need.asked, need.most)).collect()
}

/// More governors and larger cities, more work. Those who do not play ask nothing of the others.
#[tokio::test(flavor = "multi_thread")]
async fn a_stage_is_as_large_as_the_empire() {
    let mut scene = Scene::new().await;
    for (name, population) in [("Aulus", 2000), ("Bruta", 6000), ("Cato", 700), ("Dama", 499)] {
        scene.governor(name, population).await;
    }
    let away = scene.governor("Elio", 8000).await;
    scene.leaves(away, 8 * DAY).await;
    let recent = scene.governor("Flavia", 2000).await;
    scene.leaves(recent, 6 * DAY).await;
    let neighbour = scene.governor("Gades", 9000).await;
    scene.client.execute("update cities set neighbour = 1 where id = $1", &[&neighbour.1]).await.unwrap();
    assert_eq!(scene.work().await, None);
    scene.after(1).await;

    // one recipe, three, 0.35 and one more, for four governors
    let work = scene.work().await.unwrap();
    assert_eq!((work.season, work.kind, &work.place[..]), (1, WorkKind::Lighthouse, "Ostia"));
    assert_eq!((work.stage, work.stages, work.opens, work.ends), (1, 3, scene.now, scene.now + 28 * DAY * 1000));
    assert_eq!(work.limited_until, scene.now + 7 * DAY * 1000);
    assert_eq!(asked(&work), [(TIMBER, 210, 158), (STONE, 320, 240), (DENARII, 32_000, 24_000)]);
    let begins = WorkNotice::StageBegins { kind: WorkKind::Lighthouse, place: "Ostia".into(), stage: 1, stages: 3 };
    let notices = scene.notices();
    assert_eq!(notices.len(), 6, "everybody who has a city, and nobody of Rome");
    assert!(notices.iter().all(|(account, notice)| *notice == begins && *account != neighbour.0));
    scene.check().await;
}

/// With nobody else in the empire it can be done too.
#[tokio::test(flavor = "multi_thread")]
async fn one_governor_builds_a_small_one() {
    let mut scene = Scene::new().await;
    let livia = scene.governor("Livia", 2000).await;
    let other = scene.governor("Otho", 100).await;
    scene.after(1).await;
    let work = scene.work().await.unwrap();
    assert_eq!(asked(&work), [(TIMBER, 40, 40), (STONE, 60, 60), (DENARII, 6000, 6000)]);
    assert_eq!(scene.mine(livia).await, Mine { builder_from: 5200, ..Mine::default() });
    scene.notices();

    assert_eq!(scene.give(livia, STONE, 40).await, Ok(40));
    assert_eq!(scene.need(STONE).await, (60, 40));
    // 1600 of 10400 are worth so much of 40
    let given = WorkNotice::Given { city: livia.1, resource: STONE, quantity: 40, glory: 6 };
    assert_eq!(scene.notices(), [(livia.0, given)]);
    let mine = scene.mine(livia).await;
    assert_eq!((mine.shares[&STONE], mine.value), ((40, 0), 1600));
    scene.give_all(livia).await;
    assert_eq!(scene.glory(livia).await, 40);

    // the stage is ready, but the next one waits for the week
    let work = scene.work().await.unwrap();
    assert_eq!((work.stage, work.opens), (2, scene.now + 7 * DAY * 1000));
    assert_eq!(asked(&work), [(SAND, 0, 0), (BRICKS, 0, 0), (DENARII, 0, 0)], "what to store for it");
    let until = work.ends + 28 * DAY * 1000;
    let done = |percent, until| WorkNotice::StageDone {
        kind: WorkKind::Lighthouse,
        place: "Ostia".into(),
        stage: 1,
        stages: 3,
        percent,
        until,
    };
    let notices = scene.notices();
    assert!(notices.contains(&(livia.0, done(10, until))) && notices.contains(&(other.0, done(0, 0))));
    assert_eq!(scene.mine(livia).await.boons, [(WorkKind::Lighthouse, 10, until)]);
    assert_eq!(scene.mine(other).await.boons, []);
    assert_eq!(scene.ask(livia, SAND, 10).await, Err(RequestError::Refused));

    // it was easy, so the next one is larger
    scene.after(7 * DAY - 1).await;
    assert!(scene.work().await.unwrap().needs.iter().all(|need| need.asked == 0));
    scene.after(1).await;
    let work = scene.work().await.unwrap();
    assert_eq!(asked(&work), [(SAND, 75, 75), (BRICKS, 45, 45), (DENARII, 12_000, 12_000)]);
    scene.give_all(livia).await;
    scene.after(7 * DAY).await;
    scene.give_all(livia).await;
    assert_eq!(scene.mine(livia).await.boons, [(WorkKind::Lighthouse, 30, until)]);
    assert_eq!(scene.glory(livia).await, 120);
    let work = scene.work().await.unwrap();
    assert_eq!((work.stage, work.stages, work.needs.len()), (4, 3, 0));
    assert_eq!(work.builders.iter().map(|builder| &builder.name[..]).collect::<Vec<_>>(), ["Livia"]);
    assert_eq!(scene.monuments().await, [], "it is still the work of this season");
    assert_eq!(scene.ask(livia, MARBLE, 10).await, Err(RequestError::Refused));

    // the season ends: it stays on the map, its first builder has a title, and the next one is a road
    scene.after(14 * DAY).await;
    let work = scene.work().await.unwrap();
    assert_eq!((work.season, work.kind, &work.place[..], work.stage), (2, WorkKind::Road, "Brundisium", 1));
    let monuments = scene.monuments().await;
    let [monument] = &monuments[..] else { panic!("{monuments:?}") };
    assert_eq!((monument.season, monument.stages_done, monument.stages), (1, 3, 3));
    assert_eq!(monument.builders, ["Livia"]);
    let unit = scene.unit().await;
    let updates = crate::goals::snapshot(&unit, livia.0).await.unwrap();
    unit.rollback().await.unwrap();
    let is_builder = |title: &Title| (title.ranking, title.place, title.account) == (Ranking::Builders, 1, livia.0);
    let is_told = |update: &WorldUpdate| matches!(update, WorldUpdate::Goals(GoalUpdate::Titles(titles)) if titles.iter().any(is_builder));
    assert!(updates.iter().any(is_told), "{updates:?}");

    // and its light goes out for them when the season after it ends
    assert_eq!(scene.mine(livia).await.boons.len(), 1);
    scene.after(28 * DAY).await;
    assert_eq!(scene.mine(livia).await.boons, []);
    scene.check().await;
}

/// The richest one does not take it away from the others, and then he may help them out.
#[tokio::test(flavor = "multi_thread")]
async fn in_the_first_week_nobody_does_everything() {
    let mut scene = Scene::new().await;
    let rich = scene.governor("Crassus", 8000).await;
    let mut others = Vec::new();
    for index in 0..9 {
        others.push(scene.governor(&format!("Poor {index}"), 500).await);
    }
    scene.after(1).await;
    // 4 recipes and nine quarters of one, for ten governors
    let work = scene.work().await.unwrap();
    assert_eq!(asked(&work), [(TIMBER, 250, 75), (STONE, 380, 114), (DENARII, 38_000, 11_400)]);
    assert_eq!(scene.give(rich, STONE, 80).await, Ok(80));
    assert_eq!(scene.give(rich, STONE, 150).await, Ok(34), "the server takes less");
    assert_eq!(scene.give(rich, STONE, 1).await, Err(RequestError::LimitReached));
    assert_eq!(scene.give(rich, DENARII, 1_000_000).await, Ok(11_400));
    assert_eq!(scene.give(others[0], STONE, 200).await, Ok(114));
    // three parts of everything are three times the glory
    assert_eq!(scene.give(rich, TIMBER, 200).await, Ok(75));
    let most = scene.glory(rich).await;
    assert!((118..=120).contains(&most), "{most}");

    // a week later whoever wants to may finish it. It is no way to buy more glory
    scene.after(7 * DAY).await;
    scene.give_all(rich).await;
    assert_eq!(scene.work().await.unwrap().stage, 2);
    assert_eq!(scene.glory(rich).await, most);
    // the others who helped enough are builders
    assert_eq!(scene.mine(rich).await.boons.len(), 1);
    assert_eq!(scene.mine(others[0]).await.boons.len(), 1);
    assert_eq!(scene.mine(others[1]).await.boons.len(), 0);
    scene.check().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_city_gives_what_it_has() {
    let mut scene = Scene::new().await;
    let livia = scene.governor("Livia", 2000).await;
    let otho = scene.governor("Otho", 2000).await;
    scene.after(1).await;
    scene.notices();
    // what is asked for is not missing for the others
    scene.ask(livia, STONE, 90).await.unwrap();
    assert_eq!(scene.mine(livia).await.shares[&STONE], (0, 90));
    assert_eq!(scene.need(STONE).await, (120, 0));
    assert_eq!(scene.give(otho, STONE, 100).await, Ok(30));
    assert_eq!(scene.give(otho, STONE, 100).await, Err(RequestError::LimitReached));
    scene.check().await;

    // it had fewer, and the rest is missing again. The answer may come more than once
    let input = scene.inbox(livia.1).await.pop().unwrap();
    let event = scene.answer(livia.1, &input, 20).await;
    scene.event(livia.1, &event).await;
    assert_eq!(scene.need(STONE).await, (120, 50));
    assert_eq!(scene.mine(livia).await.shares[&STONE], (20, 0));
    assert_eq!(scene.give(otho, STONE, 200).await, Ok(70));

    // nothing at all
    scene.notices();
    scene.ask(livia, DENARII, 5000).await.unwrap();
    let input = scene.inbox(livia.1).await.pop().unwrap();
    scene.answer(livia.1, &input, 0).await;
    let missing = WorkNotice::Missing { city: livia.1, resource: DENARII };
    assert_eq!(scene.notices(), [(livia.0, missing)]);
    assert_eq!(scene.mine(livia).await.shares.get(&DENARII), None);
    scene.check().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_makes_no_sense_is_refused() {
    let mut scene = Scene::new().await;
    let livia = scene.governor("Livia", 2000).await;
    let otho = scene.governor("Otho", 2000).await;
    assert_eq!(scene.ask(livia, STONE, 1).await, Err(RequestError::Refused), "there is none yet");
    scene.after(1).await;
    for quantity in [0, -1, i32::MIN] {
        assert_eq!(scene.ask(livia, STONE, quantity).await, Err(RequestError::Invalid));
    }
    assert_eq!(scene.ask(livia, DENARII, 99).await, Err(RequestError::Invalid), "too little to talk about");
    assert_eq!(scene.ask(livia, WHEAT, 10).await, Err(RequestError::Invalid), "nobody builds with it");
    assert_eq!(scene.ask(livia, 255, 10).await, Err(RequestError::Invalid));
    assert_eq!(scene.ask((livia.0, otho.1), STONE, 10).await, Err(RequestError::NotYours));
    assert_eq!(scene.ask((livia.0, 999), STONE, 10).await, Err(RequestError::NotFound));
    scene.client.execute("update cities set battle = 1 where id = $1", &[&livia.1]).await.unwrap();
    assert_eq!(scene.ask(livia, STONE, 10).await, Err(RequestError::Besieged));
    assert_eq!(scene.inbox(livia.1).await, []);
    // the last denarii are few
    assert_eq!(scene.give(otho, DENARII, 11_950).await, Ok(11_950));
    assert_eq!(scene.give(otho, DENARII, 49).await, Err(RequestError::Invalid));
    assert_eq!(scene.give(otho, DENARII, 100).await, Ok(50));
    scene.check().await;
}

/// The next stage is what this one was, larger if it was easy and smaller if it was hard.
#[tokio::test(flavor = "multi_thread")]
async fn the_size_follows_the_players() {
    let mut scene = Scene::new().await;
    let livia = scene.governor("Livia", 2000).await;
    scene.after(1).await;
    assert_eq!(scene.size().await, 100);
    // in a week, as it should be
    scene.after(7 * DAY).await;
    scene.give_all(livia).await;
    scene.after(1).await;
    assert_eq!(scene.size().await, 100);
    // in two: much smaller, and the next one begins at once
    scene.after(14 * DAY).await;
    scene.give_all(livia).await;
    assert_eq!(scene.work().await.unwrap().opens, scene.now);
    scene.after(1).await;
    assert_eq!(scene.size().await, 40);
    // never: the season ends, and there is something left of it. Of 6640 denarii 5440 came in a week
    let work = scene.work().await.unwrap();
    assert_eq!(asked(&work), [(MARBLE, 6, 6), (OIL, 8, 8), (DENARII, 4000, 4000)]);
    scene.give(livia, DENARII, 4000).await.unwrap();
    scene.give(livia, OIL, 8).await.unwrap();
    scene.after(7 * DAY).await;
    let monuments = scene.monuments().await;
    assert_eq!((monuments.len(), monuments[0].stages_done), (1, 2));
    assert_eq!(scene.work().await.unwrap().season, 2);
    assert_eq!(scene.size().await, 23);
    // nobody does anything for years
    for _ in 0..12 {
        scene.after(28 * DAY).await;
    }
    assert_eq!(scene.size().await, 20);
    assert_eq!(scene.monuments().await.len(), 1);
    scene.check().await;
}

/// Without time for a stage it does not begin, and a season that is nearly over has no work.
#[tokio::test(flavor = "multi_thread")]
async fn a_late_stage_waits_for_the_next_season() {
    let mut scene = Scene::new().await;
    let livia = scene.governor("Livia", 2000).await;
    // a season that was there before the update, with less than a week left
    let sql = "insert into seasons (number, started, ends) values (4, $1, $2)";
    scene.client.execute(sql, &[&(scene.now - 22 * DAY * 1000), &(scene.now + 6 * DAY * 1000)]).await.unwrap();
    scene.after(1).await;
    assert_eq!((scene.work().await, scene.monuments().await), (None, vec![]));
    scene.after(6 * DAY).await;
    let work = scene.work().await.unwrap();
    assert_eq!((work.season, work.stage), (5, 1));

    // the second one is ready three days before the end
    scene.give_all(livia).await;
    scene.after(7 * DAY).await;
    scene.after(18 * DAY).await;
    scene.outgoing();
    scene.give_all(livia).await;
    scene.after(1).await;
    assert_eq!(scene.work().await, None);
    let monuments = scene.monuments().await;
    assert_eq!((monuments[0].season, monuments[0].stages_done), (5, 2));
    scene.check().await;
}

/// The city was asleep or under siege, and the season ended meanwhile.
#[tokio::test(flavor = "multi_thread")]
async fn a_late_answer_counts_and_builds_nothing() {
    let mut scene = Scene::new().await;
    let livia = scene.governor("Livia", 2000).await;
    scene.after(1).await;
    scene.give(livia, STONE, 60).await.unwrap();
    scene.give(livia, TIMBER, 40).await.unwrap();
    scene.ask(livia, DENARII, 6000).await.unwrap();
    let input = scene.inbox(livia.1).await.pop().unwrap();
    scene.after(28 * DAY).await;
    assert_eq!(scene.work().await.unwrap().season, 2);
    scene.answer(livia.1, &input, 6000).await;
    let work = scene.work().await.unwrap();
    assert_eq!((work.season, work.stage), (2, 1));
    assert_eq!(scene.monuments().await, []);
    assert_eq!(scene.mine(livia).await.boons, []);
    assert_eq!(scene.glory(livia).await, 40);
    scene.check().await;
}

/// The goods of a builder arrive sooner, whichever way they go, and never those of somebody else.
#[tokio::test(flavor = "multi_thread")]
async fn the_goods_of_the_builders_travel_faster() {
    let mut scene = Scene::new().await;
    let livia = scene.governor_at("Livia", 2000, (0, 0), true).await;
    let otho = scene.governor_at("Otho", 100, (500, 0), true).await;
    let galba = scene.governor_at("Galba", 100, (0, 500), true).await;
    let inland = scene.governor_at("Nerva", 100, (500, 500), false).await;
    scene.after(1).await;
    scene.give_all(livia).await;
    // by sea the whole width takes half an hour, and by land an hour. Distances are rounded up
    let minutes = |arrives: Millis, now: Millis| (arrives - now) as f64 / 60_000.0;
    for (seller, buyer, expected) in
        [(otho, livia, 13.5), (livia, otho, 13.5), (livia, inland, 42.48), (otho, galba, 21.24)]
    {
        for (governor, side) in [(seller, Side::Sell), (buyer, Side::Buy)] {
            let mut unit = scene.unit().await;
            let order = ClientMessage::PlaceOrder {
                request: 1,
                city: governor.1,
                side,
                resource: WHEAT,
                quantity: 1,
                unit_price: 30,
            };
            economy::handle_request(&mut unit, governor.0, &order).await.unwrap().unwrap();
            unit.commit().await.unwrap();
            let input = scene.inbox(governor.1).await.pop().unwrap();
            let amount = *input.args[..].get(3).unwrap_or(&input.args[2]);
            scene.answer(governor.1, &input, amount).await;
        }
        let sql = "select arrives from shipments order by id desc limit 1";
        let arrives = scene.client.query_one(sql, &[]).await.unwrap().get(0);
        let took = minutes(arrives, scene.now);
        assert!((took - expected).abs() < 0.001, "{took} minutes instead of {expected}");
    }
    // the light goes out with the season after this one
    scene.after(28 * DAY).await;
    let unit = scene.unit().await;
    let sql = format!("select {} from cities c where id = $2", super::faster("$1"));
    let row = unit.db().query_one(&sql, &[&(scene.now + 28 * DAY * 1000), &livia.1]).await.unwrap();
    assert_eq!((row.get::<_, i32>(0), row.get::<_, i32>(1)), (0, 0));
    let row = unit.db().query_one(&sql, &[&(scene.now + 27 * DAY * 1000), &livia.1]).await.unwrap();
    assert_eq!((row.get::<_, i32>(0), row.get::<_, i32>(1)), (0, 10));
}

/// A realm of before the great works, in the middle of a season.
#[tokio::test(flavor = "multi_thread")]
async fn an_old_empire_begins_at_once() {
    let database = TestDatabase::create().await;
    let mut client = database.client().await;
    crate::db::migrate_until(&mut client, "0010_reinforcements").await.unwrap();
    client.batch_execute("insert into seasons (number, started, ends) values (2, 1, 1700950000000)").await.unwrap();
    let mut scene = Scene::on(database).await;
    let livia = scene.governor("Livia", 3000).await;
    assert_eq!(scene.glory(livia).await, 0);
    scene.after(HOUR).await;
    let work = scene.work().await.unwrap();
    assert_eq!((work.season, work.kind, work.ends), (2, WorkKind::Road, 1_700_950_000_000));
    assert_eq!(asked(&work)[1], (STONE, 75, 75));
    scene.give_all(livia).await;
    scene.after(7 * DAY).await;
    // eleven days: the second one begins, and the third one has no time left
    assert_eq!(scene.work().await.unwrap().stage, 2);
    scene.after(DAY).await;
    scene.give_all(livia).await;
    scene.after(3 * DAY).await;
    assert_eq!(scene.monuments().await[0].stages_done, 2);
    scene.check().await;
}

/// Every check of the books of a work notices what it is for.
#[tokio::test(flavor = "multi_thread")]
async fn the_audit_finds_what_was_touched() {
    let mut scene = Scene::new().await;
    let livia = scene.governor("Livia", 2000).await;
    scene.after(1).await;
    scene.give_all(livia).await;
    scene.after(7 * DAY).await;
    scene.give(livia, SAND, 10).await.unwrap();
    scene.ask(livia, DENARII, 500).await.unwrap();
    scene.check().await;

    let tables = ["work_stages", "work_needs", "work_gifts", "crossings"];
    for (touch, problem) in [
        ("delete from crossings", "a gift for the great work waits"),
        ("delete from work_gifts where not has_arrived", "a gift for the great work waits"),
        ("update work_gifts set quantity = 9 where resource = 13", "something else than what the ledger says"),
        ("update work_gifts set resource = 21 where resource = 13", "something else than what the ledger says"),
        ("delete from work_gifts where resource = 13", "something else than what the ledger says"),
        ("update work_needs set given = given + 1 where resource = 13", "not what the governors gave"),
        ("update work_needs set asked = 499 where stage = 2 and resource = 0", "not what the governors gave"),
        ("update work_stages set finished = 1 where stage = 2", "a stage of the great work is ready"),
        ("update work_stages set finished = null where stage = 1", "a stage of the great work is ready"),
    ] {
        // tampering is undone by loading a copy of the tables
        scene.client.batch_execute("create schema copy").await.unwrap();
        for table in tables {
            scene.client.batch_execute(&format!("create table copy.{table} as table {table}")).await.unwrap();
        }
        scene.client.batch_execute(touch).await.unwrap();
        let problems = scene.problems().await;
        assert!(problems.iter().any(|found| found.contains(problem)), "{touch}: {problems:?}");
        for table in tables.iter().rev() {
            scene.client.batch_execute(&format!("delete from {table}")).await.unwrap();
        }
        for table in tables {
            let restore = format!("insert into {table} overriding system value table copy.{table}");
            scene.client.batch_execute(&restore).await.unwrap();
        }
        scene.client.batch_execute("drop schema copy cascade").await.unwrap();
        scene.check().await;
    }
}
