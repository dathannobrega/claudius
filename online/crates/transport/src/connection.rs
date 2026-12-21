use bytes::Bytes;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::sync::{mpsc, watch};

/// Bytes that may wait to be sent before the peer is considered too slow. Bulk transfers have their own limit.
pub const MAX_QUEUED_CONTROL: usize = 4 * 1024 * 1024;
pub const MAX_QUEUED_BULK: usize = 4 * claudius_protocol::MAX_BULK_FRAME;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Quic,
    Tls,
    /// Both ends in the same process, for tests.
    Memory,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Incoming {
    Control(Bytes),
    /// A complete bulk transfer, with the number given by the sender.
    Bulk {
        id: u32,
        data: Bytes,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SendError {
    #[error("the connection is closed")]
    Closed,
    /// The queue is full. The caller should close the connection.
    #[error("the peer is too slow")]
    TooSlow,
}

pub struct Connection {
    pub kind: Kind,
    pub peer: SocketAddr,
    pub sender: Sender,
    pub receiver: Receiver,
}

/// Sends without waiting. Cloning gives another handle to the same connection.
#[derive(Clone)]
pub struct Sender {
    queue: mpsc::UnboundedSender<Incoming>,
    queued_control: Arc<AtomicUsize>,
    queued_bulk: Arc<AtomicUsize>,
    closed: Arc<watch::Sender<bool>>,
}

/// `recv` returns `None` once the connection is closed, by either side or by an error.
pub struct Receiver {
    queue: mpsc::Receiver<Incoming>,
    closed: watch::Receiver<bool>,
}

impl Sender {
    pub fn send(&self, message: impl Into<Bytes>) -> Result<(), SendError> {
        let message = message.into();
        self.enqueue(&self.queued_control, message.len(), MAX_QUEUED_CONTROL, Incoming::Control(message))
    }

    /// Queues a large transfer. Control messages overtake it.
    pub fn send_bulk(&self, id: u32, data: impl Into<Bytes>) -> Result<(), SendError> {
        let data = data.into();
        self.enqueue(&self.queued_bulk, data.len(), MAX_QUEUED_BULK, Incoming::Bulk { id, data })
    }

    fn enqueue(&self, queued: &AtomicUsize, size: usize, max: usize, item: Incoming) -> Result<(), SendError> {
        if self.is_closed() {
            return Err(SendError::Closed);
        }
        if queued.fetch_add(size, Ordering::Relaxed) + size > max {
            queued.fetch_sub(size, Ordering::Relaxed);
            return Err(SendError::TooSlow);
        }
        self.queue.send(item).map_err(|_| SendError::Closed)
    }

    /// Ends the connection. What was queued before is still delivered, for a short time.
    pub fn close(&self) {
        self.closed.send_replace(true);
    }

    pub fn is_closed(&self) -> bool {
        *self.closed.borrow()
    }

    pub async fn closed(&self) {
        let _ = self.closed.subscribe().wait_for(|closed| *closed).await;
    }
}

impl Receiver {
    pub async fn recv(&mut self) -> Option<Incoming> {
        tokio::select! {
            biased;
            item = self.queue.recv() => item,
            _ = self.closed.wait_for(|closed| *closed) => self.queue.try_recv().ok(),
        }
    }
}

/// What a transport needs to move the bytes of one connection.
pub(crate) struct Pump {
    pub outgoing: mpsc::UnboundedReceiver<Incoming>,
    pub incoming: mpsc::Sender<Incoming>,
    pub queued_control: Arc<AtomicUsize>,
    pub queued_bulk: Arc<AtomicUsize>,
    pub closed: Arc<watch::Sender<bool>>,
}

impl Pump {
    /// Must be called for every item taken from `outgoing`, once it was handed to the network.
    pub fn sent(&self, item: &Incoming) {
        match item {
            Incoming::Control(message) => self.queued_control.fetch_sub(message.len(), Ordering::Relaxed),
            Incoming::Bulk { data, .. } => self.queued_bulk.fetch_sub(data.len(), Ordering::Relaxed),
        };
    }
}

pub(crate) fn connection(kind: Kind, peer: SocketAddr) -> (Connection, Pump) {
    let (out_tx, out_rx) = mpsc::unbounded_channel();
    let (in_tx, in_rx) = mpsc::channel(256);
    let (closed, closed_rx) = watch::channel(false);
    let closed = Arc::new(closed);
    let queued_control = Arc::new(AtomicUsize::new(0));
    let queued_bulk = Arc::new(AtomicUsize::new(0));
    let sender = Sender {
        queue: out_tx,
        queued_control: queued_control.clone(),
        queued_bulk: queued_bulk.clone(),
        closed: closed.clone(),
    };
    let receiver = Receiver { queue: in_rx, closed: closed_rx };
    let pump = Pump { outgoing: out_rx, incoming: in_tx, queued_control, queued_bulk, closed };
    (Connection { kind, peer, sender, receiver }, pump)
}

/// Two connected ends in the same process, for tests.
pub fn memory_pair() -> (Connection, Connection) {
    let peer = SocketAddr::from(([127, 0, 0, 1], 0));
    let (a, pump_a) = connection(Kind::Memory, peer);
    let (b, pump_b) = connection(Kind::Memory, peer);
    let (to_a, to_b) = (pump_a.incoming.clone(), pump_b.incoming.clone());
    tokio::spawn(copy(pump_a, to_b, b.sender.clone()));
    tokio::spawn(copy(pump_b, to_a, a.sender.clone()));
    (a, b)
}

async fn copy(mut pump: Pump, to: mpsc::Sender<Incoming>, other: Sender) {
    let mut closed = pump.closed.subscribe();
    loop {
        let item = tokio::select! {
            biased;
            item = pump.outgoing.recv() => item,
            _ = closed.wait_for(|closed| *closed) => None,
        };
        let Some(item) = item else { break };
        pump.sent(&item);
        if to.send(item).await.is_err() {
            break;
        }
    }
    pump.closed.send_replace(true);
    other.close();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn delivers_in_order_and_closes_both_ends() {
        let (a, mut b) = memory_pair();
        a.sender.send(&b"one"[..]).unwrap();
        a.sender.send_bulk(7, &b"two"[..]).unwrap();
        assert_eq!(b.receiver.recv().await, Some(Incoming::Control(Bytes::from_static(b"one"))));
        assert_eq!(b.receiver.recv().await, Some(Incoming::Bulk { id: 7, data: Bytes::from_static(b"two") }));
        a.sender.send(&b"bye"[..]).unwrap();
        a.sender.close();
        assert_eq!(b.receiver.recv().await, Some(Incoming::Control(Bytes::from_static(b"bye"))));
        assert_eq!(b.receiver.recv().await, None);
        assert_eq!(b.sender.send(&b"late"[..]), Err(SendError::Closed));
    }

    #[tokio::test]
    async fn slow_peer_is_noticed() {
        let (a, _b) = memory_pair();
        let block = Bytes::from(vec![0; 256 * 1024]);
        let result = (0..10_000).find_map(|_| a.sender.send(block.clone()).err());
        assert_eq!(result, Some(SendError::TooSlow));
    }
}
