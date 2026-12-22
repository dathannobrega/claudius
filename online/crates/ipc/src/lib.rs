//! What the world server and a city worker say to each other, over the worker's stdin and stdout.
//!
//! Frames are `u32 little endian length` + postcard. The worker answers every request, in order, with exactly one
//! [`Response`]. It holds one city, keeps no files, and dies with its parent: closing its stdin ends it.

mod serve;

use claudius_protocol::{SimEvent, SimInput};
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};

pub use serve::{serve, Engine, Refusal};

/// Snapshots are uncompressed here, both ends are on the same machine.
pub const MAX_FRAME: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Request {
    /// Founds a city from a map file.
    New {
        map_path: String,
        rules: String,
        seed: u32,
    },
    Load {
        snapshot: Vec<u8>,
    },
    /// Applies the inputs and simulates one tick each, until the city is at `until`. `inputs` is sorted by tick; the
    /// inputs of tick T are applied right before simulating T.
    Run {
        until: u32,
        inputs: Vec<(u32, SimInput)>,
        want_hash: bool,
    },
    Save,
    Summary,
    Legions,
    /// Asks which simulation this is. Needs no city.
    Identify,
    /// Applies one input now, without simulating. The events it causes come with the next `Run`. Used to find out which
    /// input crashes the simulation.
    Apply {
        input: SimInput,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Response {
    /// Answer to `New` and `Load`.
    Ready {
        tick: u32,
        sim_build: String,
    },
    Ran {
        tick: u32,
        /// One entry per input, `sim_result`: 0 is success.
        results: Vec<i32>,
        events: Vec<SimEvent>,
        hash: Option<u64>,
    },
    Saved {
        tick: u32,
        snapshot: Vec<u8>,
    },
    Summary(Summary),
    Legions(Vec<Legion>),
    Failed {
        code: i32,
        message: String,
    },
    Identity {
        sim_build: String,
    },
    /// `sim_result`: 0 is success.
    Applied {
        result: i32,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    pub tick: u32,
    pub year: i32,
    pub month: i32,
    pub day: i32,
    pub population: i32,
    pub treasury: i32,
    pub culture: i32,
    pub prosperity: i32,
    pub peace: i32,
    pub favor: i32,
    pub unemployment_percent: i32,
    pub num_legions: i32,
    pub in_battle: bool,
    /// Indexed by resource.
    pub stored: Vec<i32>,
    /// Ships can reach the city.
    pub is_coastal: bool,
    /// Food and raw materials that the land can give.
    pub produces: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Legion {
    pub formation: i32,
    pub faction: u8,
    pub figure_type: i32,
    pub alive: i32,
    pub max: i32,
    pub morale: i32,
    pub in_city: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum IpcError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("malformed frame")]
    Malformed,
}

pub fn encode<T: Serialize>(message: &T) -> Vec<u8> {
    let payload = postcard::to_stdvec(message).expect("messages are plain data");
    claudius_protocol::frame(&payload)
}

pub fn decode<T: serde::de::DeserializeOwned>(payload: &[u8]) -> Result<T, IpcError> {
    postcard::from_bytes(payload).map_err(|_| IpcError::Malformed)
}

/// Blocking read, for the worker. `None` when the other side closed the pipe between two frames.
pub fn read_message<T: serde::de::DeserializeOwned>(input: &mut impl Read) -> Result<Option<T>, IpcError> {
    let mut prefix = [0; 4];
    match input.read_exact(&mut prefix) {
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        other => other?,
    }
    let length = u32::from_le_bytes(prefix) as usize;
    if length > MAX_FRAME {
        return Err(IpcError::Malformed);
    }
    let mut payload = vec![0; length];
    input.read_exact(&mut payload)?;
    decode(&payload).map(Some)
}

/// Blocking write, for the worker.
pub fn write_message<T: Serialize>(output: &mut impl Write, message: &T) -> Result<(), IpcError> {
    output.write_all(&encode(message))?;
    Ok(output.flush()?)
}
