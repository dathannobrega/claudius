//! The network of the desktop client, called from C. The contract is in `src/online/client/net.h`.
//!
//! ```text
//!   main thread                                      network thread
//!   ffi ── client ── world, playback   ◄─ updates ── network ── transport
//!             └──────────── messages, straight to the connection ──────┘
//! ```
//!
//! Everything that the game can see lives in the main thread and changes only when it polls.

mod address;
mod clock;
mod goals;
mod keys;
mod network;
mod playback;
mod queue;
mod society;
mod text;
mod world;

pub mod abi;
pub mod client;
pub mod ffi;

pub use client::{Client, Event, Settings, Timing};
