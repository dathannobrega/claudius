use crate::metrics::Metrics;
use crate::supervisor::Seat;
use claudius_protocol::{encode, AccountId, CloseReason, ReplyValue, RequestError, ServerMessage, StreamKey};
use claudius_transport::{SendError, Sender};
use std::sync::Arc;
use std::time::Instant;

pub type ConnectionId = u64;

/// Somebody who mirrors a stage.
pub struct Watcher {
    pub connection: ConnectionId,
    pub account: AccountId,
    /// Whose commands it sends.
    pub faction: u8,
    pub sender: Sender,
    pub metrics: Arc<Metrics>,
    /// Where the player finds the stage.
    pub seat: Seat,
    /// What the seat was reserved with, for this visit.
    pub ticket: u64,
    /// The `EnterCity` or `EnterBattle` that has to be answered.
    pub request: Option<u32>,
    pub asked_at: Instant,
    /// Tick of the last snapshot it got.
    pub since: u32,
}

impl Watcher {
    /// `false` if the connection is of no use any more. The session notices by itself.
    pub fn send(&self, message: &ServerMessage) -> bool {
        self.send_encoded(encode(message).into())
    }

    pub fn send_encoded(&self, message: bytes::Bytes) -> bool {
        self.check(self.sender.send(message))
    }

    pub fn check(&self, result: Result<(), SendError>) -> bool {
        match result {
            Ok(()) | Err(SendError::Closed) => {}
            Err(error) => {
                tracing::info!(account = self.account, %error, "dropping a player");
                if error == SendError::TooSlow {
                    self.metrics.peers_too_slow_total.inc();
                }
                self.sender.close();
            }
        }
        result.is_ok()
    }

    pub fn accept(&mut self) {
        self.reply(Ok(ReplyValue::Done));
    }

    pub fn refuse(mut self, error: RequestError) {
        self.reply(Err(error));
    }

    fn reply(&mut self, result: Result<ReplyValue, RequestError>) {
        if let Some(request) = self.request.take() {
            self.send(&ServerMessage::Reply { request, result });
        }
    }

    pub fn close_stream(self, stream: StreamKey, reason: CloseReason) {
        self.send(&ServerMessage::StreamClosed { stream, reason });
    }
}
