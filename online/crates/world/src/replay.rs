//! Simulates a finished battle again and compares how it ends.

use crate::config::Config;
use crate::stage::snapshot::Snapshot;
use crate::{db, server, stage};
use anyhow::{Context, Result};
use claudius_protocol::{BattleId, SimInput};

#[derive(Debug, PartialEq, Eq)]
pub struct Replay {
    pub ticks: u32,
    pub inputs: usize,
    pub expected_hash: u64,
    pub hash: u64,
    /// The simulation that played the battle, and the one that played it again.
    pub played_with: String,
    pub replayed_with: String,
}

impl Replay {
    pub fn matches(&self) -> bool {
        self.expected_hash == self.hash
    }
}

pub async fn replay(config: &Config, battle: BattleId) -> Result<Replay> {
    let client = db::connect(&config.database.url).await?;
    let sql = "select sim_build, base_tick, base, inputs, final_tick, final_hash from battle_replays where battle = $1";
    let row = client.query_opt(sql, &[&battle]).await?.with_context(|| format!("there is no replay of {battle}"))?;
    let played_with: String = row.get(0);
    let base_tick = row.get::<_, i64>(1) as u32;
    let base = Snapshot { tick: base_tick, sim_build: played_with.clone(), data: row.get::<_, Vec<u8>>(2).into() };
    let inputs = zstd::decode_all(row.get::<_, &[u8]>(3)).context("inputs of the replay")?;
    let inputs: Vec<(u32, SimInput)> = postcard::from_bytes(&inputs).context("inputs of the replay")?;
    let final_tick = row.get::<_, i64>(4) as u32;
    let count = inputs.len();
    let hash = stage::simulate_again(&config.simulation, &base, inputs, final_tick).await?;
    Ok(Replay {
        ticks: final_tick - base_tick,
        inputs: count,
        expected_hash: row.get::<_, i64>(5) as u64,
        hash,
        played_with,
        replayed_with: server::identify(config).await?,
    })
}
