//! A town for one battle. The simulation makes it from the land of the neighbour, its seed and its strength, so it is always
//! the same one, whole again after every siege.

use super::config;
use crate::atlas::{found_with, FOUNDING_TIMEOUT};
use crate::stage::snapshot::Snapshot;
use crate::worker::{Worker, WorkerError};
use crate::world::World;
use anyhow::{bail, ensure, Result};
use claudius_ipc::{Request, Response};
use claudius_protocol::kinds::{FACTION_CITY, SYS_RAISE_TOWN};
use claudius_protocol::{BattleId, CityId, SimInput};

/// Time of the town before the army comes: the guards go to their towers, and everybody to his place.
const TICKS_TO_WAKE_UP: u32 = 200;

/// To be called before a battle opens. It does nothing for the city of a player, nor for a battle that has already begun.
pub async fn raise(world: &World, battle: BattleId) -> Result<()> {
    let row = {
        let sql = "select c.id, c.neighbour, s.map, s.seed from stages b
                   join cities c on c.id = b.city join slots s on s.id = c.slot
                   where b.kind = 1 and b.id = $1 and c.neighbour > 0
                       and not exists (select 1 from snapshots n where n.kind = 1 and n.stage = $1)";
        world.pool.get().await?.query_opt(sql, &[&battle]).await?
    };
    let Some(row) = row else { return Ok(()) };
    let (city, strength, map, seed): (CityId, i16, String, i32) = (row.get(0), row.get(1), row.get(2), row.get(3));

    let snapshot = {
        let _start = world.starts.acquire().await.expect("never closed");
        let mut worker = Worker::spawn(&world.config.simulation, "town")?;
        world.metrics().worker_starts_total.inc();
        let build = found_with(&world.config, &mut worker, &map, seed).await?;
        ensure!(build == world.sim_build, "the program of the workers changed, the server must be restarted");
        let strength = config().strength(strength);
        let args =
            [strength.population, strength.legions, strength.soldiers, i32::from(strength.walls), strength.towers];
        let input = SimInput::new(SYS_RAISE_TOWN, FACTION_CITY, args);
        match worker.call(&Request::Apply { input }, FOUNDING_TIMEOUT).await? {
            Response::Applied { result: 0 } => {}
            other => bail!("the town cannot be made: {other:?}"),
        }
        // what happens until then is of no interest to anybody
        let run = Request::Run { until: TICKS_TO_WAKE_UP, inputs: Vec::new(), want_hash: false };
        worker.call(&run, FOUNDING_TIMEOUT).await?;
        match worker.call(&Request::Save, FOUNDING_TIMEOUT).await? {
            Response::Saved { tick, snapshot } => Snapshot::compress(tick, world.sim_build.clone(), snapshot).await?,
            _ => bail!(WorkerError::Unexpected),
        }
    };

    let tick = i64::from(snapshot.tick);
    let mut client = world.pool.get().await?;
    let tx = client.transaction().await?;
    tx.execute("delete from stages where kind = 0 and id = $1", &[&city]).await?;
    tx.execute("insert into stages (kind, id, city, confirmed_tick) values (0, $1, $1, $2)", &[&city, &tick]).await?;
    tx.execute(
        "insert into snapshots (kind, stage, tick, sim_build, data) values (0, $1, $2, $3, $4)",
        &[&city, &tick, &snapshot.sim_build, &&snapshot.data[..]],
    )
    .await?;
    tx.commit().await?;
    Ok(())
}
