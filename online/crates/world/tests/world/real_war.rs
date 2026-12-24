//! A war between two cities of the real engine. Needs the same programs as `economy.rs`.

use crate::economy::{best_of_the_land, grown_city, keep_the_journal, load, Replay, Town};
use crate::real::real_game_as;
use crate::war::{check_books, outcome, send, started, states, NOBODY_ON_THE_ROAD};
use crate::Game;
use anyhow::{bail, ensure, Context, Result};
use claudius_ipc::{Request, Response};
use claudius_protocol::kinds::{FACTION_CITY, SYS_BATTLE_BEGIN, SYS_BATTLE_NUMBERS};
use claudius_protocol::{BattleOutcome, CloseReason, MarchState, Resource, SimInput, StreamKey, WorldUpdate};
use claudius_world::config::Config;
use claudius_world::testing::TestClient;
use std::collections::BTreeMap;
use std::time::Duration;

const FORMATIONS: [i32; 5] = [1, 2, 3, 4, 5];
const SOLDIERS: i32 = 80;
const MARCH_SPEED: i32 = 70;

struct War {
    game: Game,
    /// All its forts are full.
    strong: Town,
    /// Nobody defends it.
    weak: Town,
    /// What the war is for.
    resource: Resource,
}

/// Soldiers of the forts of a city.
pub async fn soldiers(state: Vec<u8>) -> Result<BTreeMap<i32, i32>> {
    let (mut worker, ..) = load(state).await?;
    match worker.call(&Request::Legions, Duration::from_secs(60)).await? {
        Response::Legions(legions) => {
            let own = legions.iter().filter(|legion| legion.faction == FACTION_CITY);
            Ok(own.map(|legion| (legion.formation, legion.alive)).collect())
        }
        other => bail!("unexpected {other:?}"),
    }
}

impl War {
    async fn prepare() -> Result<War> {
        // a number of this realm, which no copy of the simulation knows until the battle tells it
        let change = |config: &mut Config| {
            config.war.fights.insert("march_speed".into(), MARCH_SPEED);
        };
        let game = real_game_as(true, 2, change).await;
        let strong = Town::found(&game, "Roma", 1, grown_city(3, &["--garrison", "5"])?).await?;
        let weak = Town::found(&game, "Ferraria", 2, grown_city(4, &["--garrison", "0"])?).await?;
        game.stop().await;
        assert_eq!(soldiers(strong.start.clone()).await?, FORMATIONS.map(|formation| (formation, 16)).into());
        assert_eq!(soldiers(weak.start.clone()).await?.values().sum::<i32>(), 0);
        let resource = best_of_the_land(weak.start.clone()).await?;
        for town in [&strong, &weak] {
            let summary = town.grow(&game).await?;
            println!("{} denarii, stored {:?}", summary.treasury, summary.stored);
        }
        keep_the_journal(&game).await?;
        game.start_again().await;
        // the city is not the one that the atlas knows
        let sql = "update slots set produces = array[$1::smallint] where id = 2";
        game.db.execute(sql, &[&i16::from(resource)]).await?;
        Ok(War { game, strong, weak, resource })
    }

    /// The loot arrived once, the legions are in their forts, and everybody says the same.
    async fn check_end(self, outcome: &BattleOutcome) -> Result<()> {
        let War { game, mut strong, mut weak, resource } = self;
        println!("{outcome:?}");
        assert!(outcome.attacker_won && outcome.loot.iter().any(|(resource, _)| *resource != 0), "{outcome:?}");
        game.eventually(NOBODY_ON_THE_ROAD, 0).await?;
        let sql = format!(
            "select count(*) from tributes where ended is null and payer = {} and collector = {} and resource = {resource}",
            weak.city, strong.city
        );
        assert_eq!(game.count(&sql).await, 1, "no tribute");
        let sql = format!("select count(*) from cities where id = {} and shield_until > now()", weak.city);
        assert_eq!(game.count(&sql).await, 1, "no shield");
        // some of the tribute has to arrive too, and only a city that somebody plays gives any
        let sql = format!(
            "select (coalesce(sum(balance), 0) > 0)::int::bigint from ledger_accounts
             where kind = 0 and city = {} and commodity = {resource}",
            strong.city
        );
        tokio::try_join!(strong.return_to(&game), weak.return_to(&game))?;
        for _ in 0..100 {
            tokio::try_join!(strong.client.follow(500), weak.client.follow(500))?;
            if game.count(&sql).await == 1 {
                break;
            }
        }
        assert_eq!(game.count(&sql).await, 1, "nothing of the tribute arrives");
        game.stop().await;
        check_books(&game).await?;
        assert_eq!(game.count("select count(*) from test_journal where quarantined").await, 0);
        let sql = "select input from test_journal where kind = 1 order by tick, idx limit 2";
        let rows = game.db.query(sql, &[]).await?;
        let first: Vec<SimInput> = rows.iter().map(|row| postcard::from_bytes(row.get(0))).collect::<Result<_, _>>()?;
        assert_eq!([first[0].kind, first[1].kind], [SYS_BATTLE_BEGIN, SYS_BATTLE_NUMBERS]);
        assert_eq!(first[1].args[2..], [1, MARCH_SPEED]);

        let sql = "select sum(departed), sum(alive), sum(home), max(tries)::bigint from legions";
        let row = game.db.query_one(sql, &[]).await?;
        let [departed, alive, home, tries] = [0, 1, 2, 3].map(|column| row.get::<_, i64>(column) as i32);
        println!("{departed} left, {alive} survived, {home} came home, asked again {tries} times");
        for row in game.db.query("select formation, departed, alive, home from legions order by formation", &[]).await?
        {
            let [formation, departed, alive, home] = [0, 1, 2, 3].map(|column| row.get::<_, Option<i32>>(column));
            println!("legion {formation:?}: {departed:?} left, {alive:?} survived, {home:?} came home");
        }
        assert_eq!((departed, departed - alive), (SOLDIERS, outcome.attacker_losses));
        assert_eq!(home, alive, "somebody died on the way to the fort");
        let sql = "select data from snapshots where kind = 0 and stage = $1 order by tick desc limit 1";
        let row = game.db.query_one(sql, &[&strong.city]).await?;
        let forts = soldiers(zstd::decode_all(row.get::<_, &[u8]>(0))?).await?;
        println!("forts at the end: {forts:?}");
        // the barracks may have sent others in the place of the fallen
        assert!((home..=SOLDIERS).contains(&forts.values().sum::<i32>()));

        // the winner has exactly what the loser lost. What does not fit in its warehouses waits at the gates
        let replay = Replay::of(&game, &strong).await?;
        println!("the winner: {replay:?}");
        let sql = "select commodity, balance from ledger_accounts where kind = 0 and city = $1 and balance <> 0";
        let mut books = Vec::new();
        for town in [&strong, &weak] {
            let rows = game.db.query(sql, &[&town.city]).await?;
            books.push(rows.iter().map(|row| (row.get(0), row.get(1))).collect::<BTreeMap<i16, i64>>());
        }
        assert_eq!(books[0].get(&0).copied().unwrap_or(0), replay.denarii + replay.waiting);
        // both also got what Rome pays for the first steps of a city, and the war has nothing to do with that
        for (books, town) in books.iter_mut().zip([&strong, &weak]) {
            let sql = "select coalesce(sum(paid), 0)::bigint from goal_requests where city = $1 and state = 1";
            let paid: i64 = game.db.query_one(sql, &[&town.city]).await?.get(0);
            *books.entry(0).or_default() -= paid;
        }
        for (commodity, stored) in replay.stored.iter().filter(|(_, stored)| **stored != 0) {
            assert_eq!(books[0].get(commodity), Some(stored), "resource {commodity}");
        }
        for &(commodity, amount) in &outcome.loot {
            let commodity = i16::from(commodity);
            let sql =
                "select coalesce(sum(quantity), 0)::bigint from shipments where destination = $1 and resource = $2";
            let waiting: i64 = game.db.query_one(sql, &[&strong.city, &commodity]).await?.get(0);
            let (stored, lost) = (books[0].get(&commodity).copied().unwrap_or(0), -books[1][&commodity]);
            println!("{amount} of {commodity}: {stored} stored, {waiting} wait at the gates");
            if commodity == i16::from(resource) {
                assert!(stored + waiting >= amount.into());
            } else {
                assert_eq!((stored + waiting, lost), (amount.into(), amount.into()), "resource {commodity}");
            }
        }
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_real_war_from_beginning_to_end() -> Result<()> {
    let mut war = War::prepare().await?;
    let War { game, strong, weak, resource } = &mut war;
    strong.return_to(game).await?;
    weak.return_to(game).await?;
    let march = send(&mut strong.client, strong.city, weak.city, &FORMATIONS, Some(*resource)).await?;
    weak.client.until("the siege", |client| !client.closed.is_empty()).await?;
    let battle = started(&weak.client).context("a battle")?;
    assert_eq!(weak.client.closed, [(StreamKey::City(weak.city), CloseReason::Besieged(battle))]);
    // whoever comes to play has to give orders. The computer goes on commanding the army of the other one
    weak.client.enter(StreamKey::Battle(battle)).await?;
    let over = |client: &TestClient| outcome(client).is_some();
    tokio::try_join!(strong.client.until("the end", over), weak.client.until("the end", over))?;
    let result = outcome(&strong.client).context("an outcome")?;
    assert_eq!(outcome(&weak.client).as_ref(), Some(&result));

    let (home, city) = (StreamKey::City(strong.city), StreamKey::City(weak.city));
    tokio::try_join!(strong.client.enter(home), weak.client.enter(city))?;
    let gone = WorldUpdate::MarchGone(march);
    strong.client.until("the way back", |client| client.other_updates.contains(&gone)).await?;
    weak.client.follow(1000).await?;
    let journey = [MarchState::Mobilizing, MarchState::Marching, MarchState::Fighting(battle), MarchState::Returning];
    assert_eq!(states(&strong.client, march), journey);
    for town in [strong, weak] {
        let mirror = &town.client.mirror;
        println!("{} hashes the same, different at {:?}", mirror.matched, mirror.mismatched);
        ensure!(mirror.mismatched.is_empty() && mirror.matched > 0, "the copies are different");
        town.client.close();
    }
    war.check_end(&result).await
}

/// The server dies while the legions leave, in the middle of the battle and while the survivors march back.
#[tokio::test(flavor = "multi_thread")]
async fn a_real_war_with_a_server_that_dies() -> Result<()> {
    let mut war = War::prepare().await?;
    let War { game, strong, weak, resource } = &mut war;
    strong.return_to(game).await?;
    send(&mut strong.client, strong.city, weak.city, &FORMATIONS, Some(*resource)).await?;
    let moments = [
        "select count(*) from marches where state = 0
             and not exists (select 1 from inbox) and exists (select 1 from legions where state = 0)",
        "select count(*) from battles b join stages s on s.kind = 1 and s.id = b.id
         where b.state = 0 and s.confirmed_tick > (select min(tick) + 200 from snapshots where kind = 1 and stage = b.id)",
        "select count(*) from marches where state = 4",
    ];
    for moment in moments {
        game.eventually(moment, 1).await?;
        game.crash().await;
        game.start_again().await;
    }
    game.eventually("select count(*) from battles where state = 2", 1).await?;
    // whoever comes later hears about it from the news
    strong.return_to(game).await?;
    let news = strong.client.other_updates.iter().find_map(|update| match update {
        WorldUpdate::Battle(battle) => battle.outcome.clone(),
        _ => None,
    });
    let result = news.context("no news")?;
    strong.client.close();
    war.check_end(&result).await
}
