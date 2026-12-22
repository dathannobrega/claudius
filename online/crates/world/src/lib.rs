//! The world server: accounts, cities, market and war. See docs/online/ARCHITECTURE.md.

pub mod config;
pub mod db;
pub mod economy;
pub mod empire;
pub mod metrics;
pub mod rules;
pub mod stage;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod war;
pub mod worker;
pub mod world;
