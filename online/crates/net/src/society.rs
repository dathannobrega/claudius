//! Pacts, alliances and messages, as the server tells them.

use crate::abi::EventType;
use crate::client::Event;
use claudius_protocol::{SocietyNotice, SocietyUpdate};

#[derive(Default)]
pub struct Society {}

impl Society {
    pub fn apply(&mut self, update: SocietyUpdate) {
        match update {
            SocietyUpdate::Pact { .. } | SocietyUpdate::PactGone { .. } => {}
        }
    }
}

pub fn event(notice: SocietyNotice) -> Event {
    match notice {
        SocietyNotice::PactOffered { by } => Event { id: by, ..Event::new(EventType::Society) },
    }
}
