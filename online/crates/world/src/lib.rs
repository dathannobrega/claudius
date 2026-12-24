//! The world server: accounts, cities, market and war. See docs/online/ARCHITECTURE.md.

pub mod atlas;
pub mod config;
pub mod db;
pub mod economy;
pub mod empire;
pub mod goals;
mod http;
mod limits;
pub mod metrics;
mod missed;
pub mod neighbours;
pub mod panels;
mod peer;
mod players;
pub mod replay;
pub mod rules;
pub mod sensors;
pub mod server;
mod session;
pub mod society;
pub mod stage;
mod supervisor;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod war;
pub mod worker;
pub mod works;
pub mod world;
