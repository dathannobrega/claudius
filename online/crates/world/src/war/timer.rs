//! What happens because it is time.
//!
//! Everything that is due comes in the order in which it was due, also after the server was stopped for hours, and only a
//! few things in one unit. Something that fails does not stop the others.

use super::config::millis;
use super::marches::{self, State};
use super::{cities, config, reinforcements, sea, sieges};
use crate::db;
use crate::empire::Unit;
use anyhow::Result;
use claudius_protocol::{BlockadeEnd, Millis, Mission};

/// Of one unit. The beginning of a siege is some fifteen trips to the database, and everybody else waits meanwhile.
const MAX_TASKS: i64 = 10;
/// Without the timer for so long, the server was not running.
pub const DOWNTIME: Millis = 5 * 60_000;
/// The clock is not written every second.
const CLOCK_INTERVAL: Millis = 10_000;
/// Something that failed is tried again after so long.
const RETRY: Millis = 60_000;

#[derive(Clone, Copy, Debug)]
enum Task {
    ChangeWindow,
    Detect,
    March,
    LookAtLegion,
    LookAtBattle,
    ForgetBattle,
}

const TASKS: [Task; 6] =
    [Task::ChangeWindow, Task::Detect, Task::March, Task::LookAtLegion, Task::LookAtBattle, Task::ForgetBattle];

/// Returns how many things failed. That is always a mistake in here, never something that happens in the game.
pub async fn run(unit: &mut Unit) -> Result<usize> {
    clock(unit).await?;
    // the numbers are places in `TASKS`. Of the armies that wait for the same moment, the first to arrive goes first
    let sql = "(select 0 as task, id, siege_window_next_at as at, 0::bigint as since from cities
                    where siege_window_next_at <= $1
                    order by at, id limit $2)
               union all
               (select 1, id, detect_at, 0 from marches where detect_at <= $1 order by detect_at, id limit $2)
               union all
               (select 2, id, due, arrives from marches where due <= $1 order by due, arrives, id limit $2)
               union all
               (select 3, ref, look_at, 0 from legions where look_at <= $1 order by look_at, ref limit $2)
               union all
               (select 4, id, look_at, 0 from battles where look_at <= $1 order by look_at, id limit $2)
               union all
               (select 5, id, finished + $3, 0 from battles where is_news and finished <= $1 - $3
                    order by finished, id limit $2)
               order by at, task, since, id limit $2";
    let statement = unit.prepare(sql).await?;
    let rows = unit.db().query(&statement, &[&unit.now(), &MAX_TASKS, &millis(config().news)]).await?;
    let mut failed = 0;
    for row in &rows {
        let (task, id) = (TASKS[row.get::<_, i32>(0) as usize], row.get(1));
        let mark = unit.mark().await?;
        match task.run(unit, id).await {
            Ok(()) => unit.keep(mark).await?,
            Err(error) if db::is_transient(&error) => return Err(error),
            Err(error) => {
                tracing::error!(?task, id, error = format!("{error:#}"), "the war could not go on here, trying later");
                unit.undo_to(mark).await?;
                task.postpone(unit, id).await?;
                failed += 1;
            }
        }
    }
    Ok(failed)
}

impl Task {
    async fn run(self, unit: &mut Unit, id: i64) -> Result<()> {
        match self {
            Task::ChangeWindow => cities::apply_window(unit, id).await,
            Task::LookAtLegion => marches::remind(unit, id).await,
            Task::LookAtBattle => sieges::look(unit, id).await,
            Task::ForgetBattle => sieges::forget(unit, id).await,
            Task::Detect | Task::March => {
                // something before it in this unit may have changed it
                let Some(mut army) = marches::load(unit, id).await? else { return Ok(()) };
                let is_due = |at: Option<Millis>| at.is_some_and(|at| at <= unit.now());
                match (self, army.state) {
                    (Task::Detect, _) if is_due(army.detect_at) => army.be_detected(unit).await,
                    (Task::March, State::Marching | State::Waiting) if is_due(army.due) => match army.mission {
                        Mission::Siege => sieges::arrive(unit, &mut army).await,
                        Mission::Blockade | Mission::Escort => sea::arrive(unit, &mut army).await,
                        Mission::Reinforce => reinforcements::arrive(unit, &mut army).await,
                    },
                    (Task::March, State::Stationed) if is_due(army.due) => {
                        sea::withdraw(unit, &mut army, BlockadeEnd::TimeOver).await
                    }
                    (Task::March, State::Returning) if is_due(army.due) => army.enter(unit).await,
                    _ => Ok(()),
                }
            }
        }
    }

    async fn postpone(self, unit: &Unit, id: i64) -> Result<()> {
        let sql = match self {
            // it is not in the way of anybody
            Task::ForgetBattle => return Ok(()),
            Task::ChangeWindow => "update cities set siege_window_next_at = $2 where id = $1",
            Task::Detect => "update marches set detect_at = $2 where id = $1",
            Task::March => "update marches set due = $2 where id = $1",
            Task::LookAtLegion => "update legions set look_at = $2 where ref = $1",
            Task::LookAtBattle => "update battles set look_at = $2 where id = $1",
        };
        unit.db().execute(&unit.prepare(sql).await?, &[&id, &(unit.now() + RETRY)]).await?;
        Ok(())
    }
}

/// While the server was stopped no battle went on, no city answered and nobody could begin a siege.
async fn clock(unit: &mut Unit) -> Result<()> {
    let now = unit.now();
    let row = unit.db().query_opt(&unit.prepare("select ran_at from war_clock").await?, &[]).await?;
    let Some(ran_at) = row.map(|row| row.get::<_, Millis>(0)) else {
        unit.db().execute("insert into war_clock (ran_at) values ($1)", &[&now]).await?;
        return Ok(());
    };
    let stopped = now - ran_at;
    if stopped >= DOWNTIME {
        tracing::info!(seconds = stopped / 1000, "the server was stopped: battles and armies get that time back");
        sieges::postpone(unit, stopped).await?;
        for sql in [
            "update marches set waiting_since = waiting_since + $1 where state = 2",
            "update legions set look_at = look_at + $1 where look_at is not null",
        ] {
            unit.db().execute(&unit.prepare(sql).await?, &[&stopped]).await?;
        }
    }
    // the clock of the system may also go back
    if !(0..CLOCK_INTERVAL).contains(&stopped) {
        unit.db().execute(&unit.prepare("update war_clock set ran_at = $1").await?, &[&now]).await?;
    }
    Ok(())
}
