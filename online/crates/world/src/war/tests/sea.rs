use super::scene::{DAY, HOUR, MINUTE};
use super::{Governor, Scene};
use crate::economy;
use claudius_protocol::kinds::*;
use claudius_protocol::{
    AccountId, Blockade, BlockadeEnd, CityId, MarchId, MarchState, MissedKind, Mission, Notice, ReplyValue,
    RequestError, StreamKey,
};
use Mission::{Blockade as Close, Escort};

const FACTION: [u8; 2] = [FACTION_CITY, FACTION_ATTACKER];

impl Scene {
    /// Roma, whose fleet has just closed the port of Capua: it is 19:00.
    async fn closed_port(&mut self, soldiers: &[i32]) -> (Governor, Governor, MarchId) {
        let (roma, capua) = self.two_ports().await;
        let march = self.fleet(roma, capua.1, Close, 1, soldiers).await;
        self.after(7 * HOUR).await;
        assert_eq!(self.blockades().await.len(), 1);
        self.outgoing();
        (roma, capua, march)
    }

    async fn truce(&self, city: CityId) -> Option<i64> {
        let city = self.unit().await.city(city).await.unwrap().unwrap();
        city.truce_until.map(|until| (until - self.now) / 1000)
    }

    async fn state(&self, account: AccountId, march: MarchId) -> Option<(MarchState, i32)> {
        let marches = self.marches(account).await;
        marches.iter().find(|known| known.id == march).map(|march| (march.state, march.soldiers))
    }

    /// What the players hear about blockades that end: whom, why and how much the fleet took.
    fn ends(&mut self) -> Vec<(AccountId, BlockadeEnd, i32)> {
        let end = |(account, notice)| match notice {
            Notice::BlockadeOver { reason, captured, .. } => Some((account, reason, captured)),
            _ => None,
        };
        self.notices().into_iter().filter_map(end).collect()
    }

    async fn rome(&self) -> i64 {
        self.number("select coalesce(sum(balance), 0)::bigint from ledger_accounts where kind = 1 and commodity = 0")
            .await
    }

    /// What a player who was away hears when he comes back: what, which port and how much.
    async fn missed(&self, account: AccountId) -> Vec<(MissedKind, CityId, i64)> {
        let sql = "select kind, city, quantity from missed where account = $1 order by kind";
        let rows = self.database.client().await.query(sql, &[&account]).await.unwrap();
        rows.iter().map(|row| (MissedKind::ALL[row.get::<_, i16>(0) as usize], row.get(1), row.get(2))).collect()
    }

    async fn check_books(&self) {
        self.audit().await;
        let books = economy::audit(&mut self.database.client().await).await.unwrap();
        assert_eq!(books.problems, [""; 0]);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blockade_from_beginning_to_end() {
    let mut scene = Scene::new().await;
    let (roma, capua) = scene.two_ports().await;
    let stranger = scene.city("Ostia", (100, 100)).await;
    scene.execute("update slots set coastal = true").await;
    let until = scene.now / 1000 + 5 * DAY;
    scene.execute(&format!("update cities set shield_until = to_timestamp({until}) where id = {}", roma.1)).await;
    let march = scene.send_fleet(roma, capua.1, &[1, 2], Close).await.unwrap();
    assert_eq!(scene.shield(roma.1).await, Some(5 * DAY));
    scene.sail(roma.1, 500, &[16, 12]).await;
    assert_eq!((scene.shield(roma.1).await, scene.rome().await), (None, 500), "250 for each legion");
    let seen = scene.only_march(roma.0).await;
    assert_eq!((seen.mission, seen.state, seen.soldiers), (Close, MarchState::Marching, 28));
    assert_eq!(seen.arrives - scene.now, HOUR * 1000 / 2, "ships are faster than an army");

    scene.outgoing();
    scene.after(15 * MINUTE - 1).await;
    assert_eq!((scene.notices(), scene.marches(capua.0).await), (vec![], vec![]));
    scene.after(1).await;
    let notice = Notice::ArmyApproaching { march, city: capua.1, arrives: seen.arrives, soldiers: 28, mission: Close };
    assert_eq!(scene.notices(), [(capua.0, notice)]);
    // it waits outside for the hours of siege
    scene.after(6 * HOUR + 45 * MINUTE - 1).await;
    assert_eq!(scene.state(capua.0, march).await, Some((MarchState::Waiting, 28)));
    assert_eq!((scene.blockades().await, scene.notices()), (vec![], vec![]));
    scene.after(1).await;
    let blockades = scene.blockades().await;
    let (started, ends) = (scene.now, scene.now + 6 * HOUR * 1000);
    let expected = Blockade { id: blockades[0].id, port: capua.1, from: roma.1, soldiers: 28, started, ends };
    assert_eq!(blockades, [expected]);
    for account in [roma.0, capua.0] {
        assert_eq!(scene.state(account, march).await, Some((MarchState::Stationed { until: ends }, 28)));
    }
    assert_eq!(scene.marches(stranger.0).await, []);
    let blockade = blockades[0].id;
    let begun = Notice::BlockadeStarted { blockade, port: capua.1, ends, soldiers: 28 };
    assert_eq!(scene.notices(), [(capua.0, begun.clone()), (roma.0, begun)]);
    scene.check_books().await;

    scene.after(6 * HOUR - 1).await;
    assert_eq!((scene.blockades().await.len(), scene.truce(capua.1).await), (1, None));
    assert_eq!(scene.missed(capua.0).await, [], "until it is over he sees it himself");
    scene.after(1).await;
    assert_eq!((scene.blockades().await, scene.truce(capua.1).await), (vec![], Some(18 * HOUR)));
    assert_eq!(scene.ends(), [(roma.0, BlockadeEnd::TimeOver, 0), (capua.0, BlockadeEnd::TimeOver, 0)]);
    assert_eq!(scene.missed(capua.0).await, [(MissedKind::PortClosed, capua.1, 0)]);
    assert_eq!(scene.missed(roma.0).await, [(MissedKind::ClosedPort, capua.1, 0)]);
    assert_eq!(scene.marches(capua.0).await, []);
    assert_eq!(scene.send_fleet(stranger, capua.1, &[1], Close).await, Err(RequestError::Truce));
    scene.after(30 * MINUTE).await;
    assert_eq!(scene.come_home(roma.1).await, [(1, 16), (2, 12)]);
    scene.check_peace().await;
    scene.after(18 * HOUR - 30 * MINUTE).await;
    assert!(scene.send_fleet(stranger, capua.1, &[1], Close).await.is_ok());
    scene.check_books().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn not_every_fleet_may_sail() {
    let scene = Scene::new().await;
    let (roma, capua) = scene.two_ports().await;
    let inland = scene.city("Nola", (400, 400)).await;
    let send = async |from: Governor, to, formations: &[i32], mission| {
        scene.send_fleet(from, to, formations, mission).await.map(|_| ())
    };
    assert_eq!(send(roma, capua.1, &[1], Mission::Siege).await, Err(RequestError::Invalid));
    assert_eq!(send(roma, roma.1, &[1], Close).await, Err(RequestError::Invalid), "his own port");
    for formations in [&[][..], &[0], &[1, 1], &[1, 2, 3, 4, 5, 6, 7]] {
        assert_eq!(send(roma, capua.1, formations, Close).await, Err(RequestError::Invalid));
    }
    assert_eq!(send(roma, inland.1, &[1], Close).await, Err(RequestError::NoCoast));
    assert_eq!(send(inland, capua.1, &[1], Escort).await, Err(RequestError::NoCoast));
    assert_eq!(send((roma.0, capua.1), roma.1, &[1], Close).await, Err(RequestError::NotYours));
    assert_eq!(send(roma, 99, &[1], Close).await, Err(RequestError::NotFound));
    let shielded = format!("update cities set shield_until = to_timestamp({}) where id = {}", scene.now, capua.1);
    scene.execute(&shielded).await;
    assert_eq!(send(roma, capua.1, &[1], Close).await, Err(RequestError::Shielded));
    // a city with few people, that has not attacked anybody
    scene.execute(&format!("update cities set shield_until = null, population = 499 where id = {}", capua.1)).await;
    assert_eq!(send(roma, capua.1, &[1], Close).await, Err(RequestError::Shielded));
    // but anybody can help it
    assert_eq!(send(roma, capua.1, &[1], Escort).await, Ok(()));
    assert_eq!(send(roma, roma.1, &[2], Escort).await, Ok(()), "his own port");
    assert_eq!(send(roma, capua.1, &[2], Escort).await, Err(RequestError::NoLegions));
    assert_eq!(send(roma, capua.1, &[3], Escort).await, Ok(()));
    assert_eq!(send(roma, capua.1, &[4], Escort).await, Err(RequestError::LimitReached), "three armies at most");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_large_port_needs_a_large_fleet() {
    let mut scene = Scene::new().await;
    let (roma, capua) = scene.two_ports().await;
    scene.execute(&format!("update cities set population = 6000 where id = {}", capua.1)).await;
    let city = scene.unit().await.city(capua.1).await.unwrap().unwrap();
    assert_eq!(city.blockade_soldiers, 40);
    let march = scene.send_fleet(roma, capua.1, &[1, 2, 3], Close).await.unwrap();
    scene.outgoing();
    scene.sail(roma.1, 5000, &[13, 13, 13]).await;
    let small = Notice::ArmyTooSmall { march, city: capua.1, soldiers: 39, needed: 40 };
    assert_eq!(scene.notices(), [(roma.0, small)]);
    assert_eq!(scene.come_home(roma.1).await, [(1, 13), (2, 13), (3, 13)]);
    scene.check_peace().await;
    assert_eq!(scene.rome().await, 750, "the ships were ready");
    assert_eq!(scene.number("select count(*) from cities where has_attacked").await, 0);
    scene.fleet(roma, capua.1, Close, 1, &[14, 13, 13]).await;
    // to help it ten are enough
    scene.fleet(roma, capua.1, Escort, 4, &[10]).await;
    assert_eq!(scene.marches(roma.0).await.len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn ships_that_nobody_pays_do_not_sail() {
    let mut scene = Scene::new().await;
    let (roma, capua) = scene.two_ports().await;
    let march = scene.send_fleet(roma, capua.1, &[1, 2], Close).await.unwrap();
    scene.outgoing();
    scene.sail(roma.1, 499, &[16, 12]).await;
    assert_eq!(scene.notices(), [(roma.0, Notice::FleetUnpaid { march, city: capua.1, denarii: 500 })]);
    assert_eq!(scene.missed(roma.0).await, [(MissedKind::FleetUnpaid, capua.1, 0)]);
    assert_eq!(scene.come_home(roma.1).await, [(1, 16), (2, 12)]);
    scene.check_peace().await;
    assert_eq!(scene.rome().await, 0);
    assert_eq!(scene.number("select count(*) from cities where has_attacked").await, 0);
    scene.check_books().await;
    // an escort is cheaper, and costs no protection
    let march = scene.send_fleet(roma, capua.1, &[1, 2], Escort).await.unwrap();
    scene.sail(roma.1, 200, &[16, 12]).await;
    assert_eq!(scene.rome().await, 200);
    assert_eq!(scene.state(roma.0, march).await, Some((MarchState::Marching, 28)));
    assert_eq!(scene.state(capua.0, march).await, Some((MarchState::Marching, 28)), "friends do not hide");
    assert_eq!(scene.number("select count(*) from cities where has_attacked").await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_escort_opens_a_port() {
    let mut scene = Scene::new().await;
    let (roma, capua, blockade) = scene.closed_port(&[16, 14]).await;
    let ostia = scene.city("Ostia", (700, 400)).await;
    scene.execute("update slots set coastal = true").await;
    // as many are not enough: whoever is there stays
    let first = scene.fleet(ostia, capua.1, Escort, 1, &[16, 14]).await;
    scene.outgoing();
    scene.after(30 * MINUTE).await;
    let port = capua.1;
    let lost = Notice::SeaBattle { port, won: false, losses: 15, enemy_losses: 15 };
    let won = Notice::SeaBattle { port, won: true, losses: 15, enemy_losses: 15 };
    let mut expected = vec![(capua.0, lost.clone()), (ostia.0, lost), (roma.0, won)];
    let mut notices = scene.notices();
    notices.sort_by_key(|(account, _)| *account);
    expected.sort_by_key(|(account, _)| *account);
    assert_eq!(notices, expected);
    assert_eq!(scene.blockades().await[0].soldiers, 15, "everybody sees that it is weaker");
    assert!(matches!(scene.state(roma.0, blockade).await, Some((MarchState::Stationed { .. }, 15))));
    assert_eq!(scene.state(ostia.0, first).await, Some((MarchState::Returning, 15)));
    assert_eq!(scene.come_home(ostia.1).await, [(1, 8), (2, 7)]);
    assert_eq!(scene.missed(roma.0).await, [(MissedKind::SeaBattleWon, port, 15)]);
    assert_eq!(scene.missed(ostia.0).await, [(MissedKind::SeaBattleLost, port, 15)]);
    scene.check_books().await;

    // the governor of the port comes himself
    let own = scene.fleet(capua, capua.1, Escort, 1, &[16, 14]).await;
    scene.outgoing();
    scene.after(5 * MINUTE).await;
    let ends = scene.ends();
    assert_eq!(ends, [(roma.0, BlockadeEnd::Broken, 0), (capua.0, BlockadeEnd::Broken, 0)]);
    assert_eq!(scene.blockades().await, []);
    assert_eq!(scene.state(roma.0, blockade).await, Some((MarchState::Returning, 8)));
    // of 30 against 15 the winner loses half of what the other one loses
    let Some((MarchState::Stationed { until }, 27)) = scene.state(capua.0, own).await else {
        panic!("{:?}", scene.marches(capua.0).await)
    };
    assert!((6 * HOUR * 1000 - 300_000..=6 * HOUR * 1000).contains(&(until - scene.now)));
    // closed for some 35 minutes, so there is a truce of three times that
    let truce = scene.truce(capua.1).await.unwrap();
    assert!((90 * MINUTE..=105 * MINUTE).contains(&truce), "{truce}");
    scene.check_books().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_escort_keeps_a_port_open() {
    let mut scene = Scene::new().await;
    let (roma, capua) = scene.two_ports().await;
    let ostia = scene.city("Ostia", (700, 400)).await;
    scene.execute("update slots set coastal = true").await;
    scene.after(6 * HOUR).await;
    // both of them stand together: 32 against 32
    let one = scene.fleet(ostia, capua.1, Escort, 1, &[16]).await;
    let two = scene.fleet(capua, capua.1, Escort, 1, &[16]).await;
    let fleet = scene.fleet(roma, capua.1, Close, 1, &[16, 16]).await;
    scene.after(30 * MINUTE).await;
    assert!(matches!(scene.state(capua.0, one).await, Some((MarchState::Stationed { .. }, 16))));
    scene.outgoing();
    scene.after(30 * MINUTE).await;
    assert_eq!(scene.blockades().await, []);
    assert_eq!(scene.state(roma.0, fleet).await, Some((MarchState::Returning, 16)));
    let battle = |won| Notice::SeaBattle { port: capua.1, won, losses: 16, enemy_losses: 16 };
    let notices = scene.notices();
    for expected in [(roma.0, battle(false)), (capua.0, battle(true)), (ostia.0, battle(true))] {
        assert!(notices.contains(&expected), "{expected:?} in {notices:?}");
    }
    assert!(matches!(scene.state(ostia.0, one).await, Some((MarchState::Stationed { .. }, 8))));
    assert!(matches!(scene.state(capua.0, two).await, Some((MarchState::Stationed { .. }, 8))));
    scene.check_books().await;
    // the second time there are fewer of them
    scene.after(30 * MINUTE).await;
    scene.come_home(roma.1).await;
    scene.fleet(roma, capua.1, Close, 3, &[16, 16]).await;
    scene.after(30 * MINUTE).await;
    let blockades = scene.blockades().await;
    assert_eq!((blockades.len(), blockades[0].soldiers), (1, 28));
    assert_eq!(scene.state(capua.0, two).await, Some((MarchState::Returning, 4)));
    scene.check_books().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blockade_can_be_called_back() {
    let mut scene = Scene::new().await;
    let (roma, capua, march) = scene.closed_port(&[16]).await;
    scene.after(HOUR).await;
    assert_eq!(scene.recall(capua.0, march).await, Err(RequestError::NotFound));
    assert_eq!(scene.recall(roma.0, march).await, Ok(ReplyValue::Done));
    assert_eq!(scene.ends(), [(roma.0, BlockadeEnd::Recalled, 0), (capua.0, BlockadeEnd::Recalled, 0)]);
    assert_eq!((scene.blockades().await, scene.truce(capua.1).await), (vec![], Some(3 * HOUR)));
    assert_eq!(scene.recall(roma.0, march).await, Err(RequestError::Refused));
    scene.after(30 * MINUTE).await;
    assert_eq!(scene.come_home(roma.1).await, [(1, 16)]);
    scene.check_peace().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_next_fleet_waits_for_its_turn() {
    let mut scene = Scene::new().await;
    let (roma, capua, march) = scene.closed_port(&[16]).await;
    let ostia = scene.city("Ostia", (700, 400)).await;
    scene.execute("update slots set coastal = true").await;
    let next = scene.fleet(ostia, capua.1, Close, 1, &[16]).await;
    scene.after(HOUR).await;
    assert_eq!(scene.state(ostia.0, next).await, Some((MarchState::Waiting, 16)));
    // after an hour there is a truce of three, and the hours are over at 23:00
    scene.recall(roma.0, march).await.unwrap();
    scene.after(3 * HOUR - 1).await;
    assert_eq!(scene.blockades().await, []);
    scene.after(20 * HOUR + 1).await;
    assert_eq!(scene.blockades().await[0].from, ostia.1);
    scene.check_books().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn whoever_loses_a_siege_leaves_the_port_of_the_winner() {
    for (attacker_is_blockader, winner, reason) in [
        // Roma closes the port of Capua and besieges it too: a defeat opens the port
        (true, 0, BlockadeEnd::Defeated),
        // a victory gives it a shield
        (true, 1, BlockadeEnd::Shielded),
        // Capua besieges Roma and wins
        (false, 1, BlockadeEnd::Defeated),
    ] {
        let mut scene = Scene::new().await;
        let (roma, capua, _) = scene.closed_port(&[16]).await;
        let (attacker, defender) = if attacker_is_blockader { (roma, capua) } else { (capua, roma) };
        let march = scene.send(attacker, defender.1, &[5], None).await.unwrap();
        scene.leave(attacker.1, &[16]).await;
        scene.after(30 * MINUTE).await;
        let battle = scene.battle().await;
        scene.decide(battle, FACTION[winner], &[(0, 9)]).await;
        assert_eq!(scene.blockades().await.len(), 1, "a battle that is not over changes nothing");
        scene.outgoing();
        scene.finish(battle, &[]).await;
        assert_eq!(scene.ends(), [(roma.0, reason, 0), (capua.0, reason, 0)]);
        assert_eq!((scene.blockades().await, scene.truce(capua.1).await), (vec![], Some(90 * MINUTE)));
        assert_eq!(scene.state(attacker.0, march).await, Some((MarchState::Returning, 9)));
        scene.check_books().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_siege_of_somebody_else_changes_nothing() {
    let mut scene = Scene::new().await;
    let (roma, _, _) = scene.closed_port(&[16]).await;
    let ostia = scene.city("Ostia", (200, 400)).await;
    scene.march(ostia, roma.1, &[16], None).await;
    scene.after(HOUR).await;
    let battle = scene.battle().await;
    scene.decide(battle, FACTION_ATTACKER, &[(0, 9)]).await;
    scene.finish(battle, &[]).await;
    assert_eq!(scene.blockades().await.len(), 1);
    scene.check_books().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_strong_city_takes_less_from_a_weak_one() {
    for (population, percent) in [(500, 20), (1000, 20), (2000, 10), (50_000, 5)] {
        let mut scene = Scene::new().await;
        let (roma, capua) = scene.two_ports().await;
        scene.execute(&format!("update cities set population = {population} where id = {}", roma.1)).await;
        scene.fleet(roma, capua.1, Close, 1, &[16]).await;
        scene.after(7 * HOUR).await;
        assert_eq!(scene.number("select percent::bigint from blockades").await, percent, "{population} people");
        let ostia = scene.city("Ostia", (700, 400)).await;
        scene.execute("update slots set coastal = true").await;
        let mut unit = scene.unit().await;
        economy::deliver_loot(&mut unit, ostia.1, capua.1, &[(1, 100)], 0).await.unwrap();
        unit.commit().await.unwrap();
        scene.after(10 * MINUTE).await;
        scene.outgoing();
        scene.after(6 * HOUR).await;
        let taken = percent as i32;
        assert_eq!(scene.ends(), [(roma.0, BlockadeEnd::TimeOver, taken), (capua.0, BlockadeEnd::TimeOver, taken)]);
        let arrived = scene.inbox(StreamKey::City(capua.1)).await;
        assert_eq!(arrived.iter().map(|input| input.args[3]).collect::<Vec<_>>(), [100 - taken]);
        scene.check_books().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn while_the_server_is_stopped_the_time_of_a_blockade_goes_on() {
    let mut scene = Scene::new().await;
    let (roma, capua, march) = scene.closed_port(&[16]).await;
    scene.stopped(9 * HOUR).await;
    assert_eq!(scene.blockades().await, []);
    // six hours, not nine, and the truce begins when everybody can use the port again
    assert_eq!(scene.truce(capua.1).await, Some(18 * HOUR));
    assert_eq!(scene.state(roma.0, march).await, Some((MarchState::Returning, 16)));
    scene.check_books().await;
}
