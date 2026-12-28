//! The thread feed carries exchanges. Only a read says who answers and how much the next question sends.
//! Keep at most one such read in flight per watched conversation, never one for every piece of an answer.

use std::sync::Arc;

use coy_presentation::side_chat::{Refused, SideExchange, SideModel, SideTrouble};
use mixdog_app_server_client::ClientError;
use tokio::task::AbortHandle;

use super::{Choice, Connection, Inner, lock, read_models};
use crate::{LinkState, PhoneError};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SideItem {
    pub exchange: Arc<SideExchange>,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SideAnswerer {
    pub choice: SideModel,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SideInfo {
    pub sending: Option<String>,
    pub is_read: bool,
    pub supported: bool,
    pub trouble: Option<SideTrouble>,
    pub answers: Option<SideAnswerer>,
    pub chosen: Option<SideAnswerer>,
    pub next: Option<(i64, bool)>,
}

/// The observer must give back the last refused question before it tells the app the link has ended.
#[derive(Default)]
pub(super) struct Mail {
    pending: usize,
    refused: Vec<(String, Refused)>,
}

#[derive(Default)]
pub(super) struct Watch {
    reading: Option<AbortHandle>,
    fresh: bool,
    again: bool,
    missing: bool,
    trouble: Option<SideTrouble>,
    names: bool,
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(reading) = self.reading.take() {
            reading.abort();
        }
    }
}

impl Connection {
    /// The app counts viewers. Each new watch starts with a read even if the feed was quiet in between.
    pub fn watch_side_chat(&self, session: &str) {
        let mut open = lock(&self.inner.open);
        if let Some(one) = open.list.iter_mut().find(|one| one.session == session) {
            let watch = one.side.insert(Watch::default());
            watch.fresh = true;
            watch.again = true;
            self.inner.side_changed.notify_one();
        }
    }

    pub fn unwatch_side_chat(&self, session: &str) {
        if let Some(one) = lock(&self.inner.open).list.iter_mut().find(|one| one.session == session) {
            one.side = None;
            self.inner.side_changed.notify_one();
        }
    }

    /// Do not repeat a question after losing the link. The operation receipt may still come back; otherwise the field gets it back.
    pub fn ask_beside(&self, session: &str, question: String) {
        let inner = self.inner.clone();
        lock(&inner.side_mail).pending += 1;
        let ask = inner.model.ask_beside(session, question);
        let session = session.to_owned();
        self.inner.runtime.spawn(async move {
            ask.await;
            let mut mail = lock(&inner.side_mail);
            mail.refused.extend(inner.model.take_refused(&session).into_iter().map(|one| (session.clone(), one)));
            mail.pending -= 1;
            inner.side_changed.notify_one();
        });
    }

    pub async fn stop_side_chat(&self, session: &str) -> Option<SideTrouble> {
        self.inner.model.stop_side_chat(session).await.err().as_ref().map(SideTrouble::of)
    }

    pub async fn clear_side_chat(&self, session: &str) -> Option<SideTrouble> {
        self.inner.model.clear_side_chat(session).await.err().as_ref().map(SideTrouble::of)
    }

    pub async fn choose_side_model(&self, choice: Option<SideModel>) -> Option<SideTrouble> {
        self.inner.model.choose_side_model(choice).await.err().as_ref().map(SideTrouble::of)
    }
}

impl Inner {
    pub(super) fn remember_models(&self, models: Vec<Choice>) {
        lock(&self.known).read_models(models);
        self.side_changed.notify_one();
    }

    /// A new connection, or a change to the choice for all conversations on this computer.
    pub(super) fn refresh_side_chats(&self) {
        for watch in lock(&self.open).list.iter_mut().filter_map(|one| one.side.as_mut()) {
            watch.again = true;
            watch.missing = false;
            watch.trouble = None;
        }
        self.side_changed.notify_one();
    }

    pub(crate) fn take_side_refused(&self) -> Vec<(String, Refused)> {
        std::mem::take(&mut lock(&self.side_mail).refused)
    }

    pub(crate) fn side_settled(&self) -> bool {
        let mail = lock(&self.side_mail);
        mail.pending == 0 && mail.refused.is_empty()
    }

    pub(crate) fn side(self: &Arc<Self>, session: &str) -> Option<(bool, Vec<SideItem>, SideInfo)> {
        let mut open = lock(&self.open);
        let watch = open.list.iter_mut().find(|one| one.session == session)?.side.as_mut()?;
        let talk = self.model.side_chat(session).unwrap_or_default();
        if (watch.again || !talk.is_read || talk.is_stale)
            && watch.reading.is_none()
            && !watch.missing
            && watch.trouble.is_none()
            && matches!(*self.link.borrow(), LinkState::Online(_))
        {
            watch.again = false;
            let (inner, id) = (self.clone(), session.to_owned());
            watch.reading = Some(
                self.runtime
                    .spawn(async move {
                        let read = inner.model.read_side_chat(&id).await;
                        inner.side_read(&id, read);
                    })
                    .abort_handle(),
            );
        }
        let known = lock(&self.known);
        let name = |provider: &str, id: &str| {
            known.models().iter().find(|one| one.provider == provider && one.id == id).map_or_else(|| id.to_owned(), |one| one.name.clone())
        };
        let answerer = |choice: SideModel| SideAnswerer { name: name(&choice.provider, &choice.model), choice };
        let next = talk.next();
        let items = talk.exchanges.into_iter().map(|exchange| SideItem { name: name(&exchange.provider, &exchange.model), exchange }).collect();
        let info = SideInfo {
            sending: talk.sending,
            is_read: talk.is_read,
            supported: !watch.missing,
            trouble: watch.trouble.clone(),
            answers: talk.answers.map(answerer),
            chosen: talk.model.map(answerer),
            next,
        };
        Some((std::mem::take(&mut watch.fresh), items, info))
    }

    fn side_read(self: &Arc<Self>, session: &str, read: Result<(), ClientError>) {
        let mut open = lock(&self.open);
        let Some(watch) = open.list.iter_mut().find(|one| one.session == session).and_then(|one| one.side.as_mut()) else { return };
        // A read may finish just as its watch is replaced.
        if watch.reading.as_ref().is_none_or(|task| task.id() != tokio::task::id()) {
            return;
        }
        watch.reading = None;
        if let Err(error) = read {
            if !watch.again {
                let trouble = SideTrouble::of(&error);
                let refused = PhoneError::from(error);
                watch.missing =
                    matches!(refused, PhoneError::Refused { code: Some(code), .. } if matches!(code.as_str(), "methodNotFound" | "permissionDenied"));
                watch.trouble = (!watch.missing).then_some(trouble);
            }
        } else if !watch.names {
            watch.names = true;
            // Never hold up the chat for the picker. Until its list arrives the model ids stand for the names.
            let inner = self.clone();
            self.runtime.spawn(async move {
                if let Ok(client) = inner.client().await
                    && let Ok(models) = read_models(&client, false).await
                {
                    inner.remember_models(models);
                }
            });
        }
        self.side_changed.notify_one();
    }
}
