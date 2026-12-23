//! Legions in the city of an ally. The one that is attacked is Capua, and Roma attacks it.

use super::scene::{brief, reference, DAY, HOUR, MINUTE};
use super::{Governor, Scene};
use crate::empire::Outgoing;
use crate::testing::{add_city, TestDatabase};
use crate::{db, goals, war};
use claudius_protocol::kinds::*;
use claudius_protocol::{
    AccountId, BattleId, CityId, GoalRequest, GoalUpdate, HelpEnd, Helper, March, MarchId, MarchState, Millis,
    MissedKind, Mission, Notice, Ranking, RequestError, SocietyRequest, StreamKey, WorldUpdate,
};

/// Of a way of 200, the distance between Capua and each of its allies.
const WAY: i64 = 24 * MINUTE;

struct Allies {
    roma: Governor,
    capua: Governor,
    ostia: Governor,
    pisae: Governor,
}

/// Capua, Ostia and Pisae are allies. Capua has two legions of its own.
async fn allies(scene: &mut Scene) -> Allies {
    let (roma, capua) = scene.two_cities().await;
    let ostia = scene.city("Ostia", (700, 300)).await;
    let pisae = scene.city("Pisae", (700, 700)).await;
    scene.ally(&[capua.0, ostia.0, pisae.0]).await;
    scene.report(capua.1, 2).await;
    scene.outgoing();
    Allies { roma, capua, ostia, pisae }
}

/// As this player sees it.
async fn march(scene: &Scene, account: AccountId, id: MarchId) -> March {
    let marches = scene.marches(account).await;
    marches.iter().find(|march| march.id == id).unwrap_or_else(|| panic!("no march {id} in {marches:?}")).clone()
}

async fn state(scene: &Scene, account: AccountId, id: MarchId) -> (MarchState, i32) {
    let march = march(scene, account, id).await;
    (march.state, march.soldiers)
}

/// Legions and soldiers, as everybody sees them.
async fn in_camp(scene: &Scene, city: CityId) -> (i32, i32) {
    let city = scene.unit().await.city(city).await.unwrap().unwrap();
    (city.allied_legions, city.allied_soldiers)
}

/// Up to a second in which the hours of the sieges begin, plus this time.
async fn until_the_siege(scene: &mut Scene, seconds: i64) {
    let evening = super::scene::NOON + 7 * HOUR * 1000;
    let left = (evening - scene.now) / 1000 + seconds;
    scene.after(left).await;
}

/// The siege of Capua by Roma, at 19:00.
async fn siege(scene: &mut Scene, allies: &Allies, soldiers: &[i32]) -> BattleId {
    scene.march(allies.roma, allies.capua.1, soldiers, None).await;
    until_the_siege(scene, 0).await;
    scene.battle().await
}

/// What the allies are in the simulation: the arguments after the reference.
async fn called(scene: &Scene, battle: BattleId) -> Vec<Vec<i32>> {
    let mut inputs = scene.inbox(StreamKey::Battle(battle)).await;
    inputs.retain(|input| input.kind == SYS_BATTLE_ADD_LEGION && input.args.get(8) == Some(&FACTION_ALLY.into()));
    assert!(inputs.iter().all(|input| input.faction == FACTION_ALLY && reference(input) == battle));
    brief(&inputs).into_iter().map(|(_, args)| args).collect()
}

async fn points(scene: &Scene, account: AccountId) -> i64 {
    let ranking = Ranking::War as i16;
    let sql = format!(
        "select coalesce(sum(value), 0)::bigint from standings where account = {account} and ranking = {ranking}"
    );
    scene.number(&sql).await
}

#[tokio::test(flavor = "multi_thread")]
async fn legions_go_to_an_ally_and_come_back() {
    let mut scene = Scene::new().await;
    let Allies { roma, capua, ostia, .. } = allies(&mut scene).await;
    scene.execute("update cities set shield_until = '2100-01-01'").await;
    let id = scene.reinforce(ostia, capua.1, &[1, 2]).await.unwrap();
    assert_eq!(march(&scene, ostia.0, id).await.mission, Mission::Reinforce);
    assert_eq!(scene.marches(capua.0).await, [], "they are still in their city");
    scene.outgoing();
    scene.leave(ostia.1, &[16, 12]).await;
    let arrives = scene.now + WAY * 1000;
    let coming = Notice::HelpComing { march: id, from: ostia.1, city: capua.1, soldiers: 28, arrives };
    assert_eq!(scene.notices(), [(capua.0, coming)]);
    assert_eq!(state(&scene, capua.0, id).await, (MarchState::Marching, 28));
    assert_eq!(scene.marches(roma.0).await, [], "a secret");
    assert_eq!(in_camp(&scene, capua.1).await, (0, 0));

    scene.after(WAY - 1).await;
    assert_eq!(state(&scene, ostia.0, id).await, (MarchState::Marching, 28));
    scene.after(1).await;
    let arrived = Notice::HelpArrived { march: id, from: ostia.1, city: capua.1, soldiers: 28, battle: None };
    let outgoing = scene.outgoing();
    let is_public = |outgoing: &Outgoing| matches!(outgoing, Outgoing::World(WorldUpdate::City(city)) if (city.id, city.allied_legions, city.allied_soldiers) == (capua.1, 2, 28));
    assert!(outgoing.iter().any(is_public), "{outgoing:?}");
    for account in [ostia.0, capua.0] {
        assert!(outgoing.contains(&Outgoing::Notice(account, arrived.clone())));
        assert_eq!(state(&scene, account, id).await, (MarchState::Camped, 28));
    }
    // it costs nothing, and they stay
    scene.after(9 * DAY).await;
    assert_eq!(state(&scene, ostia.0, id).await, (MarchState::Camped, 28));
    assert_eq!(in_camp(&scene, capua.1).await, (2, 28));
    assert_eq!(scene.number("select count(*) from ledger_entries").await, 0);
    assert!(scene.shield(ostia.1).await.unwrap() > DAY, "whoever helps keeps his shield");
    assert_eq!(scene.number("select count(*) from cities where has_attacked").await, 0);
    assert_eq!(scene.reinforce(ostia, capua.1, &[2]).await, Err(RequestError::NoLegions));
    scene.audit().await;

    scene.outgoing();
    assert!(scene.recall(ostia.0, id).await.is_ok());
    let left = Notice::HelpLeft { march: id, from: ostia.1, city: capua.1, soldiers: 28, reason: HelpEnd::Recalled };
    assert_eq!(scene.notices(), [(capua.0, left)]);
    let seen = march(&scene, ostia.0, id).await;
    assert_eq!((seen.state, seen.arrives), (MarchState::Returning, scene.now + WAY * 1000));
    assert_eq!(scene.marches(capua.0).await, []);
    assert_eq!(in_camp(&scene, capua.1).await, (0, 0));
    assert_eq!(scene.recall(ostia.0, id).await, Err(RequestError::Refused));
    scene.after(WAY).await;
    assert_eq!(scene.come_home(ostia.1).await, [(1, 16), (2, 12)]);
    scene.check_peace().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_an_ally_may_help() {
    let mut scene = Scene::new().await;
    let Allies { roma, capua, ostia, pisae } = allies(&mut scene).await;
    scene.pact(roma.0, capua.0).await;
    assert_eq!(scene.reinforce(roma, capua.1, &[1]).await, Err(RequestError::NotAllied), "a pact is not enough");
    assert_eq!(scene.reinforce((roma.0, ostia.1), capua.1, &[1]).await, Err(RequestError::NotYours));
    assert_eq!(scene.reinforce(ostia, 99, &[1]).await, Err(RequestError::NotFound));
    assert_eq!(scene.reinforce(ostia, ostia.1, &[1]).await, Err(RequestError::Invalid));
    for formations in [&[][..], &[1, 1], &[0], &[1, 2, 3, 4, 5, 6, 7]] {
        assert_eq!(scene.reinforce(ostia, capua.1, formations).await, Err(RequestError::Invalid));
    }
    scene.execute(&format!("update cities set neighbour = 1 where id = {}", roma.1)).await;
    assert_eq!(scene.reinforce(ostia, roma.1, &[1]).await, Err(RequestError::Neighbour));
    scene.execute(&format!("update cities set neighbour = 0 where id = {}", roma.1)).await;

    // two legions of its own: three of its allies, also those that are still on their way
    assert_eq!(scene.reinforce(ostia, capua.1, &[1, 2, 3, 4]).await, Err(RequestError::CampFull));
    scene.help(ostia, capua.1, 1, &[16, 16]).await;
    assert_eq!(scene.reinforce(pisae, capua.1, &[1, 2]).await, Err(RequestError::CampFull));
    let third = scene.reinforce(pisae, capua.1, &[1]).await.unwrap();
    assert_eq!(scene.reinforce(ostia, capua.1, &[3]).await, Err(RequestError::CampFull));
    scene.after(WAY).await;
    assert_eq!(scene.reinforce(ostia, capua.1, &[3]).await, Err(RequestError::CampFull));
    // nobody came out of Pisae in the end
    scene.leave(pisae.1, &[0]).await;
    assert_eq!(scene.number(&format!("select state::bigint from marches where id = {third}")).await, 5);
    // with one it takes two, with none one
    for (legions, expected) in [(1, Err(RequestError::CampFull)), (0, Err(RequestError::CampFull)), (2, Ok(()))] {
        scene.report(capua.1, legions).await;
        assert_eq!(scene.reinforce(pisae, capua.1, &[2]).await.map(|_| ()), expected, "{legions}");
    }
    scene.report(ostia.1, 0).await;
    assert_eq!(scene.reinforce(pisae, ostia.1, &[3, 4]).await, Err(RequestError::CampFull));
    assert!(scene.reinforce(pisae, ostia.1, &[3]).await.is_ok());
    // before its first report a city may have any number
    scene.execute(&format!("delete from goal_cities where city = {}", pisae.1)).await;
    assert!(scene.reinforce(ostia, pisae.1, &[4, 5, 6]).await.is_ok());
    scene.audit().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_handful_of_soldiers_is_no_help() {
    let mut scene = Scene::new().await;
    let Allies { capua, ostia, .. } = allies(&mut scene).await;
    let id = scene.help(ostia, capua.1, 1, &[5, 4]).await;
    let small = Notice::ArmyTooSmall { march: id, city: capua.1, soldiers: 9, needed: 10 };
    assert_eq!(scene.notices(), [(ostia.0, small)]);
    assert_eq!(scene.marches(capua.0).await, []);
    assert_eq!(scene.come_home(ostia.1).await, [(1, 5), (2, 4)]);
    scene.check_peace().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_governor_of_the_city_sends_them_home() {
    let mut scene = Scene::new().await;
    let Allies { roma, capua, ostia, pisae } = allies(&mut scene).await;
    let first = scene.reinforce(ostia, capua.1, &[1]).await.unwrap();
    assert_eq!(scene.recall(capua.0, first).await, Err(RequestError::NotFound), "he does not know about it");
    scene.leave(ostia.1, &[16]).await;
    let second = scene.help(pisae, capua.1, 1, &[14]).await;
    scene.after(10 * MINUTE).await;
    assert_eq!(scene.recall(roma.0, first).await, Err(RequestError::NotFound));
    assert_eq!(scene.recall(pisae.0, first).await, Err(RequestError::NotFound));
    scene.outgoing();
    assert!(scene.recall(capua.0, first).await.is_ok());
    let home =
        |march, from, soldiers| Notice::HelpLeft { march, from, city: capua.1, soldiers, reason: HelpEnd::SentHome };
    assert_eq!(scene.notices(), [(ostia.0, home(first, ostia.1, 16))]);
    assert_eq!(march(&scene, ostia.0, first).await.arrives, scene.now + 10 * MINUTE * 1000);
    scene.after(WAY).await;
    assert_eq!(in_camp(&scene, capua.1).await, (1, 14));
    scene.outgoing();
    assert!(scene.recall(capua.0, second).await.is_ok());
    assert_eq!(scene.notices(), [(pisae.0, home(second, pisae.1, 14))]);
    assert_eq!(scene.recall(capua.0, second).await, Err(RequestError::NotFound));
    scene.after(WAY).await;
    assert_eq!((scene.come_home(ostia.1).await, scene.come_home(pisae.1).await), (vec![(1, 16)], vec![(1, 14)]));
    // an army that attacks is not sent home by those that it attacks
    let hostile = scene.march(roma, capua.1, &[16], None).await;
    scene.after(HOUR).await;
    assert_eq!(state(&scene, capua.0, hostile).await.0, MarchState::Waiting);
    assert_eq!(scene.recall(capua.0, hostile).await, Err(RequestError::NotFound));
    scene.recall(roma.0, hostile).await.unwrap();
    scene.after(HOUR).await;
    scene.come_home(roma.1).await;
    scene.check_peace().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn those_in_the_camp_fight_from_the_first_minute() {
    let mut scene = Scene::new().await;
    let all = allies(&mut scene).await;
    let Allies { roma, capua, ostia, pisae } = all;
    let one = scene.help(ostia, capua.1, 1, &[16, 12]).await;
    let other = scene.help(pisae, capua.1, 5, &[15]).await;
    scene.after(WAY).await;
    scene.outgoing();
    let battle = siege(&mut scene, &all, &[16, 16, 16]).await;
    let started = Notice::SiegeStarted { battle, city: capua.1 };
    let mut told: Vec<_> = scene.notices().into_iter().filter(|(_, notice)| *notice == started).map(|n| n.0).collect();
    told.sort();
    let mut expected = [roma.0, capua.0, ostia.0, pisae.0];
    expected.sort();
    assert_eq!(told, expected);

    let inputs = brief(&scene.inbox(StreamKey::Battle(battle)).await);
    let kinds: Vec<_> = inputs.iter().map(|input| input.0).collect();
    assert_eq!((kinds.len(), kinds[0]), (7, SYS_BATTLE_BEGIN));
    // rested: slot, type, soldiers, of, morale, training, faction, by the road
    let ally = |slot, formation, alive| vec![slot, 10 + formation, alive, 16, 100, 1, 3, 0];
    assert_eq!(
        inputs[4..].iter().map(|input| input.1.clone()).collect::<Vec<_>>(),
        [ally(0, 1, 16), ally(1, 2, 12), ally(2, 5, 15)]
    );
    let helper = |(account, from), first_slot, legions, soldiers| Helper {
        account,
        from,
        first_slot,
        legions,
        soldiers,
        losses: 0,
    };
    assert_eq!(scene.battles().await[0].helpers, [helper(ostia, 0, 2, 28), helper(pisae, 2, 1, 15)]);
    for account in [ostia.0, capua.0] {
        assert_eq!(state(&scene, account, one).await, (MarchState::Fighting(battle), 28));
    }
    let unit = scene.unit().await;
    assert_eq!(war::faction_of(&unit, battle, pisae.0).await.unwrap(), Some(FACTION_ALLY), "he may watch");
    drop(unit);
    for account in [ostia.0, capua.0] {
        assert_eq!(scene.recall(account, one).await, Err(RequestError::Refused), "not in the middle of a battle");
    }
    scene.audit().await;

    // the second legion of Ostia is wiped out, and the slots of the attackers are others
    scene.decide_with(battle, FACTION_CITY, &[(0, 0), (1, 3), (2, 0)], &[(0, 9), (1, 0), (2, 15)]).await;
    scene.outgoing();
    scene.finish(battle, &[]).await;
    let outgoing = scene.outgoing();
    let fought = |soldiers, losses| Notice::HelpFought { battle, city: capua.1, won: true, soldiers, losses };
    assert!(outgoing.contains(&Outgoing::Notice(ostia.0, fought(9, 19))), "{outgoing:?}");
    assert!(outgoing.contains(&Outgoing::Notice(pisae.0, fought(15, 0))));
    let seen = scene.battles().await.remove(0);
    let outcome = seen.outcome.unwrap();
    assert_eq!((outcome.attacker_losses, outcome.defender_losses, outcome.ally_losses), (45, 7, 19));
    assert_eq!(seen.helpers.iter().map(|helper| helper.losses).collect::<Vec<_>>(), [19, 0]);
    assert_eq!(in_camp(&scene, capua.1).await, (2, 24));
    assert_eq!(state(&scene, ostia.0, one).await, (MarchState::Camped, 9));
    assert_eq!(state(&scene, capua.0, other).await, (MarchState::Camped, 15));
    // the fort of the dead legion can be filled again
    assert_eq!(scene.come_home(ostia.1).await, [(2, 0)]);
    assert!(scene.reinforce(ostia, capua.1, &[2]).await.is_ok());
    // nobody was connected
    let sql =
        "select account, kind, city, quantity from missed where battle = $1 and kind in ($2, $3) order by account";
    let kinds = [MissedKind::HelpWon as i16, MissedKind::HelpLost as i16];
    let rows = scene.client.query(sql, &[&battle, &kinds[0], &kinds[1]]).await.unwrap();
    let missed: Vec<(i64, i16, i64, i64)> = rows.iter().map(|r| (r.get(0), r.get(1), r.get(2), r.get(3))).collect();
    assert_eq!(missed, [(ostia.0, kinds[0], capua.1, 19), (pisae.0, kinds[0], capua.1, 0)]);
    // half of the glory of the defence, and nothing of what the city has
    assert_eq!(
        [points(&scene, capua.0).await, points(&scene, ostia.0).await, points(&scene, pisae.0).await],
        [60, 30, 30]
    );
    // Rome pays Capua for its fort, and that is all
    assert_eq!(scene.number("select count(*) from ledger_entries where operation not like 'request %'").await, 0);
    scene.audit().await;

    // what the simulation says twice changes nothing
    scene.outgoing();
    let [low, high] = claudius_protocol::ref_args(battle);
    scene.event(StreamKey::Battle(battle), EVT_BATTLE_LEGION, &[low, high, 3, 0, 13, 16, 0, 0]).await;
    scene.event(StreamKey::Battle(battle), EVT_BATTLE_FINISHED, &[low, high]).await;
    assert_eq!(scene.outgoing(), []);
    assert_eq!(state(&scene, ostia.0, one).await, (MarchState::Camped, 9));
    scene.audit().await;

    // they are there for the next one, rested again
    scene.execute("update cities set shield_until = null").await;
    scene.come_home(roma.1).await;
    scene.after(20 * HOUR).await;
    scene.come_home(roma.1).await;
    scene.march(roma, capua.1, &[16], None).await;
    until_the_siege(&mut scene, 24 * HOUR).await;
    let next = scene.battle().await;
    assert_eq!(called(&scene, next).await, [vec![0, 11, 9, 16, 100, 1, 3, 0], vec![1, 15, 15, 16, 100, 1, 3, 0]]);
}

/// The whole thing, dying before every commit.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_dies_in_each_step() {
    let mut scene = Scene::new().await;
    let all = allies(&mut scene).await;
    let Allies { roma, capua, ostia, pisae } = all;
    scene.crashes = true;
    let camped = scene.help(ostia, capua.1, 1, &[16, 12]).await;
    scene.after(WAY).await;
    scene.outgoing();
    scene.march(roma, capua.1, &[16, 16], None).await;
    until_the_siege(&mut scene, -WAY + 60).await;
    let late = scene.help(pisae, capua.1, 1, &[15]).await;
    scene.after(WAY).await;
    let battle = scene.battle().await;
    assert_eq!(called(&scene, battle).await.len(), 3);
    assert_eq!(state(&scene, pisae.0, late).await, (MarchState::Fighting(battle), 15));
    scene.decide_with(battle, FACTION_CITY, &[(0, 4), (1, 0)], &[(0, 9), (1, 0), (2, 7)]).await;
    scene.outgoing();
    scene.finish(battle, &[]).await;
    let count = |notices: &[(AccountId, Notice)]| {
        notices.iter().filter(|(_, notice)| matches!(notice, Notice::HelpFought { .. })).count()
    };
    assert_eq!(count(&scene.notices()), 2);
    assert_eq!(scene.number("select count(*) from missed where kind >= 22").await, 2);
    assert_eq!([points(&scene, ostia.0).await, points(&scene, pisae.0).await], [30, 30]);
    assert_eq!(in_camp(&scene, capua.1).await, (2, 16));
    scene.audit().await;
    scene.recall(ostia.0, camped).await.unwrap();
    scene.recall(capua.0, late).await.unwrap();
    scene.after(HOUR).await;
    scene.come_home(roma.1).await;
    // the dead legion went ahead
    let mut home = scene.come_home(ostia.1).await;
    home.sort();
    assert_eq!((home, scene.come_home(pisae.1).await), (vec![(1, 9), (2, 0)], vec![(1, 7)]));
    scene.check_peace().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_before_the_siege_and_a_second_after() {
    for seconds in [-1, 0, 1] {
        let mut scene = Scene::new().await;
        let Allies { roma, capua, ostia, .. } = allies(&mut scene).await;
        scene.march(roma, capua.1, &[16, 16], None).await;
        until_the_siege(&mut scene, seconds - WAY).await;
        let id = scene.help(ostia, capua.1, 1, &[16]).await;
        scene.after(WAY - 2).await;
        for _ in 0..4 {
            scene.after(1).await;
        }
        let battle = scene.battle().await;
        assert_eq!(state(&scene, ostia.0, id).await, (MarchState::Fighting(battle), 16), "{seconds}");
        // those who come later enter by the road, and as tired as they are. At the same moment who arrived first goes first
        let (morale, by_road) = if seconds < 0 { (100, 0) } else { (80, 1) };
        assert_eq!(called(&scene, battle).await, [[0, 11, 16, 16, morale, 1, 3, by_road]], "{seconds}");
        let helpers = scene.battles().await.remove(0).helpers;
        assert_eq!((helpers.len(), helpers[0].account, helpers[0].soldiers), (1, ostia.0, 16));
        let is_in_it =
            |notice: &Notice| matches!(notice, Notice::HelpArrived { battle: Some(id), .. } if *id == battle);
        let told = scene.notices().iter().filter(|(_, notice)| is_in_it(notice)).count();
        assert_eq!(told, if seconds < 0 { 0 } else { 2 });
        scene.audit().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn whoever_comes_when_it_is_decided_only_camps() {
    let mut scene = Scene::new().await;
    let all = allies(&mut scene).await;
    let Allies { capua, ostia, .. } = all;
    let battle = siege(&mut scene, &all, &[16]).await;
    let id = scene.help(ostia, capua.1, 1, &[16]).await;
    scene.decide(battle, FACTION_CITY, &[(0, 0)]).await;
    scene.after(WAY).await;
    assert_eq!(state(&scene, ostia.0, id).await, (MarchState::Camped, 16));
    assert_eq!(called(&scene, battle).await, [[0; 0]; 0]);
    scene.outgoing();
    scene.finish(battle, &[]).await;
    assert!(!scene.notices().iter().any(|(account, _)| *account == ostia.0));
    assert_eq!(points(&scene, ostia.0).await, 0, "he did nothing");
    assert_eq!(state(&scene, ostia.0, id).await, (MarchState::Camped, 16));
    scene.audit().await;
}

/// It was called, but the battle ended before the simulation read it.
#[tokio::test(flavor = "multi_thread")]
async fn whoever_came_too_late_has_not_fought() {
    let mut scene = Scene::new().await;
    let all = allies(&mut scene).await;
    let Allies { capua, ostia, .. } = all;
    let battle = siege(&mut scene, &all, &[16]).await;
    let id = scene.help(ostia, capua.1, 1, &[16]).await;
    scene.after(WAY).await;
    assert_eq!(called(&scene, battle).await.len(), 1);
    scene.decide(battle, FACTION_CITY, &[(0, 0)]).await;
    scene.outgoing();
    scene.finish(battle, &[]).await;
    assert!(!scene.notices().iter().any(|(_, notice)| matches!(notice, Notice::HelpFought { .. })));
    assert_eq!(state(&scene, ostia.0, id).await, (MarchState::Camped, 16));
    assert_eq!(points(&scene, ostia.0).await, 0);
    scene.audit().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn peace_is_peace() {
    let mut scene = Scene::new().await;
    let all = allies(&mut scene).await;
    let Allies { roma, capua, ostia, pisae } = all;
    let friend = scene.help(ostia, capua.1, 1, &[16]).await;
    let other = scene.help(pisae, capua.1, 1, &[16]).await;
    scene.after(WAY).await;
    scene.pact(roma.0, ostia.0).await;
    let battle = siege(&mut scene, &all, &[16]).await;
    assert_eq!(state(&scene, ostia.0, friend).await, (MarchState::Camped, 16));
    assert_eq!(state(&scene, pisae.0, other).await, (MarchState::Fighting(battle), 16));
    assert_eq!(called(&scene, battle).await.len(), 1);
    // he may go meanwhile, and whoever comes later does not fight either
    scene.recall(ostia.0, friend).await.unwrap();
    let again = scene.help(ostia, capua.1, 2, &[16]).await;
    scene.after(WAY).await;
    assert_eq!(state(&scene, ostia.0, again).await, (MarchState::Camped, 16));
    assert_eq!(called(&scene, battle).await.len(), 0);
    let unit = scene.unit().await;
    assert_eq!(war::faction_of(&unit, battle, ostia.0).await.unwrap(), None);
    drop(unit);
    scene.decide_with(battle, FACTION_ATTACKER, &[(0, 10)], &[(0, 0)]).await;
    scene.outgoing();
    scene.finish(battle, &[]).await;
    let lost = Notice::HelpFought { battle, city: capua.1, won: false, soldiers: 0, losses: 16 };
    let notices = scene.notices();
    let of_help: Vec<_> = notices.iter().filter(|(_, notice)| matches!(notice, Notice::HelpFought { .. })).collect();
    assert_eq!(of_help, [&(pisae.0, lost)]);
    assert_eq!(scene.marches(pisae.0).await, [], "nobody is left of them");
    assert_eq!([points(&scene, pisae.0).await, points(&scene, ostia.0).await], [0, 0], "no glory without a victory");
    assert_eq!(in_camp(&scene, capua.1).await, (1, 16), "the city lost, and those who did not fight are still there");
    scene.audit().await;
}

/// The attacker joins the alliance of the city in the middle of the siege.
#[tokio::test(flavor = "multi_thread")]
async fn nobody_fights_against_himself() {
    let mut scene = Scene::new().await;
    let all = allies(&mut scene).await;
    let Allies { roma, capua, .. } = all;
    let battle = siege(&mut scene, &all, &[16]).await;
    scene.society(capua.0, SocietyRequest::Invite { to: roma.0 }).await.unwrap();
    let proposal = scene.number("select max(id) from proposals").await;
    scene.society(roma.0, SocietyRequest::Answer { proposal, accept: true }).await.unwrap();
    let id = scene.help(roma, capua.1, 2, &[16]).await;
    scene.after(HOUR).await;
    assert_eq!(scene.number(&format!("select state::bigint from marches where id = {id}")).await, 7);
    assert_eq!(called(&scene, battle).await.len(), 0);
    scene.audit().await;
}

#[derive(Clone, Copy, Debug)]
enum Goodbye {
    Leave,
    Removed,
    Dissolved,
}

async fn part(scene: &Scene, all: &Allies, how: Goodbye) {
    let Allies { capua, ostia, pisae, .. } = all;
    match how {
        Goodbye::Leave => scene.society(ostia.0, SocietyRequest::LeaveAlliance).await.unwrap(),
        Goodbye::Removed => {
            scene.society(capua.0, SocietyRequest::RemoveMember { account: ostia.0 }).await.unwrap();
        }
        Goodbye::Dissolved => {
            for account in [pisae.0, capua.0, ostia.0] {
                scene.society(account, SocietyRequest::LeaveAlliance).await.unwrap();
            }
            assert_eq!(scene.number("select count(*) from alliances").await, 0);
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn without_the_alliance_they_go_home() {
    for how in [Goodbye::Leave, Goodbye::Removed, Goodbye::Dissolved] {
        let mut scene = Scene::new().await;
        let all = allies(&mut scene).await;
        let Allies { capua, ostia, .. } = all;
        let camped = scene.help(ostia, capua.1, 1, &[16]).await;
        scene.after(WAY).await;
        let marching = scene.help(ostia, capua.1, 2, &[15]).await;
        scene.after(5 * MINUTE).await;
        let leaving = scene.reinforce(ostia, capua.1, &[3]).await.unwrap();
        scene.outgoing();
        part(&scene, &all, how).await;
        let mut told = scene.notices();
        told.retain(|(_, notice)| matches!(notice, Notice::HelpLeft { .. }));
        let left = |account, march, soldiers| {
            let (from, city, reason) = (ostia.1, capua.1, HelpEnd::NoAlliance);
            (account, Notice::HelpLeft { march, from, city, soldiers, reason })
        };
        let expected = [
            left(ostia.0, camped, 16),
            left(capua.0, camped, 16),
            left(ostia.0, marching, 15),
            left(capua.0, marching, 15),
            left(ostia.0, leaving, 0),
        ];
        assert_eq!(told, expected, "{how:?}");
        assert_eq!(march(&scene, ostia.0, camped).await.arrives, scene.now + WAY * 1000);
        assert_eq!(march(&scene, ostia.0, marching).await.arrives, scene.now + 5 * MINUTE * 1000);
        assert_eq!((in_camp(&scene, capua.1).await, scene.marches(capua.0).await), ((0, 0), vec![]));
        scene.audit().await;
        // the third legion leaves the city and turns around
        scene.leave(ostia.1, &[14]).await;
        assert_eq!(scene.come_home(ostia.1).await, [(3, 14)]);
        assert_eq!(scene.reinforce(ostia, capua.1, &[3]).await, Err(RequestError::NotAllied));
        scene.after(WAY).await;
        assert_eq!(scene.come_home(ostia.1).await, [(2, 15), (1, 16)]);
        scene.check_peace().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn without_the_alliance_they_finish_the_battle() {
    for how in [Goodbye::Leave, Goodbye::Removed, Goodbye::Dissolved] {
        let mut scene = Scene::new().await;
        let all = allies(&mut scene).await;
        let Allies { roma, capua, ostia, .. } = all;
        let id = scene.help(ostia, capua.1, 1, &[16, 16]).await;
        scene.after(WAY).await;
        let battle = siege(&mut scene, &all, &[16]).await;
        part(&scene, &all, how).await;
        assert_eq!(state(&scene, ostia.0, id).await, (MarchState::Fighting(battle), 32), "{how:?}");
        scene.audit().await;
        scene.decide_with(battle, FACTION_CITY, &[(0, 0)], &[(0, 0), (1, 11)]).await;
        scene.outgoing();
        scene.finish(battle, &[]).await;
        let left =
            Notice::HelpLeft { march: id, from: ostia.1, city: capua.1, soldiers: 11, reason: HelpEnd::NoAlliance };
        let notices = scene.notices();
        assert!(notices.contains(&(ostia.0, left.clone())) && notices.contains(&(capua.0, left)));
        assert_eq!(state(&scene, ostia.0, id).await, (MarchState::Returning, 11));
        assert_eq!(points(&scene, ostia.0).await, 30, "he helped");
        assert_eq!(in_camp(&scene, capua.1).await, (0, 0));
        scene.after(WAY).await;
        assert_eq!(scene.come_home(ostia.1).await, [(1, 0), (2, 11)]);
        scene.come_home(roma.1).await;
        scene.check_peace().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn whoever_helps_is_attacked_himself() {
    let mut scene = Scene::new().await;
    let all = allies(&mut scene).await;
    let Allies { roma, capua, ostia, pisae } = all;
    let id = scene.help(ostia, capua.1, 1, &[16]).await;
    scene.after(WAY).await;
    scene.march(roma, ostia.1, &[16, 16], None).await;
    until_the_siege(&mut scene, 0).await;
    let battle = scene.battle().await;
    // his legions are away, and his city defends itself with what it has
    assert_eq!(called(&scene, battle).await.len(), 0);
    assert_eq!(state(&scene, ostia.0, id).await, (MarchState::Camped, 16));
    assert_eq!(scene.reinforce(ostia, capua.1, &[2]).await, Err(RequestError::Besieged));
    // the others help him, also the one whom he helps
    let help = scene.help(capua, ostia.1, 1, &[16]).await;
    assert!(scene.reinforce(pisae, ostia.1, &[1]).await.is_ok());
    scene.after(WAY).await;
    assert_eq!(state(&scene, capua.0, help).await, (MarchState::Fighting(battle), 16));
    // he calls them back: they are at the gates while the siege goes on, and enter when the city is free
    scene.recall(ostia.0, id).await.unwrap();
    scene.leave(pisae.1, &[0]).await;
    scene.after(WAY).await;
    scene.decide_with(battle, FACTION_ATTACKER, &[(0, 10), (1, 10)], &[(0, 3)]).await;
    scene.finish(battle, &[]).await;
    assert_eq!(scene.come_home(ostia.1).await, [(1, 16)]);
    assert_eq!(state(&scene, capua.0, help).await, (MarchState::Camped, 3));
    scene.audit().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_battle_that_is_given_up_costs_nobody() {
    let mut scene = Scene::new().await;
    let all = allies(&mut scene).await;
    let Allies { capua, ostia, .. } = all;
    let id = scene.help(ostia, capua.1, 1, &[16, 12]).await;
    scene.after(WAY).await;
    let battle = siege(&mut scene, &all, &[16]).await;
    scene.decide_with(battle, FACTION_CITY, &[(0, 0)], &[(0, 1), (1, 0)]).await;
    scene.outgoing();
    // the simulation never says that it is over
    scene.after(3 * HOUR).await;
    assert_eq!(scene.number("select count(*) from battles where state = 2").await, 1);
    assert_eq!(state(&scene, ostia.0, id).await, (MarchState::Camped, 28));
    assert_eq!(in_camp(&scene, capua.1).await, (2, 28));
    assert!(!scene.notices().iter().any(|(_, notice)| matches!(notice, Notice::HelpFought { .. })));
    assert_eq!(points(&scene, ostia.0).await, 0);
    let seen = scene.battles().await.remove(0);
    assert_eq!((seen.helpers[0].losses, seen.outcome.unwrap().ally_losses), (0, 0));
    scene.audit().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn whoever_attacks_hears_how_many_there_are() {
    let mut scene = Scene::new().await;
    let all = allies(&mut scene).await;
    let Allies { roma, capua, ostia, pisae } = all;
    let id = scene.march(roma, capua.1, &[16], None).await;
    let first = scene.help(ostia, capua.1, 1, &[16]).await;
    scene.help(pisae, capua.1, 1, &[12]).await;
    let told = |scene: &mut Scene| -> Vec<i32> {
        let changes = scene.notices().into_iter().filter_map(|(account, notice)| match notice {
            Notice::GarrisonChanged { march, city, allied_soldiers } => {
                assert_eq!((account, march, city), (roma.0, id, capua.1));
                Some(allied_soldiers)
            }
            _ => None,
        });
        changes.collect()
    };
    assert_eq!(told(&mut scene), [], "nobody is there yet");
    scene.after(WAY).await;
    assert_eq!(told(&mut scene), [16, 28]);
    scene.recall(ostia.0, first).await.unwrap();
    assert_eq!(told(&mut scene), [12]);
    until_the_siege(&mut scene, 0).await;
    scene.audit().await;
    assert_eq!(told(&mut scene), []);
    // who is fighting sees them
    scene.help(ostia, capua.1, 2, &[16]).await;
    scene.after(WAY).await;
    assert_eq!(told(&mut scene), []);
}

/// The points of a defence are fewer each time, also for those who help.
#[tokio::test(flavor = "multi_thread")]
async fn friends_cannot_win_a_season_with_each_other() {
    let mut scene = Scene::new().await;
    let all = allies(&mut scene).await;
    let Allies { roma, capua, ostia, .. } = all;
    // two armies of the same governor are one deed
    scene.help(ostia, capua.1, 1, &[16]).await;
    scene.help(ostia, capua.1, 2, &[16]).await;
    scene.after(WAY).await;
    let mut expected = Vec::new();
    for (own, helped) in [(60, 30), (90, 45), (105, 53)] {
        scene.march(roma, capua.1, &[16], None).await;
        let mut hours = 0;
        while scene.number("select count(*) from battles where state < 2").await == 0 {
            scene.after(HOUR).await;
            hours += 1;
            assert!(hours < 30);
        }
        let battle = scene.battle().await;
        scene.decide_with(battle, FACTION_CITY, &[(0, 8)], &[(0, 16), (1, 16)]).await;
        scene.finish(battle, &[]).await;
        scene.execute("update cities set shield_until = null").await;
        scene.after(HOUR).await;
        scene.come_home(roma.1).await;
        assert_eq!((points(&scene, capua.0).await, points(&scene, ostia.0).await), (own, helped));
        expected.push((own, helped));
    }
    // the ranking that everybody sees has them
    let mut unit = scene.unit().await;
    goals::handle_request(&mut unit, ostia.0, GoalRequest::Rankings).await.unwrap().unwrap();
    unit.commit().await.unwrap();
    let is_mine = |outgoing: &Outgoing| matches!(outgoing, Outgoing::Private(account, WorldUpdate::Goals(GoalUpdate::Ranking { ranking: Ranking::War, value: 53, place: 2, .. })) if *account == ostia.0);
    assert!(scene.outgoing().iter().any(is_mine));
}

/// A realm from before, in the middle of a siege. Its governor gets help.
#[tokio::test(flavor = "multi_thread")]
async fn a_database_of_before() {
    let database = TestDatabase::create().await;
    let mut client = database.client().await;
    db::migrate_until(&mut client, "0006_absence").await.unwrap();
    client
        .batch_execute(
            "insert into accounts (public_key, name, name_key)
                 values ('\\x01', 'Lucius', 'lucius'), ('\\x02', 'Marcus', 'marcus'), ('\\x03', 'Aulus', 'aulus');
             insert into slots (id, name, x, y, map, seed, produces, coastal) values
                 (1, 'Roma', 200, 500, 'a.map', 1, '{1}', false), (2, 'Capua', 700, 500, 'a.map', 2, '{2}', false),
                 (3, 'Ostia', 700, 300, 'a.map', 3, '{3}', false);
             insert into cities (slot, owner, name, population) values
                 (1, 1, 'Roma', 3000), (2, 2, 'Capua', 2000), (3, 3, 'Ostia', 2000);
             insert into stages (kind, id, city) values (0, 1, 1), (0, 2, 2), (0, 3, 3), (1, 77, 2);
             insert into marches (owner, origin, target, state, journey, departed, arrives, due) values
                 (1, 1, 2, 3, 3600000, 1699959600000, 1699963200000, null),
                 (1, 1, 2, 1, 3600000, 1699963200000, 1699966800000, 1699966800000);
             insert into legions (ref, march, slot, formation, state, figure_type, departed, alive, max, morale, training)
                 values (nextval('refs'), 1, 0, 1, 1, 11, 16, 16, 16, 80, 1),
                        (nextval('refs'), 2, 0, 2, 1, 11, 16, 16, 16, 80, 1);
             insert into battles (id, march, city, origin, attacker, defender, started, ends, look_at)
                 values (77, 1, 2, 1, 1, 2, 1699963200000, 1699964400000, 1699965300000);
             update cities set battle = 77 where id = 2;",
        )
        .await
        .unwrap();
    drop(client);
    // the new server comes, twice
    drop(database.empire().await);
    let mut scene = Scene::on(database).await;
    scene.audit().await;
    let seen = scene.battles().await;
    assert_eq!((seen.len(), seen[0].id, seen[0].helpers.len()), (1, 77, 0));
    scene.ally(&[2, 3]).await;
    // so close that it arrives before the end
    scene.execute("update slots set y = 460 where id = 3").await;
    let id = scene.help((3, 3), 2, 1, &[16]).await;
    scene.after(5 * MINUTE).await;
    assert_eq!(state(&scene, 3, id).await, (MarchState::Fighting(77), 16));
    assert_eq!(called(&scene, 77).await, [[0, 11, 16, 16, 80, 1, 3, 1]]);
    scene.decide_with(77, FACTION_CITY, &[(0, 0)], &[(0, 12)]).await;
    scene.finish(77, &[]).await;
    assert_eq!(state(&scene, 3, id).await, (MarchState::Camped, 12));
    assert_eq!(scene.number("select alive::bigint from legions where march = 1").await, 0);
    scene.audit().await;
}

/// Two cities of the same player are no allies, and an army that finds nobody to help comes back.
#[tokio::test(flavor = "multi_thread")]
async fn the_city_is_not_there_any_more() {
    let mut scene = Scene::new().await;
    let Allies { capua, ostia, .. } = allies(&mut scene).await;
    let unit = scene.unit().await;
    let second = add_city(&unit, ostia.0, "Second", (600, 300)).await.unwrap();
    unit.commit().await.unwrap();
    assert_eq!(scene.reinforce(ostia, second, &[1]).await, Err(RequestError::Invalid));
    let id = scene.help(ostia, capua.1, 1, &[16]).await;
    let sql = format!("delete from stages where id = {0}; delete from cities where id = {0}", capua.1);
    scene.execute(&sql).await;
    scene.after(WAY).await;
    let home: Millis = scene.now + WAY * 1000;
    let seen = march(&scene, ostia.0, id).await;
    assert_eq!((seen.state, seen.arrives), (MarchState::Returning, home));
    scene.after(WAY).await;
    assert_eq!(scene.come_home(ostia.1).await, [(1, 16)]);
    scene.check_peace().await;
}
