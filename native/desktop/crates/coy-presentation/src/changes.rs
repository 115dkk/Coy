use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, PoisonError},
};
use tokio::sync::mpsc;

const CAPACITY: usize = 64;

/// Read the named rows from the model. A reset also invalidates their order, even if their ids are unchanged.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChangeSet {
    /// `None` covers all threads (only when more distinct threads than slots have changed).
    pub thread_id: Option<String>,
    pub inserted: Vec<String>,
    pub updated: Vec<String>,
    pub removed: Vec<String>,
    pub reset: bool,
    pub lanes_changed: bool,
    /// What waits for the person has: a request of an agent, or a command that asks.
    pub approvals_changed: bool,
    /// How a run of ultracode stands has changed.
    pub runs_changed: bool,
    /// What is known of the chat beside the thread has.
    pub side_chat_changed: bool,
}

impl ChangeSet {
    pub(crate) fn thread(id: &str) -> Self {
        Self { thread_id: Some(id.into()), ..Self::default() }
    }
}

type Queue = Arc<Mutex<VecDeque<ChangeSet>>>;

pub(crate) struct Changes {
    queue: Queue,
    wake: mpsc::Sender<()>,
}

/// A single foreground reader. The wakeup carries no data: even the last overflowing change remains readable.
pub struct ChangeReceiver {
    queue: Queue,
    wake: mpsc::Receiver<()>,
}

pub(crate) fn channel() -> (Changes, ChangeReceiver) {
    let queue = Queue::default();
    let (wake, receiver) = mpsc::channel(1);
    (Changes { queue: queue.clone(), wake }, ChangeReceiver { queue, wake: receiver })
}

impl Changes {
    pub(crate) fn send(&self, change: ChangeSet) {
        if self.wake.is_closed() {
            return;
        }
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        if queue.iter().any(|old| old.reset && old.lanes_changed && old.approvals_changed && (old.thread_id.is_none() || old.thread_id == change.thread_id)) {
            return;
        }
        if queue.len() < CAPACITY {
            queue.push_back(change);
        } else {
            let thread_id = change.thread_id;
            let mut reset = ChangeSet {
                thread_id,
                reset: true,
                lanes_changed: true,
                approvals_changed: true,
                runs_changed: true,
                side_chat_changed: true,
                ..ChangeSet::default()
            };
            queue.retain(|old| old.thread_id != reset.thread_id);
            if queue.len() == CAPACITY {
                queue.clear();
                reset.thread_id = None;
            }
            queue.push_back(reset);
        }
        drop(queue);
        let _ = self.wake.try_send(());
    }
}

impl ChangeReceiver {
    pub fn try_recv(&mut self) -> Option<ChangeSet> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner).pop_front()
    }

    pub async fn recv(&mut self) -> Option<ChangeSet> {
        loop {
            if let Some(change) = self.try_recv() {
                return Some(change);
            }
            self.wake.recv().await?;
        }
    }
}
