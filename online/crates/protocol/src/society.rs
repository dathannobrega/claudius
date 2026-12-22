//! Pacts, alliances and messages between players. See `src/society.rs` of the server.

use crate::codec::Limits;
use crate::{AccountId, CityId, Millis, Resource, MAX_CHAT, MAX_NAME};
use serde::{Deserialize, Serialize};

pub type AllianceId = i64;
pub type ProposalId = i64;
pub type MessageId = i64;

/// Who hears what a player writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Conversation {
    /// The members of the alliance that the player belongs to.
    Alliance,
    /// Nobody but this other player.
    Player(AccountId),
}

/// What a player asks for. The answer is a [`Reply`](crate::ServerMessage::Reply), with
/// [`Done`](crate::ReplyValue::Done) if it went well.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SocietyRequest {
    /// Proposes peace, or accepts what the other one proposed. When the end of a pact was announced, both can still agree
    /// that it goes on.
    OfferPact {
        to: AccountId,
    },
    /// Announces the end of a pact. It still holds for [`SocietyRules::notice`].
    EndPact {
        with: AccountId,
    },
    /// Of a proposal that the player received.
    Answer {
        proposal: ProposalId,
        accept: bool,
    },
    /// Of a proposal that the player made.
    Withdraw {
        proposal: ProposalId,
    },
    FoundAlliance {
        name: String,
    },
    /// To the alliance of the player.
    Invite {
        to: AccountId,
    },
    /// The last one closes it.
    LeaveAlliance,
    /// Only the founder.
    RemoveMember {
        account: AccountId,
    },
    SendMessage {
        to: Conversation,
        text: String,
    },
    /// Asks for the messages after `known`, 0 for all of them, and says that they have been read.
    ReadMessages {
        with: Conversation,
        known: MessageId,
    },
    /// There are no messages, proposals nor goods between two players if one of them silenced the other.
    Silence {
        account: AccountId,
        silent: bool,
    },
    /// Loads for the city of somebody else, for nothing.
    SendGoods {
        from: CityId,
        to: CityId,
        resource: Resource,
        quantity: i32,
    },
}

/// Only for whom it concerns, but the alliances, which everybody sees.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SocietyUpdate {
    Rules(SocietyRules),
    /// There is peace, until `ends` if somebody announced the end or left the alliance of both.
    Pact {
        with: AccountId,
        ends: Option<Millis>,
    },
    PactGone {
        with: AccountId,
    },
    Proposal(Proposal),
    ProposalGone(ProposalId),
    Alliance(Alliance),
    AllianceGone(AllianceId),
    /// How a conversation is now. With `last` 0 there is nothing in it.
    Conversation {
        with: Conversation,
        unread: i32,
        last: Millis,
    },
    /// Somebody has just written it.
    Message(Message),
    /// The answer to [`SocietyRequest::ReadMessages`], the oldest one first. Long ones come in several parts.
    History(Vec<Message>),
    Silenced {
        account: AccountId,
        name: String,
        silent: bool,
    },
    /// Loads that the player has sent since the day began.
    GoodsSent {
        day_ends: Millis,
        loads: i32,
        to_allies: i32,
    },
}

/// The numbers of the configuration that a player has to know. They never change while the server runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SocietyRules {
    /// How long peace still holds after its end was announced.
    pub notice: Millis,
    pub max_members: i32,
    /// Loads that a player may send in a day, and those for allies, that are counted apart.
    pub goods: i32,
    pub goods_to_allies: i32,
    /// Loads at once.
    pub largest_shipment: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    pub id: ProposalId,
    pub from: AccountId,
    pub to: AccountId,
    /// An invitation to it. `None` for a pact.
    pub alliance: Option<AllianceId>,
    pub at: Millis,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alliance {
    pub id: AllianceId,
    pub name: String,
    pub founder: AccountId,
    /// The oldest one first.
    pub members: Vec<AccountId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub id: MessageId,
    pub with: Conversation,
    pub author: AccountId,
    pub text: String,
    pub at: Millis,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SocietyNotice {
    PactOffered {
        proposal: ProposalId,
        by: AccountId,
    },
    PactMade {
        with: AccountId,
    },
    /// The other one announced it.
    PactEnding {
        with: AccountId,
        ends: Millis,
    },
    PactOver {
        with: AccountId,
    },
    Invited {
        proposal: ProposalId,
        by: AccountId,
        alliance: AllianceId,
    },
    Declined {
        by: AccountId,
    },
    MemberJoined {
        account: AccountId,
    },
    MemberLeft {
        account: AccountId,
    },
    /// The founder did it.
    Removed {
        alliance: String,
    },
    /// The founder left, and this player takes the place.
    Founder,
    Message {
        with: Conversation,
        by: AccountId,
    },
    /// For both governors.
    GoodsLeft {
        from: CityId,
        to: CityId,
        resource: Resource,
        quantity: i32,
        arrives: Millis,
    },
    GoodsArrived {
        from: CityId,
        to: CityId,
        resource: Resource,
        quantity: i32,
    },
    /// The city did not have a single load of it.
    GoodsMissing {
        from: CityId,
        to: CityId,
        resource: Resource,
    },
}

impl SocietyRequest {
    /// Every text and list that comes from a player has a limit.
    pub(crate) fn validate(&self, limits: &mut Limits) {
        match self {
            SocietyRequest::FoundAlliance { name } => limits.at_most(name.len(), MAX_NAME * 4),
            SocietyRequest::SendMessage { text, .. } => limits.at_most(text.len(), MAX_CHAT * 4),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{decode, encode, ClientMessage, CodecError};

    #[test]
    fn long_texts_are_refused() {
        let decoded = |what| decode::<ClientMessage>(&encode(&ClientMessage::Society { request: 1, what }));
        let message = |length| SocietyRequest::SendMessage { to: Conversation::Alliance, text: "é".repeat(length) };
        assert!(decoded(message(MAX_CHAT)).is_ok());
        assert_eq!(decoded(message(MAX_CHAT * 2 + 1)), Err(CodecError::LimitExceeded));
        assert_eq!(decoded(SocietyRequest::FoundAlliance { name: "a".repeat(200) }), Err(CodecError::LimitExceeded));
    }
}
