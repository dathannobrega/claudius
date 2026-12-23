//! The great work that the whole empire builds together. See `src/works.rs` of the server.

use crate::{CityId, Millis, Resource, Standing};
use serde::{Deserialize, Serialize};

/// What it is, and so what it is good for. See [`WorkBoon`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum WorkKind {
    /// Goods travel faster by sea.
    Lighthouse,
    /// Goods travel faster by land.
    Road,
}

impl WorkKind {
    pub const ALL: [WorkKind; 2] = [WorkKind::Lighthouse, WorkKind::Road];
}

/// What a stage needs of one good. The resource 0 is denarii.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkNeed {
    pub resource: Resource,
    /// 0 while the stage has not begun: how much depends on who is playing then.
    pub asked: i32,
    /// What has arrived.
    pub given: i32,
    /// What one governor may give until [`Work::limited_until`], what is on its way included.
    pub most: i32,
}

/// The work of this season. It is over when `stage` is greater than `stages`, or when the season ends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Work {
    pub season: i32,
    pub kind: WorkKind,
    /// Where it stands: "Ostia" for the lighthouse of Ostia. Everybody calls the places by the same name.
    pub place: String,
    /// In thousandths of the map of the empire.
    pub x: u16,
    pub y: u16,
    /// The one that is being built, from 1 on.
    pub stage: u8,
    pub stages: u8,
    /// When this stage begins. Until then nobody can give anything.
    pub opens: Millis,
    /// From then on everybody may give whatever is missing.
    pub limited_until: Millis,
    /// With the season, ready or not.
    pub ends: Millis,
    pub needs: Vec<WorkNeed>,
    /// Who gave most to it, in all its stages, in denarii.
    pub builders: Vec<Standing>,
}

/// What a governor has given of one good to the stage that is being built.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkShare {
    pub resource: Resource,
    pub given: i32,
    /// The city has not answered yet.
    pub on_way: i32,
}

/// The thanks of the empire: the goods that leave or reach the cities of a governor travel faster. It is nothing for armies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkBoon {
    pub kind: WorkKind,
    /// Less time on the road.
    pub percent: i32,
    pub until: Millis,
}

/// One that is over, with what was built of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Monument {
    pub season: i32,
    pub kind: WorkKind,
    pub place: String,
    pub x: u16,
    pub y: u16,
    /// Never 0: what nobody helped to build leaves nothing.
    pub stages_done: u8,
    pub stages: u8,
    /// The first ones.
    pub builders: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkRequest {
    /// Loads, or denarii, for the stage that is being built. The server takes less if less is missing or allowed. The answer
    /// is `Done`, and what the city gave comes as a [`WorkNotice`].
    Give { city: CityId, resource: Resource, quantity: i32 },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkUpdate {
    Work(Work),
    /// There is none until the next season.
    NoWork,
    /// Only for the governor who receives it.
    Mine {
        /// Of the stage that is being built. What is not here is 0.
        shares: Vec<WorkShare>,
        /// Denarii that they are worth, and from how many on he counts as one of the builders of the stage.
        value: i64,
        builder_from: i64,
        /// Those that he has now.
        boons: Vec<WorkBoon>,
        /// What each stage adds for its builders.
        stage_percent: i32,
    },
    /// All of them, the last one first.
    Monuments(Vec<Monument>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkNotice {
    /// For everybody.
    StageBegins { kind: WorkKind, place: String, stage: u8, stages: u8 },
    /// For everybody. `percent` is the boon that the receiver has from now on, 0 if he is not one of the builders.
    StageDone { kind: WorkKind, place: String, stage: u8, stages: u8, percent: i32, until: Millis },
    /// Less than what was asked for, if the city did not have more.
    Given { city: CityId, resource: Resource, quantity: i32, glory: i32 },
    /// The city had nothing of it.
    Missing { city: CityId, resource: Resource },
}
