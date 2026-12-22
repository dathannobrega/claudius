//! Who is connected.

use crate::empire::{now, Online};
use crate::stage::ConnectionId;
use claudius_protocol::{AccountId, GoodbyeReason, Notice, ServerMessage};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::{broadcast, oneshot};

struct Player {
    connection: ConnectionId,
    kick: oneshot::Sender<GoodbyeReason>,
}

pub struct Players {
    online: Online,
    players: Mutex<HashMap<AccountId, Player>>,
    max: usize,
    talk: broadcast::Sender<Arc<ServerMessage>>,
}

impl Players {
    pub fn new(online: Online, max: usize) -> Players {
        Players { online, players: Mutex::default(), max, talk: broadcast::channel(256).0 }
    }

    /// Whoever was connected with the same account is told to leave. `None` if there is no room.
    pub fn enter(&self, account: AccountId, connection: ConnectionId) -> Option<oneshot::Receiver<GoodbyeReason>> {
        let mut players = self.players.lock().expect("no panics while locked");
        if players.len() >= self.max && !players.contains_key(&account) {
            return None;
        }
        let (kick, kicked) = oneshot::channel();
        if let Some(previous) = players.insert(account, Player { connection, kick }) {
            let _ = previous.kick.send(GoodbyeReason::Replaced);
        }
        self.online.set(account, true);
        Some(kicked)
    }

    /// `false` if another connection of the same account is here now.
    pub fn leave(&self, account: AccountId, connection: ConnectionId) -> bool {
        let mut players = self.players.lock().expect("no panics while locked");
        if players.get(&account).is_none_or(|player| player.connection != connection) {
            return false;
        }
        players.remove(&account);
        self.online.set(account, false);
        true
    }

    pub fn count(&self) -> usize {
        self.players.lock().expect("no panics while locked").len()
    }

    pub fn say(&self, from: String, text: String) {
        let _ = self.talk.send(Arc::new(ServerMessage::Chat { from, text, at: now() }));
    }

    pub fn announce(&self, notice: Notice) {
        let _ = self.talk.send(Arc::new(ServerMessage::Notice(notice)));
    }

    /// Chat and announcements. Missing some of them is not serious.
    pub fn listen(&self) -> broadcast::Receiver<Arc<ServerMessage>> {
        self.talk.subscribe()
    }
}
