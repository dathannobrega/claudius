//! The network of the desktop client, called from C. The contract is in `src/online/client/net.h`, and that of the
//! updates of the game itself in `update.h`.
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
mod market;
mod network;
mod panels;
mod playback;
mod queue;
mod society;
mod text;
mod trade_rules;
mod works;
mod world;

pub mod abi;
pub mod client;
pub mod ffi;
pub mod update;

pub use client::{Client, Event, Settings, Timing};
