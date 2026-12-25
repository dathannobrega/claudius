//! A city that the server governs, attacked by one of the real engine. Needs the same programs as `economy.rs`.

use crate::economy::{grown_city, keep_the_journal, Replay, Town};
use crate::real::real_game_as;
use crate::real_war::soldiers;
use crate::war::{check_books, outcome, send, started, states, NOBODY_ON_THE_ROAD};
use crate::Game;
use anyhow::{ensure, Context, Result};
use claudius_protocol::{
    BattleId, BattleOutcome, CityId, ClientMessage, MarchState, Notice, RequestError, Side, StreamKey, WorldUpdate,
};
use claudius_world::neighbours;
use claudius_world::replay::replay;
use std::time::Instant;

/// They only come where more than 40 places are free, so these get a few.
const PLACES: usize = 44;
/// The legions of `citygen` that can take a small town alone. Those with javelins cannot.
const LEGIONARIES: i32 = 1;
const INFANTRY: i32 = 4;

/// The state in which a battle began, without the army that came.
async fn defenders(game: &Game, battle: BattleId) -> Result<i32> {
    let row = game.db.query_one("select base from battle_replays where battle = $1", &[&battle]).await?;
    Ok(soldiers(zstd::decode_all(row.get::<_, &[u8]>(0))?).await?.values().sum())
}

/// One siege, from the order until the soldiers are at home.
async fn siege(town: &mut Town, to: CityId, legion: i32) -> Result<(BattleId, BattleOutcome)> {
    town.client.notices.clear();
    town.client.other_updates.clear();
    let begun = Instant::now();
    let march = send(&mut town.client, town.city, to, &[legion], None).await?;
    town.client.until("the siege", |client| started(client).is_some()).await?;
    let battle = started(&town.client).context("a battle")?;
    // whoever attacks sees the same town as the server. Then the computer commands again
    town.client.enter(StreamKey::Battle(battle)).await?;
    town.client.follow(200).await?;
    town.client.send(&ClientMessage::LeaveCity);
    town.client.until("the end", |client| outcome(client).is_some()).await?;
    let result = outcome(&town.client).context("an outcome")?;
    println!("after {:?}: {result:?}", begun.elapsed());
    town.client.enter(StreamKey::City(town.city)).await?;
    let gone = WorldUpdate::MarchGone(march);
    town.client.until("the way back", |client| client.other_updates.contains(&gone)).await?;
    let journey = [MarchState::Mobilizing, MarchState::Marching, MarchState::Fighting(battle), MarchState::Returning];
    assert_eq!(states(&town.client, march), journey);
    Ok((battle, result))
}

/// Its people come while the soldiers are resting, and the city is ready for them.
async fn revenge(game: &Game, town: &mut Town, from: CityId) -> Result<BattleId> {
    // the ten that come do not all go home
    let is_prize = |notice: &Notice| matches!(notice, Notice::Prize { .. });
    town.client.until("the prize", |client| client.notices.iter().any(is_prize)).await?;
    game.eventually(NOBODY_ON_THE_ROAD, 0).await?;
    let strength = neighbours::config().strength(1);
    let row = &game.db.query("select id, origin from marches where is_revenge", &[]).await?[..];
    let [row] = row else { panic!("{} armies", row.len()) };
    assert_eq!(row.get::<_, CityId>(1), from);
    let march: i64 = row.get(0);
    let notices = &town.client.notices;
    let approaches = |notice: &Notice| {
        matches!(notice, Notice::ArmyApproaching { march: id, city, .. }
        if (*id, *city) == (march, town.city))
    };
    assert_eq!(notices.iter().filter(|notice| approaches(notice)).count(), 1, "{notices:?}");
    let row = game.db.query_one("select id, ends - started from battles where march = $1", &[&march]).await?;
    let battle: BattleId = row.get(0);
    let over = notices.iter().find_map(|notice| match notice {
        Notice::BattleOver { battle: id, outcome, .. } if *id == battle => Some(outcome),
        _ => None,
    });
    let outcome = over.context("nobody told how it ended")?;
    println!("the revenge: {outcome:?}");
    assert!(!outcome.attacker_won && outcome.loot.is_empty(), "ten angry men against five legions: {outcome:?}");
    let whole = (strength.loot_denarii + strength.loot_goods) * neighbours::config().revenge.prize_percent / 100;
    let denarii = whole * outcome.attacker_losses / (strength.legions * strength.soldiers);
    assert!(notices.contains(&Notice::Prize { battle, city: town.city, denarii }), "{denarii}: {notices:?}");
    town.client.enter(StreamKey::City(town.city)).await?;
    Ok(battle)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_real_siege_of_a_neighbour() -> Result<()> {
    let grown = grown_city(3, &["--garrison", "5"])?;
    let game = real_game_as(true, PLACES, |_| {}).await;
    let mut town = Town::found(&game, "Roma", 1, grown).await?;
    game.eventually("select (count(*) >= 3)::int::bigint from neighbours", 1).await?;
    game.stop().await;
    let summary = town.grow(&game).await?;
    println!("{} denarii, stored {:?}", summary.treasury, summary.stored);
    keep_the_journal(&game).await?;
    game.start_again().await;
    town.return_to(&game).await?;
    let neighbour = game.count("select min(id) from cities where neighbour = 1").await;
    let place: String = game.db.query_one("select name from cities where id = $1", &[&neighbour]).await?.get(0);
    println!("{} of {place}", game.count("select count(*) from neighbours").await);
    assert_eq!(game.count("select count(*) from stages where kind = 0").await, 1, "neighbours need no simulation");

    // it sells something, from its rows to the real warehouses
    let sql =
        format!("select (count(*) > 0)::int::bigint from orders where city = {neighbour} and is_sell and is_open");
    game.eventually(&sql, 1).await?;
    let sql = "select resource, unit_price from orders where city = $1 and is_sell and is_open order by unit_price";
    let row = &game.db.query(sql, &[&neighbour]).await?[0];
    let (goods, price) = (row.get::<_, i16>(0) as u8, row.get::<_, i32>(1));
    town.place(Side::Buy, goods, 4, price).await?;
    town.receive("bought", |shipment| shipment.from.is_some() && shipment.quantity == 4).await?;

    // nobody pays tribute for it, and nobody loses his shield
    let set = "update cities set shield_until = now() + interval '1 day' where id = $1";
    game.db.execute(set, &[&town.city]).await?;
    let refused = send(&mut town.client, town.city, neighbour, &[INFANTRY], Some(goods)).await.unwrap_err();
    assert_eq!(refused.to_string(), format!("Err({:?})", RequestError::Neighbour));
    let (first, won) = siege(&mut town, neighbour, LEGIONARIES).await?;
    game.eventually(NOBODY_ON_THE_ROAD, 0).await?;
    assert!(won.attacker_won, "{won:?}");
    let strength = neighbours::config().strength(1);
    let garrison = strength.legions * strength.soldiers;
    assert_eq!(defenders(&game, first).await?, garrison);
    let denarii = |outcome: &BattleOutcome| outcome.loot.iter().find(|(id, _)| *id == 0).map_or(0, |(_, loot)| *loot);
    assert_eq!(denarii(&won), strength.loot_denarii);
    assert!(won.loot.len() > 1, "no goods: {won:?}");
    let sql = format!("select count(*) from cities where id = {neighbour} and battle is null and shield_until > now()");
    assert_eq!(game.count(&sql).await, 1, "no time to recover");
    let sql = format!("select count(*) from cities where id = {} and shield_until > now()", town.city);
    assert_eq!(game.count(&sql).await, 1, "whoever attacks a neighbour is not at war");
    assert_eq!(game.count("select count(*) from tributes").await, 0);
    game.eventually("select count(*) from stages", 1).await?;
    let again = send(&mut town.client, town.city, neighbour, &[INFANTRY], None).await.unwrap_err();
    assert_eq!(again.to_string(), format!("Err({:?})", RequestError::Shielded));

    // later it is whole again, and gives less to the same player
    game.db.execute("update cities set shield_until = now() where id = $1", &[&neighbour]).await?;
    let (second, won) = siege(&mut town, neighbour, INFANTRY).await?;
    assert_eq!(defenders(&game, second).await?, garrison);
    assert!(won.attacker_won, "{won:?}");
    assert!((1..strength.loot_denarii * 2 / 3).contains(&denarii(&won)), "{won:?}");
    game.eventually(NOBODY_ON_THE_ROAD, 0).await?;
    for battle in [first, second] {
        let replay = replay(&game.config, battle).await?;
        assert!(replay.matches(), "{replay:?}");
    }

    game.eventually("select count(*) from shipments where resource = 0", 0).await?;
    town.client.follow(1000).await?;
    let mirror = &town.client.mirror;
    println!("{} hashes the same, different at {:?}", mirror.matched, mirror.mismatched);
    ensure!(mirror.mismatched.is_empty() && mirror.matched > 0, "the copies are different");
    game.stop().await;
    check_books(&game).await?;
    assert_eq!(game.count("select count(*) from test_journal where quarantined").await, 0);
    // the books of the empire say the same as the city
    let history = Replay::of(&game, &town).await?;
    let sql = format!("select balance from ledger_accounts where kind = 0 and city = {} and commodity = 0", town.city);
    assert_eq!(game.count(&sql).await, history.denarii + history.waiting);

    // nobody came while it was protected. Now nothing protects the winner. A city that was besieged goes on from the end of
    // the battle, which its own journal does not tell: that is why this comes after the replay
    assert_eq!(game.count("select count(*) from marches where is_revenge").await, 0);
    game.start_again().await;
    town.return_to(&game).await?;
    game.db.execute("update cities set shield_until = null where id in ($1, $2)", &[&town.city, &neighbour]).await?;
    let (third, won) = siege(&mut town, neighbour, LEGIONARIES).await?;
    assert!(won.attacker_won, "{won:?}");
    let last = revenge(&game, &mut town, neighbour).await?;
    for battle in [third, last] {
        let replay = replay(&game.config, battle).await?;
        assert!(replay.matches(), "{replay:?}");
    }
    town.client.follow(1000).await?;
    let mirror = &town.client.mirror;
    ensure!(mirror.mismatched.is_empty() && mirror.matched > 0, "the copies are different after the siege");
    game.stop().await;
    check_books(&game).await?;
    assert_eq!(game.count("select count(*) from test_journal where quarantined").await, 0);
    Ok(())
}
