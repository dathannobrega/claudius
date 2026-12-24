//! The client against a scripted server, over the real transports.

mod script;

use claudius_net::abi::{
    BlockadeEndCode, CloseCode, ErrorCode, EventType, GoalEvent, HelpEndCode, HelpEvent, Language, MissionCode,
    PeaceCode, ReplyCode, SocietyNoticeCode, State, WorkEvent, SIDE_BUY, SIDE_SELL,
};
use claudius_net::Client;
use claudius_protocol::*;
use claudius_transport::{fingerprint, Incoming, Limits};
use script::common::{soon, Server, TempDir};
use script::*;
use std::time::Duration;
use tokio::time::sleep;

#[tokio::test(flavor = "multi_thread")]
async fn first_visit_asks_and_the_second_does_not() {
    let server = Server::start(Limits::default()).await;
    let dir = TempDir::new();
    let mut player = Player::new(&dir);
    for accept in [false, true] {
        player.connect(&server, "Marcus");
        assert_eq!(player.client.state(), State::Connecting);
        player.state(State::ConfirmServer).await;
        assert_eq!(player.client.fingerprint(), fingerprint(&server.key));
        // the server did not hear a word
        assert_eq!(soon(server.accept().await.receiver.recv()).await, None);
        player.client.confirm_server(accept);
        if !accept {
            assert_eq!(player.client.state(), State::Offline);
        }
    }
    let guest = Guest::login(&server).await;
    assert_eq!(guest.hello.name, "Marcus");
    assert_eq!((guest.hello.protocol, guest.hello.sim_build.as_str()), (PROTOCOL_VERSION, BUILD));
    player.state(State::Online).await;
    assert_eq!(player.client.server_name(), "Test empire");
    assert_eq!(player.client.stats().is_quic, 1);
    drop(player);

    // another day
    let mut player = Player::new(&dir);
    player.connect(&server, "");
    let again = Guest::login(&server).await;
    assert_eq!(again.hello.public_key, guest.hello.public_key);
    player.state(State::Online).await;
    assert!(!player.seen.contains(&State::ConfirmServer));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_with_another_key_hears_nothing() {
    let dir = TempDir::new();
    let mut player = Player::new(&dir);
    let server = Server::start(Limits::default()).await;
    let known = format!("127.0.0.1:{} {}\n", server.addr().port(), "ab".repeat(32));
    std::fs::write(dir.0.join("known_servers"), &known).unwrap();
    drop(player);
    player = Player::new(&dir);
    player.connect(&server, "Marcus");
    let event = player.state(State::Failed).await;
    assert_eq!(player.client.error(), ErrorCode::ServerChanged);
    assert!(!event.text.is_empty());
    // accepting now is too late
    player.client.confirm_server(true);
    player.quiet(300).await;
    assert_eq!(player.client.state(), State::Failed);
    assert_eq!(std::fs::read_to_string(dir.0.join("known_servers")).unwrap(), known);

    // the address of an invitation says which key is the good one
    player.client.connect(&format!("claudius://127.0.0.1:{}#spki={}", server.addr().port(), "cd".repeat(32)), "Marcus");
    player.state(State::Failed).await;
    assert_eq!(player.client.error(), ErrorCode::ServerChanged);
    player.client.connect(&invitation(&server), "Marcus");
    let _guest = Guest::login(&server).await;
    player.state(State::Online).await;
    assert!(!player.seen.contains(&State::ConfirmServer));
    assert!(std::fs::read_to_string(dir.0.join("known_servers")).unwrap() != known);
}

#[tokio::test(flavor = "multi_thread")]
async fn bad_addresses_and_dead_servers_fail() {
    let dir = TempDir::new();
    let mut player = Player::new(&dir);
    player.client.connect("not an address", "Marcus");
    assert_eq!((player.client.state(), player.client.error()), (State::Failed, ErrorCode::BadAddress));
    player.state(State::Failed).await;
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    player.client.connect(&format!("127.0.0.1:{port}"), "Marcus");
    player.state(State::Failed).await;
    assert_eq!(player.client.error(), ErrorCode::Unreachable);
    // cancelled in the middle
    player.client.connect(&format!("127.0.0.1:{port}"), "Marcus");
    player.client.disconnect();
    player.quiet(2500).await;
    assert_eq!((player.client.state(), player.client.error()), (State::Offline, ErrorCode::None));
}

#[tokio::test(flavor = "multi_thread")]
async fn refusals_at_the_door_are_explained() {
    let server = Server::start(Limits::default()).await;
    let dir = TempDir::new();
    let mut player = Player::new(&dir);
    for (reason, code) in [
        (GoodbyeReason::ProtocolMismatch, ErrorCode::UpdateNeeded),
        (GoodbyeReason::SimulationMismatch, ErrorCode::UpdateNeeded),
        (GoodbyeReason::BadSignature, ErrorCode::Kicked),
        (GoodbyeReason::NameInvalid, ErrorCode::NameInvalid),
        (GoodbyeReason::NameTaken, ErrorCode::NameTaken),
        (GoodbyeReason::ServerFull, ErrorCode::ServerFull),
        (GoodbyeReason::Misbehaving, ErrorCode::Kicked),
        (GoodbyeReason::ShuttingDown, ErrorCode::Lost),
    ] {
        player.client.connect(&invitation(&server), "Marcus");
        let mut connection = server.accept().await;
        if reason != GoodbyeReason::ServerFull {
            // a full server does not even listen
            assert!(matches!(soon(connection.receiver.recv()).await, Some(Incoming::Control(_))));
        }
        let goodbye = ServerMessage::Goodbye { reason, detail: "because".into() };
        connection.sender.send(encode(&goodbye)).unwrap();
        drop(connection);
        let event = player.state(State::Failed).await;
        assert_eq!((player.client.error(), event.text.as_str()), (code, "because"), "{reason:?}");
    }
    let accepting = tokio::time::timeout(Duration::from_millis(500), server.listener.accept());
    assert!(accepting.await.is_err(), "it must not try again by itself");
}

/// The new version of a game comes out before the server is updated. The next version of these tests brings the great works.
#[tokio::test(flavor = "multi_thread")]
async fn an_older_server_is_not_asked_for_what_it_does_not_know() {
    let server = Server::start(Limits::default()).await;
    let future = Dialect::of_the_future(&[("ClientMessage", "Works")]);
    let dir = TempDir::new();
    let mut player = Player::who_speaks(&dir, future);
    player.client.connect(&invitation(&server), "Marcus");
    let mut guest = Guest::login(&server).await;
    assert_eq!(guest.hello.protocol, PROTOCOL_VERSION + 1);
    player.state(State::Online).await;

    let gift = player.client.give_to_work(1, 7, 10);
    assert_eq!(player.reply(gift).await, (ReplyCode::RealmTooOld, 0));
    let order = player.client.cancel_order(5);
    // this is the first thing that the server hears
    let ClientMessage::CancelOrder { order: 5, .. } = guest.next().await else { panic!("something else came") };
    guest.reply(order, Ok(ReplyValue::Done));
    assert_eq!(player.reply(order).await, (ReplyCode::Ok, 0));

    // it needs something that this server does not have
    let mut demanding = future;
    demanding.oldest = PROTOCOL_VERSION + 1;
    let dir = TempDir::new();
    let mut player = Player::who_speaks(&dir, demanding);
    player.client.connect(&invitation(&server), "Marcus");
    let _guest = Guest::greet(&server, PROTOCOL_VERSION).await;
    player.state(State::Failed).await;
    assert_eq!(player.client.error(), ErrorCode::UpdateNeeded);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_empire_is_shown_when_complete_and_follows_the_updates() {
    let server = Server::start(Limits::default()).await;
    let dir = TempDir::new();
    let mut player = Player::new(&dir);
    player.client.connect(&invitation(&server), "Marcus");
    let mut guest = Guest::enter(&server).await;
    guest.world(vec![slot(1, Some(10)), slot(2, Some(11)), slot(3, None), city(10, 1, ACCOUNT), city(11, 2, 99)]);
    player.state(State::LoggingIn).await;
    player.quiet(100).await;
    assert_eq!(player.client.slots().len(), 0, "not complete yet");
    guest.world(vec![order(5, 11, 7, 30), order(6, 10, 7, 20), WorldUpdate::SyncDone]);
    player.state(State::Online).await;
    player.until(EventType::WorldChanged).await;
    assert_eq!(player.client.slots().len(), 3);
    let cities: Vec<_> = player.client.cities().iter().map(|city| (city.id, city.mine)).collect();
    assert_eq!(cities, [(10, 1), (11, 0)]);
    let orders: Vec<_> = player.client.orders().iter().map(|order| (order.id, order.mine)).collect();
    assert_eq!(orders, [(6, 1), (5, 0)]);

    // the lists only change when polling
    guest.world(vec![WorldUpdate::OrderGone(6), order(7, 11, 7, 10)]);
    sleep(Duration::from_millis(200)).await;
    assert_eq!(player.client.orders()[0].id, 6);
    player.until(EventType::WorldChanged).await;
    assert_eq!(player.client.orders().iter().map(|order| order.id).collect::<Vec<_>>(), [7, 5]);

    guest.send(ServerMessage::Chat { from: "Gaius".into(), text: "ave".into(), at: 5 });
    let chat = player.until(EventType::Chat).await;
    assert_eq!((chat.name.as_str(), chat.text.as_str(), chat.time), ("Gaius", "ave", 5));
    for (mission, kind) in
        [(Mission::Siege, EventType::ArmyApproaching), (Mission::Blockade, EventType::FleetApproaching)]
    {
        let notice = Notice::ArmyApproaching { march: 1, city: 10, arrives: 77, soldiers: 32, mission };
        guest.send(ServerMessage::Notice(notice));
        let event = player.until(kind).await;
        assert_eq!((event.id, event.city, event.time, event.value), (1, 10, 77, 32));
    }
    let notice = Notice::TradeDone { city: 10, side: Side::Sell, resource: 7, quantity: 3, unit_price: 20 };
    guest.send(ServerMessage::Notice(notice));
    let event = player.until(EventType::TradeDone).await;
    assert_eq!((event.city, event.side, event.resource, event.value, event.id), (10, 1, 7, 3, 20));
    let reason = RequestError::NoMoney;
    guest.send(ServerMessage::Notice(Notice::TradeFailed {
        city: 10,
        side: Side::Buy,
        resource: 7,
        quantity: 3,
        reason,
    }));
    let event = player.until(EventType::TradeFailed).await;
    let expected = (10, 0, 7, ReplyCode::NoMoney as i32, 3);
    assert_eq!((event.city, event.side, event.resource, event.value, event.id), expected);
    guest.send(ServerMessage::Notice(Notice::ArmyTooSmall { march: 4, city: 10, soldiers: 9, needed: 40 }));
    let event = player.until(EventType::ArmyTooSmall).await;
    assert_eq!((event.id, event.city, event.value, event.extra), (4, 10, 9, 40));

    // allies
    let (march, from, city, soldiers) = (4, 11, 10, 32);
    let reason = HelpEnd::NoAlliance;
    let (kind, no_alliance) = (|kind: HelpEvent| kind as i32, HelpEndCode::NoAlliance as i32);
    for (notice, expected) in [
        (Notice::HelpComing { march, from, city, soldiers, arrives: 77 }, (kind(HelpEvent::Coming), 11, 32, 0, 77)),
        (Notice::HelpArrived { march, from, city, soldiers, battle: None }, (kind(HelpEvent::Arrived), 11, 32, 0, 0)),
        (
            Notice::HelpArrived { march, from, city, soldiers, battle: Some(9) },
            (kind(HelpEvent::Arrived), 11, 32, 1, 0),
        ),
        (Notice::HelpLeft { march, from, city, soldiers, reason }, (kind(HelpEvent::Left), 11, 32, no_alliance, 0)),
        (Notice::GarrisonChanged { march, city, allied_soldiers: 0 }, (kind(HelpEvent::Changed), 4, 0, 0, 0)),
        (Notice::HelpFought { battle: 9, city, won: true, soldiers, losses: 3 }, (kind(HelpEvent::Won), 9, 32, 3, 0)),
        (
            Notice::HelpFought { battle: 9, city, won: false, soldiers: 0, losses: 3 },
            (kind(HelpEvent::Lost), 9, 0, 3, 0),
        ),
    ] {
        guest.send(ServerMessage::Notice(notice));
        let event = player.until(EventType::Help).await;
        assert_eq!((event.side, event.id, event.value, event.extra, event.time), expected);
        assert_eq!(event.city, 10);
    }

    // at sea
    guest.send(ServerMessage::Notice(Notice::FleetUnpaid { march: 4, city: 10, denarii: 500 }));
    let event = player.until(EventType::FleetUnpaid).await;
    assert_eq!((event.id, event.city, event.value), (4, 10, 500));
    guest.send(ServerMessage::Notice(Notice::BlockadeStarted { blockade: 3, port: 10, ends: 99, soldiers: 32 }));
    let event = player.until(EventType::BlockadeStarted).await;
    assert_eq!((event.id, event.city, event.time, event.value), (3, 10, 99, 32));
    let reason = BlockadeEnd::Broken;
    guest.send(ServerMessage::Notice(Notice::BlockadeOver { blockade: 3, port: 10, reason, captured: 12 }));
    let event = player.until(EventType::BlockadeOver).await;
    assert_eq!((event.id, event.city, event.value, event.extra), (3, 10, BlockadeEndCode::Broken as i32, 12));
    guest.send(ServerMessage::Notice(Notice::CargoHeld { port: 10, resource: 7, held: 8, captured: 2, until: 99 }));
    let event = player.until(EventType::CargoHeld).await;
    assert_eq!((event.city, event.resource, event.value, event.extra, event.time), (10, 7, 8, 2, 99));
    guest.send(ServerMessage::Notice(Notice::SeaBattle { port: 10, won: true, losses: 5, enemy_losses: 24 }));
    let event = player.until(EventType::SeaBattle).await;
    assert_eq!((event.city, event.value, event.extra, event.id), (10, 1, 5, 24));

    // outside of the walls
    guest.send(ServerMessage::Notice(Notice::CargoLost { city: 10, resource: 7, lost: 7, left: 129 }));
    let event = player.until(EventType::CargoLost).await;
    assert_eq!((event.city, event.resource, event.value, event.extra), (10, 7, 7, 129));
    guest.send(ServerMessage::Notice(Notice::CargoSacked { battle: 7, city: 10, lost: 150, taken: 20 }));
    let event = player.until(EventType::CargoSacked).await;
    assert_eq!((event.id, event.city, event.value, event.extra), (7, 10, 150, 20));
}

#[tokio::test(flavor = "multi_thread")]
async fn what_goods_cost_and_what_waits_outside() {
    let server = Server::start(Limits::default()).await;
    let dir = TempDir::new();
    let mut player = Player::new(&dir);
    player.client.connect(&invitation(&server), "Marcus");
    let mut guest = Guest::enter(&server).await;
    let point = |at| PricePoint { at, sells_at: 62, buys_at: 45 };
    let news = News { id: 3, resource: 7, percent: 140, starts: 50, ends: 90 };
    let outside = Outside { city: 10, resource: 7, loads: 136, loses: 7, loses_at: Some(99) };
    guest.world(vec![
        WorldUpdate::Price(Price { resource: 7, points: vec![point(1), point(2)] }),
        WorldUpdate::LastTrade(LastTrade { resource: 7, unit_price: 58, at: 2 }),
        WorldUpdate::News(news),
        WorldUpdate::Outside(outside),
        WorldUpdate::OutsideTotal { city: 10, loads: 136 },
        WorldUpdate::SyncDone,
    ]);
    player.state(State::Online).await;
    player.until(EventType::WorldChanged).await;
    let price = player.client.prices()[0];
    assert_eq!((price.resource, price.sells_at, price.buys_at, price.last_price, price.points), (7, 62, 45, 58, 2));
    assert_eq!(player.client.price_point(7, 0).unwrap().at, 1);
    assert_eq!((player.client.price_point(7, 2), player.client.price_point(-1, 0)), (None, None));
    assert_eq!((player.client.news()[0].percent, player.client.outside()[0].loses_at), (140, 99));

    // only what happens from now on is told
    guest.world(vec![WorldUpdate::News(News { id: 4, resource: 17, percent: 70, ..news })]);
    let event = player.until(EventType::News).await;
    assert_eq!((event.id, event.resource, event.value, event.time), (4, 17, 70, 50));
    guest.world(vec![
        WorldUpdate::NewsGone(3),
        WorldUpdate::NewsGone(4),
        WorldUpdate::Outside(Outside { loads: 0, ..outside }),
    ]);
    player.poll_for(100).await;
    assert_eq!((player.client.news().len(), player.client.outside().len()), (0, 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn rules_that_buy_and_sell_by_themselves() {
    let server = Server::start(Limits::default()).await;
    let dir = TempDir::new();
    let mut player = Player::new(&dir);
    player.client.connect(&invitation(&server), "Marcus");
    let mut guest = Guest::enter(&server).await;
    let rule = TradeRule { resource: 7, side: Side::Sell, unit_price: 70, amount: 10 };
    let status = RuleStatus { city: 10, rule, state: RuleState::Trading, loads: 32, denarii: 5790 };
    let limits = RuleLimits { city: 10, budget: 6000, is_paused: false, spent: 1850, treasury: 500 };
    let order = |id| Order { id, city: 10, side: Side::Sell, resource: 7, remaining: 10, unit_price: 70 };
    guest.world(vec![
        WorldUpdate::Order(order(3)),
        WorldUpdate::Order(order(4)),
        WorldUpdate::TradeRules(RuleUpdate::Rule(status)),
        WorldUpdate::TradeRules(RuleUpdate::Limits(limits)),
        WorldUpdate::TradeRules(RuleUpdate::Order(4)),
        WorldUpdate::SyncDone,
    ]);
    player.state(State::Online).await;
    player.until(EventType::WorldChanged).await;
    let known = player.client.trade_rules()[0];
    assert_eq!((known.city, known.resource, known.side, known.unit_price, known.amount), (10, 7, SIDE_SELL, 70, 10));
    assert_eq!((known.state, known.loads, known.denarii), (RuleState::Trading as i32, 32, 5790));
    let known = player.client.rule_limits(10).unwrap();
    assert_eq!((known.budget, known.is_paused, known.spent, known.treasury), (6000, 0, 1850, 500));
    assert_eq!((player.client.is_of_rule(3), player.client.is_of_rule(4)), (false, true));

    let asked = [
        player.client.set_trade_rule(10, SIDE_BUY, 7, 62, 40),
        player.client.remove_trade_rule(10, 7),
        player.client.limit_trade_rules(10, 2000, true),
    ];
    let rule = TradeRule { resource: 7, side: Side::Buy, unit_price: 62, amount: 40 };
    let expected = [
        RuleRequest::Set { city: 10, rule },
        RuleRequest::Remove { city: 10, resource: 7 },
        RuleRequest::Limit { city: 10, budget: 2000, is_paused: true },
    ];
    for (asked, expected) in asked.into_iter().zip(expected) {
        assert_eq!(guest.next().await, ClientMessage::TradeRules { request: asked as u32, what: expected });
    }
    // neither a good that does not exist nor a side
    for asked in [player.client.set_trade_rule(10, 5, 7, 62, 40), player.client.remove_trade_rule(10, 99)] {
        assert_eq!(player.reply(asked).await.0, ReplyCode::Invalid);
    }
    guest.world(vec![WorldUpdate::OrderGone(4), WorldUpdate::TradeRules(RuleUpdate::Gone { city: 10, resource: 7 })]);
    player.poll_for(100).await;
    assert!(player.client.trade_rules().is_empty() && !player.client.is_of_rule(4));
}

#[tokio::test(flavor = "multi_thread")]
async fn what_rome_asks_for_and_who_is_the_first() {
    let server = Server::start(Limits::default()).await;
    let dir = TempDir::new();
    let mut player = Player::new(&dir);
    player.client.connect(&invitation(&server), "Marcus");
    let mut guest = Guest::enter(&server).await;
    let request = RomanRequest {
        id: 5,
        kind: RequestKind::Sell,
        resource: 7,
        target: 9,
        progress: 4,
        denarii: 80,
        glory: 3,
        step: 0,
    };
    let title = |account, ranking, place| {
        let name = format!("Player {account}");
        Title { season: 2, ranking, place, account, name, value: 70 }
    };
    let titles = vec![title(99, Ranking::War, 2), title(99, Ranking::Trade, 1), title(ACCOUNT, Ranking::People, 3)];
    let (city_of, requests) = (10, vec![request]);
    assert_eq!(player.client.goals(), None);
    guest.world(vec![
        slot(1, Some(10)),
        slot(2, Some(11)),
        city(10, 1, ACCOUNT),
        city(11, 2, 99),
        WorldUpdate::Goals(GoalUpdate::Season { number: 3, ends: 77 }),
        WorldUpdate::Goals(GoalUpdate::Titles(titles)),
        WorldUpdate::Goals(GoalUpdate::Glory { season: 6, total: 60 }),
        WorldUpdate::Goals(GoalUpdate::Requests { city: city_of, requests, next: None, exchange: 5, paid: 1, most: 2 }),
        WorldUpdate::SyncDone,
    ]);
    player.state(State::Online).await;
    player.until(EventType::WorldChanged).await;
    let goals = player.client.goals().unwrap();
    assert_eq!((goals.season, goals.ends, goals.season_glory, goals.total_glory), (3, 77, 6, 60));
    let asked = player.client.roman_requests()[0];
    assert_eq!((asked.id, asked.city, asked.kind, asked.resource), (5, 10, RequestKind::Sell as i32, 7));
    assert_eq!((asked.target, asked.progress, asked.denarii, asked.glory, asked.step), (9, 4, 80, 3, 0));
    let state = player.client.requests_state(10).unwrap();
    assert_eq!((state.next, state.exchange, state.paid, state.most), (0, 5, 1, 2));
    assert_eq!(player.client.requests_state(11), None);
    // the best title of each governor is beside the names of all his cities
    let best = player.client.title_of(11).unwrap();
    assert_eq!((best.ranking, best.place, best.mine), (Ranking::Trade as i32, 1, 0));
    assert_eq!(player.client.title_of(10).map(|title| title.mine), Some(1));
    assert_eq!(player.client.title_of(12), None);

    for (ask, expected) in [
        (player.client.exchange_request(5), GoalRequest::Exchange { id: 5 }),
        (player.client.ask_rankings(), GoalRequest::Rankings),
        (player.client.ask_hall(), GoalRequest::HallOfFame),
    ] {
        assert_eq!(guest.next().await, ClientMessage::Goals { request: ask as u32, what: expected });
        guest.reply(ask, Ok(ReplyValue::Done));
        assert_eq!(player.reply(ask).await, (ReplyCode::Ok, 0));
    }
    let (ranking, top) = (Ranking::War, vec![Standing { account: 99, name: "Gaius".into(), value: 500 }]);
    guest.world(vec![
        WorldUpdate::Goals(GoalUpdate::Ranking { ranking, top, place: 12, value: 20 }),
        WorldUpdate::Goals(GoalUpdate::HallOfFame(vec![title(99, Ranking::Glory, 1)])),
    ]);
    guest.send(ServerMessage::Notice(Notice::Goals(GoalNotice::Fulfilled { city: 10, request, paid: 60 })));
    // it was said after the lists, so they are here too
    let event = player.until(EventType::Goals).await;
    assert_eq!((event.side, event.city, event.value, event.extra), (GoalEvent::Fulfilled as i32, 10, 60, 3));
    assert_eq!((event.id, event.resource, event.time, event.request), (RequestKind::Sell as i64, 7, 9, 0));
    let rows: Vec<_> = player.client.standings().iter().map(|row| (row.place, row.mine, row.value)).collect();
    assert_eq!(rows, [(1, 0, 500), (12, 1, 20)]);
    assert_eq!(player.client.hall().len(), 1);
    let notice = GoalNotice::Title { season: 3, ranking: Ranking::Culture, place: 2 };
    guest.send(ServerMessage::Notice(Notice::Goals(notice)));
    let event = player.until(EventType::Goals).await;
    let expected = (GoalEvent::Title as i32, 2, Ranking::Culture as i32, 3);
    assert_eq!((event.side, event.value, event.extra, event.id), expected);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_great_work() {
    let server = Server::start(Limits::default()).await;
    let dir = TempDir::new();
    let mut player = Player::new(&dir);
    player.client.connect(&invitation(&server), "Marcus");
    let mut guest = Guest::enter(&server).await;
    assert_eq!(player.client.work(), None);
    let standing = |account, value| Standing { account, name: format!("Player {account}"), value };
    let work = |stage, given| Work {
        season: 3,
        kind: WorkKind::Road,
        place: "Brundisium".into(),
        x: 540,
        y: 470,
        stage,
        stages: 3,
        opens: 11,
        limited_until: 22,
        ends: 33,
        needs: vec![
            WorkNeed { resource: 0, asked: 20_000, given, most: 9000 },
            WorkNeed { resource: 14, asked: 100, given: 5, most: 30 },
        ],
        builders: vec![standing(99, 800), standing(ACCOUNT, 700)],
    };
    let boon = WorkBoon { kind: WorkKind::Lighthouse, percent: 20, until: 44 };
    let share = WorkShare { resource: 0, given: 500, on_way: 200 };
    let mine = |shares, value| {
        let boons = vec![boon];
        WorkUpdate::Mine { shares, value, builder_from: 4000, boons, stage_percent: 10 }
    };
    let monument = Monument {
        season: 2,
        kind: WorkKind::Lighthouse,
        place: "Ostia".into(),
        x: 420,
        y: 440,
        stages_done: 2,
        stages: 3,
        builders: vec!["Livia".into(), "Gaius".into()],
    };
    guest.world(vec![
        WorldUpdate::Works(WorkUpdate::Work(work(1, 500))),
        WorldUpdate::Works(mine(vec![share], 500)),
        WorldUpdate::Works(WorkUpdate::Monuments(vec![monument])),
        WorldUpdate::SyncDone,
    ]);
    player.state(State::Online).await;
    player.until(EventType::WorldChanged).await;
    let seen = player.client.work().unwrap();
    assert_eq!((seen.season, seen.kind, seen.x, seen.y, seen.stage, seen.stages), (3, 1, 540, 470, 1, 3));
    assert_eq!((seen.opens, seen.limited_until, seen.ends), (11, 22, 33));
    assert_eq!((seen.my_value, seen.builder_from, seen.stage_percent), (500, 4000, 10));
    assert_eq!(&seen.place[..11], b"Brundisium\0");
    let needs: Vec<_> = player.client.work_needs().iter().map(|n| (n.resource, n.asked, n.mine, n.on_way)).collect();
    assert_eq!(needs, [(0, 20_000, 500, 200), (14, 100, 0, 0)]);
    let builders: Vec<_> = player.client.work_builders().iter().map(|b| (b.place, b.mine, b.value)).collect();
    assert_eq!(builders, [(1, 0, 800), (2, 1, 700)]);
    let boons: Vec<_> = player.client.work_boons().iter().map(|b| (b.kind, b.percent, b.until)).collect();
    assert_eq!(boons, [(0, 20, 44)]);
    let monument = player.client.monuments()[0];
    assert_eq!((monument.season, monument.stages_done, &monument.builders[1][..6]), (2, 2, &b"Gaius\0"[..]));
    assert_eq!(monument.builders[2][0], 0);

    // denarii are the resource 0, and what is no resource does not leave
    for resource in [0, 14] {
        let ask = player.client.give_to_work(10, resource, 5);
        let what = WorkRequest::Give { city: 10, resource: resource as u8, quantity: 5 };
        assert_eq!(guest.next().await, ClientMessage::Works { request: ask as u32, what });
        guest.reply(ask, Ok(ReplyValue::Done));
        assert_eq!(player.reply(ask).await, (ReplyCode::Ok, 0));
    }
    let wrong = player.client.give_to_work(10, -3, 5);
    assert_eq!(player.reply(wrong).await, (ReplyCode::Invalid, 0));

    let (kind, place) = (WorkKind::Road, "Brundisium".to_owned());
    for notice in [
        WorkNotice::Given { city: 10, resource: 14, quantity: 5, glory: 2 },
        WorkNotice::Missing { city: 10, resource: 14 },
        WorkNotice::StageDone { kind, place: place.clone(), stage: 1, stages: 3, percent: 10, until: 55 },
        WorkNotice::StageBegins { kind, place, stage: 2, stages: 3 },
    ] {
        guest.send(ServerMessage::Notice(Notice::Works(notice)));
    }
    let event = player.until(EventType::Works).await;
    assert_eq!((event.side, event.city, event.resource), (WorkEvent::Given as i32, 10, 14));
    assert_eq!((event.value, event.extra), (5, 2));
    let event = player.until(EventType::Works).await;
    assert_eq!((event.side, event.city, event.resource), (WorkEvent::Missing as i32, 10, 14));
    let event = player.until(EventType::Works).await;
    assert_eq!((event.side, event.id, event.value, event.extra), (WorkEvent::StageDone as i32, 1, 1, 3));
    assert_eq!((event.request, event.time, &event.name[..]), (10, 55, "Brundisium"));
    let event = player.until(EventType::Works).await;
    assert_eq!((event.side, event.id, event.value, event.extra), (WorkEvent::StageBegins as i32, 1, 2, 3));

    // the next stage has nothing of the player, and in the end there is no work. What is said after a list has it
    let missing = || ServerMessage::Notice(Notice::Works(WorkNotice::Missing { city: 10, resource: 14 }));
    guest.world(vec![WorldUpdate::Works(WorkUpdate::Work(work(2, 0)))]);
    guest.send(missing());
    player.until(EventType::Works).await;
    assert_eq!((player.client.work_needs()[0].mine, player.client.work().unwrap().my_value), (0, 0));
    guest.world(vec![WorldUpdate::Works(WorkUpdate::NoWork)]);
    guest.send(missing());
    player.until(EventType::Works).await;
    assert_eq!((player.client.work(), player.client.work_needs().len()), (None, 0));
}

/// The game goes on without a panel that it can not show, and a button that nobody ever described is not pressed.
#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_panel_is_left_out() {
    let server = Server::start(Limits::default()).await;
    let dir = TempDir::new();
    let mut player = Player::new(&dir);
    player.client.connect(&invitation(&server), "Marcus");
    let mut guest = Guest::login(&server).await;
    player.state(State::Online).await;
    let words = |text: &str| Words { en: text.into(), es: format!("{text} es"), pt: format!("{text} pt") };
    let panel = |name: &str| Panel {
        name: name.into(),
        title: words("Title"),
        parts: vec![PanelPart::Number {
            name: "loads".into(),
            text: words("Loads"),
            min: 1,
            max: 9,
            step: 1,
            start: 2,
        }],
        buttons: vec![PanelButton { name: "sell".into(), text: words("Sell"), act: PanelAct::Ask, why_not: None }],
    };
    let good = |name| WorldUpdate::Panel(SealedPanel::new(&panel(name)).unwrap());
    // half of one, a kind of part that nobody knows, and one whose text is an address
    let bytes = encode(&panel("bad"));
    let half = bytes[..bytes.len() / 2].to_vec();
    let mut unknown = bytes.clone();
    let part = unknown.windows(6).position(|bytes| bytes == b"\x05loads").unwrap() - 1;
    unknown[part] = 77;
    let address = encode(&Panel { title: words("www.example.org"), ..panel("bad") });
    let wrong = [half, unknown, address].map(|bytes| WorldUpdate::Panel(SealedPanel::from_bytes(bytes)));
    let [half, unknown, address] = wrong;
    guest.world(vec![good("first"), half, unknown, address, good("second")]);
    let mut reasons = Vec::new();
    for _ in 0..3 {
        reasons.push(player.until(EventType::PanelIgnored).await.text);
    }
    assert!(reasons[2].contains("address"), "{reasons:?}");
    assert_eq!((player.client.panel_count(), player.client.state()), (2, State::Online));
    let second = player.client.panel(1, Language::Portuguese).unwrap();
    assert!(second.name.starts_with(b"second\0") && second.title.starts_with(b"Title pt\0"));

    let numbers = || vec![PanelNumber { name: "loads".into(), value: 4 }];
    let request = player.client.press_panel_button("second".into(), "sell".into(), numbers());
    let what = PanelRequest::Press { panel: "second".into(), button: "sell".into(), numbers: numbers() };
    assert_eq!(guest.next().await, ClientMessage::Panel { request: request as u32, what });
    guest.reply(request, Err(RequestError::NoGoods));
    assert_eq!(player.reply(request).await, (ReplyCode::NoGoods, 0));
    for (panel, button) in [("", "sell"), ("second", ""), ("second", &"x".repeat(MAX_PANEL_NAME + 1)[..])] {
        let request = player.client.press_panel_button(panel.into(), button.into(), numbers());
        assert_eq!(player.reply(request).await, (ReplyCode::Invalid, 0));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn requests_are_answered_once() {
    let server = Server::start(Limits::default()).await;
    let dir = TempDir::new();
    let mut player = Player::new(&dir);
    // without a server
    let request = player.client.cancel_order(1);
    assert!(request > 0);
    assert_eq!(player.reply(request).await, (ReplyCode::Internal, 0));

    player.client.connect(&invitation(&server), "Marcus");
    let mut guest = Guest::login(&server).await;
    player.state(State::Online).await;
    let request = player.client.found_city(3, " Nova Roma ");
    let message = guest.next().await;
    assert_eq!(message, ClientMessage::FoundCity { request: request as u32, slot: 3, name: "Nova Roma".into() });
    guest.reply(request, Ok(ReplyValue::CityFounded(12)));
    guest.reply(request, Err(RequestError::NoMoney));
    guest.reply(12345, Ok(ReplyValue::Done));
    assert_eq!(player.reply(request).await, (ReplyCode::Ok, 12));
    player.quiet(100).await;

    let request = player.client.place_order(10, 1, 7, 4, 50);
    let expected = ClientMessage::PlaceOrder {
        request: request as u32,
        city: 10,
        side: Side::Sell,
        resource: 7,
        quantity: 4,
        unit_price: 50,
    };
    assert_eq!(guest.next().await, expected);
    guest.reply(request, Err(RequestError::NoGoods));
    assert_eq!(player.reply(request).await, (ReplyCode::NoGoods, 0));
    let mut marches = Vec::new();
    for (demand, expected) in [(0, None), (10, Some(10))] {
        let march = player.client.send_march(10, 11, &[4, 5], demand);
        let (request, formations) = (march as u32, vec![4, 5]);
        let expected = ClientMessage::SendMarch { request, from: 10, to: 11, formations, demand: expected };
        assert_eq!(guest.next().await, expected);
        marches.push(march);
    }

    let fleet = player.client.send_fleet(10, 11, &[4, 5], MissionCode::Escort as i32);
    let (request, formations, mission) = (fleet as u32, vec![4, 5], Mission::Escort);
    assert_eq!(guest.next().await, ClientMessage::SendFleet { request, from: 10, to: 11, formations, mission });
    guest.reply(fleet, Err(RequestError::Truce));
    assert_eq!(player.reply(fleet).await, (ReplyCode::Truce, 0));

    let help = player.client.reinforce(10, 11, &[4, 5]);
    let (request, formations) = (help as u32, vec![4, 5]);
    assert_eq!(guest.next().await, ClientMessage::Reinforce { request, from: 10, to: 11, formations });
    guest.reply(help, Err(RequestError::CampFull));
    assert_eq!(player.reply(help).await, (ReplyCode::CampFull, 0));

    for request in [
        player.client.reinforce(10, 11, &[]),
        player.client.reinforce(10, 11, &[1; 21]),
        player.client.send_fleet(10, 11, &[], MissionCode::Escort as i32),
        player.client.send_fleet(10, 11, &[1], MissionCode::Siege as i32),
        player.client.send_fleet(10, 11, &[1], 3),
        player.client.place_order(10, 2, 7, 4, 50),
        player.client.place_order(10, 1, 300, 4, 50),
        player.client.trade_with_rome(10, 1, 0, 4),
        player.client.send_march(10, 11, &[], 0),
        player.client.send_march(10, 11, &[1; 21], 0),
        player.client.send_march(10, 11, &[1], -1),
        player.client.send_march(10, 11, &[1], 64),
        player.client.set_siege_window(10, 1440),
    ] {
        assert_eq!(player.reply(request).await, (ReplyCode::Invalid, 0));
    }
    player.client.send_chat("  \n ");
    player.client.send_chat(&"ñ".repeat(500));
    assert_eq!(guest.next().await, ClientMessage::Chat { text: "ñ".repeat(MAX_CHAT) });

    // the marches are not answered before the connection is lost
    guest.vanish().await;
    for march in marches {
        assert_eq!(player.reply(march).await, (ReplyCode::Internal, 0));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn plays_in_lockstep_and_repairs_what_diverges() {
    let server = Server::start(Limits::default()).await;
    let dir = TempDir::new();
    let mut player = Player::new(&dir);
    player.client.connect(&invitation(&server), "Marcus");
    let mut guest = Guest::login(&server).await;
    player.state(State::Online).await;

    let request = player.client.enter(StreamKey::City(10));
    let mut city = guest.let_in(StreamKey::City(10)).await;
    // turns before the snapshot is even sent
    city.advance(&mut guest, 5, &[SimInput::new(1, 1, vec![42])]);
    city.send_snapshot(&mut guest);
    city.advance(&mut guest, 5, &[]);
    assert_eq!(player.reply(request).await, (ReplyCode::Ok, 0));
    player.play_until(city.sim.tick).await;
    assert_eq!(player.sim, city.sim);
    assert_eq!(player.client.stats().buffered_ticks, 0);

    // commands of the player come back in a turn
    player.client.send_input(SimInput::new(7, 1, vec![1, 2, 3]));
    let ClientMessage::Command { seq: 1, input } = guest.next().await else { panic!("expected a command") };
    city.advance(&mut guest, 3, &[input]);
    guest.send(ServerMessage::CommandRefused { seq: 1, reason: RequestError::Refused });
    player.play_until(city.sim.tick).await;
    assert_eq!(player.sim, city.sim);
    let refused = player.until(EventType::CommandRefused).await;
    assert_eq!((refused.request, refused.value), (1, ReplyCode::Refused as i32));

    // hashes are compared, and reported
    city.advance_with_hash(&mut guest, 4);
    player.play_until(city.sim.tick).await;
    let report = ClientMessage::HashReport { tick: city.sim.tick, hash: city.sim.hash() };
    assert_eq!(guest.next().await, report);
    assert_eq!(player.client.stats().desyncs, 0);

    // something goes wrong in the client
    player.sim.state ^= 1;
    city.advance_with_hash(&mut guest, 4);
    player.play_until(city.sim.tick).await;
    assert!(matches!(guest.next().await, ClientMessage::HashReport { .. }));
    assert_eq!(guest.next().await, ClientMessage::Resync);
    assert_eq!(player.client.stats().desyncs, 1);
    city.advance(&mut guest, 2, &[]);
    city.announce_snapshot(&mut guest);
    city.advance(&mut guest, 2, &[]);
    city.send_snapshot(&mut guest);
    player.play_until(city.sim.tick).await;
    assert_eq!(player.sim, city.sim);

    // a missing turn. The second trouble in a row waits a second
    city.sim.tick += 1;
    city.advance(&mut guest, 1, &[]);
    player.poll_for(1200).await;
    assert_eq!(guest.next().await, ClientMessage::Resync);
    assert_eq!(player.client.stats().desyncs, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn changes_of_city_do_not_mix_their_turns() {
    let server = Server::start(Limits::default()).await;
    let dir = TempDir::new();
    let mut player = Player::new(&dir);
    player.client.connect(&invitation(&server), "Marcus");
    let mut guest = Guest::login(&server).await;
    player.state(State::Online).await;
    player.client.send_input(SimInput::new(1, 1, vec![]));
    assert_eq!(player.until(EventType::CommandRefused).await.value, ReplyCode::NotInCity as i32);

    player.client.enter(StreamKey::City(10));
    let mut first = guest.let_in(StreamKey::City(10)).await;
    first.send_snapshot(&mut guest);
    first.advance(&mut guest, 5, &[]);
    player.play_until(first.sim.tick).await;

    let request = player.client.enter(StreamKey::Battle(77));
    assert!(!player.client.can_step(first.sim.tick + 1));
    first.advance(&mut guest, 50, &[SimInput::new(9, 1, vec![])]);
    let mut battle = guest.let_in(StreamKey::Battle(77)).await;
    battle.send_snapshot(&mut guest);
    battle.advance(&mut guest, 3, &[]);
    assert_eq!(player.reply(request).await, (ReplyCode::Ok, 0));
    player.play_until(battle.sim.tick).await;
    assert_eq!((player.sim, player.place), (battle.sim, Some(StreamKey::Battle(77))));

    guest.send(ServerMessage::StreamClosed { stream: StreamKey::City(10), reason: CloseReason::Left });
    guest.send(ServerMessage::StreamClosed { stream: StreamKey::Battle(77), reason: CloseReason::BattleOver });
    assert_eq!(player.until(EventType::StreamClosed).await.value, CloseCode::BattleOver as i32);

    // refused: the city is under siege
    let request = player.client.enter(StreamKey::City(10));
    let ClientMessage::EnterCity { .. } = guest.next().await else { panic!("expected to enter") };
    guest.reply(request, Err(RequestError::Besieged));
    assert_eq!(player.reply(request).await, (ReplyCode::Besieged, 0));
    assert_eq!(guest.next().await, ClientMessage::LeaveCity);

    player.client.enter(StreamKey::City(10));
    guest.let_in(StreamKey::City(10)).await;
    player.client.leave();
    assert_eq!(guest.next().await, ClientMessage::LeaveCity);
    assert_eq!(player.until(EventType::StreamClosed).await.value, CloseCode::Left as i32);
}

#[tokio::test(flavor = "multi_thread")]
async fn comes_back_to_the_same_city_after_losing_the_connection() {
    let server = Server::start(Limits::default()).await;
    let dir = TempDir::new();
    let mut player = Player::new(&dir);
    player.client.connect(&invitation(&server), "Marcus");
    let mut guest = Guest::enter(&server).await;
    guest.world(vec![city(10, 1, ACCOUNT), city(11, 2, 99), WorldUpdate::SyncDone]);
    player.state(State::Online).await;
    player.client.enter(StreamKey::City(10));
    let mut city_10 = guest.let_in(StreamKey::City(10)).await;
    city_10.send_snapshot(&mut guest);
    city_10.advance(&mut guest, 5, &[]);
    player.play_until(city_10.sim.tick).await;

    guest.vanish().await;
    player.state(State::Connecting).await;
    assert_eq!(player.client.cities().len(), 2, "the empire is still shown");
    // full at the first attempt
    let connection = server.accept().await;
    let goodbye = ServerMessage::Goodbye { reason: GoodbyeReason::ServerFull, detail: String::new() };
    connection.sender.send(encode(&goodbye)).unwrap();
    drop(connection);

    let mut guest = Guest::enter(&server).await;
    guest.world(vec![city(10, 1, ACCOUNT), WorldUpdate::SyncDone]);
    player.state(State::Online).await;
    assert_eq!(player.client.cities().len(), 1);
    let mut again = guest.let_in_at(StreamKey::City(10), city_10.sim).await;
    again.advance(&mut guest, 30, &[SimInput::new(3, 1, vec![3])]);
    again.send_snapshot(&mut guest);
    again.advance(&mut guest, 5, &[]);
    player.play_until(again.sim.tick).await;
    assert_eq!(player.sim, again.sim);
    assert!(!player.seen.contains(&State::Failed));

    // besieged while the connection was down
    guest.vanish().await;
    let mut guest = Guest::enter(&server).await;
    guest.world(vec![city(10, 1, ACCOUNT), battle(5, 10), WorldUpdate::SyncDone]);
    player.poll_for(100).await;
    let ClientMessage::EnterCity { request, city: 10 } = guest.next().await else { panic!("expected to enter") };
    guest.reply(request as i32, Err(RequestError::Besieged));
    let closed = player.until(EventType::StreamClosed).await;
    assert_eq!((closed.value, closed.id), (CloseCode::Besieged as i32, 5));
}

#[tokio::test(flavor = "multi_thread")]
async fn gives_up_after_a_while_and_not_before() {
    let server = Server::start(Limits::default()).await;
    let dir = TempDir::new();
    let mut player = Player::new(&dir);
    player.client.connect(&invitation(&server), "Marcus");
    let guest = Guest::login(&server).await;
    player.state(State::Online).await;
    server.listener.close();
    let start = std::time::Instant::now();
    guest.vanish().await;
    player.state(State::Failed).await;
    assert_eq!(player.client.error(), ErrorCode::Lost);
    assert!(start.elapsed() > timing().give_up_after, "{:?}", start.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn does_not_come_back_when_it_is_not_wanted() {
    let server = Server::start(Limits::default()).await;
    let dir = TempDir::new();
    let mut player = Player::new(&dir);
    for (reason, code) in [
        (GoodbyeReason::Replaced, ErrorCode::Replaced),
        (GoodbyeReason::Misbehaving, ErrorCode::Kicked),
        (GoodbyeReason::SimulationMismatch, ErrorCode::UpdateNeeded),
    ] {
        player.client.connect(&invitation(&server), "Marcus");
        let mut guest = Guest::login(&server).await;
        player.state(State::Online).await;
        guest.send(ServerMessage::Goodbye { reason, detail: String::new() });
        drop(guest);
        player.state(State::Failed).await;
        assert_eq!(player.client.error(), code);
    }
    let accepting = tokio::time::timeout(Duration::from_millis(500), server.listener.accept());
    assert!(accepting.await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn survives_a_hostile_server() {
    let server = Server::start(Limits::default()).await;
    let dir = TempDir::new();
    let mut player = Player::new(&dir);
    player.client.connect(&invitation(&server), "Marcus");
    let mut guest = Guest::login(&server).await;
    player.state(State::Online).await;

    // a snapshot that decompresses to 1 GiB
    player.client.enter(StreamKey::City(10));
    let mut city = guest.let_in(StreamKey::City(10)).await;
    let bomb = zstd::encode_all(std::io::Read::take(std::io::repeat(0), 1 << 30), 1).unwrap();
    assert!(bomb.len() < MAX_BULK_FRAME);
    city.announce_snapshot(&mut guest);
    guest.connection.sender.send_bulk(city.bulk, bomb).unwrap();
    player.poll_for(1500).await;
    assert_eq!(guest.next().await, ClientMessage::Resync);
    city.announce_snapshot(&mut guest);
    guest.connection.sender.send_bulk(city.bulk, &b"not zstd"[..]).unwrap();
    player.poll_for(1500).await;
    assert_eq!(guest.next().await, ClientMessage::Resync);
    city.announce_snapshot(&mut guest);
    city.send_snapshot(&mut guest);
    city.advance(&mut guest, 1, &[]);
    player.play_until(city.sim.tick).await;

    // endless chat: a frame ends anyway
    let sender = guest.connection.sender.clone();
    let flood = tokio::spawn(async move {
        let chat = ServerMessage::Chat { from: "x".repeat(1000), text: "€".repeat(1000), at: 0 };
        while !sender.is_closed() {
            if sender.send(encode(&chat)).is_err() {
                sleep(Duration::from_millis(1)).await;
            }
        }
    });
    sleep(Duration::from_millis(300)).await;
    let mut frames = 0;
    let flood_start = std::time::Instant::now();
    while frames < 5 {
        assert!(flood_start.elapsed() < Duration::from_secs(15), "only {frames} frames with messages");
        let start = std::time::Instant::now();
        let mut events = 0;
        while player.client.poll().is_some() {
            events += 1;
        }
        assert!(events <= 1000, "{events}");
        assert!(start.elapsed() < Duration::from_millis(500), "{:?}", start.elapsed());
        frames += u32::from(events > 0);
        sleep(Duration::from_millis(20)).await;
    }

    // nonsense: the connection is closed, and tried again
    guest.connection.sender.close();
    flood.await.unwrap();
    let mut guest = tokio::select! {
        guest = Guest::login(&server) => guest,
        () = player.poll_forever() => unreachable!(),
    };
    player.state(State::Online).await;
    guest.let_in(StreamKey::City(10)).await;
    guest.connection.sender.send(vec![0xff; 100]).unwrap();
    assert_eq!(soon(guest.last_words()).await, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn knows_the_time_of_the_server() {
    let server = Server::start(Limits::default()).await;
    let dir = TempDir::new();
    let mut player = Player::new(&dir);
    player.client.connect(&invitation(&server), "Marcus");
    let mut guest = Guest::login(&server).await;
    guest.time_offset = 3_600_000;
    player.state(State::Online).await;
    let answering = tokio::spawn(async move {
        let _ = tokio::time::timeout(Duration::from_millis(1500), guest.next()).await;
        guest
    });
    player.poll_for(1500).await;
    let guest = answering.await.unwrap();
    let error = player.client.server_time() - guest.time();
    assert!(error.abs() < 50, "{error} ms of error");
    assert!(player.client.stats().rtt_ms < 50);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_was_said_last_arrives_when_the_game_ends() {
    let server = Server::start(Limits::default()).await;
    let dir = TempDir::new();
    let mut player = Player::new(&dir);
    player.client.connect(&invitation(&server), "Marcus");
    let mut guest = Guest::login(&server).await;
    player.state(State::Online).await;
    player.client.send_chat("vale");
    let start = std::time::Instant::now();
    let client: Client = player.client;
    drop(client);
    assert!(start.elapsed() < Duration::from_millis(1500), "{:?}", start.elapsed());
    assert_eq!(guest.next().await, ClientMessage::Chat { text: "vale".into() });
    assert_eq!(soon(guest.last_words()).await, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn every_request_and_every_attempt_is_answered() {
    let dir = TempDir::new();
    let mut player = Player::new(&dir);
    // answered by ourselves, and right after that the player goes away
    let first = player.client.place_order(10, 2, 7, 4, 50);
    player.client.disconnect();
    let second = player.client.place_order(10, 2, 7, 4, 50);
    player.client.connect("not an address", "Marcus");
    assert_eq!(player.reply(first).await, (ReplyCode::Invalid, 0));
    assert_eq!(player.reply(second).await, (ReplyCode::Invalid, 0));
    player.state(State::Failed).await;
    // the same mistake again is another failure
    for _ in 0..2 {
        player.client.connect("not an address", "Marcus");
        player.state(State::Failed).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_change_of_city_leaves_the_old_one() {
    let server = Server::start(Limits::default()).await;
    let dir = TempDir::new();
    let mut player = Player::new(&dir);
    player.client.connect(&invitation(&server), "Marcus");
    let mut guest = Guest::login(&server).await;
    player.state(State::Online).await;
    player.client.enter(StreamKey::City(10));
    let mut city = guest.let_in(StreamKey::City(10)).await;
    city.send_snapshot(&mut guest);
    city.advance(&mut guest, 5, &[]);
    player.play_until(city.sim.tick).await;

    let request = player.client.enter(StreamKey::City(11));
    assert!(matches!(guest.next().await, ClientMessage::EnterCity { city: 11, .. }));
    guest.reply(request, Err(RequestError::Invalid));
    assert_eq!(player.reply(request).await, (ReplyCode::Invalid, 0));
    // the server still has us in the first city
    assert_eq!(guest.next().await, ClientMessage::LeaveCity);
    assert!(!player.client.can_step(city.sim.tick + 1));
}

#[tokio::test(flavor = "multi_thread")]
async fn news_of_the_old_city_do_not_reach_the_new_one() {
    let server = Server::start(Limits::default()).await;
    let dir = TempDir::new();
    let mut player = Player::new(&dir);
    player.client.connect(&invitation(&server), "Marcus");
    let mut guest = Guest::login(&server).await;
    player.state(State::Online).await;
    player.client.enter(StreamKey::City(10));
    let mut first = guest.let_in(StreamKey::City(10)).await;
    first.send_snapshot(&mut guest);
    first.advance(&mut guest, 5, &[]);
    player.play_until(first.sim.tick).await;

    // both in the same frame
    player.client.leave();
    player.client.enter(StreamKey::City(11));
    assert_eq!(guest.next().await, ClientMessage::LeaveCity);
    guest.send(ServerMessage::StreamClosed { stream: StreamKey::City(10), reason: CloseReason::Left });
    let mut second = guest.let_in_at(StreamKey::City(11), ToySim { tick: 7, state: 7 }).await;
    second.send_snapshot(&mut guest);
    second.advance(&mut guest, 5, &[]);
    player.play_until(second.sim.tick).await;
    assert_eq!((player.sim, player.place), (second.sim, Some(StreamKey::City(11))));
    assert!(!player.has(EventType::StreamClosed));
}

#[tokio::test(flavor = "multi_thread")]
async fn governors_alliances_and_messages() {
    let server = Server::start(Limits::default()).await;
    let dir = TempDir::new();
    let mut player = Player::new(&dir);
    player.client.connect(&invitation(&server), "Marcus");
    let mut guest = Guest::enter(&server).await;
    let society = |updates: Vec<SocietyUpdate>| updates.into_iter().map(WorldUpdate::Society).collect::<Vec<_>>();
    let alliance = |members: &[AccountId]| {
        SocietyUpdate::Alliance(Alliance { id: 5, name: "Pax".into(), founder: 3, members: members.to_vec() })
    };
    let with = Conversation::Player(2);
    let said = |id, author, text: &str| Message { id, with, author, text: text.into(), at: id * 10 };
    let chat = |from: &str| ServerMessage::Chat { from: from.into(), text: "ave".into(), at: 7 };
    guest.send(chat("Player 3"));
    guest.world(vec![city(10, 1, ACCOUNT), city(11, 2, 2), city(12, 3, 3), city(13, 4, 3), city(14, 5, 4)]);
    let mut updates = society(vec![
        SocietyUpdate::Rules(SocietyRules { goods: 100, max_members: 10, ..SocietyRules::default() }),
        alliance(&[3, 4]),
        SocietyUpdate::Pact { with: 3, ends: Some(99) },
        SocietyUpdate::Proposal(Proposal { id: 8, from: 4, to: ACCOUNT, alliance: Some(5), at: 1 }),
        SocietyUpdate::Conversation { with, unread: 2, last: 20 },
        SocietyUpdate::Silenced { account: 4, name: "Player 4".into(), silent: true },
    ]);
    updates.push(WorldUpdate::SyncDone);
    guest.world(updates);
    player.state(State::Online).await;
    assert_eq!(player.until(EventType::Chat).await.value, 1, "said before");
    guest.send(chat("Player 4"));
    guest.send(chat("Player 3"));
    assert_eq!(player.until(EventType::Chat).await.value, 0);
    player.poll_for(50).await;
    assert!(!player.has(EventType::Chat), "Player 4 is silenced");

    let governors: Vec<_> =
        player.client.governors().iter().map(|g| (g.account, g.city, g.peace, g.population)).collect();
    let expected = [
        (ACCOUNT, 10, PeaceCode::None as i32, 500),
        (4, 14, PeaceCode::None as i32, 500),
        (3, 12, PeaceCode::Ending as i32, 1000),
        (2, 11, PeaceCode::None as i32, 500),
    ];
    assert_eq!(governors, expected, "who waits for an answer comes first");
    assert_eq!(player.client.governor_of(13).unwrap().peace_ends, 99);
    assert_eq!(player.client.governor(4).unwrap().invitation_to_me, 8);
    let summary = player.client.society();
    assert_eq!((summary.alliance, summary.waiting, summary.unread, summary.goods_left), (0, 1, 2, 100));

    // the conversation is opened, and asked for once
    for _ in 0..3 {
        player.client.see_messages(2);
        player.poll_for(20).await;
    }
    let ClientMessage::Society { request, what } = guest.next().await else { panic!("expected a question") };
    assert_eq!(what, SocietyRequest::ReadMessages { with, known: 0 });
    assert_eq!(player.client.society().unread, 0);
    guest.world(society(vec![
        SocietyUpdate::History(vec![said(1, 2, "ave"), said(2, 2, "are you there?")]),
        SocietyUpdate::Conversation { with, unread: 0, last: 20 },
    ]));
    guest.reply(request as i32, Ok(ReplyValue::Done));
    player.until(EventType::WorldChanged).await;
    player.poll_for(50).await;
    assert!(!player.has(EventType::Reply), "the game did not ask for it");
    assert_eq!((player.client.message_count(2), player.client.message_count(0)), (2, 0));
    let first = player.client.message_get(2, 0).unwrap();
    assert!(first.text.starts_with(b"ave\0") && first.author_name.starts_with(b"Player 2\0") && first.mine == 0);

    let request = player.client.send_message(2, " yes\n");
    let what = SocietyRequest::SendMessage { to: with, text: "yes".into() };
    assert_eq!(guest.next().await, ClientMessage::Society { request: request as u32, what });
    guest.reply(request, Ok(ReplyValue::Done));
    assert_eq!(player.reply(request).await, (ReplyCode::Ok, 0));
    for (account, text) in [(-1, "ave"), (2, " \n")] {
        let request = player.client.send_message(account, text);
        assert_eq!(player.reply(request).await, (ReplyCode::Invalid, 0));
    }

    // it joins, and somebody writes
    guest.world(society(vec![alliance(&[3, 4, ACCOUNT]), SocietyUpdate::ProposalGone(8)]));
    let inside = Conversation::Alliance;
    guest.world(society(vec![SocietyUpdate::Message(Message { with: inside, ..said(3, 3, "welcome") })]));
    let notice = SocietyNotice::Message { with: inside, by: 3 };
    guest.send(ServerMessage::Notice(Notice::Society(notice)));
    let event = player.until(EventType::Society).await;
    assert_eq!((event.value, event.id, event.extra), (SocietyNoticeCode::Message as i32, 3, 1));
    assert_eq!((&event.name[..], &event.text[..]), ("Player 3", "welcome"));
    let summary = player.client.society();
    assert_eq!((summary.alliance, summary.is_founder, summary.waiting, summary.unread_alliance), (5, 0, 0, 1));
    assert_eq!(player.client.governor(3).unwrap().peace, PeaceCode::Allied as i32);
    let members: Vec<_> = (0..4).filter_map(|index| player.client.member(5, index)).map(|m| m.account).collect();
    assert_eq!(members, [3, 4, ACCOUNT]);
    let first = player.client.alliances()[0];
    assert_eq!((first.mine, first.members, first.founder), (1, 3, 3));
}
