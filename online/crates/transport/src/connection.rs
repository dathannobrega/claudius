use bytes::Bytes;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::sync::{mpsc, watch, OwnedSemaphorePermit, Semaphore};

/// Bytes that may wait to be sent before the peer is considered too slow. Bulk transfers have their own limit.
pub const MAX_QUEUED_CONTROL: usize = 4 * 1024 * 1024;
pub const MAX_QUEUED_BULK: usize = 4 * claudius_protocol::MAX_BULK_FRAME;

/// Received bytes that may wait for the application. Beyond that the network is not read, so the peer has to wait.
const MAX_WAITING_CONTROL: usize = 4 * claudius_protocol::MAX_FRAME;
const MAX_WAITING_BULK: usize = claudius_protocol::MAX_BULK_FRAME;
/// What a message costs at least, so that many empty ones are not free.
const MIN_COST: usize = 64;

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
    /// Larger than `MAX_FRAME`, or `MAX_BULK_FRAME` for bulk. The peer would refuse it.
    #[error("the message is too large")]
    TooLarge,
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
    queue: mpsc::UnboundedReceiver<Waiting>,
    closed: watch::Receiver<bool>,
}

/// A received item and the part of the budget that it holds until the application takes it.
struct Waiting {
    item: Incoming,
    _budget: OwnedSemaphorePermit,
}

impl Sender {
    pub fn send(&self, message: impl Into<Bytes>) -> Result<(), SendError> {
        let message = message.into();
        if message.len() > claudius_protocol::MAX_FRAME {
            return Err(SendError::TooLarge);
        }
        self.enqueue(&self.queued_control, message.len(), MAX_QUEUED_CONTROL, Incoming::Control(message))
    }

    /// Queues a large transfer. Control messages overtake it.
    pub fn send_bulk(&self, id: u32, data: impl Into<Bytes>) -> Result<(), SendError> {
        let data = data.into();
        if data.len() > claudius_protocol::MAX_BULK_FRAME {
            return Err(SendError::TooLarge);
        }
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

    /// Ends some time after [`Self::close`], when what was queued has been delivered or given up.
    pub async fn finished(&self) {
        self.queue.closed().await;
    }
}

impl Receiver {
    pub async fn recv(&mut self) -> Option<Incoming> {
        tokio::select! {
            biased;
            waiting = self.queue.recv() => waiting,
            _ = self.closed.wait_for(|closed| *closed) => self.queue.try_recv().ok(),
        }
        .map(|waiting| waiting.item)
    }
}

/// The application is gone: nobody will read what arrives.
#[derive(Debug)]
pub(crate) struct Gone;

/// Where a transport leaves what it receives. Waits when the application is slow, which is what slows down the peer.
#[derive(Clone)]
pub(crate) struct Inbox {
    queue: mpsc::UnboundedSender<Waiting>,
    control: Arc<Semaphore>,
    bulk: Arc<Semaphore>,
}

/// Room for a bulk transfer, taken before receiving it.
pub(crate) struct Reservation(OwnedSemaphorePermit);

impl Inbox {
    pub async fn control(&self, message: Bytes) -> Result<(), Gone> {
        let budget = take(&self.control, message.len(), MAX_WAITING_CONTROL).await;
        self.queue.send(Waiting { item: Incoming::Control(message), _budget: budget }).map_err(|_| Gone)
    }

    pub async fn reserve_bulk(&self, size: usize) -> Reservation {
        Reservation(take(&self.bulk, size, MAX_WAITING_BULK).await)
    }

    pub fn bulk(&self, id: u32, data: Bytes, room: Reservation) -> Result<(), Gone> {
        self.queue.send(Waiting { item: Incoming::Bulk { id, data }, _budget: room.0 }).map_err(|_| Gone)
    }

    async fn put(&self, item: Incoming) -> Result<(), Gone> {
        match item {
            Incoming::Control(message) => self.control(message).await,
            Incoming::Bulk { id, data } => {
                let room = self.reserve_bulk(data.len()).await;
                self.bulk(id, data, room)
            }
        }
    }

    /// Ends when the application dropped its [`Receiver`].
    pub async fn gone(&self) {
        self.queue.closed().await;
    }
}

async fn take(budget: &Arc<Semaphore>, size: usize, max: usize) -> OwnedSemaphorePermit {
    let cost = size.clamp(MIN_COST, max) as u32;
    budget.clone().acquire_many_owned(cost).await.expect("the budget is never closed")
}

/// What a transport needs to move the bytes of one connection.
pub(crate) struct Pump {
    pub outgoing: mpsc::UnboundedReceiver<Incoming>,
    pub incoming: Inbox,
    pub sent: Sent,
    pub closed: Arc<watch::Sender<bool>>,
}

#[derive(Clone)]
pub(crate) struct Sent {
    queued_control: Arc<AtomicUsize>,
    queued_bulk: Arc<AtomicUsize>,
}

impl Sent {
    /// Must be called for every item taken from `outgoing`, once it was handed to the network.
    pub fn control(&self, size: usize) {
        self.queued_control.fetch_sub(size, Ordering::Relaxed);
    }

    pub fn bulk(&self, size: usize) {
        self.queued_bulk.fetch_sub(size, Ordering::Relaxed);
    }

    fn item(&self, item: &Incoming) {
        match item {
            Incoming::Control(message) => self.control(message.len()),
            Incoming::Bulk { data, .. } => self.bulk(data.len()),
        }
    }
}

pub(crate) fn connection(kind: Kind, peer: SocketAddr) -> (Connection, Pump) {
    let (out_tx, out_rx) = mpsc::unbounded_channel();
    let (in_tx, in_rx) = mpsc::unbounded_channel();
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
    let incoming = Inbox {
        queue: in_tx,
        control: Arc::new(Semaphore::new(MAX_WAITING_CONTROL)),
        bulk: Arc::new(Semaphore::new(MAX_WAITING_BULK)),
    };
    let pump = Pump { outgoing: out_rx, incoming, sent: Sent { queued_control, queued_bulk }, closed };
    (Connection { kind, peer, sender, receiver }, pump)
}

/// Two connected ends in the same process, for tests.
pub fn memory_pair() -> (Connection, Connection) {
    let peer = SocketAddr::from(([127, 0, 0, 1], 0));
    let (a, pump_a) = connection(Kind::Memory, peer);
    let (b, pump_b) = connection(Kind::Memory, peer);
    let (to_a, to_b) = (pump_a.incoming.clone(), pump_b.incoming.clone());
    tokio::spawn(copy(pump_a, to_b, b.sender.closed.clone()));
    tokio::spawn(copy(pump_b, to_a, a.sender.closed.clone()));
    (a, b)
}

async fn copy(mut pump: Pump, to: Inbox, other: Arc<watch::Sender<bool>>) {
    let mut closed = pump.closed.subscribe();
    loop {
        let item = tokio::select! {
            biased;
            item = pump.outgoing.recv() => item,
            _ = closed.wait_for(|closed| *closed) => None,
            () = to.gone() => None,
        };
        let Some(item) = item else { break };
        pump.sent.item(&item);
        if to.put(item).await.is_err() {
            break;
        }
    }
    pump.closed.send_replace(true);
    other.send_replace(true);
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
