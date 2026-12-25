//! What happens to a player who is not connected, for the day that he comes back.
//!
//! Notices of the same kind are added up, so that a long absence is still a short list. See [`Unit::notify`].

use crate::empire::Unit;
use crate::world::World;
use anyhow::{Context, Result};
use claudius_protocol::{AccountId, Away, CityId, GoalNotice, Missed, MissedKind, Notice, RequestError, Side};
use std::collections::BTreeMap;

/// More would not fit in a window anyway.
const MOST: i64 = 60;

/// How the notice is remembered. `None` for what is of no use later, and for the end of a battle or of a blockade: only the
/// rules of the war know which side the player was on.
pub fn of(notice: &Notice) -> Option<Missed> {
    let missed = |kind, city, resource, quantity: i32, denarii| {
        let (times, quantity) = (1, quantity.into());
        Some(Missed { kind, city, resource, battle: 0, times, quantity, denarii })
    };
    match *notice {
        Notice::TradeDone { city, side, resource, quantity, unit_price } => {
            let kind = if side == Side::Buy { MissedKind::Bought } else { MissedKind::Sold };
            missed(kind, city, resource, quantity, i64::from(quantity) * i64::from(unit_price))
        }
        Notice::TradeFailed { city, resource, quantity, reason, .. } => {
            let kind = if reason == RequestError::NoMoney { MissedKind::NoMoney } else { MissedKind::NoGoods };
            missed(kind, city, resource, quantity, 0)
        }
        Notice::WarehousesFull { city, resource, waiting } => {
            missed(MissedKind::WarehousesFull, city, resource, waiting, 0)
        }
        Notice::ArmyTooSmall { city, soldiers, .. } => missed(MissedKind::ArmyTooSmall, city, 0, soldiers, 0),
        Notice::FleetUnpaid { city, denarii, .. } => missed(MissedKind::FleetUnpaid, city, 0, 0, denarii.into()),
        // the others arrive later
        Notice::CargoHeld { port, resource, captured, .. } if captured > 0 => {
            missed(MissedKind::CargoTaken, port, resource, captured, 0)
        }
        Notice::SeaBattle { port, won, losses, .. } => {
            let kind = if won { MissedKind::SeaBattleWon } else { MissedKind::SeaBattleLost };
            missed(kind, port, 0, losses, 0)
        }
        Notice::HelpFought { battle, city, won, losses, .. } => {
            let kind = if won { MissedKind::HelpWon } else { MissedKind::HelpLost };
            let (resource, times, quantity, denarii) = (0, 1, losses.into(), 0);
            Some(Missed { kind, city, resource, battle, times, quantity, denarii })
        }
        Notice::Goals(GoalNotice::Fulfilled { city, request, paid }) => {
            missed(MissedKind::RequestFulfilled, city, 0, request.glory, paid.into())
        }
        Notice::Goals(GoalNotice::Title { season, ranking, place }) => Some(Missed {
            kind: MissedKind::Title,
            city: 0,
            resource: ranking as u8,
            battle: season.into(),
            times: 1,
            quantity: place.into(),
            denarii: 0,
        }),
        Notice::ArmyApproaching { .. }
        | Notice::SiegeStarted { .. }
        | Notice::BattleOver { .. }
        | Notice::Prize { .. }
        | Notice::CargoHeld { .. }
        | Notice::BlockadeStarted { .. }
        | Notice::BlockadeOver { .. }
        | Notice::ServerRestart { .. }
        | Notice::HelpComing { .. }
        | Notice::HelpArrived { .. }
        | Notice::HelpLeft { .. }
        | Notice::GarrisonChanged { .. }
        | Notice::Goals(GoalNotice::SeasonOver { .. })
        | Notice::Society(_)
        // who helped to build it is remembered by the work itself
        | Notice::Works(_)
        // only while he is there, and what is lost in a siege is another thing for each side
        | Notice::CargoLost { .. }
        | Notice::CargoSacked { .. } => None,
    }
}

/// What was missed: the key of the table without the account.
type Subject = (i16, CityId, i16, i64);

/// All of them at once: everybody else waits meanwhile, and an order may trade with hundreds of cities.
pub async fn store(unit: &Unit, missed: &[(AccountId, Missed)]) -> Result<()> {
    if missed.is_empty() {
        return Ok(());
    }
    let is_last = |kind| kind == MissedKind::WarehousesFull;
    // times, quantity and denarii
    let mut sums: BTreeMap<(AccountId, Subject), (i32, i64, i64)> = BTreeMap::new();
    for (account, missed) in missed {
        let Missed { kind, city, resource, battle, times, quantity, denarii } = *missed;
        let sum = sums.entry((*account, (kind as i16, city, resource.into(), battle))).or_default();
        *sum = (sum.0 + times, if is_last(kind) { quantity } else { sum.1 + quantity }, sum.2 + denarii);
    }
    let sql = "insert into missed (account, kind, city, resource, battle, times, quantity, denarii)
               select a.id, u.kind, u.city, u.resource, u.battle, u.times, u.quantity, u.denarii
               from unnest($1::bigint[], $2::smallint[], $3::bigint[], $4::smallint[], $5::bigint[], $6::int[],
                   $7::bigint[], $8::bigint[]) as u (account, kind, city, resource, battle, times, quantity, denarii)
               -- nobody comes back to the cities of the server
               join accounts a on a.id = u.account and a.public_key <> ''
               on conflict (account, kind, city, resource, battle) do update set
                   times = missed.times + excluded.times,
                   quantity = excluded.quantity + case when missed.kind = $9 then 0 else missed.quantity end,
                   denarii = missed.denarii + excluded.denarii";
    let accounts: Vec<AccountId> = sums.keys().map(|(account, _)| *account).collect();
    let kinds: Vec<i16> = sums.keys().map(|(_, (kind, ..))| *kind).collect();
    let cities: Vec<CityId> = sums.keys().map(|(_, (_, city, ..))| *city).collect();
    let resources: Vec<i16> = sums.keys().map(|(_, (_, _, resource, _))| *resource).collect();
    let battles: Vec<i64> = sums.keys().map(|(_, (.., battle))| *battle).collect();
    let times: Vec<i32> = sums.values().map(|sum| sum.0).collect();
    let quantities: Vec<i64> = sums.values().map(|sum| sum.1).collect();
    let denarii: Vec<i64> = sums.values().map(|sum| sum.2).collect();
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 9] = [
        &accounts,
        &kinds,
        &cities,
        &resources,
        &battles,
        &times,
        &quantities,
        &denarii,
        &(MissedKind::WarehousesFull as i16),
    ];
    unit.db().execute(&unit.prepare(sql).await?, &args).await?;
    Ok(())
}

/// For the owner of a city who is about to enter it. What it says is not said again.
pub async fn report(world: &World, account: AccountId, city: CityId) -> Result<Option<Away>> {
    let client = world.pool.get().await?;
    let sql = "select case when not governor_present then (extract(epoch from governor_left) * 1000)::bigint end,
                   left_tick, left_population, left_treasury from cities where id = $1";
    let row = client.query_one(&client.prepare_cached(sql).await?, &[&city]).await?;
    let since = row.get(0);
    // of a war one remembers the other city
    let sql = "with seen as (delete from missed m where account = $1 and (city = $2 or not exists
                   (select 1 from cities c where c.id = m.city and c.owner = $1)) returning *)
               select kind, city, resource, battle, times, quantity, denarii from seen
               order by kind, quantity desc, city, resource, battle limit $3";
    let rows = client.query(&client.prepare_cached(sql).await?, &[&account, &city, &MOST]).await?;
    let missed = rows.iter().map(missed).collect::<Result<Vec<_>>>()?;
    let away = Away {
        city,
        since,
        tick: row.get::<_, i64>(1).try_into()?,
        population: row.get(2),
        treasury: row.get(3),
        missed,
    };
    Ok((since.is_some() || !away.missed.is_empty()).then_some(away))
}

fn missed(row: &tokio_postgres::Row) -> Result<Missed> {
    let kind: i16 = row.get(0);
    Ok(Missed {
        kind: *MissedKind::ALL.get(kind as usize).with_context(|| format!("missed kind {kind}"))?,
        city: row.get(1),
        resource: row.get::<_, i16>(2).try_into()?,
        battle: row.get(3),
        times: row.get(4),
        quantity: row.get(5),
        denarii: row.get(6),
    })
}
