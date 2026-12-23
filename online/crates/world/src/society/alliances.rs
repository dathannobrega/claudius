//! Alliances: some players at peace with each other, with a name that everybody sees.

use super::{config, may_reach, messages, notify, pacts, proposals};
use crate::atlas::is_good_name;
use crate::empire::Unit;
use crate::war;
use anyhow::{Context, Result};
use claudius_protocol::{AccountId, Alliance, AllianceId, RequestError, SocietyNotice, SocietyUpdate, WorldUpdate};
use tokio_postgres::Row;

const SELECT: &str = "select a.id, a.name, a.founder, array_agg(m.account order by m.joined)
                      from alliances a join alliance_members m on m.alliance = a.id";

fn alliance(row: &Row) -> Alliance {
    Alliance { id: row.get(0), name: row.get(1), founder: row.get(2), members: row.get(3) }
}

/// `None` if nobody is in it any more.
async fn load(unit: &Unit, id: AllianceId) -> Result<Option<Alliance>> {
    let sql = format!("{SELECT} where a.id = $1 group by a.id");
    Ok(unit.db().query_opt(&unit.prepare(&sql).await?, &[&id]).await?.as_ref().map(alliance))
}

pub async fn of(unit: &Unit, account: AccountId) -> Result<Option<Alliance>> {
    let sql = "select alliance from alliance_members where account = $1";
    match unit.db().query_opt(&unit.prepare(sql).await?, &[&account]).await? {
        Some(row) => Ok(Some(load(unit, row.get(0)).await?.context("an alliance without members")?)),
        None => Ok(None),
    }
}

async fn publish(unit: &mut Unit, id: AllianceId) -> Result<()> {
    let update = match load(unit, id).await? {
        Some(alliance) => SocietyUpdate::Alliance(alliance),
        None => SocietyUpdate::AllianceGone(id),
    };
    unit.publish(WorldUpdate::Society(update));
    Ok(())
}

/// `FoundAlliance`
pub async fn found(unit: &mut Unit, account: AccountId, name: &str) -> Result<Result<(), RequestError>> {
    if super::capital(unit, account).await?.is_none() || of(unit, account).await?.is_some() {
        return Ok(Err(RequestError::Refused));
    }
    if !is_good_name(name) {
        return Ok(Err(RequestError::Invalid));
    }
    let sql = "insert into alliances (name, name_key, founder, founded) values ($1, $2, $3, $4)
               on conflict (name_key) do nothing returning id";
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 4] = [&name, &name.to_lowercase(), &account, &unit.now()];
    let Some(row) = unit.db().query_opt(&unit.prepare(sql).await?, &args).await? else {
        return Ok(Err(RequestError::Taken));
    };
    enter(unit, account, row.get(0)).await?;
    Ok(Ok(()))
}

async fn enter(unit: &mut Unit, account: AccountId, id: AllianceId) -> Result<()> {
    let sql = "insert into alliance_members (account, alliance, heard_from)
               values ($1, $2, (select coalesce(max(id), 0) from messages))";
    unit.db().execute(&unit.prepare(sql).await?, &[&account, &id]).await?;
    proposals::close_invitations_to(unit, account).await?;
    publish(unit, id).await
}

/// `Invite`. Any member can.
pub async fn invite(unit: &mut Unit, account: AccountId, to: AccountId) -> Result<Result<(), RequestError>> {
    if let Err(refusal) = may_reach(unit, account, to).await? {
        return Ok(Err(refusal));
    }
    let Some(alliance) = of(unit, account).await? else { return Ok(Err(RequestError::Refused)) };
    if alliance.members.contains(&to) {
        return Ok(Err(RequestError::Invalid));
    }
    if alliance.members.len() >= config().max_members as usize {
        return Ok(Err(RequestError::LimitReached));
    }
    proposals::make(unit, account, to, Some(alliance.id)).await
}

/// Accepts an invitation, that stays open if this is not possible yet.
pub async fn join(unit: &mut Unit, account: AccountId, id: AllianceId) -> Result<Result<(), RequestError>> {
    if of(unit, account).await?.is_some() {
        return Ok(Err(RequestError::Refused));
    }
    let alliance = load(unit, id).await?.context("an invitation to an alliance without members")?;
    if alliance.members.len() >= config().max_members as usize {
        return Ok(Err(RequestError::LimitReached));
    }
    enter(unit, account, id).await?;
    for member in alliance.members {
        notify(unit, member, SocietyNotice::MemberJoined { account });
        war::on_peace(unit, account, member).await?;
    }
    Ok(Ok(()))
}

/// `LeaveAlliance`
pub async fn leave(unit: &mut Unit, account: AccountId) -> Result<Result<(), RequestError>> {
    let Some(alliance) = of(unit, account).await? else { return Ok(Err(RequestError::NotFound)) };
    exit(unit, account, alliance).await?;
    Ok(Ok(()))
}

/// `RemoveMember`
pub async fn remove(unit: &mut Unit, account: AccountId, member: AccountId) -> Result<Result<(), RequestError>> {
    let Some(alliance) = of(unit, account).await? else { return Ok(Err(RequestError::NotFound)) };
    if alliance.founder != account {
        return Ok(Err(RequestError::NotYours));
    }
    if member == account || !alliance.members.contains(&member) {
        return Ok(Err(RequestError::NotFound));
    }
    let name = alliance.name.clone();
    exit(unit, member, alliance).await?;
    notify(unit, member, SocietyNotice::Removed { alliance: name });
    Ok(Ok(()))
}

async fn exit(unit: &mut Unit, account: AccountId, alliance: Alliance) -> Result<()> {
    let id = alliance.id;
    let sql = "delete from alliance_members where account = $1";
    unit.db().execute(&unit.prepare(sql).await?, &[&account]).await?;
    proposals::close_invitations_by(unit, account).await?;
    messages::forget_alliance(unit, account, id).await?;
    let others: Vec<AccountId> = alliance.members.into_iter().filter(|member| *member != account).collect();
    let Some(&oldest) = others.first() else {
        messages::delete_alliance(unit, id).await?;
        unit.db().execute(&unit.prepare("delete from alliances where id = $1").await?, &[&id]).await?;
        return publish(unit, id).await;
    };
    if alliance.founder == account {
        let sql = "update alliances set founder = $2 where id = $1";
        unit.db().execute(&unit.prepare(sql).await?, &[&id, &oldest]).await?;
        notify(unit, oldest, SocietyNotice::Founder);
    }
    publish(unit, id).await?;
    for member in others {
        pacts::part(unit, account, member).await?;
        war::on_alliance_over(unit, account, member).await?;
        notify(unit, member, SocietyNotice::MemberLeft { account });
    }
    Ok(())
}

pub async fn snapshot(unit: &Unit) -> Result<Vec<SocietyUpdate>> {
    let sql = format!("{SELECT} group by a.id order by a.id");
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[]).await?;
    Ok(rows.iter().map(|row| SocietyUpdate::Alliance(alliance(row))).collect())
}
