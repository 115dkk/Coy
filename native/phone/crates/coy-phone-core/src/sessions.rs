//! The list of sessions: the newest page by page, kept current from the app feed.

use std::collections::HashMap;

use coy_presentation::listing::{self, SessionIndex};
use coy_presentation::{Approval, HowFar, Lane, Plan};
use mixdog_app_server_client::RpcNotification;
use mixdog_protocol::ThreadSummary;

/// How many sessions a page brings into the list, at least.
pub(crate) const PAGE: usize = 30;

/// One line of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub id: String,
    /// Empty until the core has made one up from the first message.
    pub title: String,
    /// The beginning of its first message.
    pub preview: String,
    /// The project's folder on the core; `None` for a task without one.
    pub folder: Option<String>,
    /// When something last happened in it (epoch ms).
    pub active_at: i64,
    pub working: bool,
    pub needs_approval: bool,
    pub has_question: bool,
    /// How far it is with its steps, while it works.
    pub how_far: Option<HowFar>,
    /// A limit has stopped it, and this is when the core goes on with it by itself (epoch ms).
    pub goes_on_at: Option<i64>,
}

impl Session {
    /// `how_far`: what is known of its steps, whether it works or not.
    pub(crate) fn of(summary: &ThreadSummary, lanes: &[Lane], asked: &[Approval], how_far: Option<HowFar>, plan: Option<Plan>) -> Self {
        let lane = lanes.iter().find(|lane| lane.thread_id == summary.id.as_str());
        let marks = listing::marks(summary, lane, asked);
        let working = marks.working && plan.is_none();
        Self {
            id: summary.id.to_string(),
            title: summary.title.clone(),
            preview: summary.preview.clone(),
            folder: listing::folder_of(summary).map(str::to_owned),
            active_at: summary.activity_at.unwrap_or(summary.updated_at).max(summary.updated_at),
            working,
            needs_approval: marks.approval,
            has_question: marks.question,
            // A list that is left behind rests, and says nothing of what goes on.
            how_far: how_far.filter(|_| working),
            goes_on_at: plan.map(|plan| plan.at),
        }
    }
}

/// A session that was looked for: what the list says of it, and where the words were said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundSession {
    pub id: String,
    pub title: String,
    pub begins: String,
    pub folder: Option<String>,
    pub active_at: i64,
    pub archived: bool,
    pub passage: Option<Passage>,
}

impl FoundSession {
    pub(crate) fn of(summary: &ThreadSummary) -> Self {
        let Session { id, title, preview, folder, active_at, .. } = Session::of(summary, &[], &[], None, None);
        Self { id, title, begins: preview, folder, active_at, archived: summary.archived == Some(true), passage: None }
    }
}

/// The best passage of a session, in one line, and whether the person said it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passage {
    pub text: String,
    pub by_person: bool,
}

/// A part of what was found. `next` leads to the part behind it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub sessions: Vec<FoundSession>,
    pub next: Option<String>,
}

/// The sessions that are known, the most recent first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sessions {
    pub items: Vec<Session>,
    /// The core has older ones ([`crate::Connection::more_sessions`]).
    pub more: bool,
    /// The core has told its list. Until then an empty one says nothing.
    pub known: bool,
}

/// What is known of the core's list, and where the next page begins.
#[derive(Default)]
pub(crate) struct SessionList {
    index: SessionIndex,
    /// Hide the row, not its summary. A refusal then reveals even edits that arrived meanwhile.
    pub(crate) hiding: std::collections::HashSet<String>,
    cursor: Option<String>,
    known: bool,
    /// What the feed told while a page was on its way: it may be newer than the page, so it is told again on top of it.
    meanwhile: Vec<RpcNotification>,
    reading: bool,
}

impl SessionList {
    pub fn follow(&mut self, notification: &RpcNotification) -> bool {
        if self.reading {
            self.meanwhile.push(notification.clone());
        }
        self.index.apply(notification)
    }

    pub fn upsert(&mut self, summary: ThreadSummary) {
        self.index.upsert(summary);
    }

    pub fn archived(&mut self, session: &str, archived: bool) {
        self.index.set_archived(session, archived);
    }

    /// The list knows archived sessions too, even though it does not show them.
    pub fn get(&self, id: &str) -> Option<&ThreadSummary> {
        self.index.get(id)
    }

    pub fn listed(&self) -> usize {
        self.index.listed().len()
    }

    pub fn cursor(&self) -> Option<String> {
        self.cursor.clone()
    }

    pub fn begin(&mut self) {
        self.reading = true;
        self.meanwhile.clear();
    }

    /// `threads` are on top of what is known, or in place of it when the list was read `anew`; the next page begins at `cursor`.
    pub fn end(&mut self, threads: Vec<ThreadSummary>, cursor: Option<String>, anew: bool) {
        if anew {
            self.index = SessionIndex::default();
        }
        for thread in threads {
            self.index.upsert(thread);
        }
        for notification in std::mem::take(&mut self.meanwhile) {
            self.index.apply(&notification);
        }
        (self.cursor, self.known) = (cursor, true);
    }

    /// No page is on its way any more.
    pub fn stop(&mut self) {
        self.reading = false;
        self.meanwhile.clear();
    }

    /// Whether the session is the person's own, and not that of an agent that works for another.
    pub fn is_persons(&self, session: &str) -> bool {
        self.get(session).is_some_and(is_persons)
    }

    /// `open`: how far the sessions are whose own lists are known here, which say more than their summaries. `plan`: when the core goes on with
    /// one by itself.
    pub fn view(&self, lanes: &[Lane], asked: &[Approval], open: &HashMap<String, HowFar>, plan: impl Fn(&ThreadSummary) -> Option<Plan>) -> Sessions {
        // One that is just being opened has a lane without its list yet.
        let how_far = |summary: &ThreadSummary| open.get(summary.id.as_str()).cloned().or_else(|| HowFar::of(summary));
        let items = self
            .index
            .listed()
            .into_iter()
            .filter(|summary| !self.hiding.contains(summary.id.as_str()))
            .map(|summary| Session::of(summary, lanes, asked, how_far(summary), plan(summary)))
            .collect();
        Sessions { items, more: self.cursor.is_some(), known: self.known }
    }
}

pub(crate) fn is_persons(summary: &ThreadSummary) -> bool {
    summary.agent_session != Some(true) && summary.parent_thread_id.is_none()
}

/// How many of `threads` the list shows.
pub(crate) fn shown(threads: &[ThreadSummary]) -> usize {
    let mut index = SessionIndex::default();
    index.replace(threads.to_vec());
    index.listed().len()
}
