use super::scene::{brief, reference, DAY, HOUR, MINUTE};
use super::{Governor, Scene};
use crate::empire::Outgoing;
use crate::{economy, war};
use claudius_protocol::kinds::*;
use claudius_protocol::{
    ref_args, BattleId, BattleOutcome, ClientMessage, March, MarchState, MissedKind, Notice, RequestError, Resource,
    Side, SimEvent, StreamKey, WorldUpdate,
};

const WHEAT: u8 = 1;
const IRON: u8 = 10;

/// The army of the first city is in front of the second one at 19:00, and the battle begins.
async fn siege(scene: &mut Scene, soldiers: &[i32], demand: Option<Resource>) -> (Governor, Governor, BattleId) {
    let (roma, capua) = scene.two_cities().await;
    let battle = attack(scene, roma, capua, soldiers, demand).await;
    (roma, capua, battle)
}

async fn attack(
    scene: &mut Scene,
    from: Governor,
    to: Governor,
    soldiers: &[i32],
    demand: Option<Resource>,
) -> BattleId {
    scene.march(from, to.1, soldiers, demand).await;
    for _ in 0..30 {
        scene.after(HOUR).await;
        if scene.number(&format!("select count(*) from battles where state < 2 and city = {}", to.1)).await == 1 {
            return scene.battle().await;
        }
    }
    panic!("the siege does not begin");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_battle_is_prepared() {
    let mut scene = Scene::new().await;
    let (roma, capua, battle) = siege(&mut scene, &[16, 0, 12], None).await;
    let inputs = scene.inbox(StreamKey::Battle(battle)).await;
    assert!(inputs.iter().all(|input| reference(input) == battle));
    let expected = [
        (SYS_BATTLE_BEGIN, vec![24_000, 20, CONTROL_AI, CONTROL_AI]),
        (SYS_BATTLE_ADD_LEGION, vec![0, 11, 16, 16, 80, 1]),
        (SYS_BATTLE_ADD_LEGION, vec![2, 13, 12, 16, 80, 1]),
    ];
    assert_eq!(brief(&inputs), expected);
    let notices = scene.notices();
    let started = Notice::SiegeStarted { battle, city: capua.1 };
    assert_eq!(notices[1..], [(capua.0, started.clone()), (roma.0, started)]);
    let seen = &scene.battles().await[0];
    assert_eq!((seen.attacker, seen.defender, seen.city), (roma.0, capua.0, capua.1));
    assert_eq!((seen.ends - seen.started, &seen.outcome), (1_200_000, &None));

    let stranger = scene.city("Ostia", (1, 1)).await;
    let unit = scene.unit().await;
    let mut factions = Vec::new();
    for account in [roma.0, capua.0, stranger.0] {
        factions.push(war::faction_of(&unit, battle, account).await.unwrap());
    }
    assert_eq!(factions, [Some(FACTION_ATTACKER), Some(FACTION_CITY), None]);
    assert_eq!(war::faction_of(&unit, 99, roma.0).await.unwrap(), None);
    drop(unit);
    assert_eq!(scene.recall(roma.0, 1).await, Err(RequestError::Refused));
    assert_eq!(scene.send(capua, roma.1, &[1], None).await, Err(RequestError::Besieged));
    scene.audit().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_winner_takes_the_loot_and_a_tribute() {
    let mut scene = Scene::new().await;
    let (roma, capua, battle) = siege(&mut scene, &[16, 16, 16], Some(WHEAT)).await;
    scene.inbox(StreamKey::Battle(battle)).await;
    scene.decide(battle, FACTION_ATTACKER, &[(0, 10), (1, 0)]).await;
    // the tribute is the prize
    let inputs = scene.inbox(StreamKey::Battle(battle)).await;
    assert_eq!(brief(&inputs), [(SYS_BATTLE_FINISH, vec![5, 2])]);
    scene.outgoing();
    scene.finish(battle, &[(0, 300), (1, 7), (6, 2)]).await;

    let outcome = BattleOutcome {
        attacker_won: true,
        reason: 3,
        attacker_losses: 22,
        defender_losses: 7,
        ally_losses: 0,
        buildings_destroyed: 4,
        loot: vec![(0, 300), (1, 7), (6, 2)],
    };
    let outgoing = scene.outgoing();
    let over = Notice::BattleOver { battle, city: capua.1, outcome: outcome.clone() };
    for account in [roma.0, capua.0] {
        assert!(outgoing.contains(&Outgoing::Notice(account, over.clone())));
    }
    // nobody was connected: each one will hear it from his side. (kind, account, city, soldiers, denarii)
    let sql = "select kind, account, city, quantity, denarii from missed where battle = $1 order by kind";
    let rows = scene.client.query(sql, &[&battle]).await.unwrap();
    let missed: Vec<(i16, i64, i64, i64, i64)> =
        rows.iter().map(|row| (row.get(0), row.get(1), row.get(2), row.get(3), row.get(4))).collect();
    let (won, lost) = (MissedKind::AttackWon as i16, MissedKind::DefenceLost as i16);
    assert_eq!(missed, [(won, roma.0, capua.1, 22, 300), (lost, capua.0, roma.1, 7, 300)]);
    let tributes: Vec<_> = outgoing
        .iter()
        .filter_map(|outgoing| match outgoing {
            Outgoing::World(WorldUpdate::Tribute(tribute)) => Some((tribute.from, tribute.to, tribute.resource)),
            _ => None,
        })
        .collect();
    assert_eq!(tributes, [(capua.1, roma.1, WHEAT)]);
    assert_eq!(scene.battles().await[0].outcome, Some(outcome));
    assert_eq!(scene.shield(capua.1).await, Some(2 * DAY));
    // the denarii are there at once, and the dead legion can be filled again
    let inputs = scene.inbox(StreamKey::City(roma.1)).await;
    assert_eq!(brief(&inputs), [(SYS_TREASURY_CREDIT, vec![300]), (SYS_LEGION_RETURN, vec![2, 0, 60])]);
    let dead = [inputs[1].args[0], inputs[1].args[1], 2, 0];
    scene.event(StreamKey::City(roma.1), EVT_LEGION_HOME, &dead).await;
    let seen = scene.only_march(roma.0).await;
    // the third legion was not in the report: nothing happened to it
    assert_eq!((seen.state, seen.soldiers, seen.arrives), (MarchState::Returning, 26, scene.now + 3_600_000));
    assert_eq!(scene.marches(capua.0).await, []);
    scene.after(HOUR).await;
    assert_eq!(scene.come_home(roma.1).await, [(1, 10), (3, 16)]);
    scene.check_peace().await;
    scene.after(DAY).await;
    assert_eq!(scene.battles().await, [], "old news");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_repelled_army_leaves_nothing_but_a_shield() {
    let mut scene = Scene::new().await;
    let (roma, capua, battle) = siege(&mut scene, &[16, 16], Some(WHEAT)).await;
    scene.inbox(StreamKey::Battle(battle)).await;
    scene.decide(battle, FACTION_CITY, &[(0, 0), (1, 0)]).await;
    let inputs = scene.inbox(StreamKey::Battle(battle)).await;
    assert_eq!(brief(&inputs), [(SYS_BATTLE_FINISH, vec![0, 0])]);
    scene.outgoing();
    scene.finish(battle, &[]).await;
    // five minutes for each soldier
    assert_eq!(scene.shield(capua.1).await, Some(32 * 5 * MINUTE));
    assert_eq!(scene.marches(roma.0).await, [], "nobody comes back");
    assert_eq!(scene.number("select count(*) from tributes").await, 0);
    assert_eq!(scene.come_home(roma.1).await, [(1, 0), (2, 0)]);
    scene.check_peace().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_attack_that_was_none_protects_nobody() {
    let mut scene = Scene::new().await;
    let (_, capua, battle) = siege(&mut scene, &[16], None).await;
    scene.decide(battle, FACTION_CITY, &[(0, 16)]).await;
    scene.finish(battle, &[]).await;
    assert_eq!(scene.shield(capua.1).await, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn freedom_is_won_in_battle() {
    let mut scene = Scene::new().await;
    let (roma, capua, battle) = siege(&mut scene, &[16], Some(WHEAT)).await;
    scene.decide(battle, FACTION_ATTACKER, &[(0, 16)]).await;
    scene.finish(battle, &[]).await;
    scene.after(HOUR).await;
    scene.come_home(roma.1).await;
    let sql = "select count(*) from tributes where ended is null";
    assert_eq!(scene.number(sql).await, 1);
    // whoever attacks gives up the shield
    assert!(scene.shield(capua.1).await.is_some());
    let battle = attack(&mut scene, capua, roma, &[16], None).await;
    assert_eq!(scene.shield(capua.1).await, None);
    scene.decide(battle, FACTION_ATTACKER, &[(0, 16)]).await;
    scene.finish(battle, &[]).await;
    assert_eq!(scene.number(sql).await, 0);
}

/// It may have got one after its army left.
#[tokio::test(flavor = "multi_thread")]
async fn whoever_besieges_has_no_shield() {
    let mut scene = Scene::new().await;
    let (roma, capua) = scene.two_cities().await;
    scene.march(roma, capua.1, &[16], None).await;
    let until = scene.now / 1000 + 9 * DAY;
    scene.execute(&format!("update cities set shield_until = to_timestamp({until}) where id = {}", roma.1)).await;
    scene.after(HOUR).await;
    assert!(scene.shield(roma.1).await.is_some());
    scene.after(6 * HOUR).await;
    scene.battle().await;
    assert_eq!(scene.shield(roma.1).await, None);
}

/// Whoever pays is free when it repels its collector, but not from others, and not if nobody won.
#[tokio::test(flavor = "multi_thread")]
async fn freedom_is_won_at_the_own_walls() {
    let mut scene = Scene::new().await;
    let (roma, capua) = scene.two_cities().await;
    let ostia = scene.city("Ostia", (300, 500)).await;
    let mut unit = scene.unit().await;
    economy::start_tribute(&mut unit, capua.1, roma.1, WHEAT).await.unwrap();
    economy::start_tribute(&mut unit, capua.1, ostia.1, IRON).await.unwrap();
    economy::start_tribute(&mut unit, roma.1, capua.1, IRON).await.unwrap();
    unit.commit().await.unwrap();
    let tributes =
        "select coalesce(sum(1::bigint << (collector * 10 + payer)::int), 0)::bigint from tributes where ended is null";
    let sum = |tributes: &[(Governor, Governor)]| -> i64 {
        tributes.iter().map(|(payer, collector)| 1 << (collector.1 * 10 + payer.1)).sum()
    };
    let everything = sum(&[(capua, roma), (capua, ostia), (roma, capua)]);
    assert_eq!(scene.number(tributes).await, everything);

    // the simulation has no winner
    let battle = attack(&mut scene, roma, capua, &[16], None).await;
    scene.finish(battle, &[]).await;
    assert_eq!(scene.number(tributes).await, everything);
    scene.after(HOUR).await;
    scene.come_home(roma.1).await;
    // it is given up
    attack(&mut scene, roma, capua, &[16], None).await;
    scene.after(3 * HOUR).await;
    assert_eq!(scene.number("select count(*) from battles where state < 2").await, 0);
    assert_eq!(scene.number(tributes).await, everything);
    scene.after(HOUR).await;
    scene.come_home(roma.1).await;
    // the city wins
    let battle = attack(&mut scene, roma, capua, &[16], None).await;
    scene.decide(battle, FACTION_CITY, &[(0, 7)]).await;
    assert_eq!(scene.number(tributes).await, everything, "not before the battle is over");
    scene.inbox(StreamKey::City(capua.1)).await;
    scene.finish(battle, &[]).await;
    assert_eq!(scene.number(tributes).await, sum(&[(capua, ostia), (roma, capua)]));
    // the land hears it too
    let inputs = scene.inbox(StreamKey::City(capua.1)).await;
    assert_eq!(inputs.iter().map(|input| input.kind).collect::<Vec<_>>(), [SYS_TRIBUTE]);
}

#[tokio::test(flavor = "multi_thread")]
async fn beating_the_same_city_again_gives_less() {
    let mut scene = Scene::new().await;
    let (roma, capua) = scene.two_cities().await;
    for expected in [[20, 10], [10, 5], [5, 2]] {
        let battle = attack(&mut scene, roma, capua, &[16], None).await;
        scene.inbox(StreamKey::Battle(battle)).await;
        scene.decide(battle, FACTION_ATTACKER, &[(0, 16)]).await;
        let inputs = scene.inbox(StreamKey::Battle(battle)).await;
        assert_eq!(brief(&inputs), [(SYS_BATTLE_FINISH, expected.to_vec())]);
        scene.finish(battle, &[]).await;
        scene.after(HOUR).await;
        scene.come_home(roma.1).await;
        // the shield is not what is tested here
        scene.execute("update cities set shield_until = null").await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shield_stops_who_is_on_the_way() {
    let mut scene = Scene::new().await;
    let (roma, capua) = scene.two_cities().await;
    let ostia = scene.city("Ostia", (300, 500)).await;
    scene.march(roma, capua.1, &[16], None).await;
    scene.march(ostia, capua.1, &[16], None).await;
    scene.after(7 * HOUR).await;
    // the first one to arrive fights first
    let battle = scene.battle().await;
    assert_eq!(scene.battles().await[0].attacker, ostia.0);
    assert_eq!(scene.only_march(roma.0).await.state, MarchState::Waiting);
    scene.decide(battle, FACTION_ATTACKER, &[(0, 16)]).await;
    scene.finish(battle, &[]).await;
    scene.after(1).await;
    assert_eq!(scene.only_march(roma.0).await.state, MarchState::Returning, "two days are too long");
    assert_eq!(scene.send(ostia, capua.1, &[2], None).await, Err(RequestError::Shielded));
    // a repelled attack protects only for some time, and the next one waits
    scene.execute("update cities set shield_until = null").await;
    let nola = scene.city("Nola", (700, 600)).await;
    let battle = attack(&mut scene, nola, capua, &[16], None).await;
    scene.come_home(ostia.1).await;
    scene.march(ostia, capua.1, &[16], None).await;
    scene.decide(battle, FACTION_CITY, &[(0, 0)]).await;
    scene.finish(battle, &[]).await;
    scene.after(80 * MINUTE - 1).await;
    assert_eq!(scene.battles().await.iter().filter(|battle| battle.outcome.is_none()).count(), 0);
    scene.after(1).await;
    scene.battle().await;
    scene.audit().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn two_cities_attack_each_other() {
    let mut scene = Scene::new().await;
    let (roma, capua) = scene.two_cities().await;
    scene.march(roma, capua.1, &[16], None).await;
    scene.march(capua, roma.1, &[16], None).await;
    scene.after(7 * HOUR).await;
    let battles = scene.battles().await;
    assert_eq!(battles.len(), 2);
    for battle in &battles {
        scene.decide(battle.id, FACTION_ATTACKER, &[(0, 9)]).await;
    }
    // one of them goes home while its city is still besieged, by a battle that takes longer than any other
    scene.finish(battles[0].id, &[]).await;
    scene.execute("update battles set look_at = look_at + 200000000 where state < 2").await;
    scene.after(2 * HOUR).await;
    assert_eq!(scene.marches(roma.0).await[0].state, MarchState::Returning);
    // the input waits until the end of the siege, and nobody asks again meanwhile
    let waiting = scene.inbox(StreamKey::City(roma.1)).await;
    assert_eq!(brief(&waiting), [(SYS_LEGION_RETURN, vec![1, 9, 60])]);
    scene.after(DAY).await;
    assert_eq!(scene.inbox(StreamKey::City(roma.1)).await, []);
    scene.finish(battles[1].id, &[]).await;
    let args = [waiting[0].args[0], waiting[0].args[1], 1, 9];
    scene.event(StreamKey::City(roma.1), EVT_LEGION_HOME, &args).await;
    scene.after(HOUR).await;
    assert_eq!(scene.come_home(capua.1).await, [(1, 9)]);
    scene.check_peace().await;
}

/// Those who were walking out of the city or into it when the siege began go on in the battle, which is where the news
/// about them come from.
#[tokio::test(flavor = "multi_thread")]
async fn legions_come_and_go_during_a_siege() {
    let mut scene = Scene::new().await;
    let (roma, capua) = scene.two_cities().await;
    let ostia = scene.city("Ostia", (300, 500)).await;
    scene.march(ostia, roma.1, &[16], None).await;
    let first = scene.march(roma, capua.1, &[12], None).await;
    scene.after(5 * HOUR + 55 * MINUTE).await;
    scene.recall(roma.0, first).await.unwrap();
    scene.after(HOUR).await;
    let [entering] = &scene.inbox(StreamKey::City(roma.1)).await[..] else { panic!("one legion comes home") };
    scene.after(3 * MINUTE).await;
    let second = scene.send(roma, capua.1, &[2, 3], None).await.unwrap();
    let leaving = scene.inbox(StreamKey::City(roma.1)).await;
    scene.after(2 * MINUTE).await;
    let stage = StreamKey::Battle(scene.battle().await);

    let &[low, high, ..] = &entering.args[..] else { panic!("{entering:?}") };
    scene.event(stage, EVT_LEGION_HOME, &[low, high, 1, 12]).await;
    let own = |marches: Vec<March>| marches.into_iter().filter(|march| march.owner == roma.0).collect::<Vec<_>>();
    let ids: Vec<_> = own(scene.marches(roma.0).await).iter().map(|march| march.id).collect();
    assert_eq!(ids, [second], "the first one is over");
    for (input, alive) in leaving.iter().zip([10, 0]) {
        let &[low, high, formation] = &input.args[..] else { panic!("{input:?}") };
        scene.event(stage, EVT_LEGION_DEPARTED, &[low, high, formation, 13, alive, 16, 80, 0]).await;
    }
    let seen = &own(scene.marches(roma.0).await)[0];
    assert_eq!((seen.state, seen.soldiers), (MarchState::Marching, 10));
    assert_eq!(scene.number("select sum(departed - home)::bigint from legions where state = 3").await, 0);
    scene.audit().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_battle_that_does_not_end() {
    let mut scene = Scene::new().await;
    let (roma, capua, battle) = siege(&mut scene, &[16, 14], None).await;
    scene.inbox(StreamKey::Battle(battle)).await;
    let set_ticks = |confirmed: i64| format!("update stages set confirmed_tick = {confirmed} where kind = 1");
    scene.execute(&set_ticks(1000)).await;
    let sql = "insert into snapshots (kind, stage, tick, sim_build, data) values (1, $1, 1000, 'test', '')";
    scene.client.execute(sql, &[&battle]).await.unwrap();
    // slow, but it goes on
    for tick in [9000, 12_000, 19_000] {
        scene.execute(&set_ticks(tick)).await;
        scene.after(15 * MINUTE).await;
        assert_eq!(scene.inbox(StreamKey::Battle(battle)).await, []);
    }
    // from here on it does not
    scene.after(20 * MINUTE).await;
    let inputs = scene.inbox(StreamKey::Battle(battle)).await;
    assert_eq!(brief(&inputs), [(SYS_BATTLE_FINISH, vec![0, 0])]);
    scene.after(40 * MINUTE).await;
    assert_eq!(scene.inbox(StreamKey::Battle(battle)).await, [], "only once");
    scene.audit().await;
    scene.after(30 * MINUTE).await;
    // given up: as if it had never been
    assert_eq!(scene.number("select count(*) from stages where kind = 1").await, 0);
    let outcome = scene.battles().await[0].outcome.clone().unwrap();
    assert_eq!((outcome.attacker_won, outcome.attacker_losses), (false, 0));
    assert_eq!(scene.shield(capua.1).await, None);
    scene.after(HOUR).await;
    assert_eq!(scene.come_home(roma.1).await, [(1, 16), (2, 14)]);
    scene.check_peace().await;
}

/// `EVT_BATTLE_ENDED` never came: the input that begins the battle broke the simulation.
/// The patience that was lost before a battle could begin is not missing when it is decided.
#[tokio::test(flavor = "multi_thread")]
async fn a_battle_that_begins_late() {
    begin_late(false).await;
    begin_late(true).await;
}

async fn begin_late(is_fast: bool) {
    let mut scene = Scene::new().await;
    let (roma, _, battle) = siege(&mut scene, &[16], None).await;
    let looks = "select looks::bigint from battles";
    // twenty minutes of battle, and fifteen for each look
    scene.after(85 * MINUTE).await;
    assert_eq!(scene.number(looks).await, 4);
    let sql = "insert into snapshots (kind, stage, tick, sim_build, data) values (1, $1, 1000, 'test', '')";
    scene.client.execute(sql, &[&battle]).await.unwrap();
    // it goes on, and then it takes too long. Or it has already taken too long when somebody looks for the first time
    for ticks in if is_fast { vec![30_000] } else { vec![5000, 30_000] } {
        scene.execute(&format!("update stages set confirmed_tick = {ticks} where kind = 1")).await;
        scene.after(15 * MINUTE).await;
        assert_eq!(scene.number(looks).await, i64::from(ticks == 30_000));
    }
    scene.decide(battle, FACTION_ATTACKER, &[(0, 16)]).await;
    // the order to finish gets lost, and comes again
    for _ in 0..2 {
        let inputs = scene.inbox(StreamKey::Battle(battle)).await;
        assert_eq!(brief(&inputs).last(), Some(&(SYS_BATTLE_FINISH, vec![20, 10])));
        scene.after(16 * MINUTE).await;
    }
    scene.finish(battle, &[(1, 7)]).await;
    assert!(scene.battles().await[0].outcome.as_ref().unwrap().attacker_won);
    scene.after(HOUR).await;
    assert_eq!(scene.come_home(roma.1).await, [(1, 16)]);
    scene.check_peace().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_battle_without_a_winner() {
    let mut scene = Scene::new().await;
    let (roma, _, battle) = siege(&mut scene, &[16], Some(WHEAT)).await;
    scene.finish(battle, &[]).await;
    assert_eq!(scene.number("select count(*) from tributes").await, 0);
    scene.after(HOUR).await;
    assert_eq!(scene.come_home(roma.1).await, [(1, 16)]);
    scene.check_peace().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn old_events_change_nothing() {
    let mut scene = Scene::new().await;
    let (roma, capua, battle) = siege(&mut scene, &[16, 16], None).await;
    scene.decide(battle, FACTION_ATTACKER, &[(0, 10), (1, 9)]).await;
    scene.inbox(StreamKey::Battle(battle)).await;
    scene.outgoing();
    scene.decide(battle, FACTION_CITY, &[(0, 0), (1, 0)]).await;
    assert_eq!(scene.inbox(StreamKey::Battle(battle)).await, []);
    scene.finish(battle, &[(1, 5), (1, 500)]).await;
    let before = scene.battles().await;
    scene.outgoing();
    scene.finish(battle, &[(2, 5)]).await;
    scene.decide(battle, FACTION_CITY, &[(0, 0)]).await;
    assert_eq!(scene.outgoing(), []);
    assert_eq!(scene.battles().await, before);
    assert_eq!(before[0].outcome.as_ref().unwrap().loot, [(1, 5)]);
    let [low, high] = ref_args(12345);
    scene.event(StreamKey::City(capua.1), EVT_LEGION_HOME, &[low, high, 1, 16]).await;
    scene.event(StreamKey::City(capua.1), EVT_LEGION_DEPARTED, &[low, high, 1, 13, 16, 16, 80, 0]).await;
    assert_eq!(scene.outgoing(), []);
    scene.after(HOUR).await;
    assert_eq!(scene.come_home(roma.1).await, [(1, 10), (2, 9)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_server_was_stopped_for_ten_hours() {
    let mut scene = Scene::new().await;
    let (roma, capua, battle) = siege(&mut scene, &[16], None).await;
    let ostia = scene.city("Ostia", (700, 100)).await;
    let nola = scene.city("Nola", (700, 900)).await;
    scene.march(ostia, nola.1, &[16], None).await;
    scene.march(nola, ostia.1, &[16], None).await;
    let ends = scene.battles().await[0].ends;
    scene.outgoing();
    // from 19:00 to 05:00
    scene.stopped(10 * HOUR).await;
    assert_eq!(scene.battles().await[0].ends, ends + 10 * HOUR * 1000);
    assert_eq!(scene.inbox(StreamKey::Battle(battle)).await.len(), 2, "nobody thinks that the battle hangs");
    // they arrive now, and wait for the next evening
    let states: Vec<_> = scene.marches(nola.0).await.iter().map(|march| march.state).collect();
    assert_eq!(states, [MarchState::Waiting, MarchState::Waiting], "their own and the one that they see");
    let told = scene.notices().iter().filter(|(_, notice)| matches!(notice, Notice::ArmyApproaching { .. })).count();
    assert_eq!(told, 2);
    scene.after(14 * HOUR).await;
    assert_eq!(scene.battles().await.len(), 3);
    assert_eq!(scene.only_march(roma.0).await.to, capua.1);
    scene.audit().await;
}

/// The orders of a city, already paid for: resource and what is left of them.
async fn orders(scene: &Scene) -> Vec<(i16, i32)> {
    let sql = "select resource, remaining from orders where is_open order by id";
    scene.client.query(sql, &[]).await.unwrap().iter().map(|row| (row.get(0), row.get(1))).collect()
}

/// Forty loads of iron for sale and five hundred denarii for ten of oil.
async fn trade(scene: &mut Scene, (account, city): Governor) {
    for (side, resource, quantity, unit_price) in [(Side::Sell, 10, 40, 60), (Side::Buy, 17, 10, 50)] {
        let order = ClientMessage::PlaceOrder { request: 1, city, side, resource, quantity, unit_price };
        let mut unit = scene.unit().await;
        economy::handle_request(&mut unit, account, &order).await.unwrap().unwrap();
        unit.commit().await.unwrap();
        let [input] = &scene.inbox(StreamKey::City(city)).await[..] else { panic!("one input for each order") };
        let (kind, args) = match (input.kind, &input.args[..]) {
            (SYS_EXPORT, &[low, high, resource, loads, ..]) => (EVT_EXPORTED, vec![low, high, resource, loads, loads]),
            (SYS_TREASURY_DEBIT, &[low, high, denarii]) => (EVT_TREASURY_DEBITED, vec![low, high, denarii, denarii]),
            other => panic!("{other:?}"),
        };
        let mut unit = scene.unit().await;
        economy::on_event(&mut unit, city, &SimEvent { tick: 1, seq: 0, kind, args }).await.unwrap();
        unit.commit().await.unwrap();
    }
    assert_eq!(orders(scene).await, [(10, 40), (17, 10)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_market_is_no_hiding_place() {
    for (winner, left) in [(FACTION_ATTACKER, [(10, 32), (17, 9)]), (FACTION_CITY, [(10, 40), (17, 10)])] {
        let mut scene = Scene::new().await;
        let (roma, capua) = scene.two_cities().await;
        trade(&mut scene, capua).await;
        let battle = attack(&mut scene, roma, capua, &[16], None).await;
        scene.decide(battle, winner, &[(0, 16)]).await;
        scene.finish(battle, &[]).await;
        assert_eq!(orders(&scene).await, left);
        let mut taken = brief(&scene.inbox(StreamKey::City(roma.1)).await);
        taken.retain(|(kind, _)| *kind == SYS_TREASURY_CREDIT);
        let loads = scene.number("select coalesce(sum(quantity), 0) from shipments").await;
        match winner {
            FACTION_ATTACKER => assert_eq!((taken, loads), (vec![(SYS_TREASURY_CREDIT, vec![50])], 8)),
            _ => assert_eq!((taken, loads), (vec![], 0)),
        }
        let books = economy::audit(&mut scene.database.client().await).await.unwrap();
        assert_eq!(books.problems, [""; 0]);
    }
}
