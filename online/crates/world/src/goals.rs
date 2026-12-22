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
pub enum Deed {
    /// A month went by.
    Month { city: CityId, report: Report },
    /// Goods changed hands between two cities, or between a city and Rome (`None`). It is called once per deal.
    Trade { seller: Option<CityId>, buyer: Option<CityId>, resource: Resource, quantity: i32, unit_price: i32 },
    /// A siege with a winner. The losses are soldiers.
    Siege { attacker: CityId, defender: CityId, attacker_won: bool, attacker_losses: i32, defender_losses: i32 },
    /// Legions of this city helped an ally to repel an attacker. It is called once per governor who did.
    Help { helper: CityId, attacker: CityId },
}

/// If something is wrong here only the glory is lost: the trade, the siege or the month goes on.
pub async fn on_deed(unit: &mut Unit, deed: Deed) -> Result<()> {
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

async fn count(unit: &mut Unit, deed: Deed) -> Result<()> {
    match deed {
        Deed::Month { city, ref report } => requests::on_month(unit, city, report).await,
        Deed::Trade { seller, buyer, resource, quantity, unit_price } => {
            let seller = side(unit, seller).await?;
            let buyer = side(unit, buyer).await?;
            if let (Some(seller), Some(buyer)) = (&seller, &buyer) {
                // from one own city to another one
                if seller.owner == buyer.owner {
                    return Ok(());
                }
                rankings::on_trade(unit, [seller, buyer], resource, quantity, unit_price).await?;
            }
            for (one, other, is_sale) in [(&seller, &buyer, true), (&buyer, &seller, false)] {
                if let Some(one) = one {
                    let with = other.as_ref().map(|other| other.city);
                    requests::on_trade(unit, one.city, with, is_sale, resource, quantity).await?;
                }
            }
            Ok(())
        }
        Deed::Siege { attacker, defender, attacker_won, .. } => {
            let (winner, loser) = if attacker_won { (attacker, defender) } else { (defender, attacker) };
            let (Some(winner), Some(loser)) = (side(unit, Some(winner)).await?, side(unit, Some(loser)).await?) else {
                return Ok(());
            };
            let victory = if attacker_won { Victory::Conquest } else { Victory::Defence };
            rankings::on_victory(unit, &winner, &loser, victory).await?;
            requests::on_victory(unit, winner.city).await
        }
        Deed::Help { helper, attacker } => {
            let (Some(helper), Some(loser)) = (side(unit, Some(helper)).await?, side(unit, Some(attacker)).await?)
            else {
                return Ok(());
            };
            rankings::on_victory(unit, &helper, &loser, Victory::Help).await
        }
    }
}

/// `None` for Rome, and for a city that is not there any more.
async fn side(unit: &Unit, city: Option<CityId>) -> Result<Option<Side>> {
    let Some(city) = city else { return Ok(None) };
    let sql = "select owner, population, neighbour > 0 from cities where id = $1";
    let row = unit.db().query_opt(&unit.prepare(sql).await?, &[&city]).await?;
    Ok(row.map(|row| Side { city, owner: row.get(0), population: row.get(1), is_neighbour: row.get(2) }))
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
