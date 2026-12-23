use super::Scene;
use crate::society;
use crate::war::tests::scene::{DAY, HOUR};
use claudius_protocol::{Conversation, MarchState, RequestError, SocietyNotice, SocietyRequest};

fn found(name: &str) -> SocietyRequest {
    SocietyRequest::FoundAlliance { name: name.into() }
}

#[tokio::test(flavor = "multi_thread")]
async fn names() {
    let scene = Scene::new().await;
    let [(a, _), (b, _), (c, _)] = scene.governors().await;
    let endless = "a".repeat(33);
    for name in ["", "ab", " Pax", "Pax\nRomana", "Pax\u{202e}", "Pax\u{200b}", "Pax  Romana", "<Pax>", &endless] {
        assert_eq!(scene.ask(a, found(name)).await, Err(RequestError::Invalid), "{name:?}");
    }
    scene.ask(a, found("Pax Ægyptia")).await.unwrap();
    assert_eq!(scene.ask(b, found("PAX ægyptia")).await, Err(RequestError::Taken));
    assert_eq!(scene.ask(a, found("Another")).await, Err(RequestError::Refused), "one at a time");
    scene.ask(b, found("Pax Romana")).await.unwrap();
    // the name is free again when nobody is left
    scene.ask(a, SocietyRequest::LeaveAlliance).await.unwrap();
    assert_eq!(scene.ask(a, SocietyRequest::LeaveAlliance).await, Err(RequestError::NotFound));
    scene.ask(c, found("PAX ÆGYPTIA")).await.unwrap();
    assert_eq!(scene.all_alliances().await.len(), 2);
    assert_eq!(scene.ask(99, found("Nobody")).await, Err(RequestError::Refused));
}

#[tokio::test(flavor = "multi_thread")]
async fn members_are_at_peace_and_everybody_sees_them() {
    let mut scene = Scene::new().await;
    let [a, b, c, d] = scene.governors().await;
    // whoever comes in calls the armies back
    scene.march(c, a.1, &[16], None).await;
    scene.alliance("Pax Romana", &[a.0, b.0]).await;
    scene.told();
    scene.ask(b.0, SocietyRequest::Invite { to: c.0 }).await.unwrap();
    let invitation = scene.invitation(b.0, c.0).await.unwrap();
    let alliance = *scene.all_alliances().await.keys().next().unwrap();
    assert_eq!(scene.told(), [(c.0, SocietyNotice::Invited { proposal: invitation, by: b.0, alliance })]);
    assert_eq!(scene.answer(d.0, invitation, true).await, Err(RequestError::NotFound));
    assert_eq!(scene.only_march(c.0).await.state, MarchState::Marching);
    scene.answer(c.0, invitation, true).await.unwrap();
    assert_eq!(scene.only_march(c.0).await.state, MarchState::Returning);
    let joined = SocietyNotice::MemberJoined { account: c.0 };
    assert_eq!(scene.told(), [(a.0, joined.clone()), (b.0, joined)]);

    assert!(scene.are_at_peace(a.0, c.0).await && scene.are_at_peace(b.0, c.0).await);
    assert!(!scene.are_at_peace(a.0, d.0).await);
    let unit = scene.unit().await;
    assert!(
        society::are_allied(&unit, a.0, c.0).await.unwrap() && !society::are_allied(&unit, a.0, d.0).await.unwrap()
    );
    assert!(!society::are_allied(&unit, a.0, a.0).await.unwrap());
    drop(unit);
    assert_eq!(scene.send(a, b.1, &[1], None).await, Err(RequestError::AtPeace));
    assert_eq!(scene.offer(a.0, b.0).await, Err(RequestError::AtPeace));
    let seen = scene.snapshot(d.0).await;
    let seen = &seen.alliances[&alliance];
    assert_eq!((&seen.name[..], seen.founder, &seen.members[..]), ("Pax Romana", a.0, &[a.0, b.0, c.0][..]));
    assert_eq!(scene.ask(a.0, SocietyRequest::Invite { to: b.0 }).await, Err(RequestError::Invalid));
    assert_eq!(scene.ask(d.0, SocietyRequest::Invite { to: a.0 }).await, Err(RequestError::Refused));
    scene.check_views(&[a.0, b.0, c.0, d.0]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn whoever_leaves_has_a_day_of_peace() {
    let mut scene = Scene::new().await;
    let [a, b, c, d] = scene.governors().await;
    scene.alliance("Pax Romana", &[a.0, b.0, c.0]).await;
    scene.told();
    scene.ask(c.0, SocietyRequest::LeaveAlliance).await.unwrap();
    let left = SocietyNotice::MemberLeft { account: c.0 };
    assert_eq!(scene.told(), [(a.0, left.clone()), (b.0, left)]);
    assert_eq!(scene.members(a.0).await, [a.0, b.0]);
    assert_eq!(scene.send(c, a.1, &[1], None).await, Err(RequestError::AtPeace));
    assert_eq!(scene.send(b, c.1, &[1], None).await, Err(RequestError::AtPeace));
    scene.pass(DAY - 1).await;
    assert_eq!(scene.send(c, a.1, &[1], None).await, Err(RequestError::AtPeace));
    scene.pass(1).await;
    assert!(scene.send(c, a.1, &[1], None).await.is_ok());
    assert!(!scene.are_at_peace(c.0, b.0).await && scene.are_at_peace(a.0, b.0).await);
    scene.check_views(&[a.0, b.0, c.0, d.0]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn leaving_while_a_war_is_on_its_way() {
    let mut scene = Scene::new().await;
    let [a, b, c] = scene.governors().await;
    scene.alliance("Pax Romana", &[a.0, b.0]).await;
    // c attacks both, comes to be their friend and leaves at once
    scene.march(c, a.1, &[16], None).await;
    scene.after(600).await;
    scene.march(a, c.1, &[16], None).await;
    scene.join(a.0, c.0).await.unwrap();
    scene.ask(c.0, SocietyRequest::LeaveAlliance).await.unwrap();
    for (governor, other) in [(a, c), (c, a)] {
        let march = scene.marches(governor.0).await.into_iter().find(|march| march.owner == governor.0).unwrap();
        assert_eq!((march.to, march.state), (other.1, MarchState::Returning));
    }
    // the armies are not on the road any more, and new ones have to wait
    assert_eq!(scene.send(c, b.1, &[2], None).await, Err(RequestError::AtPeace));
    scene.pass(DAY).await;
    assert_eq!(scene.number("select count(*) from battles").await, 0);
    assert!(scene.send(c, b.1, &[2], None).await.is_ok());
    // and an army that is on its way when somebody comes back turns around again
    scene.leave(c.1, &[16]).await;
    scene.join(b.0, c.0).await.unwrap();
    scene.pass(2 * DAY).await;
    assert_eq!(scene.number("select count(*) from battles").await, 0);
    scene.check().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pact_outlives_the_alliance() {
    let mut scene = Scene::new().await;
    let [(a, _), (b, _), (c, _)] = scene.governors().await;
    scene.peace(a, b).await;
    scene.peace(a, c).await;
    scene.ask(c, SocietyRequest::EndPact { with: a }).await.unwrap();
    scene.pass(12 * HOUR).await;
    scene.alliance("Pax Romana", &[a, b, c]).await;
    scene.ask(b, SocietyRequest::LeaveAlliance).await.unwrap();
    scene.ask(c, SocietyRequest::LeaveAlliance).await.unwrap();
    let pacts = scene.snapshot(a).await.pacts;
    assert_eq!((pacts[&b], pacts[&c]), (None, Some(scene.now + DAY * 1000)), "the longest of both");
    scene.pass(2 * DAY).await;
    assert!(scene.are_at_peace(a, b).await && !scene.are_at_peace(a, c).await);
    scene.check_views(&[a, b, c]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_founder() {
    let mut scene = Scene::new().await;
    let [(a, _), (b, _), (c, _), (d, _)] = scene.governors().await;
    // b came before c, whatever their numbers say
    scene.alliance("Pax Romana", &[a, c, b]).await;
    let remove = |account| SocietyRequest::RemoveMember { account };
    assert_eq!(scene.ask(b, remove(c)).await, Err(RequestError::NotYours));
    assert_eq!(scene.ask(d, remove(c)).await, Err(RequestError::NotFound));
    for nobody in [a, d, 99, -1] {
        assert_eq!(scene.ask(a, remove(nobody)).await, Err(RequestError::NotFound));
    }
    // the invitations of somebody who leaves are worth nothing
    scene.ask(a, SocietyRequest::Invite { to: d }).await.unwrap();
    let invitation = scene.invitation(a, d).await.unwrap();
    scene.told();
    scene.ask(a, SocietyRequest::LeaveAlliance).await.unwrap();
    let left = SocietyNotice::MemberLeft { account: a };
    assert_eq!(scene.told(), [(c, SocietyNotice::Founder), (c, left.clone()), (b, left)]);
    assert_eq!(scene.answer(d, invitation, true).await, Err(RequestError::NotFound));
    assert_eq!(scene.all_alliances().await.values().next().unwrap().founder, c);

    assert_eq!(scene.ask(b, remove(c)).await, Err(RequestError::NotYours));
    scene.ask(c, remove(b)).await.unwrap();
    let removed = SocietyNotice::Removed { alliance: "Pax Romana".into() };
    assert_eq!(scene.told(), [(c, SocietyNotice::MemberLeft { account: b }), (b, removed)]);
    assert!(scene.are_at_peace(b, c).await, "for a day");
    scene.ask(c, SocietyRequest::LeaveAlliance).await.unwrap();
    assert!(scene.all_alliances().await.is_empty());
    scene.check_views(&[a, b, c, d]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_last_place() {
    let mut scene = Scene::new().await;
    let all = scene.governors::<12>().await.map(|(account, _)| account);
    scene.alliance("Pax Romana", &all[..9]).await;
    let (x, y) = (all[10], all[11]);
    for account in [x, y] {
        scene.ask(all[3], SocietyRequest::Invite { to: account }).await.unwrap();
    }
    let (first, second) = (scene.invitation(all[3], x).await.unwrap(), scene.invitation(all[3], y).await.unwrap());
    let (one, other) = tokio::join!(scene.answer(x, first, true), scene.answer(y, second, true));
    let refused = Err(RequestError::LimitReached);
    assert!((one, other) == (Ok(()), refused) || (one, other) == (refused, Ok(())), "{one:?} {other:?}");
    assert_eq!(scene.members(all[0]).await.len(), 10);
    assert_eq!(scene.ask(all[0], SocietyRequest::Invite { to: all[9] }).await, refused);
    // there is a place again, and the invitation is still good
    scene.ask(all[1], SocietyRequest::LeaveAlliance).await.unwrap();
    let (late, invitation) = if one.is_err() { (x, first) } else { (y, second) };
    scene.answer(late, invitation, true).await.unwrap();
    scene.check_views(&all).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_is_in_two_alliances() {
    let mut scene = Scene::new().await;
    let [(a, _), (b, _), (c, _), (d, _)] = scene.governors().await;
    scene.alliance("Pax Romana", &[a]).await;
    scene.alliance("Pax Punica", &[b]).await;
    for by in [a, b] {
        scene.ask(by, SocietyRequest::Invite { to: c }).await.unwrap();
        scene.ask(by, SocietyRequest::Invite { to: d }).await.unwrap();
    }
    let (first, second) = (scene.invitation(a, c).await.unwrap(), scene.invitation(b, c).await.unwrap());
    let (one, other) = tokio::join!(scene.answer(c, first, true), scene.answer(c, second, true));
    assert!(one.is_ok() != other.is_ok(), "{one:?} {other:?}");
    assert!(scene.snapshot(c).await.proposals.is_empty());
    // whoever founds one does not need the invitations either
    scene.ask(d, found("Pax Gallica")).await.unwrap();
    assert!(scene.snapshot(d).await.proposals.is_empty());
    // they can be invited, but have to leave the other one before
    scene.ask(a, SocietyRequest::Invite { to: d }).await.unwrap();
    let invitation = scene.invitation(a, d).await.unwrap();
    assert_eq!(scene.answer(d, invitation, true).await, Err(RequestError::Refused));
    scene.ask(d, SocietyRequest::LeaveAlliance).await.unwrap();
    scene.answer(d, invitation, true).await.unwrap();
    assert!(scene.members(a).await.contains(&d));
    scene.check_views(&[a, b, c, d]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_said_inside_stays_inside() {
    let mut scene = Scene::new().await;
    let [(a, _), (b, _), (c, _), (d, _)] = scene.governors().await;
    let inside = Conversation::Alliance;
    scene.alliance("Pax Romana", &[a, b]).await;
    scene.write(a, inside, "attack at dawn").await.unwrap();
    // c comes later, and does not read what was said before
    scene.join(a, c).await.unwrap();
    assert_eq!(scene.read(c, inside).await.unwrap(), [""; 0]);
    scene.listen();
    scene.write(b, inside, "welcome").await.unwrap();
    assert!(!scene.concerned().contains(&d));
    assert_eq!(scene.read(c, inside).await.unwrap(), ["welcome"]);
    assert_eq!(scene.read(b, inside).await.unwrap(), ["attack at dawn", "welcome"]);
    assert_eq!(scene.read(d, inside).await, Err(RequestError::NotFound));
    assert_eq!(scene.write(d, inside, "let me in").await, Err(RequestError::NotFound));
    // whoever left reads nothing any more, and what was said meanwhile neither if they come back
    scene.ask(c, SocietyRequest::LeaveAlliance).await.unwrap();
    scene.write(a, inside, "that was a spy").await.unwrap();
    assert_eq!(scene.read(c, inside).await, Err(RequestError::NotFound));
    assert_eq!(scene.snapshot(c).await.unread(inside), 0);
    scene.join(b, c).await.unwrap();
    assert_eq!(scene.read(c, inside).await.unwrap(), [""; 0]);
    scene.check_views(&[a, b, c, d]).await;
    // and with the last one everything is gone
    for account in [a, b, c] {
        scene.ask(account, SocietyRequest::LeaveAlliance).await.unwrap();
    }
    assert_eq!(scene.number("select count(*) from messages").await, 0);
}
