//! Offers of peace and invitations: one player asks and the other one answers.

use super::config::millis;
use super::{alliances, config, notify, pacts, publish_to};
use crate::empire::Unit;
use anyhow::Result;
use claudius_protocol::{
    AccountId, AllianceId, Millis, Proposal, ProposalId, RequestError, SocietyNotice, SocietyUpdate,
};
use tokio_postgres::Row;

const DAY: Millis = 24 * 3_600_000;
/// Of one unit.
const MAX_OLD: i64 = 100;

const COLUMNS: &str = "id, sender, receiver, alliance, at";

fn proposal(row: &Row) -> Proposal {
    Proposal { id: row.get(0), from: row.get(1), to: row.get(2), alliance: row.get(3), at: row.get(4) }
}

pub async fn find_open(
    unit: &Unit,
    from: AccountId,
    to: AccountId,
    alliance: Option<AllianceId>,
) -> Result<Option<ProposalId>> {
    let sql = "select id from proposals
               where sender = $1 and receiver = $2 and alliance is not distinct from $3 and not closed";
    let row = unit.db().query_opt(&unit.prepare(sql).await?, &[&from, &to, &alliance]).await?;
    Ok(row.map(|row| row.get(0)))
}

/// The caller knows that it makes sense.
pub async fn make(
    unit: &mut Unit,
    from: AccountId,
    to: AccountId,
    alliance: Option<AllianceId>,
) -> Result<Result<(), RequestError>> {
    if find_open(unit, from, to, alliance).await?.is_some() {
        return Ok(Ok(()));
    }
    let sql = "select count(*), count(*) filter (where receiver = $2) from proposals where sender = $1 and at > $3";
    let row = unit.db().query_one(&unit.prepare(sql).await?, &[&from, &to, &(unit.now() - DAY)]).await?;
    let (all, to_one): (i64, i64) = (row.get(0), row.get(1));
    if all >= config().proposals_per_day.into() || to_one >= config().proposals_to_one.into() {
        return Ok(Err(RequestError::LimitReached));
    }
    let sql =
        format!("insert into proposals (sender, receiver, alliance, at) values ($1, $2, $3, $4) returning {COLUMNS}");
    let row = unit.db().query_one(&unit.prepare(&sql).await?, &[&from, &to, &alliance, &unit.now()]).await?;
    let new = proposal(&row);
    let notice = match alliance {
        None => SocietyNotice::PactOffered { proposal: new.id, by: from },
        Some(alliance) => SocietyNotice::Invited { proposal: new.id, by: from, alliance },
    };
    publish_to(unit, from, SocietyUpdate::Proposal(new.clone()));
    publish_to(unit, to, SocietyUpdate::Proposal(new));
    notify(unit, to, notice);
    Ok(Ok(()))
}

async fn open(unit: &Unit, id: ProposalId) -> Result<Option<Proposal>> {
    let sql = format!("select {COLUMNS} from proposals where id = $1 and not closed");
    Ok(unit.db().query_opt(&unit.prepare(&sql).await?, &[&id]).await?.as_ref().map(proposal))
}

/// `Answer`
pub async fn answer(
    unit: &mut Unit,
    account: AccountId,
    id: ProposalId,
    accept: bool,
) -> Result<Result<(), RequestError>> {
    // whether it exists is nobody else's business
    let Some(proposal) = open(unit, id).await?.filter(|proposal| proposal.to == account) else {
        return Ok(Err(RequestError::NotFound));
    };
    if !accept {
        close(unit, "id = $1", id).await?;
        notify(unit, proposal.from, SocietyNotice::Declined { by: account });
        return Ok(Ok(()));
    }
    match proposal.alliance {
        None => {
            close(unit, "id = $1", id).await?;
            pacts::make(unit, proposal.from, account).await?;
            Ok(Ok(()))
        }
        Some(alliance) => alliances::join(unit, account, alliance).await,
    }
}

/// `Withdraw`
pub async fn withdraw(unit: &mut Unit, account: AccountId, id: ProposalId) -> Result<Result<(), RequestError>> {
    if open(unit, id).await?.is_none_or(|proposal| proposal.from != account) {
        return Ok(Err(RequestError::NotFound));
    }
    close(unit, "id = $1", id).await?;
    Ok(Ok(()))
}

/// Closes the open ones for which `condition` is true. `$1` in it is `key`.
async fn close(unit: &mut Unit, condition: &str, key: i64) -> Result<()> {
    let sql =
        format!("update proposals set closed = true where {condition} and not closed returning id, sender, receiver");
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&key]).await?;
    tell_gone(unit, &rows);
    Ok(())
}

/// Rows with the proposal, who made it and who got it.
fn tell_gone(unit: &mut Unit, rows: &[Row]) {
    for row in rows {
        for account in [row.get(1), row.get(2)] {
            publish_to(unit, account, SocietyUpdate::ProposalGone(row.get(0)));
        }
    }
}

/// Whoever is in an alliance has nothing to do with the invitations of others.
pub async fn close_invitations_to(unit: &mut Unit, account: AccountId) -> Result<()> {
    close(unit, "receiver = $1 and alliance is not null", account).await
}

/// An invitation is only good while whoever made it is a member.
pub async fn close_invitations_by(unit: &mut Unit, account: AccountId) -> Result<()> {
    close(unit, "sender = $1 and alliance is not null", account).await
}

/// One of them does not want to know anything of the other one.
pub async fn close_between(unit: &mut Unit, one: AccountId, other: AccountId) -> Result<()> {
    let sql = "update proposals set closed = true
               where ((sender = $1 and receiver = $2) or (sender = $2 and receiver = $1)) and not closed
               returning id, sender, receiver";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&one, &other]).await?;
    tell_gone(unit, &rows);
    Ok(())
}

/// Nobody answered them.
pub async fn close_old(unit: &mut Unit) -> Result<()> {
    let (now, lifetime) = (unit.now(), millis(config().proposal_lifetime));
    let sql = "update proposals set closed = true
               where id in (select id from proposals where at <= $1 and not closed order by at limit $2)
               returning id, sender, receiver";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&(now - lifetime), &MAX_OLD]).await?;
    tell_gone(unit, &rows);
    let sql = "delete from proposals where closed and at <= $1";
    unit.db().execute(&unit.prepare(sql).await?, &[&(now - DAY)]).await?;
    Ok(())
}

pub async fn snapshot(unit: &Unit, account: AccountId) -> Result<Vec<SocietyUpdate>> {
    let sql =
        format!("select {COLUMNS} from proposals where (sender = $1 or receiver = $1) and not closed order by id");
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&account]).await?;
    Ok(rows.iter().map(|row| SocietyUpdate::Proposal(proposal(row))).collect())
}
