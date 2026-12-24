//! Games and servers of different versions understand each other: what the other side does not know yet is not sent to it.
//!
//! `messages.txt` says since which version each thing exists. Nobody has to remember it: `tests/messages.rs` compares the list with
//! the sources, and fails when something is missing. Here it is only read.

use crate::{CloseReason, GoodbyeReason, ReplyValue, RequestError, ServerMessage, OLDEST_PROTOCOL, PROTOCOL_VERSION};
use serde::ser::{self, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::sync::OnceLock;

/// By the names of an enum and of one of its variants.
type Since = HashMap<(&'static str, &'static str), u16>;

/// What one side of a connection speaks.
#[derive(Clone, Copy)]
pub struct Dialect {
    pub oldest: u16,
    pub newest: u16,
    since: &'static Since,
}

impl Default for Dialect {
    /// That of this program.
    fn default() -> Self {
        static SINCE: OnceLock<Since> = OnceLock::new();
        Dialect { oldest: OLDEST_PROTOCOL, newest: PROTOCOL_VERSION, since: SINCE.get_or_init(read_messages) }
    }
}

impl fmt::Debug for Dialect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}..={}", self.oldest, self.newest)
    }
}

impl PartialEq for Dialect {
    fn eq(&self, other: &Self) -> bool {
        (self.oldest, self.newest) == (other.oldest, other.newest) && self.since == other.since
    }
}

fn read_messages() -> Since {
    let mut since = Since::new();
    for line in include_str!("../messages.txt").lines() {
        let Some((version, what)) = line.split_once(' ') else { continue };
        let (Ok(version), Some((name, rest))) = (version.parse(), what.split_once("::")) else { continue };
        let variant = rest.split([' ', '(']).next().unwrap_or(rest);
        since.insert((name, variant), version);
    }
    since
}

impl Dialect {
    /// As if the next version were already here, and had brought these variants. For the tests: the versions that exist today are
    /// not enough to see how an older one gets along.
    pub fn of_the_future(brought: &[(&'static str, &'static str)]) -> Dialect {
        let today = Dialect::default();
        let mut since = today.since.clone();
        for variant in brought {
            assert!(since.insert(*variant, today.newest + 1).is_some(), "{variant:?} does not exist");
        }
        Dialect { newest: today.newest + 1, since: Box::leak(Box::new(since)), ..today }
    }

    /// The version in which both sides talk, or `None` if the other one is too old.
    pub fn common_with(&self, other: u16) -> Option<u16> {
        (other >= self.oldest).then_some(other.min(self.newest))
    }

    /// Whether a version can read all of it.
    pub fn is_known<T: Serialize>(&self, message: &T, version: u16) -> bool {
        version >= self.newest || self.since(message) <= version
    }

    /// The first version that has everything that is in it.
    pub fn since<T: Serialize>(&self, message: &T) -> u16 {
        let mut walk = Walk { since: self.since, newest: 0 };
        message.serialize(&mut walk).expect("messages are plain data");
        walk.newest
    }

    /// What a game of an older version can read of a message. `None` if there is nothing in it for that game. An answer that somebody
    /// waits for always arrives.
    pub fn translate(&self, message: ServerMessage, version: u16) -> Option<ServerMessage> {
        if self.is_known(&message, version) {
            return Some(message);
        }
        match message {
            ServerMessage::World(mut updates) => {
                updates.retain(|update| self.is_known(update, version));
                (!updates.is_empty()).then_some(ServerMessage::World(updates))
            }
            ServerMessage::Away(mut away) => {
                away.missed.retain(|missed| self.is_known(missed, version));
                Some(ServerMessage::Away(away)).filter(|away| self.is_known(away, version))
            }
            ServerMessage::Reply { request, result } => {
                let result = result.map(|_| ReplyValue::Done).map_err(|_| RequestError::Refused);
                Some(ServerMessage::Reply { request, result })
            }
            ServerMessage::CommandRefused { seq, .. } => {
                Some(ServerMessage::CommandRefused { seq, reason: RequestError::Refused })
            }
            ServerMessage::StreamClosed { stream, .. } => {
                Some(ServerMessage::StreamClosed { stream, reason: CloseReason::ServerError })
            }
            ServerMessage::Goodbye { detail, .. } => {
                Some(ServerMessage::Goodbye { reason: GoodbyeReason::Misbehaving, detail })
            }
            _ => None,
        }
    }
}

/// Goes through a value as if it were written, and only looks at which variants there are in it.
struct Walk<'a> {
    since: &'a Since,
    newest: u16,
}

impl Walk<'_> {
    fn see(&mut self, name: &'static str, variant: &'static str) {
        // `Result` is not ours: it was always there
        self.newest = self.newest.max(self.since.get(&(name, variant)).copied().unwrap_or(0));
    }
}

macro_rules! nothing_to_see {
    ($($method:ident: $type:ty),*) => {
        $(fn $method(self, _: $type) -> Result<(), fmt::Error> { Ok(()) })*
    };
}

impl<'a, 'b> ser::Serializer for &'a mut Walk<'b> {
    type Ok = ();
    type Error = fmt::Error;
    type SerializeSeq = Self;
    type SerializeTuple = Self;
    type SerializeTupleStruct = Self;
    type SerializeTupleVariant = Self;
    type SerializeMap = Self;
    type SerializeStruct = Self;
    type SerializeStructVariant = Self;

    nothing_to_see! {
        serialize_bool: bool, serialize_i8: i8, serialize_i16: i16, serialize_i32: i32, serialize_i64: i64, serialize_u8: u8,
        serialize_u16: u16, serialize_u32: u32, serialize_u64: u64, serialize_f32: f32, serialize_f64: f64, serialize_char: char,
        serialize_str: &str, serialize_bytes: &[u8], serialize_unit_struct: &'static str
    }

    fn serialize_unit(self) -> Result<(), fmt::Error> {
        Ok(())
    }

    fn serialize_none(self) -> Result<(), fmt::Error> {
        Ok(())
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<(), fmt::Error> {
        value.serialize(self)
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(self, _: &'static str, value: &T) -> Result<(), fmt::Error> {
        value.serialize(self)
    }

    fn serialize_unit_variant(self, name: &'static str, _: u32, variant: &'static str) -> Result<(), fmt::Error> {
        self.see(name, variant);
        Ok(())
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        name: &'static str,
        _: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<(), fmt::Error> {
        self.see(name, variant);
        value.serialize(self)
    }

    fn serialize_tuple_variant(
        self,
        name: &'static str,
        _: u32,
        variant: &'static str,
        _: usize,
    ) -> Result<Self, fmt::Error> {
        self.see(name, variant);
        Ok(self)
    }

    fn serialize_struct_variant(
        self,
        name: &'static str,
        _: u32,
        variant: &'static str,
        _: usize,
    ) -> Result<Self, fmt::Error> {
        self.see(name, variant);
        Ok(self)
    }

    fn serialize_seq(self, _: Option<usize>) -> Result<Self, fmt::Error> {
        Ok(self)
    }

    fn serialize_tuple(self, _: usize) -> Result<Self, fmt::Error> {
        Ok(self)
    }

    fn serialize_tuple_struct(self, _: &'static str, _: usize) -> Result<Self, fmt::Error> {
        Ok(self)
    }

    fn serialize_map(self, _: Option<usize>) -> Result<Self, fmt::Error> {
        Ok(self)
    }

    fn serialize_struct(self, _: &'static str, _: usize) -> Result<Self, fmt::Error> {
        Ok(self)
    }
}

macro_rules! walk_through {
    ($($trait:ident $method:ident ($($key:ty)?)),*) => {
        $(impl ser::$trait for &mut Walk<'_> {
            type Ok = ();
            type Error = fmt::Error;

            fn $method<T: Serialize + ?Sized>(&mut self, $(_: $key,)? value: &T) -> Result<(), fmt::Error> {
                value.serialize(&mut **self)
            }

            fn end(self) -> Result<(), fmt::Error> {
                Ok(())
            }
        })*
    };
}

walk_through!(
    SerializeSeq serialize_element(),
    SerializeTuple serialize_element(),
    SerializeTupleStruct serialize_field(),
    SerializeTupleVariant serialize_field(),
    SerializeStruct serialize_field(&'static str),
    SerializeStructVariant serialize_field(&'static str)
);

impl ser::SerializeMap for &mut Walk<'_> {
    type Ok = ();
    type Error = fmt::Error;

    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), fmt::Error> {
        key.serialize(&mut **self)
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), fmt::Error> {
        value.serialize(&mut **self)
    }

    fn end(self) -> Result<(), fmt::Error> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Away, Missed, MissedKind, Notice, StreamKey, WorldUpdate};

    /// The next version brings all of this.
    fn future() -> Dialect {
        Dialect::of_the_future(&[
            ("WorldUpdate", "NewsGone"),
            ("ReplyValue", "MarchSent"),
            ("RequestError", "CampFull"),
            ("CloseReason", "Idle"),
            ("GoodbyeReason", "TooSlow"),
            ("MissedKind", "SackedCargo"),
            ("Notice", "ServerRestart"),
        ])
    }

    fn missed(kind: MissedKind) -> Missed {
        Missed { kind, city: 1, resource: 0, battle: 0, times: 1, quantity: 0, denarii: 0 }
    }

    #[test]
    fn both_sides_find_the_version_that_they_share() {
        let future = future();
        assert_eq!(future.common_with(PROTOCOL_VERSION), Some(PROTOCOL_VERSION));
        assert_eq!(future.common_with(PROTOCOL_VERSION + 1), Some(PROTOCOL_VERSION + 1));
        assert_eq!(future.common_with(u16::MAX), Some(PROTOCOL_VERSION + 1), "whoever is newer adapts to us");
        assert_eq!(future.common_with(OLDEST_PROTOCOL - 1), None);
    }

    #[test]
    fn everything_that_exists_is_known_today() {
        let today = Dialect::default();
        assert!(today.since.len() > 150, "{}", today.since.len());
        assert!(today.since.values().all(|version| *version <= today.newest));
        assert!((1..=today.newest).contains(&today.since(&ServerMessage::World(vec![WorldUpdate::SyncDone]))));
    }

    #[test]
    fn an_older_game_only_gets_what_it_knows() {
        let future = future();
        let old = |message| future.translate(message, PROTOCOL_VERSION);
        let new = |message| future.translate(message, PROTOCOL_VERSION + 1);

        let world = |updates| ServerMessage::World(updates);
        let mixed = world(vec![WorldUpdate::OrderGone(1), WorldUpdate::NewsGone(2), WorldUpdate::SyncDone]);
        assert_eq!(old(mixed.clone()), Some(world(vec![WorldUpdate::OrderGone(1), WorldUpdate::SyncDone])));
        assert_eq!(new(mixed.clone()), Some(mixed));
        assert_eq!(old(world(vec![WorldUpdate::NewsGone(2)])), None);
        assert_eq!(old(ServerMessage::Notice(Notice::ServerRestart { at: 1 })), None);

        let away =
            |missed| ServerMessage::Away(Away { city: 1, since: None, tick: 2, population: 3, treasury: 4, missed });
        let kinds = [MissedKind::Sold, MissedKind::SackedCargo, MissedKind::Bought];
        assert_eq!(
            old(away(kinds.map(missed).to_vec())),
            Some(away(vec![missed(MissedKind::Sold), missed(MissedKind::Bought)]))
        );
    }

    #[test]
    fn whoever_waits_for_an_answer_gets_one() {
        let future = future();
        let old = |message| future.translate(message, PROTOCOL_VERSION);
        let reply = |result| ServerMessage::Reply { request: 7, result };
        assert_eq!(old(reply(Ok(ReplyValue::MarchSent(1)))), Some(reply(Ok(ReplyValue::Done))));
        assert_eq!(old(reply(Err(RequestError::CampFull))), Some(reply(Err(RequestError::Refused))));
        assert_eq!(old(reply(Err(RequestError::Truce))), Some(reply(Err(RequestError::Truce))));
        assert_eq!(
            old(ServerMessage::CommandRefused { seq: 7, reason: RequestError::CampFull }),
            Some(ServerMessage::CommandRefused { seq: 7, reason: RequestError::Refused })
        );
        let closed = |reason| ServerMessage::StreamClosed { stream: StreamKey::City(1), reason };
        assert_eq!(old(closed(CloseReason::Idle)), Some(closed(CloseReason::ServerError)));
        let goodbye = |reason| ServerMessage::Goodbye { reason, detail: "why".into() };
        assert_eq!(old(goodbye(GoodbyeReason::TooSlow)), Some(goodbye(GoodbyeReason::Misbehaving)));
    }
}
