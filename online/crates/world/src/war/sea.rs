//! Fleets: legions on ships that close the port of somebody, or that keep a port open.
//!
//! There are no battles at sea in the simulation, so the numbers decide here: whoever comes with more soldiers takes the port,
//! and otherwise whoever was there keeps it. So there is never a blockade and an escort in the same port. A fleet stays until
//! its time is over, and then a port that was closed has some peace. What all this does to the goods and to the market is in
//! `src/economy/blockades.rs`.

use super::config::millis;
use super::marches::{self, Army, State};
use super::{cities, config, sieges};
use crate::economy;
use crate::empire::Unit;
use crate::society;
use anyhow::{ensure, Context, Result};
use claudius_protocol::{
    AccountId, Blockade, BlockadeEnd, BlockadeId, CityId, MarchId, Millis, Missed, MissedKind, Mission, Notice,
    WorldUpdate,
};
use std::collections::BTreeSet;
use tokio_postgres::Row;

/// A closed port.
struct Closed {
    id: BlockadeId,
    march: MarchId,
    port: CityId,
    origin: CityId,
    /// Of the fleet.
    owner: AccountId,
    started: Millis,
    ends: Millis,
    soldiers: i32,
}

const COLUMNS: &str = "b.id, b.march, b.port, b.origin, b.owner, b.started, b.ends, soldiers_of(m)";

fn closed(row: &Row) -> Closed {
    Closed {
        id: row.get(0),
        march: row.get(1),
        port: row.get(2),
        origin: row.get(3),
        owner: row.get(4),
        started: row.get(5),
        ends: row.get(6),
        soldiers: row.get(7),
    }
}

async fn of_port(unit: &Unit, port: CityId) -> Result<Option<Closed>> {
    let sql = format!(
        "select {COLUMNS} from blockades b join marches m on m.id = b.march where b.port = $1 and b.finished is null"
    );
    Ok(unit.db().query_opt(&unit.prepare(&sql).await?, &[&port]).await?.as_ref().map(closed))
}

impl Closed {
    fn update(&self) -> WorldUpdate {
        WorldUpdate::Blockade(Blockade {
            id: self.id,
            port: self.port,
            from: self.origin,
            soldiers: self.soldiers,
            started: self.started,
            ends: self.ends,
        })
    }
}

/// How long nobody can close a port again.
fn truce(closed: Millis) -> Millis {
    closed.max(0) * i64::from(config().sea.truce_percent) / 100
}

/// A fleet is in front of the port, or has been there for some time.
pub async fn arrive(unit: &mut Unit, fleet: &mut Army) -> Result<()> {
    if fleet.detect_at.is_some() {
        fleet.be_detected(unit).await?;
    }
    let is_blockade = fleet.mission == Mission::Blockade;
    let port = cities::find(unit, fleet.target).await?.filter(|city| city.is_coastal);
    let Some(port) = port.filter(|city| !is_blockade || city.owner != fleet.owner) else {
        return fleet.go_home(unit, fleet.journey).await;
    };
    if is_blockade && society::are_at_peace(unit, fleet.owner, port.owner).await? {
        return fleet.go_home(unit, fleet.journey).await;
    }
    let current = of_port(unit, fleet.target).await?;
    if !is_blockade {
        return relieve(unit, fleet, &port, current).await;
    }
    let now = unit.now();
    // behind another fleet there is nothing to do before the truce that follows it. If it leaves earlier, this one is called
    let other = current.map_or(0, |closed| closed.ends + truce(closed.ends - closed.started));
    let opening = port.next_opening(now.max(other).max(port.truce_until.unwrap_or(0)));
    if opening > now {
        return fleet.wait(unit, opening).await;
    }
    close(unit, fleet, &port).await
}

/// `(coming, there)`: the losses of whoever comes to a port and of whoever is there. The larger fleet wins, and of two equal
/// ones the one that was there.
fn clash(coming: i32, there: i32) -> (i32, i32) {
    let (winner, loser) = if coming > there { (coming, there) } else { (there, coming) };
    let defeat = i64::from(loser) * i64::from(config().sea.defeat_percent) / 100;
    let victory = defeat * i64::from(loser) / i64::from(winner.max(1));
    if coming > there {
        (victory as i32, defeat as i32)
    } else {
        (defeat as i32, victory as i32)
    }
}

/// Closes the port, if no escort prevents it.
async fn close(unit: &mut Unit, fleet: &mut Army, port: &cities::City) -> Result<()> {
    let sql = "select id from marches where target = $1 and state = 6 and mission = 2 order by id";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&fleet.target]).await?;
    let mut escorts = Vec::new();
    for row in &rows {
        let mut escort = marches::load(unit, row.get(0)).await?.context("an escort that has just been there")?;
        if escort.owner == fleet.owner {
            // nobody fights against himself
            escort.retreat(unit).await?;
        } else {
            escorts.push(escort);
        }
    }
    let there: i32 = escorts.iter().map(|escort| escort.soldiers).sum();
    if there > 0 {
        let has_won = fleet.soldiers > there;
        let (losses, enemy_losses) = clash(fleet.soldiers, there);
        marches::bury(unit, &[fleet.id], losses).await?;
        marches::bury(unit, &escorts.iter().map(|escort| escort.id).collect::<Vec<_>>(), enemy_losses).await?;
        let mut defenders: BTreeSet<AccountId> = escorts.iter().map(|escort| escort.owner).collect();
        defenders.insert(port.owner);
        tell_battle(unit, fleet.target, has_won, (fleet.owner, losses), (&defenders, enemy_losses));
        for escort in &escorts {
            let mut escort = marches::load(unit, escort.id).await?.context("an escort that has just fought")?;
            if has_won {
                escort.retreat(unit).await?;
            } else {
                escort.save(unit, true).await?;
            }
        }
        *fleet = marches::load(unit, fleet.id).await?.context("a fleet that has just fought")?;
        if !has_won {
            fleet.retreat(unit).await?;
            return cities::unprotect(unit, fleet.origin).await;
        }
    }

    let (now, sea) = (unit.now(), &config().sea);
    let home = cities::find(unit, fleet.origin).await?;
    let population = home.map_or(0, |home| home.population);
    let part = f64::from(sea.capture_percent) * sieges::merit(population, port.population, sea.weakest_percent);
    let percent = (part + 1e-9) as i32;
    let ends = now + millis(sea.blockade_duration);
    let sql = "insert into blockades (march, port, origin, owner, percent, started, ends)
               values ($1, $2, $3, $4, $5, $6, $7) returning id";
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 7] =
        [&fleet.id, &fleet.target, &fleet.origin, &fleet.owner, &percent, &now, &ends];
    let id: BlockadeId = unit.db().query_one(&unit.prepare(sql).await?, &args).await?.get(0);
    station(unit, fleet, ends).await?;
    let blockade = Closed {
        id,
        march: fleet.id,
        port: fleet.target,
        origin: fleet.origin,
        owner: fleet.owner,
        started: now,
        ends,
        soldiers: fleet.soldiers,
    };
    unit.publish(blockade.update());
    for account in [port.owner, fleet.owner] {
        let (port, soldiers) = (fleet.target, fleet.soldiers);
        unit.notify(account, Notice::BlockadeStarted { blockade: id, port, ends, soldiers });
    }
    // it may have won another shield while its fleet was at sea
    cities::unprotect(unit, fleet.origin).await
}

/// An escort arrives. Whoever closes the port has to be beaten first.
async fn relieve(unit: &mut Unit, fleet: &mut Army, port: &cities::City, blockade: Option<Closed>) -> Result<()> {
    if let Some(mut blockade) = blockade {
        if blockade.owner == fleet.owner {
            return fleet.go_home(unit, fleet.journey).await;
        }
        let has_won = fleet.soldiers > blockade.soldiers;
        let (losses, enemy_losses) = clash(fleet.soldiers, blockade.soldiers);
        marches::bury(unit, &[fleet.id], losses).await?;
        marches::bury(unit, &[blockade.march], enemy_losses).await?;
        let friends = BTreeSet::from([fleet.owner, port.owner]);
        tell_battle(unit, fleet.target, !has_won, (blockade.owner, enemy_losses), (&friends, losses));
        let enemy = marches::load(unit, blockade.march).await?;
        let mut enemy = enemy.context("a blockade without a fleet")?;
        *fleet = marches::load(unit, fleet.id).await?.context("a fleet that has just fought")?;
        if !has_won {
            enemy.save(unit, true).await?;
            blockade.soldiers = enemy.soldiers;
            unit.publish(blockade.update());
            return fleet.retreat(unit).await;
        }
        withdraw(unit, &mut enemy, BlockadeEnd::Broken).await?;
    }
    station(unit, fleet, unit.now() + millis(config().sea.escort_duration)).await
}

/// Each side hears it from its own point of view.
fn tell_battle(
    unit: &mut Unit,
    port: CityId,
    blockade_won: bool,
    (blockader, losses): (AccountId, i32),
    (escorts, escort_losses): (&BTreeSet<AccountId>, i32),
) {
    unit.notify(blockader, Notice::SeaBattle { port, won: blockade_won, losses, enemy_losses: escort_losses });
    for account in escorts {
        let notice = Notice::SeaBattle { port, won: !blockade_won, losses: escort_losses, enemy_losses: losses };
        unit.notify(*account, notice);
    }
}

async fn station(unit: &mut Unit, fleet: &mut Army, until: Millis) -> Result<()> {
    let was_seen = fleet.is_seen();
    (fleet.state, fleet.due, fleet.waiting_since) = (State::Stationed, Some(until), None);
    fleet.save(unit, was_seen).await
}

/// A fleet leaves its port. If it closed it, the port is open.
pub async fn withdraw(unit: &mut Unit, fleet: &mut Army, reason: BlockadeEnd) -> Result<()> {
    ensure!(fleet.state == State::Stationed, "the fleet {} is in no port", fleet.id);
    if fleet.mission == Mission::Blockade {
        let blockade = of_port(unit, fleet.target).await?.filter(|blockade| blockade.march == fleet.id);
        open(unit, &blockade.context("a fleet that closes nothing")?, reason).await?;
    }
    fleet.retreat(unit).await
}

async fn open(unit: &mut Unit, blockade: &Closed, reason: BlockadeEnd) -> Result<()> {
    let (now, port) = (unit.now(), blockade.port);
    let sql = "update blockades set finished = $2, reason = $3 where id = $1 returning captured::int";
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 3] = [&blockade.id, &now, &(reason as i16)];
    let captured: i32 = unit.db().query_one(&unit.prepare(sql).await?, &args).await?.get(0);
    // the time in which the server was stopped after its end does not count
    let until = now + truce(now.min(blockade.ends) - blockade.started);
    let sql = "update cities set sea_truce_until = greatest(sea_truce_until, $2) where id = $1";
    unit.db().execute(&unit.prepare(sql).await?, &[&port, &until]).await?;
    unit.publish(WorldUpdate::BlockadeGone(blockade.id));
    let mut concerned = economy::reopen_port(unit, blockade.id, port).await?;
    let missed =
        |kind| Missed { kind, city: port, resource: 0, battle: 0, times: 1, quantity: captured.into(), denarii: 0 };
    if let Some(city) = cities::find(unit, port).await? {
        unit.publish_city(port).await?;
        concerned.insert(city.owner);
        unit.remember(city.owner, missed(MissedKind::PortClosed));
    }
    concerned.insert(blockade.owner);
    unit.remember(blockade.owner, missed(MissedKind::ClosedPort));
    for account in concerned {
        unit.notify(account, Notice::BlockadeOver { blockade: blockade.id, port, reason, captured });
    }
    // others may be waiting for their turn
    marches::look_again(unit, port).await
}

/// The city lost a siege against this player: its fleets leave his ports alone.
pub async fn on_defeat(unit: &mut Unit, loser: CityId, winner: AccountId) -> Result<()> {
    let sql = "select b.march from blockades b join cities c on c.id = b.port
               where b.finished is null and b.origin = $1 and c.owner = $2 order by b.id";
    for row in unit.db().query(&unit.prepare(sql).await?, &[&loser, &winner]).await? {
        let fleet = marches::load(unit, row.get(0)).await?;
        withdraw(unit, &mut fleet.context("a blockade without a fleet")?, BlockadeEnd::Defeated).await?;
    }
    Ok(())
}

/// The city got a shield, and that is also for its port.
pub async fn on_shield(unit: &mut Unit, city: CityId) -> Result<()> {
    let Some(blockade) = of_port(unit, city).await? else { return Ok(()) };
    let fleet = marches::load(unit, blockade.march).await?;
    withdraw(unit, &mut fleet.context("a blockade without a fleet")?, BlockadeEnd::Shielded).await
}

/// Everybody sees which ports are closed.
pub async fn snapshot(unit: &Unit) -> Result<Vec<WorldUpdate>> {
    let sql = format!(
        "select {COLUMNS} from blockades b join marches m on m.id = b.march where b.finished is null order by b.id"
    );
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[]).await?;
    Ok(rows.iter().map(|row| closed(row).update()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_larger_fleet_loses_fewer() {
        // the losses of whoever comes, and of whoever is there
        assert_eq!(clash(48, 48), (24, 24));
        assert_eq!(clash(49, 48), (23, 24));
        assert_eq!(clash(96, 48), (12, 24));
        assert_eq!(clash(48, 96), (24, 12));
        assert_eq!(clash(10, 96), (5, 0));
        assert_eq!(clash(10, 0), (0, 0));
    }

    #[test]
    fn a_port_is_open_most_of_the_time() {
        let hour = 3_600_000;
        assert_eq!([truce(6 * hour), truce(hour), truce(0), truce(-hour)], [18 * hour, 3 * hour, 0, 0]);
        let sea = &config().sea;
        let soldiers = |population| sea.soldiers_to_close(population);
        assert_eq!([soldiers(0), soldiers(1500), soldiers(3000), soldiers(26_000)], [10, 10, 20, 48]);
    }
}
