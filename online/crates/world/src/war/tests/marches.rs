use super::scene::{brief, reference, DAY, HOUR, MINUTE};
use super::Scene;
use crate::empire::Outgoing;
use claudius_protocol::kinds::*;
use claudius_protocol::{ClientMessage, MarchState, Mission, Notice, ReplyValue, RequestError, StreamKey, WorldUpdate};

const WHEAT: u8 = 1;
const IRON: u8 = 10;

#[tokio::test(flavor = "multi_thread")]
async fn who_may_attack_whom() {
    let scene = Scene::new().await;
    let (roma, capua) = scene.two_cities().await;
    assert_eq!(scene.send(roma, 99, &[1], None).await, Err(RequestError::NotFound));
    assert_eq!(scene.send((roma.0, 99), capua.1, &[1], None).await, Err(RequestError::NotFound));
    assert_eq!(scene.send((roma.0, capua.1), roma.1, &[1], None).await, Err(RequestError::NotYours));
    assert_eq!(scene.send(roma, roma.1, &[1], None).await, Err(RequestError::Invalid));
    for formations in [&[][..], &[1, 2, 1], &[0], &[-1], &[1, 2, 3, 4, 5, 6, 7]] {
        assert_eq!(scene.send(roma, capua.1, formations, None).await, Err(RequestError::Invalid), "{formations:?}");
    }
    // its land has no iron, and oil comes from a workshop
    scene.execute("update slots set produces = '{1, 17}'").await;
    for demand in [IRON, 17, 0, 255] {
        assert_eq!(scene.send(roma, capua.1, &[1], Some(demand)).await, Err(RequestError::Invalid), "{demand}");
    }
    scene.execute(&format!("update cities set battle = 5 where id = {}", roma.1)).await;
    assert_eq!(scene.send(roma, capua.1, &[1], None).await, Err(RequestError::Besieged));
    scene.execute("update cities set battle = null").await;

    scene.execute(&format!("update cities set population = 499 where id = {}", capua.1)).await;
    assert_eq!(scene.send(roma, capua.1, &[1], None).await, Err(RequestError::Shielded));
    scene.execute("update cities set has_attacked = true").await;
    assert!(scene.send(roma, capua.1, &[1], Some(WHEAT)).await.is_ok(), "whoever attacks can be attacked");
    assert_eq!(scene.send(roma, capua.1, &[2, 1], None).await, Err(RequestError::NoLegions));
    assert!(scene.send(roma, capua.1, &[2], None).await.is_ok());
    assert!(scene.send(roma, capua.1, &[3], None).await.is_ok());
    assert_eq!(scene.send(roma, capua.1, &[4], None).await, Err(RequestError::LimitReached));
    let chat = ClientMessage::Chat { text: "ave".into() };
    assert_eq!(scene.request(roma.0, chat).await, Err(RequestError::Invalid));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_army_leaves_when_everybody_is_out() {
    let mut scene = Scene::new().await;
    let (roma, capua) = scene.two_cities().await;
    let march = scene.send(roma, capua.1, &[3, 1, 7], Some(WHEAT)).await.unwrap();
    let seen = scene.only_march(roma.0).await;
    assert_eq!((seen.id, seen.state, seen.soldiers, seen.demand), (march, MarchState::Mobilizing, 0, Some(WHEAT)));

    let inputs = scene.inbox(StreamKey::City(roma.1)).await;
    let called = [3, 1, 7].map(|formation| (SYS_LEGION_DISPATCH, vec![formation]));
    assert_eq!(brief(&inputs), called);
    assert!(reference(&inputs[0]) != reference(&inputs[1]), "the simulation applies a reference only once");
    scene.departed(roma.1, &inputs[1], 16).await;
    scene.departed(roma.1, &inputs[1], 16).await;
    scene.after(3 * MINUTE).await;
    // there is no seventh legion
    scene.departed(roma.1, &inputs[2], 0).await;
    let seen = scene.only_march(roma.0).await;
    assert_eq!((seen.state, seen.soldiers), (MarchState::Mobilizing, 16));
    scene.departed(roma.1, &inputs[0], 11).await;
    let seen = scene.only_march(roma.0).await;
    assert_eq!((seen.state, seen.soldiers), (MarchState::Marching, 27));
    assert_eq!((seen.departed, seen.arrives), (scene.now, scene.now + HOUR * 1000));
    assert_eq!(scene.notices(), []);
    scene.audit().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_came() {
    let mut scene = Scene::new().await;
    let (roma, capua) = scene.two_cities().await;
    scene.send(roma, capua.1, &[8, 9], None).await.unwrap();
    let march = scene.only_march(roma.0).await.id;
    scene.outgoing();
    scene.leave(roma.1, &[0, 0]).await;
    assert_eq!(scene.notices(), [(roma.0, Notice::ArmyTooSmall { march, city: capua.1, soldiers: 0, needed: 10 })]);
    assert_eq!(scene.marches(roma.0).await, []);
    scene.check_peace().await;
    assert!(scene.send(roma, capua.1, &[8], None).await.is_ok(), "the legions are free again");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_handful_of_soldiers_is_no_army() {
    let mut scene = Scene::new().await;
    let (roma, capua) = scene.two_cities().await;
    let until = scene.now / 1000 + 5 * DAY;
    scene.execute(&format!("update cities set shield_until = to_timestamp({until}) where id = {}", roma.1)).await;
    let attackers = "select count(*) from cities where has_attacked";

    let march = scene.send(roma, capua.1, &[1, 2], None).await.unwrap();
    scene.outgoing();
    scene.leave(roma.1, &[5, 4]).await;
    // only the owner hears about it, and has lost nothing
    let outgoing = scene.outgoing();
    let notice = Notice::ArmyTooSmall { march, city: capua.1, soldiers: 9, needed: 10 };
    assert!(outgoing.contains(&Outgoing::Notice(roma.0, notice)), "{outgoing:?}");
    let is_private = |outgoing: &Outgoing| match outgoing {
        Outgoing::Private(account, _) | Outgoing::Notice(account, _) => *account == roma.0,
        _ => false,
    };
    assert!(outgoing.iter().all(is_private), "{outgoing:?}");
    let seen = scene.only_march(roma.0).await;
    assert_eq!((seen.state, seen.soldiers, seen.arrives), (MarchState::Returning, 9, scene.now));
    assert_eq!((scene.shield(roma.1).await, scene.number(attackers).await), (Some(5 * DAY), 0));
    assert_eq!(scene.recall(roma.0, march).await, Err(RequestError::Refused));
    assert_eq!(scene.come_home(roma.1).await, [(1, 5), (2, 4)]);
    scene.check_peace().await;
    scene.after(DAY).await;
    assert_eq!((scene.battles().await, scene.marches(capua.0).await), (vec![], vec![]));

    // ten are enough
    let march = scene.march(roma, capua.1, &[5, 5], None).await;
    let seen = scene.only_march(roma.0).await;
    assert_eq!((seen.id, seen.state, seen.soldiers), (march, MarchState::Marching, 10));
    assert_eq!((scene.shield(roma.1).await, scene.number(attackers).await), (None, 1));
    // and those who fall later do not matter
    let battle = loop {
        scene.after(HOUR).await;
        if scene.number("select count(*) from battles").await == 1 {
            break scene.battle().await;
        }
    };
    scene.outgoing();
    scene.decide(battle, FACTION_ATTACKER, &[(0, 1), (1, 0)]).await;
    scene.finish(battle, &[]).await;
    assert!(scene.battles().await[0].outcome.as_ref().unwrap().attacker_won);
    let too_small = |(_, notice): &(_, Notice)| matches!(notice, Notice::ArmyTooSmall { .. });
    assert!(!scene.notices().iter().any(too_small));
    let seen = scene.only_march(roma.0).await;
    assert_eq!((seen.state, seen.soldiers, seen.arrives), (MarchState::Returning, 1, scene.now + HOUR * 1000));
    scene.after(HOUR).await;
    assert_eq!(scene.come_home(roma.1).await, [(2, 0), (1, 1)], "the dead need no time");
    scene.check_peace().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_scouts_see_the_army_when_it_is_near() {
    let mut scene = Scene::new().await;
    let (roma, capua) = scene.two_cities().await;
    let stranger = scene.city("Ostia", (100, 100)).await;
    let march = scene.march(roma, capua.1, &[16, 12], Some(WHEAT)).await;
    let arrives = scene.now + HOUR * 1000;
    scene.after(45 * MINUTE - 1).await;
    assert_eq!(scene.notices(), []);
    assert_eq!(scene.marches(capua.0).await, []);
    scene.after(1).await;
    let notice = Notice::ArmyApproaching { march, city: capua.1, arrives, soldiers: 28, mission: Mission::Siege };
    assert_eq!(scene.notices(), [(capua.0, notice)]);
    assert_eq!(scene.marches(capua.0).await, scene.marches(roma.0).await);
    assert_eq!(scene.only_march(capua.0).await.demand, Some(WHEAT));
    assert_eq!(scene.marches(stranger.0).await, []);
    // a neighbour has less time
    let near = scene.city("Nola", (710, 500)).await;
    scene.march(near, capua.1, &[16], None).await;
    scene.after(149).await;
    assert_eq!(scene.notices(), []);
    scene.after(1).await;
    assert_eq!(scene.notices().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_army_can_be_called_back() {
    let mut scene = Scene::new().await;
    let (roma, capua) = scene.two_cities().await;
    let march = scene.march(roma, capua.1, &[16, 12], None).await;
    assert_eq!(scene.recall(capua.0, march).await, Err(RequestError::NotFound));
    assert_eq!(scene.recall(roma.0, 99).await, Err(RequestError::NotFound));
    scene.after(50 * MINUTE).await;
    assert_eq!(scene.marches(capua.0).await.len(), 1);
    assert_eq!(scene.recall(roma.0, march).await, Ok(ReplyValue::Done));
    assert_eq!(scene.recall(roma.0, march).await, Err(RequestError::Refused));
    assert_eq!(scene.marches(capua.0).await, []);
    let seen = scene.only_march(roma.0).await;
    // ten minutes were left of one hour, so it is seen where it was
    assert_eq!((seen.state, seen.soldiers), (MarchState::Returning, 28));
    assert_eq!((seen.departed, seen.arrives), (scene.now - 600_000, scene.now + 3_000_000));
    scene.after(50 * MINUTE - 1).await;
    assert_eq!(scene.come_home(roma.1).await, []);
    scene.after(1).await;
    assert_eq!(scene.come_home(roma.1).await, [(1, 16), (2, 12)]);
    assert_eq!(scene.marches(roma.0).await, []);
    assert_eq!(scene.recall(roma.0, march).await, Err(RequestError::NotFound));
    scene.check_peace().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn called_back_at_the_door() {
    let mut scene = Scene::new().await;
    let (roma, capua) = scene.two_cities().await;
    let march = scene.send(roma, capua.1, &[1, 2, 3], None).await.unwrap();
    let inputs = scene.inbox(StreamKey::City(roma.1)).await;
    scene.departed(roma.1, &inputs[0], 16).await;
    scene.recall(roma.0, march).await.unwrap();
    // the first is out and enters at once, the others when they are out
    assert_eq!(scene.come_home(roma.1).await, [(1, 16)]);
    scene.departed(roma.1, &inputs[1], 15).await;
    assert_eq!(scene.only_march(roma.0).await.state, MarchState::Returning);
    assert_eq!(scene.come_home(roma.1).await, [(2, 15)]);
    assert_eq!(scene.marches(roma.0).await.len(), 1);
    scene.departed(roma.1, &inputs[2], 0).await;
    assert_eq!(scene.marches(roma.0).await, []);
    scene.check_peace().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_army_does_not_wait_for_ever() {
    let mut scene = Scene::new().await;
    let (roma, capua) = scene.two_cities().await;
    // somebody else besieges it, for days
    let march = scene.march(roma, capua.1, &[16], None).await;
    scene.execute(&format!("update cities set battle = 5 where id = {}", capua.1)).await;
    // from 13:00 until the last hours that begin within 36 hours are over, the next day at 23:00
    scene.after(HOUR + 34 * HOUR - 1).await;
    assert_eq!(scene.only_march(roma.0).await.state, MarchState::Waiting);
    assert_eq!(scene.marches(capua.0).await.len(), 1);
    scene.after(MINUTE).await;
    let seen = scene.only_march(roma.0).await;
    assert_eq!((seen.id, seen.state), (march, MarchState::Returning));
    assert_eq!(scene.marches(capua.0).await, []);
    scene.after(HOUR).await;
    assert_eq!(scene.come_home(roma.1).await, [(1, 16)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_target_does_not_exist_any_more() {
    let mut scene = Scene::new().await;
    let (roma, capua) = scene.two_cities().await;
    scene.march(roma, capua.1, &[16], None).await;
    scene.execute(&format!("delete from stages where id = {0}; delete from cities where id = {0}", capua.1)).await;
    scene.after(HOUR).await;
    assert_eq!(scene.only_march(roma.0).await.state, MarchState::Returning);
    scene.after(HOUR).await;
    assert_eq!(scene.come_home(roma.1).await, [(1, 16)]);
    scene.check_peace().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_home_does_not_exist_any_more() {
    let mut scene = Scene::new().await;
    let (roma, capua) = scene.two_cities().await;
    let march = scene.march(roma, capua.1, &[16], None).await;
    scene.recall(roma.0, march).await.unwrap();
    scene.send(roma, capua.1, &[2], None).await.unwrap();
    scene.execute(&format!("delete from stages where id = {0}; delete from cities where id = {0}", roma.1)).await;
    scene.after(DAY).await;
    // the soldiers are lost, and it is written down
    scene.check_peace().await;
    assert_eq!(scene.number("select sum(departed - home) from legions").await, 16);
}

/// The simulation broke with the input, which was put aside: nobody will ever answer.
#[tokio::test(flavor = "multi_thread")]
async fn a_lost_input_is_sent_again() {
    let mut scene = Scene::new().await;
    let (roma, capua) = scene.two_cities().await;
    scene.send(roma, capua.1, &[1, 2], None).await.unwrap();
    // while it waits in the inbox nothing is lost: the city sleeps, or its simulation cannot start
    scene.after(2 * HOUR).await;
    let inputs = scene.inbox(StreamKey::City(roma.1)).await;
    assert_eq!(inputs.len(), 2);
    scene.departed(roma.1, &inputs[0], 16).await;
    scene.after(10 * MINUTE).await;
    let again = scene.inbox(StreamKey::City(roma.1)).await;
    assert_eq!(again, inputs[1..]);
    // a stage that was given up is not asked
    scene.execute("update stages set failure = 'broken'").await;
    scene.after(2 * HOUR).await;
    assert_eq!(scene.inbox(StreamKey::City(roma.1)).await, []);
    scene.execute("update stages set failure = null").await;
    for _ in 0..2 {
        scene.after(10 * MINUTE).await;
        assert_eq!(scene.inbox(StreamKey::City(roma.1)).await, inputs[1..]);
    }
    assert_eq!(scene.only_march(roma.0).await.state, MarchState::Mobilizing);
    // after the third time it goes without the second legion
    scene.after(10 * MINUTE).await;
    let seen = scene.only_march(roma.0).await;
    assert_eq!((seen.state, seen.soldiers), (MarchState::Marching, 16));
    // which left after all, and goes back
    scene.outgoing();
    scene.departed(roma.1, &inputs[1], 14).await;
    // nobody hears that the army has grown
    assert_eq!(scene.only_march(roma.0).await, seen);
    let told = Outgoing::Private(roma.0, WorldUpdate::March(seen.clone()));
    assert!(scene.outgoing().iter().all(|outgoing| *outgoing == told));
    assert_eq!(scene.come_home(roma.1).await, [(2, 14)]);
    assert_eq!(scene.only_march(roma.0).await, seen);

    scene.recall(roma.0, seen.id).await.unwrap();
    scene.after(MINUTE).await;
    let returning = scene.inbox(StreamKey::City(roma.1)).await;
    assert_eq!(brief(&returning), [(SYS_LEGION_RETURN, vec![1, 16, 80])]);
    for _ in 0..3 {
        scene.after(11 * MINUTE).await;
        assert_eq!(scene.inbox(StreamKey::City(roma.1)).await, returning);
    }
    scene.after(11 * MINUTE).await;
    scene.check_peace().await;
    assert_eq!(scene.number("select sum(departed - home) from legions").await, 16);
    // better late than never
    let args = [returning[0].args[0], returning[0].args[1], 1, 13];
    scene.event(StreamKey::City(roma.1), EVT_LEGION_HOME, &args).await;
    assert_eq!(scene.number("select sum(departed - home) from legions").await, 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_broken_march_does_not_stop_the_others() {
    let mut scene = Scene::new().await;
    let (roma, capua) = scene.two_cities().await;
    let broken = scene.march(roma, capua.1, &[16], None).await;
    scene.send(roma, capua.1, &[2], None).await.unwrap();
    scene.leave(roma.1, &[10]).await;
    scene.execute(&format!("update marches set demand = 999, detect_at = null where id = {broken}")).await;
    scene.after(HOUR).await;
    let sql = "select count(*) from marches where state = 2";
    assert_eq!(scene.number(sql).await, 1, "the other one waits in front of the city");
    scene.execute(&format!("update marches set demand = null where id = {broken}")).await;
    scene.after(MINUTE).await;
    assert_eq!(scene.number(sql).await, 2);
}

/// Of what fails after a mark nothing is left, neither in the tables nor for the players.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_undone_was_never_told() {
    let mut scene = Scene::new().await;
    let (roma, _) = scene.two_cities().await;
    let notice = |at| Notice::ServerRestart { at };
    let mut unit = scene.unit().await;
    unit.notify(roma.0, notice(1));
    let mark = unit.mark().await.unwrap();
    unit.notify(roma.0, notice(2));
    unit.db().execute("update cities set population = 1", &[]).await.unwrap();
    assert!(unit.db().execute("update cities set population = 1 / 0", &[]).await.is_err());
    unit.undo_to(mark).await.unwrap();
    let mark = unit.mark().await.unwrap();
    unit.notify(roma.0, notice(3));
    unit.db().execute("update cities set population = 3", &[]).await.unwrap();
    unit.keep(mark).await.unwrap();
    unit.commit().await.unwrap();
    assert_eq!(scene.notices(), [(roma.0, notice(1)), (roma.0, notice(3))]);
    assert_eq!(scene.number("select sum(population)::bigint from cities").await, 6);
}
