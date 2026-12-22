use anyhow::{Context, Result};
use bytes::Bytes;

/// Larger than any city. A broken snapshot must not take the memory of the server.
const MAX_SIZE: usize = claudius_ipc::MAX_FRAME;
const LEVEL: i32 = 3;

/// A city at a tick, as it travels and as it is stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub tick: u32,
    pub sim_build: String,
    /// zstd
    pub data: Bytes,
}

impl Snapshot {
    /// Takes some milliseconds, away from the async threads.
    pub async fn compress(tick: u32, sim_build: String, state: Vec<u8>) -> Result<Snapshot> {
        let data = tokio::task::spawn_blocking(move || zstd::bulk::compress(&state, LEVEL)).await??;
        anyhow::ensure!(data.len() <= claudius_protocol::MAX_BULK_FRAME, "a snapshot of {} bytes", data.len());
        Ok(Snapshot { tick, sim_build, data: data.into() })
    }

    pub async fn state(&self) -> Result<Vec<u8>> {
        let data = self.data.clone();
        tokio::task::spawn_blocking(move || decompress(&data)).await?
    }
}

fn decompress(data: &[u8]) -> Result<Vec<u8>> {
    use std::io::Read;
    let mut state = Vec::new();
    let decoder = zstd::Decoder::new(data)?;
    decoder.take(MAX_SIZE as u64 + 1).read_to_end(&mut state).context("broken snapshot")?;
    anyhow::ensure!(state.len() <= MAX_SIZE, "the snapshot is too large");
    Ok(state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn survives_the_trip_and_refuses_garbage() {
        let state: Vec<u8> = (0..100_000u32).flat_map(|i| (i / 7).to_le_bytes()).collect();
        let snapshot = Snapshot::compress(5, "x".into(), state.clone()).await.unwrap();
        assert!(snapshot.data.len() < state.len());
        assert_eq!(snapshot.state().await.unwrap(), state);
        let broken = Snapshot { data: snapshot.data.slice(..snapshot.data.len() / 2), ..snapshot };
        assert!(broken.state().await.is_err());
    }
}
