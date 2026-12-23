//! Peace between two players. A pact holds until some time after one of them announces its end, and whoever leaves an
//! alliance has the same time of peace with those who stay: nobody is stabbed in the back.

use super::config::millis;
use super::{are_allied, config, may_reach, notify, proposals, publish_to, remember_the_end};
use crate::empire::Unit;
use crate::war;
use anyhow::Result;
use claudius_protocol::{AccountId, Millis, RequestError, SocietyNotice, SocietyUpdate};

/// Of one unit.
const MAX_ENDED: i64 = 100;

fn pair(a: AccountId, b: AccountId) -> (AccountId, AccountId) {
    (a.min(b), a.max(b))
}

/// `Some(None)`: a pact without an end.
async fn find(unit: &Unit, a: AccountId, b: AccountId) -> Result<Option<Option<Millis>>> {
    let (one, other) = pair(a, b);
    let sql = "select ends from pacts where one = $1 and other = $2 and (ends is null or ends > $3)";
    let row = unit.db().query_opt(&unit.prepare(sql).await?, &[&one, &other, &unit.now()]).await?;
    Ok(row.map(|row| row.get(0)))
}

pub async fn holds(unit: &Unit, a: AccountId, b: AccountId) -> Result<bool> {
    Ok(find(unit, a, b).await?.is_some())
}

/// `OfferPact`
pub async fn offer(unit: &mut Unit, account: AccountId, to: AccountId) -> Result<Result<(), RequestError>> {
    if let Err(refusal) = may_reach(unit, account, to).await? {
        return Ok(Err(refusal));
    }
    if find(unit, account, to).await? == Some(None) || are_allied(unit, account, to).await? {
        return Ok(Err(RequestError::AtPeace));
    }
    // both want the same thing
    if let Some(theirs) = proposals::find_open(unit, to, account, None).await? {
        return proposals::answer(unit, account, theirs, true).await;
    }
    proposals::make(unit, account, to, None).await
}

/// Both agreed. The caller has already closed the offer.
pub async fn make(unit: &mut Unit, a: AccountId, b: AccountId) -> Result<()> {
    let (one, other) = pair(a, b);
    let sql = "insert into pacts (one, other) values ($1, $2) on conflict (one, other) do update set ends = null";
    unit.db().execute(&unit.prepare(sql).await?, &[&one, &other]).await?;
    for (account, with) in [(a, b), (b, a)] {
        publish_to(unit, account, SocietyUpdate::Pact { with, ends: None });
        notify(unit, account, SocietyNotice::PactMade { with });
    }
    war::on_peace(unit, a, b).await
}

/// `EndPact`
pub async fn end(unit: &mut Unit, account: AccountId, with: AccountId) -> Result<Result<(), RequestError>> {
    match find(unit, account, with).await? {
        None => return Ok(Err(RequestError::NotFound)),
        // it was already announced
        Some(Some(_)) => return Ok(Ok(())),
        Some(None) => {}
    }
    let (one, other) = pair(account, with);
    let ends = unit.now() + millis(config().notice);
    let sql = "update pacts set ends = $3 where one = $1 and other = $2";
    unit.db().execute(&unit.prepare(sql).await?, &[&one, &other, &ends]).await?;
    publish_to(unit, account, SocietyUpdate::Pact { with, ends: Some(ends) });
    publish_to(unit, with, SocietyUpdate::Pact { with: account, ends: Some(ends) });
    notify(unit, with, SocietyNotice::PactEnding { with: account, ends });
    remember_the_end(unit, with, account).await?;
    Ok(Ok(()))
}

/// They are not in the same alliance any more. A pact between them goes on as it was, if it lasts longer.
pub async fn part(unit: &mut Unit, a: AccountId, b: AccountId) -> Result<()> {
    let (one, other) = pair(a, b);
    let ends = unit.now() + millis(config().notice);
    let sql = "insert into pacts (one, other, ends) values ($1, $2, $3)
               on conflict (one, other) do update set ends = greatest(pacts.ends, excluded.ends)
               where pacts.ends is not null";
    unit.db().execute(&unit.prepare(sql).await?, &[&one, &other, &ends]).await?;
    let ends = find(unit, a, b).await?.flatten();
    for (account, with) in [(a, b), (b, a)] {
        publish_to(unit, account, SocietyUpdate::Pact { with, ends });
        if ends.is_some() {
            remember_the_end(unit, account, with).await?;
        }
    }
    Ok(())
}

/// Those whose time is over.
pub async fn end_old(unit: &mut Unit) -> Result<()> {
    let sql = "delete from pacts where (one, other) in (select one, other from pacts where ends <= $1 limit $2)
               returning one, other";
    for row in unit.db().query(&unit.prepare(sql).await?, &[&unit.now(), &MAX_ENDED]).await? {
        let (one, other): (AccountId, AccountId) = (row.get(0), row.get(1));
        let are_allied = are_allied(unit, one, other).await?;
        for (account, with) in [(one, other), (other, one)] {
            publish_to(unit, account, SocietyUpdate::PactGone { with });
            if !are_allied {
                notify(unit, account, SocietyNotice::PactOver { with });
            }
        }
    }
    Ok(())
}

pub async fn snapshot(unit: &Unit, account: AccountId) -> Result<Vec<SocietyUpdate>> {
    let sql = "select case when one = $1 then other else one end, ends from pacts
               where (one = $1 or other = $1) and (ends is null or ends > $2) order by 1";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&account, &unit.now()]).await?;
    Ok(rows.iter().map(|row| SocietyUpdate::Pact { with: row.get(0), ends: row.get(1) }).collect())
}
