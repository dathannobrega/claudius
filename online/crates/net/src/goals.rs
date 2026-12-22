//! Seasons, rankings and what Rome asks for, as the server tells it.

use crate::abi::EventType;
use crate::client::Event;
use claudius_protocol::{GoalNotice, GoalUpdate};

#[derive(Default)]
pub struct Goals {}

impl Goals {
    pub fn apply(&mut self, update: GoalUpdate) {
        match update {
            GoalUpdate::Season { .. } => {}
        }
    }
}

pub fn event(notice: GoalNotice) -> Event {
    match notice {
        GoalNotice::SeasonOver { number } => Event { value: number, ..Event::new(EventType::Goals) },
    }
}
