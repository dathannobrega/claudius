//! A siege of the real engine in which the legions of an ally help. Needs the same programs as `economy.rs`.

use crate::economy::{grown_city, Town};
use crate::real::real_game_as;
use crate::real_war::soldiers;
use crate::war::{ally, check_books, outcome, send, started, NOBODY_ON_THE_ROAD};
use crate::Game;
use anyhow::{bail, ensure, Context, Result};
use claudius_protocol::kinds::CMD_LEGION_MOVE;
use claudius_protocol::{
    BattleOutcome, CityId, ClientMessage, MarchId, Mission, Notice, ReplyValue, RequestError, StreamKey, WorldUpdate,
};
use claudius_world::testing::TestClient;
use std::collections::BTreeMap;

const GARRISON: i32 = 32;
const LEGION: i32 = 16;

/// The notice about the end of a battle is for the two that fight it. The others know how it ended from the news.
fn news(client: &TestClient) -> Option<BattleOutcome> {
    client.other_updates.iter().find_map(|update| match update {
        WorldUpdate::Battle(battle) => battle.outcome.clone(),
        _ => None,
    })
}

struct Siege {
    game: Game,
    attacker: Town,
    /// Has five legions of his own, and sends some to the host.
    helper: Town,
    host: Town,
}

async fn reinforce(client: &mut TestClient, from: CityId, to: CityId, formations: &[i32]) -> Result<MarchId> {
    let formations = formations.to_vec();
    let march = |request| ClientMessage::Reinforce { request, from, to, formations };
    match client.request(march).await? {
        Ok(ReplyValue::MarchSent(march)) => Ok(march),
        other => bail!("{other:?}"),
    }
}

impl Siege {
    async fn prepare() -> Result<Siege> {
        let game = real_game_as(true, 3, |_| {}).await;
        let strong = grown_city(3, &["--garrison", "5"])?;
        let mut siege = Siege {
            attacker: Town::found(&game, "Roma", 1, strong.clone()).await?,
            helper: Town::found(&game, "Capua", 2, strong).await?,
            host: Town::found(&game, "Ferraria", 3, grown_city(4, &["--garrison", "2"])?).await?,
            game,
        };
        siege.game.stop().await;
        for town in [&siege.attacker, &siege.helper, &siege.host] {
            town.grow(&siege.game).await?;
        }
        siege.game.start_again().await;
        siege.everybody_returns().await?;
        // a city takes one legion more than it has forts, and the empire knows them from its monthly report
        let report = format!("select count(*) from goal_cities where city = {} and legions >= 2", siege.host.city);
        siege.game.eventually(&report, 1).await?;
        ally(&siege.game, &mut [&mut siege.host.client, &mut siege.helper.client]).await?;
        Ok(siege)
    }

    async fn everybody_returns(&mut self) -> Result<()> {
        let Siege { game, attacker, helper, host } = self;
        tokio::try_join!(attacker.return_to(game), helper.return_to(game), host.return_to(game))?;
        Ok(())
    }

    /// Two legions of the ally camp in the city.
    async fn camp(&mut self) -> Result<()> {
        let (from, to) = (self.helper.city, self.host.city);
        reinforce(&mut self.helper.client, from, to, &[1, 2]).await?;
        let is_there = |client: &TestClient| client.world_cities[&to].allied_legions == 2;
        let (attacker, host) = (&mut self.attacker.client, &mut self.host.client);
        // it is no secret for the others
        tokio::try_join!(attacker.until("the help", is_there), host.until("the help", is_there))?;
        assert_eq!(attacker.world_cities[&to].allied_soldiers, 2 * LEGION);
        Ok(())
    }

    async fn attack(&mut self) -> Result<()> {
        let (from, to) = (self.attacker.city, self.host.city);
        send(&mut self.attacker.client, from, to, &[1, 2, 3, 4], None).await?;
        Ok(())
    }

    /// Whoever is left in the camp goes home, and everything that the empire wrote down is right.
    async fn check_end(mut self, outcome: &BattleOutcome) -> Result<()> {
        println!("{outcome:?}");
        let game = &self.game;
        game.eventually("select count(*) from battles where state < 2", 0).await?;
        game.eventually("select count(*) from marches where state in (0, 1)", 0).await?;
        for row in game.db.query("select id from marches where state = 7", &[]).await? {
            let march = row.get(0);
            let reply = self.helper.client.request(|request| ClientMessage::RecallMarch { request, march }).await?;
            assert_eq!(reply, Ok(ReplyValue::Done));
        }
        game.eventually(NOBODY_ON_THE_ROAD, 0).await?;
        for town in [&self.attacker, &self.helper, &self.host] {
            town.client.close();
        }
        game.stop().await;
        check_books(game).await?;

        let losses = [(&self.attacker, outcome.attacker_losses), (&self.helper, outcome.ally_losses)];
        for (town, losses) in losses {
            let sql =
                "select sum(l.departed), sum(l.alive), sum(l.home) from legions l join marches m on m.id = l.march
                       where m.origin = $1";
            let row = game.db.query_one(sql, &[&town.city]).await?;
            let [departed, alive, home] = [0, 1, 2].map(|column| row.get::<_, i64>(column) as i32);
            println!("of {}: {departed} left, {alive} survived, {home} came home", town.city);
            assert_eq!((departed - alive, home), (losses, alive));
            // the barracks may have sent others in the place of the fallen
            assert!((5 * LEGION - losses..=5 * LEGION).contains(&self.at_home(town).await?));
        }
        assert!(self.at_home(&self.host).await? >= GARRISON - outcome.defender_losses);
        // the engine and the empire counted the same soldiers, each legion on its own
        let sql = "select count(*) from battle_allies a join legions l on l.ref = a.legion
                   join battle_legions r on r.battle = a.battle and r.faction = 3 and r.slot = a.slot
                   where r.initial <> a.soldiers or r.alive > l.alive";
        assert_eq!(game.count(sql).await, 0);
        Ok(())
    }

    async fn at_home(&self, town: &Town) -> Result<i32> {
        let sql = "select data from snapshots where kind = 0 and stage = $1 order by tick desc limit 1";
        let row = self.game.db.query_one(sql, &[&town.city]).await?;
        let forts: BTreeMap<i32, i32> = soldiers(zstd::decode_all(row.get::<_, &[u8]>(0))?).await?;
        println!("forts of {} at the end: {forts:?}", town.city);
        Ok(forts.values().sum())
    }
}

/// Two legions wait in the camp and one more comes in the middle of the battle. Its owner watches.
#[tokio::test(flavor = "multi_thread")]
async fn a_real_siege_with_the_legions_of_an_ally() -> Result<()> {
    let mut siege = Siege::prepare().await?;
    siege.camp().await?;
    siege.attack().await?;
    let Siege { attacker, helper, host, .. } = &mut siege;
    let has_begun = |client: &TestClient| started(client).is_some();
    tokio::try_join!(host.client.until("the siege", has_begun), helper.client.until("the siege", has_begun))?;
    let battle = started(&host.client).context("a battle")?;
    assert_eq!(started(&helper.client), Some(battle));
    let late = reinforce(&mut helper.client, helper.city, host.city, &[3]).await?;
    let stage = StreamKey::Battle(battle);
    // the attacker stays away: a governor who comes and says nothing leaves his legions where they are
    tokio::try_join!(host.client.enter(stage), helper.client.enter(stage))?;

    // the host may command the legions of the other one, and their owner may only look
    let order = helper.client.command(CMD_LEGION_MOVE, [1, 40, 40]);
    helper.client.until("the refusal", |client| client.refused.iter().any(|refused| refused.0 == order)).await?;
    assert_eq!(helper.client.refused.last(), Some(&(order, RequestError::Refused)));

    let is_over = |client: &TestClient| outcome(client).is_some();
    tokio::try_join!(
        attacker.client.until("the end", is_over),
        host.client.until("the end", is_over),
        helper.client.until("the end", |client| news(client).is_some())
    )?;
    let result = outcome(&host.client).context("an outcome")?;
    for town in [&*attacker, helper, host] {
        assert_eq!(news(&town.client).as_ref(), Some(&result));
    }
    for town in [&*helper, host] {
        let mirror = &town.client.mirror;
        println!("{} hashes the same, different at {:?}", mirror.matched, mirror.mismatched);
        ensure!(mirror.mismatched.is_empty() && mirror.matched > 0, "the copies are different");
    }
    let fallen = [result.attacker_losses, result.defender_losses + result.ally_losses];
    assert!(fallen.iter().all(|&soldiers| soldiers > 0), "nobody fought: {result:?}");
    let came_late = host.client.notices.iter().any(|notice| match *notice {
        Notice::HelpArrived { march, battle: Some(into), .. } => march == late && into == battle,
        _ => false,
    });
    println!("the third legion fought: {came_late}");
    let fought = |notice: &Notice| match *notice {
        Notice::HelpFought { won, soldiers, losses, .. } => Some((won, soldiers, losses)),
        _ => None,
    };
    // one for each of his armies, soon after the news
    let armies = 1 + usize::from(came_late);
    let has_heard = |client: &TestClient| client.notices.iter().filter_map(fought).count() >= armies;
    helper.client.until("the thanks", has_heard).await?;
    let told: Vec<_> = helper.client.notices.iter().filter_map(fought).collect();
    assert_eq!(told.len(), armies, "{told:?}");
    assert!(told.iter().all(|army| army.0 != result.attacker_won), "{told:?}");
    assert_eq!(told.iter().map(|army| army.2).sum::<i32>(), result.ally_losses);
    assert_eq!(told.iter().map(|army| army.1 + army.2).sum::<i32>(), (told.len() as i32 + 1) * LEGION);

    // the city goes on as always
    host.client.enter(StreamKey::City(host.city)).await?;
    host.client.follow(1000).await?;
    ensure!(host.client.mirror.mismatched.is_empty(), "the copies are different");
    siege.check_end(&result).await
}

/// The server dies while the allies leave, while they wait, in the middle of the battle and while they go home.
#[tokio::test(flavor = "multi_thread")]
async fn a_real_siege_with_allies_and_a_server_that_dies() -> Result<()> {
    let mut siege = Siege::prepare().await?;
    let (from, to) = (siege.helper.city, siege.host.city);
    reinforce(&mut siege.helper.client, from, to, &[1, 2]).await?;
    let moments = [
        "select count(*) from marches where state = 0 and exists (select 1 from legions where state = 0)",
        "select count(*) from marches where state = 7",
    ];
    for moment in moments {
        siege.game.eventually(moment, 1).await?;
        siege.game.crash().await;
        siege.game.start_again().await;
    }
    siege.everybody_returns().await?;
    siege.attack().await?;
    let moment = "select count(*) from battles b join stages s on s.kind = 1 and s.id = b.id
        where b.state = 0 and s.confirmed_tick > (select min(tick) + 200 from snapshots where kind = 1 and stage = b.id)";
    siege.game.eventually(moment, 1).await?;
    siege.game.crash().await;
    siege.game.start_again().await;
    siege.game.eventually("select count(*) from battles where state = 2", 1).await?;
    // whoever comes later hears about it from the news
    siege.everybody_returns().await?;
    let result = news(&siege.helper.client).context("no news")?;
    let is_way_back = |update: &WorldUpdate| match update {
        WorldUpdate::March(march) => march.owner == siege.helper.client.account && march.mission == Mission::Reinforce,
        _ => false,
    };
    if siege.helper.client.other_updates.iter().any(is_way_back) {
        let march = siege.game.count("select id from marches where state = 7").await;
        let recall = |request| ClientMessage::RecallMarch { request, march };
        assert_eq!(siege.helper.client.request(recall).await?, Ok(ReplyValue::Done));
        siege.game.eventually("select count(*) from marches where state = 4 and mission = 3", 1).await?;
        siege.game.crash().await;
        siege.game.start_again().await;
        siege.everybody_returns().await?;
    }
    siege.check_end(&result).await
}
