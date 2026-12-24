//! What the client and the world server say to each other. No I/O here.
//!
//! Messages are encoded with postcard and travel in frames: `u32 little endian length` + payload. Decoding is total: no
//! input from the network can panic, and every collection has a limit enforced by [`Validate`].

mod codec;
mod goals;
mod messages;
mod sim;
mod society;
mod trade_rules;
mod works;

pub use codec::{decode, encode, frame, CodecError, FrameDecoder, MAX_BULK_FRAME, MAX_FRAME};
pub use goals::*;
pub use messages::*;
pub use sim::{kinds, ref_args, ref_from_args, SimEvent, SimInput, MAX_ARGS};
pub use society::*;
pub use trade_rules::*;
pub use works::*;

/// Bumped on any change of the messages. Client and server must match exactly.
pub const PROTOCOL_VERSION: u16 = 10;

/// Default port, for both QUIC (UDP) and the TLS fallback (TCP).
pub const DEFAULT_PORT: u16 = 29073;

/// ALPN of both transports.
pub const ALPN: &[u8] = b"claudius/1";

/// Speed of every city: ticks per second. A day has 50 ticks and a month has 16 days.
pub const TICKS_PER_SECOND: u32 = 20;
pub const TICKS_PER_MONTH: u32 = 800;

/// The server only announces hashes of ticks that are multiples of this. A client has usually simulated the tick when the
/// hash arrives, so it computes and keeps the last hashes of these ticks.
pub const HASH_INTERVAL_TICKS: u32 = 100;

/// Resources are identified by the engine's `resource_type`; 0 means denarii wherever a resource is optional.
pub type Resource = u8;
pub const MAX_RESOURCES: usize = 64;
