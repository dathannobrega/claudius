//! Pacts, alliances and messages between players. See `src/society.rs` of the server.

use crate::codec::Limits;
use crate::AccountId;
use serde::{Deserialize, Serialize};

/// What a player asks for. The answer is a [`Reply`](crate::ServerMessage::Reply).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SocietyRequest {
    /// Proposes peace, or accepts what the other one proposed.
    OfferPact { to: AccountId },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SocietyUpdate {
    Pact { with: AccountId },
    PactGone { with: AccountId },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SocietyNotice {
    PactOffered { by: AccountId },
}

impl SocietyRequest {
    /// Every text and list that comes from a player has a limit.
    pub(crate) fn validate(&self, _limits: &mut Limits) {}
}
