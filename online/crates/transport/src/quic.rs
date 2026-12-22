//! One connection over QUIC.
//!
//! The client opens one bidirectional stream for the control messages, in frames. The first frame of the client is empty: a
//! stream is invisible to the server until something is sent, and the server may want to speak first. Every bulk transfer has a unidirectional
//! stream of its own, with lower priority: `u32 id`, `u32 length`, data, end of the stream.

use crate::connection::{Inbox, Incoming, Pump, Sent};
use crate::FLUSH_TIMEOUT;
use bytes::Bytes;
use claudius_protocol::{frame, FrameDecoder, MAX_FRAME};
use quinn::{RecvStream, SendStream, TransportConfig, VarInt};
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio::time::{sleep, timeout};

const CLOSED: VarInt = VarInt::from_u32(0);
const BROKEN: VarInt = VarInt::from_u32(1);
const BULK_PRIORITY: i32 = -1;

/// Unacknowledged data of one stream. A bulk transfer cannot fill the window of the connection, so there is always room
/// for control messages.
const STREAM_WINDOW: u32 = 2 * 1024 * 1024;
const CONNECTION_WINDOW: u32 = 5 * 1024 * 1024;
/// The same for clients that only send control messages.
const SMALL_STREAM_WINDOW: u32 = 512 * 1024;

pub(crate) enum Role {
    Client,
    /// Largest bulk transfer accepted from the client, 0 for none.
    #[cfg_attr(not(feature = "server"), allow(dead_code))]
    Server {
        max_bulk: usize,
    },
}

impl Role {
    fn max_bulk(&self) -> usize {
        match self {
            Role::Client => claudius_protocol::MAX_BULK_FRAME,
            Role::Server { max_bulk } => (*max_bulk).min(claudius_protocol::MAX_BULK_FRAME),
        }
    }

    pub fn transport_config(&self, idle_timeout: Duration) -> TransportConfig {
        let bulk = self.max_bulk() > 0;
        // Congestion control is the default, Cubic. The BBR of quinn is much faster when packets are lost at random, but it
        // floods slow links: twice the packets and three times the latency.
        let mut config = TransportConfig::default();
        config
            .max_concurrent_bidi_streams(VarInt::from_u32(matches!(self, Role::Server { .. }).into()))
            .max_concurrent_uni_streams(VarInt::from_u32(if bulk { 2 } else { 0 }))
            .stream_receive_window(VarInt::from_u32(if bulk { STREAM_WINDOW } else { SMALL_STREAM_WINDOW }))
            .receive_window(VarInt::from_u32(if bulk { CONNECTION_WINDOW } else { 2 * SMALL_STREAM_WINDOW }))
            .send_window(CONNECTION_WINDOW.into())
            .datagram_receive_buffer_size(None)
            .max_idle_timeout(idle_timeout.try_into().ok())
            .keep_alive_interval(Some(idle_timeout / 3));
        config
    }
}

/// Why the connection cannot go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Broken {
    /// It was lost or closed by the peer. What had been received can still be read.
    Lost,
    /// The peer does not respect the protocol.
    Violation,
}

impl<E: std::error::Error> From<E> for Broken {
    fn from(_: E) -> Self {
        Broken::Lost
    }
}

/// Moves the bytes until the connection ends.
pub(crate) async fn run(connection: quinn::Connection, role: Role, pump: Pump) {
    let Pump { outgoing, incoming, sent, closed } = pump;
    let mut is_closed = closed.subscribe();
    let out_of_time = async {
        let _ = is_closed.wait_for(|closed| *closed).await;
        sleep(FLUSH_TIMEOUT).await;
    };
    let gone = async {
        incoming.gone().await;
        closed.send_replace(true);
        std::future::pending::<()>().await;
    };
    let result = tokio::select! {
        result = transfer(&connection, &role, outgoing, &incoming, &sent, &closed) => result,
        () = out_of_time => Ok(()),
        () = gone => Ok(()),
    };
    connection.close(if result == Err(Broken::Violation) { BROKEN } else { CLOSED }, b"");
    closed.send_replace(true);
}

/// Ends when one of the sides has nothing else to say and the other one has received everything.
async fn transfer(
    connection: &quinn::Connection,
    role: &Role,
    mut outgoing: mpsc::UnboundedReceiver<Incoming>,
    incoming: &Inbox,
    sent: &Sent,
    closed: &watch::Sender<bool>,
) -> Result<(), Broken> {
    let (mut control_out, mut control_in) = match role {
        Role::Client => connection.open_bi().await?,
        Role::Server { .. } => connection.accept_bi().await?,
    };
    match role {
        Role::Client => control_out.write_chunk(frame(&[]).into()).await?,
        Role::Server { .. } => {
            let mut first = [1; 4];
            control_in.read_exact(&mut first).await?;
            if first != [0; 4] {
                return Err(Broken::Violation);
            }
        }
    }

    let writing = async {
        let (bulk_tx, bulk_rx) = mpsc::unbounded_channel();
        let messages = async {
            let mut is_closed = closed.subscribe();
            loop {
                let item = tokio::select! {
                    biased;
                    item = outgoing.recv() => item,
                    _ = is_closed.wait_for(|closed| *closed) => None,
                };
                match item {
                    Some(Incoming::Control(message)) => {
                        control_out.write_chunk(frame(&message).into()).await?;
                        sent.control(message.len());
                    }
                    Some(Incoming::Bulk { id, data }) => drop(bulk_tx.send((id, data))),
                    None => break,
                }
            }
            // also when every sender was dropped
            closed.send_replace(true);
            drop(bulk_tx);
            finish(&mut control_out).await
        };
        tokio::try_join!(messages, write_bulk(connection, bulk_rx, sent)).map(|_| ())
    };
    let reading = async {
        let control = read_control(control_in, incoming);
        let bulk = read_bulk(connection, incoming, role.max_bulk());
        tokio::pin!(control, bulk);
        tokio::select! {
            biased;
            result = &mut control => result?,
            result = &mut bulk => {
                if result == Err(Broken::Lost) {
                    let _ = timeout(FLUSH_TIMEOUT, control).await;
                }
                return result;
            }
        }
        // The peer said goodbye, but a bulk transfer may still be on its way. The peer closes once it has arrived.
        let _ = timeout(FLUSH_TIMEOUT, bulk).await;
        Ok(())
    };
    tokio::pin!(reading);
    let result = tokio::select! {
        result = writing => result,
        result = &mut reading => return result,
    };
    if result.is_err() {
        // most likely the peer closed: its last words may be waiting to be read
        let _ = timeout(FLUSH_TIMEOUT, reading).await;
    }
    result
}

/// Waits until the peer has everything.
async fn finish(stream: &mut SendStream) -> Result<(), Broken> {
    stream.finish()?;
    stream.stopped().await?;
    Ok(())
}

async fn write_bulk(
    connection: &quinn::Connection,
    mut queue: mpsc::UnboundedReceiver<(u32, Bytes)>,
    sent: &Sent,
) -> Result<(), Broken> {
    while let Some((id, data)) = queue.recv().await {
        let mut stream = connection.open_uni().await?;
        stream.set_priority(BULK_PRIORITY)?;
        let mut header = [0; 8];
        header[..4].copy_from_slice(&id.to_le_bytes());
        header[4..].copy_from_slice(&(data.len() as u32).to_le_bytes());
        stream.write_all(&header).await?;
        // copied in small pieces: a slice of `data` would keep all of it in memory until the last byte is acknowledged
        stream.write_all(&data).await?;
        finish(&mut stream).await?;
        sent.bulk(data.len());
    }
    Ok(())
}

async fn read_control(mut stream: RecvStream, inbox: &Inbox) -> Result<(), Broken> {
    let mut decoder = FrameDecoder::new(MAX_FRAME);
    while let Some(chunk) = stream.read_chunk(64 * 1024, true).await? {
        decoder.push(&chunk.bytes);
        while let Some(message) = decoder.next_frame().map_err(|_| Broken::Violation)? {
            if inbox.control(message.into()).await.is_err() {
                // the application is gone, whatever else comes does not matter
                return Ok(());
            }
        }
    }
    Ok(())
}

async fn read_bulk(connection: &quinn::Connection, inbox: &Inbox, max: usize) -> Result<(), Broken> {
    loop {
        let mut stream = connection.accept_uni().await?;
        let mut header = [0; 8];
        stream.read_exact(&mut header).await?;
        let id = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
        let length = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        if length > max {
            return Err(Broken::Violation);
        }
        let room = inbox.reserve_bulk(length).await;
        let mut data = Vec::new();
        while let Some(chunk) = stream.read_chunk(256 * 1024, true).await? {
            if data.len() + chunk.bytes.len() > length {
                return Err(Broken::Violation);
            }
            data.extend_from_slice(&chunk.bytes);
        }
        if data.len() < length {
            return Err(Broken::Violation);
        }
        let _ = inbox.bulk(id, data.into(), room);
    }
}
