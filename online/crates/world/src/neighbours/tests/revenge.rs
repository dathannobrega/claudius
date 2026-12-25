//! Whoever beats a neighbour may be besieged by it.

use super::*;
use crate::neighbours::RevengeConfig;
use claudius_protocol::{Battle, March, MarchId};

const MINUTE: i64 = 60;
const DAY: i64 = 24 * HOUR;

fn rules() -> &'static RevengeConfig {
    &config().revenge
}

fn hours(time: std::time::Duration) -> i64 {
    time.as_secs() as i64 / HOUR
}

/// An empire with neighbours of all the strengths, and a player who had something to do with them. His hours are from 19:00 to 23:00.
async fn scene() -> (Scene, Governor) {
    let mut scene = Scene::new(100).await;
    let governor = scene.player(45).await;
    scene.settle().await;
    (scene, governor)
}

async fn neighbour(scene: &Scene, strength: i16) -> CityId {
    scene.number(&format!("select min(id) from cities where neighbour = {strength}")).await
}

impl Scene {
    async fn revenge(&self, from: CityId, to: CityId) -> Option<MarchId> {
        let mut unit = self.unit().await;
        let march = war::send_revenge(&mut unit, from, to).await.unwrap();
        unit.commit().await.unwrap();
        march
    }

    async fn marches(&self, account: AccountId) -> Vec<March> {
        let march = |update| match update {
            WorldUpdate::March(march) => Some(march),
            _ => None,
        };
        war::snapshot(&self.unit().await, account).await.unwrap().into_iter().filter_map(march).collect()
    }

    async fn battle(&self) -> Option<Battle> {
        let battle = |update| match update {
            WorldUpdate::Battle(battle) if battle.outcome.is_none() => Some(battle),
            _ => None,
        };
        war::snapshot(&self.unit().await, 0).await.unwrap().into_iter().find_map(battle)
    }

    /// The simulation ends the battle, with so many attackers alive in each legion.
    async fn resolve(&mut self, battle: BattleId, winner: u8, alive: &[i32]) {
        let stage = StreamKey::Battle(battle);
        let [low, high] = ref_args(battle);
        self.event(stage, EVT_BATTLE_LEGION, &[low, high, 1, 5, 13, 16, 9, 50]).await;
        for (slot, alive) in (0..).zip(alive) {
            let sql = format!(
                "select l.departed::bigint from legions l join battles b on b.march = l.march
                               where b.id = {battle} and l.slot = {slot}"
            );
            let came = self.number(&sql).await as i32;
            self.event(stage, EVT_BATTLE_LEGION, &[low, high, 2, slot, 13, came, *alive, 40]).await;
        }
        self.event(stage, EVT_BATTLE_ENDED, &[low, high, winner.into(), 0, 7, 700]).await;
        let finish = self.inbox(stage).await.pop().unwrap();
        assert_eq!((finish.kind, &finish.args[2..]), (SYS_BATTLE_FINISH, &[0, 0][..]), "they take nothing");
        self.event(stage, EVT_BATTLE_FINISHED, &[low, high]).await;
        self.client.execute("update cities set battle = null where battle = $1", &[&battle]).await.unwrap();
        self.client.execute("delete from stages where kind = 1 and id = $1", &[&battle]).await.unwrap();
    }

    async fn shield(&self, city: CityId) -> Option<Millis> {
        self.unit().await.city(city).await.unwrap().unwrap().shield_until.filter(|until| *until > self.now)
    }

    fn notices(&mut self) -> Vec<(AccountId, Notice)> {
        let notice = |outgoing| match outgoing {
            Outgoing::Notice(account, notice) => Some((account, notice)),
            _ => None,
        };
        self.outgoing().into_iter().filter_map(notice).collect()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_city_that_resists_gets_a_prize() {
    let (mut scene, governor) = scene().await;
    let from = neighbour(&scene, 2).await;
    let march = scene.revenge(from, governor.1).await.unwrap();
    let begun = scene.now;
    let opening = scene.number("select arrives from marches").await;
    let wait = (opening - begun) / 1000;
    assert!((hours(rules().delay) * HOUR..(hours(rules().delay) + 20) * HOUR).contains(&wait), "in {wait} seconds");

    // nobody knows, until some hours before
    scene.outgoing();
    scene.after(wait - 4 * HOUR - MINUTE, 300).await;
    assert_eq!(scene.marches(governor.0).await, []);
    assert_eq!(scene.notices(), []);
    scene.after(2 * MINUTE, MINUTE).await;
    let [coming] = &scene.marches(governor.0).await[..] else { panic!("nobody comes") };
    assert_eq!((coming.id, coming.from, coming.to, coming.soldiers), (march, from, governor.1, 28));
    assert_eq!((coming.arrives, coming.mission, coming.state), (opening, Mission::Siege, MarchState::Marching));
    assert!(matches!(scene.notices()[..], [(account, Notice::ArmyApproaching { arrives, soldiers: 28, .. })]
        if account == governor.0 && arrives == opening));
    scene.check().await;
    // whoever sees it cannot send it away
    let recall = ClientMessage::RecallMarch { request: 1, march };
    assert_eq!(scene.request(governor.0, recall).await, Err(RequestError::NotFound));

    scene.after(4 * HOUR, 60).await;
    let battle = scene.battle().await.expect("a battle in the hours of the city");
    assert_eq!((battle.city, battle.march, battle.defender), (governor.1, march, governor.0));
    assert_eq!(battle.ends - battle.started, 300_000, "a short one");
    let inputs = scene.inbox(StreamKey::Battle(battle.id)).await;
    let told: Vec<_> = inputs.iter().map(|input| (input.kind, &input.args[2..])).collect();
    let expected = [
        (SYS_BATTLE_BEGIN, &[6000, 3, CONTROL_AI, CONTROL_AI][..]),
        (SYS_BATTLE_ADD_LEGION, &[0, 13, 14, 16, 70, 0][..]),
        (SYS_BATTLE_ADD_LEGION, &[1, 11, 14, 16, 70, 0][..]),
    ];
    assert_eq!(told, expected);
    let faction = war::faction_of(&scene.unit().await, battle.id, governor.0).await.unwrap();
    assert_eq!(faction, Some(FACTION_CITY), "he may command his legions");
    scene.check().await;

    // 21 of 28 fell
    scene.outgoing();
    scene.resolve(battle.id, FACTION_CITY, &[7, 0]).await;
    let prize = 10_000 * 25 / 100 * 21 / 28;
    let notices: Vec<_> = scene.notices().into_iter().filter(|(account, _)| *account == governor.0).collect();
    assert!(matches!(&notices[0].1, Notice::BattleOver { outcome, .. }
        if !outcome.attacker_won && outcome.attacker_losses == 21 && outcome.loot.is_empty()));
    assert_eq!(notices[1].1, Notice::Prize { battle: battle.id, city: governor.1, denarii: prize });
    assert_eq!(scene.answer(governor.1).await, i64::from(prize));
    let sql = format!("select denarii from missed where account = {} and battle = {}", governor.0, battle.id);
    assert_eq!(scene.number(&sql).await, i64::from(prize), "if he was not there he reads it later");
    assert_eq!(scene.shield(governor.1).await, None, "nobody hides behind a small siege");
    assert_eq!(scene.number("select has_attacked::int::bigint from cities where id = 1").await, 0);
    assert_eq!(scene.marches(governor.0).await, []);
    assert_eq!(scene.number("select count(*) from marches where state <> 5").await, 0);
    assert_eq!(scene.number("select count(*) from legions where state <> 3").await, 0);
    scene.after(HOUR, 60).await;
    scene.check().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_city_that_falls_loses_nothing_else() {
    let (mut scene, governor) = scene().await;
    let march = scene.revenge(neighbour(&scene, 3).await, governor.1).await.unwrap();
    assert_eq!(scene.number(&format!("select sum(alive)::bigint from legions where march = {march}")).await, 64);
    scene.after(30 * HOUR, 300).await;
    let battle = scene.battle().await.unwrap();
    scene.inbox(StreamKey::Battle(battle.id)).await;
    scene.outgoing();
    scene.resolve(battle.id, FACTION_ATTACKER, &[16, 16, 10, 4]).await;
    let notices = scene.notices();
    assert!(notices.iter().any(|(account, notice)| *account == governor.0
        && matches!(notice, Notice::BattleOver { outcome, .. } if outcome.attacker_won && outcome.loot.is_empty())));
    assert!(!notices.iter().any(|(_, notice)| matches!(notice, Notice::Prize { .. })), "{notices:?}");
    let asked = scene.inbox(StreamKey::City(governor.1)).await;
    assert!(asked.is_empty(), "nothing leaves the city: {asked:?}");
    assert_eq!(scene.shield(governor.1).await, None);
    for table in ["tributes", "shipments", "battle_loot"] {
        assert_eq!(scene.number(&format!("select count(*) from {table}")).await, 0, "{table}");
    }
    assert_eq!(scene.number("select count(*) from marches where state <> 5").await, 0);
    // it won, and that is worth no glory for a city of the server
    assert_eq!(scene.number("select count(*) from standings where ranking = 3 and value > 0").await, 0);
    scene.check().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn who_is_left_in_peace() {
    let mut scene = Scene::new(100).await;
    let (governor, second) = (scene.player(45).await, scene.player(46).await);
    scene.settle().await;
    let (one, other) = (neighbour(&scene, 1).await, neighbour(&scene, 2).await);
    let city = governor.1;
    scene.client.batch_execute("update cities set population = 499, has_attacked = true where id = 1").await.unwrap();
    assert_eq!(scene.revenge(one, city).await, None, "a small city, also if it ever attacked somebody");
    scene.client.batch_execute("update cities set population = 1000 where id = 1").await.unwrap();
    let unit = scene.unit().await;
    war::shield(&unit, city, std::time::Duration::from_secs(600)).await.unwrap();
    unit.commit().await.unwrap();
    assert_eq!(scene.revenge(one, city).await, None, "a protected one, however short the time");
    scene.after(11 * MINUTE, 60).await;
    assert_eq!(scene.revenge(one, other).await, None, "one of their own");
    assert_eq!(scene.revenge(one, 9999).await, None, "nobody lives there any more");

    assert!(scene.revenge(one, city).await.is_some());
    assert_eq!(scene.revenge(other, city).await, None, "two at once");
    assert_eq!(scene.revenge(one, second.1).await, None, "its garrison is on the road");
    assert!(scene.revenge(other, second.1).await.is_some());

    // he got a shield while they were on the road: they wait, and in the end they give up
    let unit = scene.unit().await;
    war::shield(&unit, city, std::time::Duration::from_secs(5 * DAY as u64)).await.unwrap();
    unit.commit().await.unwrap();
    scene.after(3 * DAY, 600).await;
    let sql = format!("select count(*) from battles where city = {city}");
    assert_eq!(scene.number(&sql).await, 0);
    let sql = format!("select count(*) from marches where target = {city} and state <> 5");
    assert_eq!(scene.number(&sql).await, 0);
    let sql = format!("update cities set shield_until = null where id = {city}");
    scene.client.batch_execute(&sql).await.unwrap();
    assert!(scene.revenge(one, city).await.is_some(), "the rest is over");
    scene.check().await;
}

/// After a victory, and never without one.
#[tokio::test(flavor = "multi_thread")]
async fn only_whoever_beat_them() {
    let (mut scene, governor) = scene().await;
    let target = neighbour(&scene, 1).await;
    let battle = attack(&mut scene, governor, target).await;
    end(&mut scene, governor, battle, FACTION_CITY).await;
    assert_eq!(scene.number("select count(*) from marches where is_revenge").await, 0, "they won");
    // one of two times: this many without any would be one time in a million
    let mut victories = 0;
    while scene.number("select count(*) from marches where is_revenge").await == 0 {
        assert!(victories < 20, "they never come");
        victories += 1;
        scene.after(9 * HOUR, 600).await;
        let battle = attack(&mut scene, governor, target).await;
        end(&mut scene, governor, battle, FACTION_ATTACKER).await;
        scene.check().await;
    }
    let sql =
        format!("select count(*) from marches where is_revenge and origin = {target} and target = {}", governor.1);
    assert_eq!(scene.number(&sql).await, 1);
}
