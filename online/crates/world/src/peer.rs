//! The way to one player. His game may be of an older version than the server: what it does not know is left out.

use claudius_protocol::{decode, encode, Dialect, ServerMessage, WorldUpdate, MAX_FRAME};
use claudius_transport::{SendError, Sender};

const UPDATES_PER_MESSAGE: usize = 200;

/// Everything that a player gets goes through here.
#[derive(Clone)]
pub struct Peer {
    sender: Sender,
    dialect: Dialect,
    /// In which both sides talk.
    version: u16,
}

impl Peer {
    /// Before it says who it is only the first words can be said, and those are the same in every version.
    pub fn new(sender: Sender, dialect: Dialect) -> Peer {
        Peer { sender, dialect, version: dialect.oldest }
    }

    /// `false` if the game is too old.
    pub fn agree_on(&mut self, version: u16) -> bool {
        let common = self.dialect.common_with(version);
        self.version = common.unwrap_or(self.version);
        common.is_some()
    }

    pub fn version(&self) -> u16 {
        self.version
    }

    pub fn send(&self, message: &ServerMessage) -> Result<(), SendError> {
        if self.dialect.is_known(message, self.version) {
            return self.sender.send(encode(message));
        }
        match self.dialect.translate(message.clone(), self.version) {
            Some(message) => self.sender.send(encode(&message)),
            None => Ok(()),
        }
    }

    /// In as many messages as it takes.
    pub fn send_updates(&self, mut updates: Vec<WorldUpdate>) -> Result<(), SendError> {
        updates.retain(|update| self.dialect.is_known(update, self.version));
        while !updates.is_empty() {
            let mut count = updates.len().min(UPDATES_PER_MESSAGE);
            let (message, rest) = loop {
                let rest = updates.split_off(count);
                let message = encode(&ServerMessage::World(updates));
                if message.len() <= MAX_FRAME || count == 1 {
                    break (message, rest);
                }
                // does not happen with the current types, but a frame that is too large would end the connection
                let Ok(ServerMessage::World(mut all)) = decode(&message) else { return Err(SendError::TooLarge) };
                all.extend(rest);
                updates = all;
                count /= 2;
            };
            self.sender.send(message)?;
            updates = rest;
        }
        Ok(())
    }

    pub fn send_bulk(&self, id: u32, data: bytes::Bytes) -> Result<(), SendError> {
        self.sender.send_bulk(id, data)
    }

    pub fn close(&self) {
        self.sender.close();
    }

    pub async fn finished(&self) {
        self.sender.finished().await;
    }
}
