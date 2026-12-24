//! What the client and the world server say to each other. No I/O here.
//!
//! Messages are encoded with postcard and travel in frames: `u32 little endian length` + payload. Decoding is total: no
//! input from the network can panic, and every collection has a limit enforced by [`Validate`].

mod codec;
mod goals;
mod messages;
mod panels;
mod sim;
mod society;
mod trade_rules;
mod versions;
mod works;

pub use codec::{decode, encode, frame, CodecError, FrameDecoder, MAX_BULK_FRAME, MAX_FRAME};
pub use goals::*;
pub use messages::*;
pub use panels::*;
pub use sim::{kinds, ref_args, ref_from_args, SimEvent, SimInput, MAX_ARGS, WAR_NUMBERS, WAR_NUMBERS_IN_INPUT};
pub use society::*;
pub use trade_rules::*;
pub use versions::Dialect;
pub use works::*;

/// Version of the messages. It grows by one when something is added to those of the last release, always at the end of an enum, and
/// `UPDATE_MESSAGES=1 cargo test -p claudius-protocol --test messages` writes down what came with it.
pub const PROTOCOL_VERSION: u16 = 11;

/// The oldest version, of a game or of a server, that the other side still talks to. What an older one does not know is not sent to
/// it, see [`Dialect`]. Only if something that already exists has to change this grows too, and then the players and the server have
/// to be updated on the same day. The versions up to 10 only talked to themselves.
pub const OLDEST_PROTOCOL: u16 = 11;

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
