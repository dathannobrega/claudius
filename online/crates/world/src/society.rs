//! What players are to each other: pacts, alliances and messages. See "Society" in docs/online/ARCHITECTURE.md.
//!
//! All of it is between governors, that is, players with a city: whoever comes without one can only talk in the chat of the
//! empire. All the state is in the tables of `migrations/0009_society.sql`, and every change of it is one [`Unit`].

mod alliances;
mod config;
mod messages;
mod pacts;
mod proposals;
#[cfg(test)]
mod tests;

use crate::economy;
use crate::empire::Unit;
use anyhow::Result;
use claudius_protocol::{
    AccountId, CityId, Missed, MissedKind, ReplyValue, RequestError, SocietyNotice, SocietyRequest, SocietyRules,
    SocietyUpdate, WorldUpdate,
};
use std::sync::OnceLock;

pub use config::{GoodsConfig, MessagesConfig, SocietyConfig};
pub use messages::{chat_history, clean, say};

static CONFIG: OnceLock<SocietyConfig> = OnceLock::new();

/// Called once by the server, before anything else. The defaults apply if it never is.
pub fn configure(config: SocietyConfig) {
    let _ = CONFIG.set(config);
}

pub fn config() -> &'static SocietyConfig {
    CONFIG.get_or_init(SocietyConfig::default)
}

/// Called about once per second.
pub async fn on_timer(unit: &mut Unit) -> Result<()> {
    pacts::end_old(unit).await?;
    proposals::close_old(unit).await?;
    messages::delete_old(unit).await
}

/// On a refusal the caller drops the unit.
pub async fn handle_request(
    unit: &mut Unit,
    account: AccountId,
    request: &SocietyRequest,
) -> Result<Result<ReplyValue, RequestError>> {
    let result = match request {
        SocietyRequest::OfferPact { to } => pacts::offer(unit, account, *to).await?,
        SocietyRequest::EndPact { with } => pacts::end(unit, account, *with).await?,
        SocietyRequest::Answer { proposal, accept } => proposals::answer(unit, account, *proposal, *accept).await?,
        SocietyRequest::Withdraw { proposal } => proposals::withdraw(unit, account, *proposal).await?,
        SocietyRequest::FoundAlliance { name } => alliances::found(unit, account, name).await?,
        SocietyRequest::Invite { to } => alliances::invite(unit, account, *to).await?,
        SocietyRequest::LeaveAlliance => alliances::leave(unit, account).await?,
        SocietyRequest::RemoveMember { account: member } => alliances::remove(unit, account, *member).await?,
        SocietyRequest::SendMessage { to, text } => messages::send(unit, account, *to, text).await?,
        SocietyRequest::ReadMessages { with, known } => messages::read(unit, account, *with, *known).await?,
        SocietyRequest::Silence { account: other, silent } => messages::silence(unit, account, *other, *silent).await?,
        SocietyRequest::SendGoods { from, to, resource, quantity } => {
            economy::send_gift(unit, account, *from, *to, *resource, *quantity).await?
        }
    };
    Ok(result.map(|()| ReplyValue::Done))
}

/// Whether these players may not attack each other. The war asks when an army leaves and again when it arrives.
pub async fn are_at_peace(unit: &Unit, one: AccountId, other: AccountId) -> Result<bool> {
    Ok(pacts::holds(unit, one, other).await? || are_allied(unit, one, other).await?)
}

/// Whether they are in the same alliance.
pub async fn are_allied(unit: &Unit, one: AccountId, other: AccountId) -> Result<bool> {
    let sql = "select exists (select 1 from alliance_members a join alliance_members b using (alliance)
                              where a.account = $1 and b.account = $2)";
    Ok(one != other && unit.db().query_one(&unit.prepare(sql).await?, &[&one, &other]).await?.get(0))
}

/// Everything that this player may see, sent when connecting. The same as receiving every update since the beginning.
pub async fn snapshot(unit: &Unit, account: AccountId) -> Result<Vec<WorldUpdate>> {
    let config = config();
    let mut updates = vec![SocietyUpdate::Rules(SocietyRules {
        notice: config::millis(config.notice),
        max_members: config.max_members as i32,
        goods: config.goods.per_sender,
        goods_to_allies: config.goods.per_sender_allied,
        largest_shipment: economy::config().max_quantity,
    })];
    updates.extend(alliances::snapshot(unit).await?);
    updates.extend(pacts::snapshot(unit, account).await?);
    updates.extend(proposals::snapshot(unit, account).await?);
    updates.extend(messages::snapshot(unit, account).await?);
    updates.push(economy::gifts_sent(unit, account).await?);
    Ok(updates.into_iter().map(WorldUpdate::Society).collect())
}

/// Whether one of them silenced the other: then nothing goes from one to the other.
pub async fn is_silence_between(unit: &Unit, one: AccountId, other: AccountId) -> Result<bool> {
    let sql = "select exists (select 1 from silences
                              where (account = $1 and silenced = $2) or (account = $2 and silenced = $1))";
    Ok(unit.db().query_one(&unit.prepare(sql).await?, &[&one, &other]).await?.get(0))
}

/// Whether the first one may ask something of the other one, or write to them.
async fn may_reach(unit: &Unit, account: AccountId, other: AccountId) -> Result<Result<(), RequestError>> {
    if account == other {
        return Ok(Err(RequestError::Invalid));
    }
    if capital(unit, account).await?.is_none() {
        return Ok(Err(RequestError::Refused));
    }
    let sql = "select coalesce(bool_or(neighbour > 0), false) from cities where owner = $1 having count(*) > 0";
    Ok(match unit.db().query_opt(&unit.prepare(sql).await?, &[&other]).await? {
        None => Err(RequestError::NotFound),
        Some(row) if row.get(0) => Err(RequestError::Neighbour),
        Some(_) if is_silence_between(unit, account, other).await? => Err(RequestError::Refused),
        Some(_) => Ok(()),
    })
}

/// The oldest city of a player. Nobody is a governor without one.
async fn capital(unit: &Unit, account: AccountId) -> Result<Option<CityId>> {
    let sql = "select min(id) from cities where owner = $1 and neighbour = 0";
    Ok(unit.db().query_one(&unit.prepare(sql).await?, &[&account]).await?.get(0))
}

fn publish_to(unit: &mut Unit, account: AccountId, update: SocietyUpdate) {
    unit.publish_to(account, WorldUpdate::Society(update));
}

fn notify(unit: &mut Unit, account: AccountId, notice: SocietyNotice) {
    unit.notify(account, claudius_protocol::Notice::Society(notice));
}

/// For a player who is not connected: the peace with this one will be over when he comes back.
async fn remember_the_end(unit: &mut Unit, account: AccountId, with: AccountId) -> Result<()> {
    if let Some(city) = capital(unit, with).await? {
        let kind = MissedKind::PeaceEnding;
        unit.remember(account, Missed { kind, city, resource: 0, battle: 0, times: 1, quantity: 0, denarii: 0 });
    }
    Ok(())
}
