//! Help for tests, compiled only for them (feature `testing`).
//!
//! ```ignore
//! use claudius_world::testing::{self, TestDatabase};
//!
//! #[tokio::test(flavor = "multi_thread")]
//! async fn goods_arrive() -> anyhow::Result<()> {
//!     let database = TestDatabase::create().await; // its own database, dropped at the end
//!     let empire = database.empire().await;        // migrated
//!     let mut updates = empire.subscribe();        // what the players receive, in the order of the commits
//!
//!     let mut unit = empire.begin().await?;
//!     unit.set_now(1_700_000_000_000);             // the rules see this time, and only this
//!     let owner = testing::add_account(&unit, "Lucius").await?;
//!     let roma = testing::add_city(&unit, owner, "Roma", (500, 500)).await?;
//!     // ... call the rules here with `&mut unit`
//!     unit.commit().await?;                        // or drop it: as if the server had crashed in the middle
//!
//!     // what the stage of the city would receive, removed from the inbox as the stage does
//!     let unit = empire.begin().await?;
//!     let inputs = testing::take_inbox(&unit, StreamKey::City(roma)).await?;
//!     unit.commit().await?;
//!     // ... make up the events that answer them and give them to `on_event`
//!     Ok(())
//! }
//! ```
//!
//! There is one unit at a time: a second `begin()` waits until the first unit is committed or dropped, for ever if both
//! belong to the same task.

mod city;
mod client;
mod database;
mod rules;
mod server;

pub use city::{poison, FakeCity};
pub use client::{Copy, Gone, Mirror, Player, TestClient};
pub use database::*;
pub use rules::RecordingRules;
pub use server::{fake_places, fast_config, real_worker, TestServer};
