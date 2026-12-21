//! Connections between clients and the world server, the same over QUIC (UDP) and TLS (TCP).
//!
//! A [`Connection`] carries two kinds of payload: ordered control messages, and bulk transfers (snapshots) that must not
//! delay the control messages. This crate moves bytes; what they mean is up to `claudius-protocol`.

mod connection;

pub use connection::{memory_pair, Connection, Incoming, Kind, Receiver, SendError, Sender};
