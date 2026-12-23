//! Why to go on: seasons with winners, rankings and what Rome asks for. See "Goals" in docs/online/ARCHITECTURE.md.
//!
//! Everything is counted from the [`Deed`]s that the rest of the empire tells: no city is ever asked for anything. All the
//! state is in the tables of `migrations/0008_goals.sql`, and every change of it is one [`Unit`].

mod choice;
mod config;
mod rankings;
mod requests;
mod seasons;
#[cfg(test)]
mod tests;

use crate::db;
use crate::empire::Unit;
use anyhow::Result;
use claudius_protocol::{AccountId, CityId, GoalRequest, ReplyValue, RequestError, Resource, WorldUpdate};
use rankings::{Side, Victory};
use std::collections::BTreeMap;
use std::sync::OnceLock;

pub use config::{GoalsConfig, RankingsConfig, RewardsConfig, SizesConfig, StepsConfig};
pub use requests::Report;

static CONFIG: OnceLock<GoalsConfig> = OnceLock::new();

/// Called once by the server, before anything else. The defaults apply if it never is.
pub fn configure(config: GoalsConfig) {
    let _ = CONFIG.set(config);
}

pub fn config() -> &'static GoalsConfig {
    CONFIG.get_or_init(GoalsConfig::default)
}

/// Called about once per second.
pub async fn on_timer(unit: &mut Unit) -> Result<()> {
    let sql = "select not exists (select 1 from seasons where closed is null and ends > $1),
                   exists (select 1 from cities c where c.neighbour = 0
                       and not exists (select 1 from goal_cities g where g.city = c.id)),
                   exists (select 1 from goal_cities where refill_at <= $1)";
    let row = unit.db().query_one(&unit.prepare(sql).await?, &[&unit.now()]).await?;
    let (is_season_over, has_new) = (row.get(0), row.get(1));
    if is_season_over {
        seasons::go_on(unit).await?;
    }
    if has_new {
        requests::adopt(unit).await?;
    }
    if has_new || row.get(2) {
        requests::refill(unit).await?;
    }
    Ok(())
}

/// What happens in the empire and counts for something. Everybody who knows of one calls [`on_deed`], in the same unit.
#[derive(Clone, Copy, Debug)]
pub enum Deed<'a> {
    /// A city was founded in this unit.
    Founded { city: CityId, owner: AccountId },
    /// A month went by.
    Month { city: CityId, report: Report },
    /// All the deals of one order, together: there may be hundreds, and everybody else waits meanwhile.
    Trades(&'a [Trade]),
    /// A siege with a winner. The losses are soldiers.
    Siege { attacker: CityId, defender: CityId, attacker_won: bool, attacker_losses: i32, defender_losses: i32 },
    /// Legions of this city helped an ally to repel an attacker. It is called once per governor who did.
    Help { helper: CityId, attacker: CityId },
    /// This governor gave something to the great work, worth so many denarii. The glory is already in `work_gifts`.
    Built { account: AccountId, denarii: i64, glory: i32 },
}

/// Goods that changed hands between two cities, or between a city and Rome (`None`).
#[derive(Clone, Copy, Debug)]
pub struct Trade {
    pub seller: Option<CityId>,
    pub buyer: Option<CityId>,
    pub resource: Resource,
    pub quantity: i32,
    pub unit_price: i32,
}

/// If something is wrong here only the glory is lost: the trade, the siege or the month goes on.
pub async fn on_deed(unit: &mut Unit, deed: Deed<'_>) -> Result<()> {
    let mark = unit.mark().await?;
    match count(unit, deed).await {
        Ok(()) => unit.keep(mark).await,
        Err(error) if db::is_transient(&error) => Err(error),
        Err(error) => {
            tracing::error!(?deed, error = format!("{error:#}"), "a deed that does not count");
            unit.undo_to(mark).await
        }
    }
}

async fn count(unit: &mut Unit, deed: Deed<'_>) -> Result<()> {
    match deed {
        Deed::Founded { city, owner } => requests::on_founding(unit, city, owner).await,
        Deed::Month { city, ref report } => requests::on_month(unit, city, report).await,
        Deed::Trades(trades) => {
            let cities: Vec<CityId> = trades.iter().flat_map(|trade| [trade.seller, trade.buyer]).flatten().collect();
            let sides = sides(unit, &cities).await?;
            let side = |city: Option<CityId>| city.and_then(|city| sides.get(&city));
            let (mut between_players, mut exchanges) = (Vec::new(), Vec::new());
            for trade in trades {
                let (seller, buyer) = (side(trade.seller), side(trade.buyer));
                if let (Some(seller), Some(buyer)) = (seller, buyer) {
                    // from one own city to another one
                    if seller.owner == buyer.owner {
                        continue;
                    }
                    between_players.push(([seller, buyer], *trade));
                }
                for (one, other, is_sale) in [(seller, buyer, true), (buyer, seller, false)] {
                    if let Some(one) = one {
                        let with = other.map(|other| other.city);
                        let Trade { resource, quantity, .. } = *trade;
                        exchanges.push(requests::Exchange { city: one.city, with, is_sale, resource, quantity });
                    }
                }
            }
            rankings::on_trades(unit, &between_players).await?;
            requests::on_trades(unit, &exchanges).await
        }
        Deed::Siege { attacker, defender, attacker_won, .. } => {
            let (winner, loser) = if attacker_won { (attacker, defender) } else { (defender, attacker) };
            let sides = sides(unit, &[winner, loser]).await?;
            let (Some(winner), Some(loser)) = (sides.get(&winner), sides.get(&loser)) else { return Ok(()) };
            let victory = if attacker_won { Victory::Conquest } else { Victory::Defence };
            rankings::on_victory(unit, winner, loser, victory).await?;
            requests::on_victory(unit, winner.city).await
        }
        Deed::Help { helper, attacker } => {
            let sides = sides(unit, &[helper, attacker]).await?;
            let (Some(helper), Some(loser)) = (sides.get(&helper), sides.get(&attacker)) else { return Ok(()) };
            rankings::on_victory(unit, helper, loser, Victory::Help).await
        }
        Deed::Built { account, denarii, glory } => {
            rankings::on_built(unit, account, denarii).await?;
            rankings::add_glory(unit, account, glory).await
        }
    }
}

/// Without those that are not there any more.
async fn sides(unit: &Unit, cities: &[CityId]) -> Result<BTreeMap<CityId, Side>> {
    let sql = "select id, owner, population, neighbour > 0 from cities where id = any($1)";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&cities]).await?;
    let side = |row: &tokio_postgres::Row| Side {
        city: row.get(0),
        owner: row.get(1),
        population: row.get(2),
        is_neighbour: row.get(3),
    };
    Ok(rows.iter().map(|row| (row.get(0), side(row))).collect())
}

/// Forts of a city, as far as anybody knows: `None` before its first report.
pub async fn legions_of(unit: &Unit, city: CityId) -> Result<Option<i32>> {
    let sql = "select legions from goal_cities where city = $1 and not waits_for_report";
    Ok(unit.db().query_opt(&unit.prepare(sql).await?, &[&city]).await?.map(|row| row.get(0)))
}

/// On a refusal the caller drops the unit.
pub async fn handle_request(
    unit: &mut Unit,
    account: AccountId,
    request: GoalRequest,
) -> Result<Result<ReplyValue, RequestError>> {
    let updates = match request {
        GoalRequest::Exchange { id } => return requests::exchange(unit, account, id).await,
        GoalRequest::Rankings => rankings::all(unit, account).await?,
        GoalRequest::HallOfFame => vec![seasons::hall_of_fame(unit).await?],
    };
    for update in updates {
        unit.publish_to(account, update);
    }
    Ok(Ok(ReplyValue::Done))
}

/// Everything that this player may see, sent when connecting. The same as receiving every update since the beginning, but for
/// the rankings: they are only for who asks.
pub async fn snapshot(unit: &Unit, account: AccountId) -> Result<Vec<WorldUpdate>> {
    let mut updates = seasons::snapshot(unit).await?;
    updates.push(rankings::glory(unit, account).await?);
    updates.extend(requests::snapshot(unit, account).await?);
    Ok(updates)
}
