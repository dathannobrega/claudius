//! From the network thread to the main one. The network waits when the game does not poll, so memory is limited.

use std::sync::Arc;
use tokio::sync::{mpsc, OwnedSemaphorePermit, Semaphore};

/// Memory of the messages that wait.
const MAX_BYTES: usize = 8 * 1024 * 1024;
const MIN_COST: usize = 256;
/// Snapshots that wait, the largest things there are.
const MAX_SNAPSHOTS: usize = 2;

struct Waiting<T> {
    item: T,
    _room: Option<OwnedSemaphorePermit>,
}

pub struct QueueSender<T> {
    items: mpsc::UnboundedSender<Waiting<T>>,
    bytes: Arc<Semaphore>,
    snapshots: Arc<Semaphore>,
}

pub struct QueueReceiver<T> {
    items: mpsc::UnboundedReceiver<Waiting<T>>,
}

pub fn queue<T>() -> (QueueSender<T>, QueueReceiver<T>) {
    let (sender, receiver) = mpsc::unbounded_channel();
    let sender = QueueSender {
        items: sender,
        bytes: Arc::new(Semaphore::new(MAX_BYTES)),
        snapshots: Arc::new(Semaphore::new(MAX_SNAPSHOTS)),
    };
    (sender, QueueReceiver { items: receiver })
}

impl<T> QueueSender<T> {
    /// `size` is what the item takes in memory, more or less.
    pub async fn push(&self, item: T, size: usize) {
        let cost = size.clamp(MIN_COST, MAX_BYTES) as u32;
        self.send(item, self.bytes.clone().acquire_many_owned(cost).await.ok());
    }

    pub async fn push_snapshot(&self, item: T) {
        self.send(item, self.snapshots.clone().acquire_owned().await.ok());
    }

    /// Without waiting, for something small that happens once.
    pub fn push_now(&self, item: T) {
        self.send(item, None);
    }

    fn send(&self, item: T, room: Option<OwnedSemaphorePermit>) {
        // if the game is gone, this thread is about to end too
        let _ = self.items.send(Waiting { item, _room: room });
    }
}

impl<T> QueueReceiver<T> {
    pub fn try_recv(&mut self) -> Option<T> {
        self.items.try_recv().ok().map(|waiting| waiting.item)
    }
}
