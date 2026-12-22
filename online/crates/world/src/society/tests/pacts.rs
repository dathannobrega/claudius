use super::Scene;
use crate::testing;
use crate::war::tests::scene::{DAY, HOUR, MINUTE};
use claudius_protocol::{
    BlockadeEnd, MarchState, MissedKind, Mission, Notice, RequestError, SocietyNotice, SocietyRequest,
};

#[tokio::test(flavor = "multi_thread")]
async fn one_offers_and_the_other_accepts() {
    let mut scene = Scene::new().await;
    let [(a, home), (b, city), (c, _)] = scene.governors().await;
    scene.offer(a, b).await.unwrap();
    let offer = scene.only_proposal(b).await;
    assert_eq!((offer.from, offer.to, offer.alliance, offer.at), (a, b, None, scene.now));
    assert_eq!(scene.told(), [(b, SocietyNotice::PactOffered { proposal: offer.id, by: a })]);
    assert!(!scene.are_at_peace(a, b).await, "an offer is no peace");
    // again, and nobody hears it twice
    scene.offer(a, b).await.unwrap();
    assert_eq!(scene.told(), []);

    // nobody else can answer, nor know whether it exists
    for (account, accept) in [(a, true), (c, true), (c, false), (0, true)] {
        assert_eq!(scene.answer(account, offer.id, accept).await, Err(RequestError::NotFound));
    }
    for account in [b, c] {
        let withdraw = SocietyRequest::Withdraw { proposal: offer.id };
        assert_eq!(scene.ask(account, withdraw).await, Err(RequestError::NotFound));
    }
    scene.answer(b, offer.id, true).await.unwrap();
    assert_eq!(scene.told(), [(a, SocietyNotice::PactMade { with: b }), (b, SocietyNotice::PactMade { with: a })]);
    assert!(scene.are_at_peace(a, b).await);
    assert!(!scene.are_at_peace(a, c).await && !scene.are_at_peace(b, c).await);
    assert_eq!(scene.answer(b, offer.id, true).await, Err(RequestError::NotFound), "it was already answered");
    assert_eq!(scene.offer(a, b).await, Err(RequestError::AtPeace));

    assert_eq!(scene.send((a, home), city, &[1], None).await, Err(RequestError::AtPeace));
    scene.execute("update slots set coastal = true").await;
    assert_eq!(scene.send_fleet((a, home), city, &[1], Mission::Blockade).await, Err(RequestError::AtPeace));
    assert!(scene.send_fleet((a, home), city, &[1], Mission::Escort).await.is_ok(), "a friend can help");
    scene.check_views(&[a, b, c]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn both_offer_at_once() {
    let mut scene = Scene::new().await;
    let [(a, _), (b, _)] = scene.governors().await;
    let (one, other) = tokio::join!(scene.offer(a, b), scene.offer(b, a));
    assert_eq!((one, other), (Ok(()), Ok(())));
    assert!(scene.are_at_peace(a, b).await);
    assert!(scene.snapshot(a).await.proposals.is_empty() && scene.snapshot(b).await.proposals.is_empty());
    scene.check_views(&[a, b]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_offer_that_is_not_there_any_more() {
    let mut scene = Scene::new().await;
    let [(a, _), (b, _)] = scene.governors().await;
    scene.offer(a, b).await.unwrap();
    let first = scene.only_proposal(b).await.id;
    scene.ask(a, SocietyRequest::Withdraw { proposal: first }).await.unwrap();
    assert_eq!(scene.answer(b, first, true).await, Err(RequestError::NotFound));
    assert_eq!(scene.ask(a, SocietyRequest::Withdraw { proposal: first }).await, Err(RequestError::NotFound));

    // refused
    scene.offer(a, b).await.unwrap();
    let second = scene.only_proposal(b).await.id;
    scene.told();
    scene.answer(b, second, false).await.unwrap();
    assert_eq!(scene.told(), [(a, SocietyNotice::Declined { by: b })]);
    assert_eq!(scene.answer(b, second, true).await, Err(RequestError::NotFound));

    // too old
    scene.offer(a, b).await.unwrap();
    let third = scene.only_proposal(b).await.id;
    scene.pass(7 * DAY - 1).await;
    assert_eq!(scene.only_proposal(a).await.id, third);
    scene.pass(1).await;
    assert_eq!(scene.answer(b, third, true).await, Err(RequestError::NotFound));
    assert!(!scene.are_at_peace(a, b).await);
    scene.check_views(&[a, b]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_is_asked_all_the_time() {
    let mut scene = Scene::new().await;
    let others = scene.governors::<9>().await.map(|(account, _)| account);
    let (a, others) = others.split_first().unwrap();
    for round in 0..4 {
        for &other in &others[..7] {
            let result = scene.offer(*a, other).await;
            // three times for each of them, and twenty in all
            let is_too_much = round == 3 || (round == 2 && other == others[6]);
            assert_eq!(result, if is_too_much { Err(RequestError::LimitReached) } else { Ok(()) }, "{round}");
            if !is_too_much {
                let proposal = scene.only_proposal(other).await.id;
                scene.ask(*a, SocietyRequest::Withdraw { proposal }).await.unwrap();
            }
        }
    }
    assert_eq!(scene.offer(*a, others[7]).await, Err(RequestError::LimitReached));
    scene.offer(others[7], *a).await.unwrap();
    // to accept is not to ask
    scene.offer(*a, others[7]).await.unwrap();
    assert!(scene.are_at_peace(*a, others[7]).await);
    scene.pass(DAY).await;
    scene.offer(*a, others[0]).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_is_stabbed_in_the_back() {
    let mut scene = Scene::new().await;
    let [(a, home), (b, city), (c, _)] = scene.governors().await;
    scene.peace(a, b).await;
    scene.told();
    assert_eq!(scene.ask(c, SocietyRequest::EndPact { with: b }).await, Err(RequestError::NotFound));
    scene.ask(a, SocietyRequest::EndPact { with: b }).await.unwrap();
    let ends = scene.now + DAY * 1000;
    assert_eq!(scene.told(), [(b, SocietyNotice::PactEnding { with: a, ends })]);
    scene.pass(HOUR).await;
    // to say it again does not change it
    scene.ask(b, SocietyRequest::EndPact { with: a }).await.unwrap();
    assert_eq!(scene.snapshot(b).await.pacts[&a], Some(ends));
    scene.pass(23 * HOUR - 1).await;
    assert_eq!(scene.send((a, home), city, &[1], None).await, Err(RequestError::AtPeace));
    scene.told();
    scene.now += 1000;
    // to the millisecond, without waiting for the timer
    assert!(!scene.are_at_peace(a, b).await);
    scene.pass(0).await;
    assert_eq!(scene.told(), [(a, SocietyNotice::PactOver { with: b }), (b, SocietyNotice::PactOver { with: a })]);
    assert!(scene.send((a, home), city, &[1], None).await.is_ok());
    // b was not connected
    let sql = "select kind::bigint from missed where account = ";
    assert_eq!(scene.number(&format!("{sql}{b} and city = {home}")).await, MissedKind::PeaceEnding as i64);
    assert_eq!(scene.number(&format!("select count(*) from missed where account = {a}")).await, 0);
    scene.check_views(&[a, b, c]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pact_that_was_ending_goes_on() {
    let mut scene = Scene::new().await;
    let [(a, _), (b, _)] = scene.governors().await;
    scene.peace(a, b).await;
    scene.ask(a, SocietyRequest::EndPact { with: b }).await.unwrap();
    scene.pass(HOUR).await;
    scene.offer(b, a).await.unwrap();
    assert!(scene.snapshot(a).await.pacts[&b].is_some(), "not yet");
    scene.offer(a, b).await.unwrap();
    scene.pass(3 * DAY).await;
    assert!(scene.are_at_peace(a, b).await);
    assert_eq!(scene.snapshot(a).await.pacts[&b], None);
    scene.check_views(&[a, b]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn armies_on_their_way_go_home() {
    let mut scene = Scene::new().await;
    let [a, b, c] = scene.governors().await;
    // one is called, one marches and one waits outside, and there is another one against somebody else
    scene.march(a, b.1, &[16], None).await;
    scene.after(2 * HOUR).await;
    assert_eq!(scene.only_march(b.0).await.state, MarchState::Waiting);
    let marching = scene.march(b, a.1, &[16], None).await;
    scene.after(MINUTE).await;
    let called = scene.send(b, a.1, &[2], None).await.unwrap();
    let other = scene.send(b, c.1, &[3], None).await.unwrap();
    scene.peace(a.0, b.0).await;

    assert_eq!(scene.only_march(a.0).await.state, MarchState::Returning);
    for march in scene.marches(b.0).await {
        let expected = if march.id == other { MarchState::Mobilizing } else { MarchState::Returning };
        assert_eq!(march.state, expected, "{march:?}");
        if march.id == marching {
            assert_eq!(march.arrives, scene.now + MINUTE * 1000, "as far as it was");
        }
    }
    assert_eq!(scene.marches(b.0).await.len(), 3);
    // the legion that was still inside comes out, and goes in again
    scene.leave(b.1, &[14, 16]).await;
    scene.after(3 * HOUR).await;
    assert_eq!(scene.come_home(b.1).await.len(), 2);
    assert!(!scene.marches(b.0).await.iter().any(|march| march.id == called));
    scene.after(DAY).await;
    assert_eq!(scene.number("select count(*) from battles").await, 1, "only against the third one");
    scene.check().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_closed_port_opens() {
    let mut scene = Scene::new().await;
    let [a, b] = scene.governors().await;
    scene.execute("update slots set coastal = true").await;
    scene.fleet(a, b.1, Mission::Blockade, 1, &[16]).await;
    while scene.blockades().await.is_empty() {
        scene.after(HOUR).await;
    }
    scene.notices();
    scene.peace(a.0, b.0).await;
    assert_eq!(scene.blockades().await, []);
    let is_over =
        |(_, notice): &(_, Notice)| matches!(notice, Notice::BlockadeOver { reason: BlockadeEnd::Recalled, .. });
    assert_eq!(scene.notices().iter().filter(|notice| is_over(notice)).count(), 2);
    assert_eq!(scene.only_march(a.0).await.state, MarchState::Returning);
    scene.check().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_siege_that_has_begun_goes_on() {
    let mut scene = Scene::new().await;
    let [a, b] = scene.governors().await;
    scene.march(a, b.1, &[16], None).await;
    while scene.battles().await.is_empty() {
        scene.after(HOUR).await;
    }
    let battle = scene.battle().await;
    scene.peace(a.0, b.0).await;
    assert_eq!(scene.battle().await, battle);
    scene.check().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_between_governors() {
    let scene = Scene::new().await;
    let [(a, _), (b, city)] = scene.governors().await;
    let unit = scene.unit().await;
    let nomad = testing::add_account(&unit, "Nomad").await.unwrap();
    unit.commit().await.unwrap();
    for (from, to, refusal) in [
        (a, a, RequestError::Invalid),
        (a, 99, RequestError::NotFound),
        (a, 0, RequestError::NotFound),
        (a, -5, RequestError::NotFound),
        (a, i64::MIN, RequestError::NotFound),
        (a, nomad, RequestError::NotFound),
        (nomad, a, RequestError::Refused),
        (99, a, RequestError::Refused),
    ] {
        assert_eq!(scene.offer(from, to).await, Err(refusal), "{from} {to}");
        assert_eq!(scene.ask(from, SocietyRequest::Invite { to }).await, Err(refusal), "{from} {to}");
        assert_eq!(scene.write(from, claudius_protocol::Conversation::Player(to), "ave").await, Err(refusal));
    }
    // the server governs it now
    scene.execute(&format!("update cities set neighbour = 2 where id = {city}")).await;
    assert_eq!(scene.offer(a, b).await, Err(RequestError::Neighbour));
    assert_eq!(scene.offer(b, a).await, Err(RequestError::Refused));
}
