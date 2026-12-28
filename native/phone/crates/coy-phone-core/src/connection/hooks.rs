//! Watches last only while the page or the message field is on screen. Each has its own read clock: a reply for
//! one conversation cannot settle a switch on the page, or an answer for another folder.

use std::sync::Arc;

use coy_presentation::hooks::{self, Card, Change, HooksList, Page, Switches};
use mixdog_app_server_client::{ClientError, ProtocolClient};
use tokio::task::AbortHandle;

use super::{Client, Connection, Inner, Place, lock};
use crate::{LinkState, PhoneError, Update};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HookTarget {
    Page(Option<String>),
    Card(Place),
}

#[derive(Clone, Debug, PartialEq)]
pub enum HookView {
    Page(Page),
    Card(Option<Card>),
    Failed(HookFailure),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HookFailure {
    OldComputer,
    Busy,
    Refused(String),
    Away,
    Unknown,
    Failed,
}

impl From<ClientError> for HookFailure {
    fn from(error: ClientError) -> Self {
        if hooks::is_missing(&error) {
            return Self::OldComputer;
        }
        if matches!(error, ClientError::OpNotApplied(_)) {
            return Self::Away;
        }
        match PhoneError::from(error) {
            PhoneError::Refused { message, .. } => Self::Refused(message),
            PhoneError::Closed | PhoneError::Lost => Self::Away,
            PhoneError::Unknown { .. } => Self::Unknown,
            _ => Self::Failed,
        }
    }
}

impl HookTarget {
    async fn read(&self, client: &Client) -> Result<HooksList, ClientError> {
        match self {
            Self::Page(project) | Self::Card(Place::Folder(project)) => hooks::list(client, project.as_deref()).await,
            Self::Card(Place::Session(id)) => {
                let answer = hooks::of_conversation(client, id).await?;
                Ok(HooksList { hooks: answer.hooks, folder: answer.folder, problems: vec![], all_off: false })
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Watches {
    open: Vec<Watch>,
    missing: Option<String>,
    generation: u64,
    pending: Vec<Change>,
}

struct Watch {
    target: HookTarget,
    switches: Switches,
    // `begin` must succeed on every watch or none. Keep the keys until each watch has read past the change.
    settling: Vec<(String, usize)>,
    last_read: usize,
    last: Option<Result<HooksList, HookFailure>>,
    dirty: bool,
    reading: Option<AbortHandle>,
    again: bool,
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Watch {
    fn cancel(&mut self) {
        if let Some(task) = self.reading.take() {
            task.abort();
        }
        self.again = false;
    }

    fn update(&mut self) -> Option<Update> {
        if !std::mem::take(&mut self.dirty) {
            return None;
        }
        let view = match self.last.as_ref()? {
            Err(why) => HookView::Failed(why.clone()),
            Ok(list) => match &self.target {
                HookTarget::Page(_) => HookView::Page(Page::read(list, &self.switches)),
                HookTarget::Card(_) => HookView::Card(Card::read(list.folder.as_ref(), &list.hooks, &self.switches)),
            },
        };
        Some(Update::Hooks { target: self.target.clone(), view: Box::new(view) })
    }

    fn refresh(&mut self, inner: &Arc<Inner>) {
        if self.reading.is_some() {
            self.again = true;
            return;
        }
        let Some(client) = inner.client.borrow().clone() else { return };
        if !matches!(*inner.link.borrow(), LinkState::Online(_)) {
            return;
        }
        let (target, owner, read) = (self.target.clone(), inner.clone(), self.switches.read());
        self.last_read = read;
        let task = inner.runtime.spawn(async move {
            let answer = target.read(&client).await.map_err(HookFailure::from);
            let mut watches = lock(&owner.hooks);
            // Even a watch of the same folder may have been closed and opened again.
            let Some(watch) = watches.open.iter_mut().find(|one| one.reading.as_ref().is_some_and(|task| task.id() == tokio::task::id())) else {
                return;
            };
            watch.reading = None;
            if matches!(answer, Err(HookFailure::OldComputer)) {
                watches.unsupported(&owner);
            } else {
                if answer.is_ok() {
                    watch.switches.answered(read);
                    watch.settling.retain(|(_, after)| *after >= read);
                }
                watch.last = Some(answer);
                watch.dirty = true;
                if std::mem::take(&mut watch.again) {
                    watch.refresh(&owner);
                }
            }
            owner.hook_changed.notify_one();
        });
        self.reading = Some(task.abort_handle());
    }
}

impl Watches {
    fn unsupported(&mut self, inner: &Inner) {
        if let LinkState::Online(info) = &*inner.link.borrow() {
            self.missing = Some(info.version.clone());
        }
        for watch in &mut self.open {
            watch.cancel();
            watch.last = Some(Err(HookFailure::OldComputer));
            watch.dirty = true;
        }
    }
}

impl Connection {
    pub fn watch_hooks(&self, target: HookTarget) {
        // A new task without a project cannot have a folder question.
        if target == HookTarget::Card(Place::Folder(None)) {
            return;
        }
        let mut watches = lock(&self.inner.hooks);
        if let Some(watch) = watches.open.iter_mut().find(|one| one.target == target) {
            if !matches!(watch.last, Some(Err(HookFailure::OldComputer))) {
                watch.refresh(&self.inner);
            }
            return;
        }
        let mut switches = Switches::default();
        for change in &watches.pending {
            switches.begin(change);
        }
        let mut watch = Watch { target, switches, settling: vec![], last_read: 0, last: None, dirty: false, reading: None, again: false };
        if watches.missing.is_some() {
            watch.last = Some(Err(HookFailure::OldComputer));
            watch.dirty = true;
            self.inner.hook_changed.notify_one();
        } else {
            watch.refresh(&self.inner);
        }
        watches.open.push(watch);
    }

    pub fn unwatch_hooks(&self, target: &HookTarget) {
        lock(&self.inner.hooks).open.retain(|one| &one.target != target);
    }

    /// One attempt only. A lost reply may be settled by the client's operation receipt, never by making another change.
    pub async fn change_hooks(&self, change: Change) -> Result<(), HookFailure> {
        let (client, generation) = {
            let mut watches = lock(&self.inner.hooks);
            if watches.missing.is_some() {
                return Err(HookFailure::OldComputer);
            }
            let client = self.inner.client.borrow().clone().ok_or(HookFailure::Away)?;
            if !matches!(client.status(), super::ConnectionStatus::Ready { .. }) {
                return Err(HookFailure::Away);
            }
            let key = change.key();
            if watches.pending.iter().any(|one| one.key() == key) || watches.open.iter().any(|watch| watch.settling.iter().any(|(name, _)| name == &key)) {
                return Err(HookFailure::Busy);
            }
            for watch in &mut watches.open {
                watch.dirty |= watch.switches.begin(&change);
            }
            watches.pending.push(change.clone());
            self.inner.hook_changed.notify_one();
            (client, watches.generation)
        };
        let answer = hooks::make(client.as_ref(), &change).await.map_err(HookFailure::from);
        let mut watches = lock(&self.inner.hooks);
        if generation != watches.generation {
            return answer;
        }
        watches.pending.retain(|one| one != &change);
        if answer == Err(HookFailure::OldComputer) {
            watches.unsupported(&self.inner);
        } else if watches.missing.is_none() {
            for watch in &mut watches.open {
                match &answer {
                    Err(HookFailure::Refused(why)) => {
                        watch.switches.refused(&change, why.clone());
                        watch.dirty = true;
                    }
                    _ => {
                        watch.switches.made(&change);
                        watch.settling.push((change.key(), watch.last_read));
                    }
                }
                watch.refresh(&self.inner);
            }
        }
        self.inner.hook_changed.notify_one();
        answer
    }
}

impl Inner {
    pub(crate) fn take_hooks(&self) -> Vec<Update> {
        lock(&self.hooks).open.iter_mut().filter_map(Watch::update).collect()
    }

    pub(super) fn refresh_hooks(self: &Arc<Self>) {
        let mut watches = lock(&self.hooks);
        if watches.missing.is_none() {
            for watch in &mut watches.open {
                watch.refresh(self);
            }
        }
    }

    pub(super) fn hook_link(self: &Arc<Self>) {
        let mut watches = lock(&self.hooks);
        watches.generation += 1;
        watches.pending.clear();
        if let LinkState::Online(info) = &*self.link.borrow() {
            if watches.missing.as_ref() == Some(&info.version) {
                return;
            }
            watches.missing = None;
        }
        for watch in &mut watches.open {
            watch.cancel();
            watch.switches.forget();
            watch.settling.clear();
            watch.refresh(self);
        }
    }
}
