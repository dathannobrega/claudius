//! Pacts, alliances, messages and gifts through the protocol: who is told what, and what an attacker gets.

use crate::Game;
use anyhow::{Context, Result};
use claudius_protocol::{
    CityId, ClientMessage, Conversation, GoodbyeReason, Notice, ReplyValue, RequestError, Resource, SocietyNotice,
    SocietyRequest, SocietyUpdate, WorldUpdate, MAX_CHAT, MAX_NAME,
};
use claudius_world::config::Rate;
use claudius_world::testing::{fake_places, Player, TestClient};

/// The fake cities begin with 20 loads of every other resource.
const WHEAT: Resource = 1;

async fn game() -> Game {
    Game::start_as(true, env!("CARGO_BIN_EXE_claudius-fake-worker").as_ref(), fake_places(8), |_| {}).await
}

/// Somebody with a city, on the map.
async fn governor(game: &Game, name: &str, slot: i32) -> Result<(Player, TestClient, CityId)> {
    let player = Player::new(name);
    let mut client = game.join(&player).await;
    let city = client.found_city(slot, &format!("City of {name}")).await?;
    Ok((player, client, city))
}

async fn ask(client: &mut TestClient, what: SocietyRequest) -> Result<Result<ReplyValue, RequestError>> {
    client.request(|request| ClientMessage::Society { request, what }).await
}

async fn done(client: &mut TestClient, what: SocietyRequest) -> Result<()> {
    let shown = format!("{what:?}");
    assert_eq!(ask(client, what).await?, Ok(ReplyValue::Done), "{shown}");
    Ok(())
}

fn write(to: Conversation, text: &str) -> SocietyRequest {
    SocietyRequest::SendMessage { to, text: text.into() }
}

/// What this player was told about the others, without what everybody may know.
fn private(client: &TestClient) -> Vec<String> {
    let updates = client.other_updates.iter().filter_map(|update| match update {
        WorldUpdate::Society(SocietyUpdate::Alliance(_) | SocietyUpdate::AllianceGone(_)) => None,
        WorldUpdate::Society(SocietyUpdate::Rules(_) | SocietyUpdate::GoodsSent { loads: 0, to_allies: 0, .. }) => None,
        WorldUpdate::Society(update) => Some(format!("{update:?}")),
        _ => None,
    });
    let notices = client.notices.iter().filter(|notice| matches!(notice, Notice::Society(_)));
    updates.chain(notices.map(|notice| format!("{notice:?}"))).collect()
}

fn has_heard(client: &TestClient, expected: &SocietyNotice) -> bool {
    client.notices.iter().any(|notice| matches!(notice, Notice::Society(notice) if notice == expected))
}

fn proposal_of(client: &TestClient) -> Option<i64> {
    client.notices.iter().rev().find_map(|notice| match notice {
        Notice::Society(SocietyNotice::PactOffered { proposal, .. } | SocietyNotice::Invited { proposal, .. }) => {
            Some(*proposal)
        }
        _ => None,
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_third_player_gets_nothing_private() -> Result<()> {
    let game = game().await;
    let (_, mut lucius, rome) = governor(&game, "Lucius", 1).await?;
    let (_, mut livia, ostia) = governor(&game, "Livia", 2).await?;
    let (spying, mut spy, capri) = governor(&game, "Spy", 3).await?;

    done(&mut lucius, SocietyRequest::OfferPact { to: livia.account }).await?;
    livia.until("the offer", |client| proposal_of(client).is_some()).await?;
    let offer = proposal_of(&livia).context("no offer")?;
    // it is not for the spy, not even with its number
    assert_eq!(
        ask(&mut spy, SocietyRequest::Answer { proposal: offer, accept: true }).await?,
        Err(RequestError::NotFound)
    );
    assert_eq!(ask(&mut spy, SocietyRequest::Withdraw { proposal: offer }).await?, Err(RequestError::NotFound));
    done(&mut livia, SocietyRequest::Answer { proposal: offer, accept: true }).await?;
    let made = SocietyNotice::PactMade { with: livia.account };
    lucius.until("peace", |client| has_heard(client, &made)).await?;

    done(&mut lucius, SocietyRequest::FoundAlliance { name: "Foedus".into() }).await?;
    livia.notices.clear();
    done(&mut lucius, SocietyRequest::Invite { to: livia.account }).await?;
    livia.until("the invitation", |client| proposal_of(client).is_some()).await?;
    let invitation = proposal_of(&livia).context("no invitation")?;
    assert_eq!(
        ask(&mut spy, SocietyRequest::Answer { proposal: invitation, accept: true }).await?,
        Err(RequestError::NotFound)
    );
    done(&mut livia, SocietyRequest::Answer { proposal: invitation, accept: true }).await?;
    done(&mut lucius, write(Conversation::Player(livia.account), "secret of two")).await?;
    done(&mut livia, write(Conversation::Alliance, "secret of the alliance")).await?;
    let said = SocietyNotice::Message { with: Conversation::Alliance, by: livia.account };
    lucius.until("the message", |client| has_heard(client, &said)).await?;

    let gift = |from, to| SocietyRequest::SendGoods { from, to, resource: WHEAT, quantity: 5 };
    done(&mut lucius, gift(rome, ostia)).await?;
    let is_here = |notice: &Notice| matches!(notice, Notice::Society(SocietyNotice::GoodsArrived { quantity: 5, .. }));
    livia.until("the gift", |client| client.notices.iter().any(is_here)).await?;

    // what belongs to others, asked for by its number
    let (lucius_id, livia_id) = (lucius.account, livia.account);
    let read = |with| SocietyRequest::ReadMessages { with, known: 0 };
    for (what, refusal) in [
        (gift(rome, capri), RequestError::NotYours),
        (gift(ostia, capri), RequestError::NotYours),
        (gift(capri, 9999), RequestError::NotFound),
        (read(Conversation::Alliance), RequestError::NotFound),
        (write(Conversation::Alliance, "let me in"), RequestError::NotFound),
        (write(Conversation::Player(9999), "anybody?"), RequestError::NotFound),
        (write(Conversation::Player(i64::MIN), "anybody?"), RequestError::NotFound),
        (SocietyRequest::RemoveMember { account: livia_id }, RequestError::NotFound),
        (SocietyRequest::LeaveAlliance, RequestError::NotFound),
        (SocietyRequest::Invite { to: livia_id }, RequestError::Refused),
        (SocietyRequest::EndPact { with: lucius_id }, RequestError::NotFound),
        (SocietyRequest::Silence { account: 9999, silent: true }, RequestError::NotFound),
    ] {
        let shown = format!("{what:?}");
        assert_eq!(ask(&mut spy, what).await?, Err(refusal), "{shown}");
    }
    // their own conversations are empty
    let _ = ask(&mut spy, read(Conversation::Player(lucius_id))).await?;
    let _ = ask(&mut spy, read(Conversation::Player(livia_id))).await?;
    let is_empty = |told: &String| told == "History([])" || told.ends_with("unread: 0, last: 0 }");
    let told: Vec<String> = private(&spy).into_iter().filter(|told| !is_empty(told)).collect();
    assert_eq!(told, Vec::<String>::new());

    // nor does another visit tell more
    spy.close();
    let spy = game.join(&spying).await;
    assert_eq!(private(&spy), Vec::<String>::new());
    let alliances = |client: &TestClient| {
        let is_one = |update: &&WorldUpdate| matches!(update, WorldUpdate::Society(SocietyUpdate::Alliance(_)));
        client.other_updates.iter().filter(is_one).count()
    };
    assert_eq!(alliances(&spy), 1, "everybody knows who is in which alliance");
    assert_eq!(game.count("select count(*) from messages").await, 2);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn messages_wait_for_whoever_is_not_there() -> Result<()> {
    let game = game().await;
    let (_, mut lucius, _) = governor(&game, "Lucius", 1).await?;
    let (living, livia, _) = governor(&game, "Livia", 2).await?;
    let (livia_id, lucius_id) = (livia.account, lucius.account);
    livia.close();
    for text in ["salve", "\u{202e}nobody\u{200b} home?\n\u{7}", "vale"] {
        done(&mut lucius, write(Conversation::Player(livia_id), text)).await?;
    }
    // and the server starts again in between
    game.stop().await;
    game.start_again().await;
    let mut livia = game.join(&living).await;
    let with = Conversation::Player(lucius_id);
    let unread = |client: &TestClient| {
        client.other_updates.iter().rev().find_map(|update| match update {
            WorldUpdate::Society(SocietyUpdate::Conversation { with: other, unread, .. }) if *other == with => {
                Some(*unread)
            }
            _ => None,
        })
    };
    assert_eq!(unread(&livia), Some(3));
    done(&mut livia, SocietyRequest::ReadMessages { with, known: 0 }).await?;
    let history = livia.other_updates.iter().find_map(|update| match update {
        WorldUpdate::Society(SocietyUpdate::History(messages)) => Some(messages.clone()),
        _ => None,
    });
    let texts: Vec<String> = history.context("no answer")?.into_iter().map(|message| message.text).collect();
    assert_eq!(texts, ["salve", "nobody home?", "vale"]);
    assert_eq!(unread(&livia), Some(0));
    livia.close();
    let livia = game.join(&living).await;
    assert_eq!(unread(&livia), Some(0));
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_chat_is_there_for_whoever_comes_later() -> Result<()> {
    let program = env!("CARGO_BIN_EXE_claudius-fake-worker").as_ref();
    let game = Game::start_as(true, program, fake_places(8), |config| {
        config.limits.chat = Rate { per_second: 1000.0, burst: 1000.0 };
    })
    .await;
    let talkative = Player::new("Lucius");
    let mut lucius = game.join(&talkative).await;
    for number in 0..60 {
        lucius.send(&ClientMessage::Chat { text: format!("line {number}") });
        lucius.until("the own line", |client| client.chat.len() > number).await?;
    }
    let expected: Vec<(String, String)> =
        (10..60).map(|number| ("Lucius".to_string(), format!("line {number}"))).collect();
    // before the world is complete, and so it is known to be old
    assert_eq!(game.join(&Player::new("Livia")).await.chat, expected);
    lucius.close();
    game.stop().await;
    game.start_again().await;
    let mut lucius = game.join(&talkative).await;
    assert_eq!(lucius.chat, expected);
    lucius.send(&ClientMessage::Chat { text: "again".into() });
    lucius.until("a new line", |client| client.chat.len() == 51).await
}

#[tokio::test(flavor = "multi_thread")]
async fn floods_and_huge_texts() -> Result<()> {
    let program = env!("CARGO_BIN_EXE_claudius-fake-worker").as_ref();
    let game = Game::start_as(true, program, fake_places(8), |config| {
        config.limits.chat = Rate { per_second: 0.01, burst: 5.0 };
    })
    .await;
    let (player, mut lucius, _) = governor(&game, "Lucius", 1).await?;
    let (_, mut livia, _) = governor(&game, "Livia", 2).await?;
    let to = Conversation::Player(livia.account);
    let mut results = Vec::new();
    for number in 0..40 {
        results.push(ask(&mut lucius, write(to, &format!("buy my wine {number}"))).await?);
    }
    let sent = results.iter().filter(|result| result.is_ok()).count();
    assert!((20..=22).contains(&sent), "{sent} messages in a moment");
    assert_eq!(results.last(), Some(&Err(RequestError::RateLimited)));
    let count = game.count("select count(*) from messages").await;
    assert_eq!(count, sent as i64);

    // the chat of the empire has its own limit
    for number in 0..40 {
        lucius.send(&ClientMessage::Chat { text: format!("wine {number}") });
    }
    // and nobody is asked again and again
    let offer = SocietyRequest::OfferPact { to: livia.account };
    for _ in 0..3 {
        livia.notices.clear();
        done(&mut lucius, offer.clone()).await?;
        livia.until("an offer", |client| proposal_of(client).is_some()).await?;
        let proposal = proposal_of(&livia).context("no offer")?;
        done(&mut livia, SocietyRequest::Answer { proposal, accept: false }).await?;
    }
    assert_eq!(ask(&mut lucius, offer).await?, Err(RequestError::LimitReached));
    assert!((1..=6).contains(&lucius.chat.len()), "{} lines", lucius.chat.len());

    // too long for a line: cut. Too long for anything honest: goodbye
    let long = "é".repeat(MAX_CHAT + 50);
    livia
        .request(|request| ClientMessage::Society { request, what: write(Conversation::Player(1), &long) })
        .await?
        .ok();
    let longest = "select coalesce(max(char_length(text)), 0)::bigint from messages";
    assert!(game.count(longest).await <= MAX_CHAT as i64);
    let huge = SocietyRequest::FoundAlliance { name: "V".repeat(MAX_NAME * 4 + 1) };
    lucius.send(&ClientMessage::Society { request: 900, what: huge });
    assert_eq!(lucius.end().await?, Some(GoodbyeReason::Misbehaving));
    let mut lucius = game.join(&player).await;
    lucius.send(&ClientMessage::Society { request: 901, what: write(to, &"x".repeat(MAX_CHAT * 4 + 1)) });
    assert_eq!(lucius.end().await?, Some(GoodbyeReason::Misbehaving));
    assert_eq!(game.count("select count(*) from alliances").await, 0);
    Ok(())
}
