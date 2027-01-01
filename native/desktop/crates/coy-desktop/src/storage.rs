//! Settings, Storage: what Coy's data takes on the disk, by kind, and deleting parts of it by choice. The core measures, judges what can go, and
//! deletes (`storage/*`). One deletion runs at a time, whichever window or phone has started it, and all of them show it. Below that stand what goes
//! by itself: how long sessions are kept (`retention.rs`), and the folders that tasks have for themselves (`task_folder/list.rs`).
//!
//! [`known`] has what the core has told, [`listing`] a list and the choice in it, [`question`] what is asked before something goes. This is the way to
//! the core and from one view to the other; [`draw`] and [`rows`] are how the two views look.

mod draw;
mod known;
mod listing;
mod question;
mod rows;
mod words;

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_protocol::v2::storage::{
    StorageCleanCancelled, StorageCleanFailure, StorageCleanInput, StorageCleanPreview, StorageCleanRun, StorageCleanStarted, StorageItem, StorageItems,
    StorageKind, StorageSummary,
};
use mixdog_app_server_client::{ClientError, RpcNotification, engine::Client};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::account::error_text;
use crate::confirm;
use crate::connection::Core;
use crate::extensions::{call, is_escape};
use crate::prefs::Prefs;
use crate::retention::SessionsGroup;
use crate::settings::Place;
use crate::strings::{I18n, t};
use crate::task_folder::list::TaskFolders;
use crate::theme::AppTheme;
use crate::widgets;

use known::Known;
use listing::{Listing, Of, WHOLE};
use question::asked;

const UNREAD: &str = "Couldn't load storage.";
const NOT_DONE: &str = "The action could not be completed.";
const NOTHING: &str = "No items to delete.";

async fn ask<T: DeserializeOwned>(client: Arc<Client>, method: &'static str, params: Value) -> Result<T, ClientError> {
    let answer = call(client, method, params).await?;
    serde_json::from_value(answer).map_err(|error| ClientError::ProtocolViolation(error.to_string()))
}

/// The rows of a list from `cursor` on, a page or as many as it takes to have `least`.
async fn read_rows(client: Arc<Client>, of: Of, cursor: Option<String>, least: usize) -> Result<StorageItems, ClientError> {
    let mut rows = StorageItems { next_cursor: cursor, ..StorageItems::default() };
    loop {
        let query = of.query(rows.next_cursor.take(), least - rows.items.len());
        let page: StorageItems = ask(client.clone(), "storage/listStorageItems", json!({ "query": query })).await?;
        let ends = page.items.is_empty() || page.next_cursor.is_none();
        let items = std::mem::take(&mut rows.items);
        rows = StorageItems { items: items.into_iter().chain(page.items).collect(), measuring: rows.measuring || page.measuring, ..page };
        if ends || rows.items.len() >= least {
            return Ok(rows);
        }
    }
}

/// What stayed of a run, as it is listed now. What is another thing since is not among it: that is a new choice.
async fn find_again(client: Arc<Client>, failures: Vec<StorageCleanFailure>) -> Result<Vec<StorageItem>, ClientError> {
    let kinds: BTreeSet<StorageKind> = failures.iter().filter_map(|failure| failure.kind).collect();
    let mut missing: HashSet<String> = failures.into_iter().map(|failure| failure.id).collect();
    let mut found = Vec::new();
    for kind in kinds {
        let mut cursor = None;
        while !missing.is_empty() {
            let page = read_rows(client.clone(), Of::Kind(kind), cursor, WHOLE).await?;
            found.extend(page.items.into_iter().filter(|item| missing.remove(&item.id)));
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
    }
    Ok(found)
}

/// What the deletion of `items` comes to; nothing where there are none.
async fn look_at(client: Arc<Client>, items: Vec<StorageItem>) -> Result<(Vec<StorageItem>, Option<StorageCleanPreview>), ClientError> {
    if items.is_empty() {
        return Ok((items, None));
    }
    let input = StorageCleanInput { ids: items.iter().map(|item| item.id.clone()).collect(), ..StorageCleanInput::default() };
    let preview = ask(client, "storage/previewStorageClean", json!({ "input": input })).await?;
    Ok((items, Some(preview)))
}

/// A list on the screen.
struct Open {
    listing: Listing,
    /// The next rows on their way, or all of them anew.
    reading: Option<Task<()>>,
    error: Option<SharedString>,
    scroll: UniformListScrollHandle,
    /// Up to which row it was drawn last.
    drawn_to: usize,
}

enum View {
    Overview,
    List(Box<Open>),
}

/// Where a choice was made, which the core tells on with the run.
#[derive(Clone, Copy)]
struct Origin {
    kind: Option<StorageKind>,
    /// More was chosen than one run takes.
    beyond: bool,
}

pub struct StoragePanel {
    core: Option<Core>,
    /// Counts the connections: an answer of an earlier one says nothing about this one.
    link: usize,
    known: Known,
    /// Made when the page is first drawn.
    sessions: Option<Entity<SessionsGroup>>,
    folders: Entity<TaskFolders>,
    view: View,
    place: Place,
    /// The page is on the screen.
    here: bool,
    /// The core looks at a choice before the person is asked. Whoever goes away meanwhile is not asked.
    looking: Option<Task<()>>,
    /// The person has agreed, and the core has not answered yet.
    starting: bool,
    focus: FocusHandle,
    /// Has the keys for the rows of a list, of which only those on the screen are there.
    rows_focus: FocusHandle,
    /// Another part of the page is on the screen: the focus goes to its start.
    refocus: bool,
    /// The sizes could not be read, in the core's words.
    unread: Option<SharedString>,
    /// What else went wrong, and the core's words for it.
    error: Option<(SharedString, Option<SharedString>)>,
}

impl StoragePanel {
    pub fn new(core: Option<Core>, place: Place, cx: &mut Context<Self>) -> Self {
        let mut panel = StoragePanel {
            core: None,
            link: 0,
            known: Known::default(),
            sessions: None,
            folders: cx.new(|cx| TaskFolders::new(None, cx)),
            view: View::Overview,
            place,
            here: true,
            looking: None,
            starting: false,
            focus: cx.focus_handle(),
            rows_focus: cx.focus_handle().tab_stop(true),
            refocus: false,
            unread: None,
            error: None,
        };
        panel.known.visit(Prefs::get(cx).storage_run_seen.clone());
        panel.set_core(core, cx);
        panel
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        self.link += 1;
        if let Some(sessions) = &self.sessions {
            sessions.update(cx, |sessions, cx| sessions.set_core(core.clone(), cx));
        }
        self.folders.update(cx, |folders, cx| folders.set_core(core.clone(), cx));
        self.core = core;
        self.known.relink();
        (self.looking, self.starting, self.unread) = (None, false, None);
        self.turn(View::Overview, cx);
        self.read(cx);
    }

    /// The page is shown again.
    pub fn shown(&mut self, cx: &mut Context<Self>) {
        self.here = true;
        self.known.visit(Prefs::get(cx).storage_run_seen.clone());
        // The first view leaves the keys to the page.
        self.refocus = self.fills();
        self.error = None;
        self.folders.update(cx, |folders, cx| folders.read(cx));
        self.reread(cx);
    }

    /// How long sessions are kept may be something else now.
    pub fn section_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(sessions) = &self.sessions {
            sessions.update(cx, |sessions, cx| sessions.read(cx));
        }
    }

    /// Another page is shown.
    pub fn left(&mut self) {
        (self.here, self.looking) = (false, None);
    }

    /// Reads what is on the page anew, at first and where news may have been missed.
    pub fn reread(&mut self, cx: &mut Context<Self>) {
        self.read(cx);
        self.renew(cx);
        self.note_end(cx);
        cx.notify();
    }

    /// Whether the view is as high as the window has room, and scrolls by itself.
    pub fn fills(&self) -> bool {
        matches!(self.view, View::List(_))
    }

    /// What the core tells without being asked.
    pub fn told(&mut self, notification: &RpcNotification, cx: &mut Context<Self>) {
        let params = notification.params.clone().unwrap_or_default();
        self.change(cx, |known| {
            if let Err(error) = known.told(&notification.method, params) {
                log::warn!("{} does not read: {error}", notification.method);
            }
        });
    }

    /// Everything that the page learns goes through here. A list that is open follows.
    fn change(&mut self, cx: &mut Context<Self>, learn: impl FnOnce(&mut Known)) {
        let (before, was_at_work) = (self.known.stand(), self.known.at_work().is_some());
        learn(&mut self.known);
        if was_at_work && self.known.at_work().is_none() {
            // What was said of it is over.
            self.error = None;
        }
        if self.known.stand() != before {
            self.renew(cx);
        }
        self.note_end(cx);
        cx.notify();
    }

    /// Notes that the end of the run was on the screen: the next visit does not begin with it.
    fn note_end(&self, cx: &mut Context<Self>) {
        let seen = self.known.end_shown().filter(|_| self.here && !self.fills());
        if let Some(run) = seen.filter(|run| Prefs::get(cx).storage_run_seen.as_deref() != Some(*run)).map(str::to_owned) {
            Prefs::update(cx, |prefs| prefs.storage_run_seen = Some(run));
        }
    }

    fn failed(&mut self, what: &str, error: &ClientError, cx: &mut Context<Self>) {
        log::warn!("the data on the disk: {error}");
        self.error = Some((t(cx, what), Some(error_text(error).into())));
        cx.notify();
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let (link, before) = (self.link, self.known.news());
        let asking = core.spawn(ask::<StorageSummary>(core.client.clone(), "storage/getStorageSummary", json!({})));
        cx.spawn(async move |this, cx| {
            let Some(answer) = asking.await else { return };
            let _ = this.update(cx, |panel, cx| match answer {
                _ if panel.link != link => {}
                Ok(summary) => {
                    panel.unread = None;
                    panel.change(cx, |known| known.answered(summary, before));
                }
                Err(error) => {
                    log::warn!("reading the sizes of the data: {error}");
                    panel.unread = Some(error_text(&error).into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // ── from one view to another ──

    fn turn(&mut self, view: View, cx: &mut Context<Self>) {
        match (&self.view, &view) {
            (View::Overview, View::Overview) => return,
            (View::Overview, _) => self.place.open(),
            _ => self.place.close(),
        }
        (self.view, self.refocus, self.error, self.looking) = (view, true, None, None);
        self.note_end(cx);
        cx.notify();
    }

    fn open(&mut self, of: Of, cx: &mut Context<Self>) {
        let open = Open { listing: Listing::new(of), reading: None, error: None, scroll: UniformListScrollHandle::new(), drawn_to: 0 };
        self.turn(View::List(Box::new(open)), cx);
        self.read_on(cx);
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        self.turn(View::Overview, cx);
    }

    // ── a list ──

    /// Reads the next rows, when there are too few below those on the screen or all of them are chosen.
    fn read_on(&mut self, cx: &mut Context<Self>) {
        let View::List(open) = &self.view else { return };
        if open.reading.is_none()
            && open.error.is_none()
            && let Some((cursor, least)) = open.listing.wants(open.drawn_to)
        {
            self.ask_rows(cursor, least, false, cx);
        }
    }

    /// Reads the list anew.
    fn renew(&mut self, cx: &mut Context<Self>) {
        if let View::List(open) = &self.view {
            self.ask_rows(None, open.listing.held(), true, cx);
        }
    }

    fn ask_rows(&mut self, cursor: Option<String>, least: usize, anew: bool, cx: &mut Context<Self>) {
        let (Some(core), View::List(open)) = (self.core.clone(), &mut self.view) else { return };
        let asking = core.spawn_while_wanted(read_rows(core.client.clone(), open.listing.of, cursor, least));
        open.error = None;
        open.reading = Some(cx.spawn(async move |this, cx| {
            let answer = asking.await;
            let _ = this.update(cx, |panel, cx| {
                let View::List(open) = &mut panel.view else { return };
                open.reading = None;
                match answer {
                    Some(Ok(rows)) if anew => open.listing.renew(rows),
                    Some(Ok(rows)) => open.listing.add(rows),
                    Some(Err(error)) => {
                        log::warn!("reading a list of the data: {error}");
                        open.error = Some(error_text(&error).into());
                    }
                    None => {}
                }
                panel.read_on(cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    // ── a deletion ──

    /// Nothing is being deleted, and nothing is asked about it.
    fn is_free(&self) -> bool {
        self.core.is_some() && self.looking.is_none() && !self.starting && self.known.at_work().is_none()
    }

    /// Deletes what is chosen in the list.
    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let View::List(open) = &self.view else { return };
        let (Some(core), picked) = (self.core.clone().filter(|_| self.is_free() && open.listing.is_settled()), open.listing.picked()) else { return };
        if !picked.items.is_empty() {
            let from = Origin { kind: open.listing.of.kind(), beyond: picked.beyond > 0 };
            self.look(core.clone(), look_at(core.client.clone(), picked.items), from, window, cx);
        }
    }

    /// Tries again what stayed of `run`.
    fn retry(&mut self, run: &StorageCleanRun, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone().filter(|_| self.is_free()) else { return };
        let failures: Vec<StorageCleanFailure> = run.failures.iter().filter(|failure| words::can_be_tried_again(failure)).cloned().collect();
        let client = core.client.clone();
        let looking = async move { look_at(client.clone(), find_again(client, failures).await?).await };
        self.look(core, looking, Origin { kind: run.kind, beyond: false }, window, cx);
    }

    /// Has the core look at a choice, and asks the person.
    fn look(
        &mut self,
        core: Core,
        looking: impl Future<Output = Result<(Vec<StorageItem>, Option<StorageCleanPreview>), ClientError>> + Send + 'static,
        from: Origin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let looking = core.spawn_while_wanted(looking);
        self.error = None;
        self.looking = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = looking.await;
            let _ = this.update_in(cx, |panel, window, cx| {
                panel.looking = None;
                cx.notify();
                let (items, preview) = match answer {
                    Some(Ok(looked)) => looked,
                    Some(Err(error)) => return panel.failed(NOT_DONE, &error, cx),
                    None => return,
                };
                let strings = cx.global::<I18n>().0;
                let Some(asked) = preview.and_then(|preview| asked(&items, preview, &strings)) else {
                    panel.error = Some((t(cx, NOTHING), None));
                    return panel.renew(cx);
                };
                let (choice, this) = (asked.choice(cx), cx.weak_entity());
                let input = StorageCleanInput {
                    ids: items.into_iter().map(|item| item.id).collect(),
                    kind: from.kind,
                    confirmed: Some(asked.confirmed).filter(|confirmed| !confirmed.is_empty()),
                };
                confirm::ask_which(choice, window, cx, move |_, _, cx| {
                    let _ = this.update(cx, |panel, cx| panel.start(input, from.beyond, cx));
                });
            });
        }));
        cx.notify();
    }

    fn start(&mut self, input: StorageCleanInput, beyond: bool, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone().filter(|_| !self.starting) else { return };
        let link = self.link;
        let starting = core.spawn(ask::<StorageCleanStarted>(core.client.clone(), "storage/cleanStorage", json!({ "input": input })));
        // The button that was pressed is off now, or gone.
        (self.starting, self.error, self.refocus) = (true, None, true);
        cx.spawn(async move |this, cx| {
            let answer = starting.await;
            let _ = this.update(cx, |panel, cx| {
                if panel.link != link {
                    return;
                }
                panel.starting = false;
                match answer {
                    Some(Ok(StorageCleanStarted { started, run, left })) => {
                        if started {
                            panel.known.leaves(run.run_id.clone(), if beyond { left } else { 0 });
                            panel.turn(View::Overview, cx);
                        } else {
                            panel.error = Some((t(cx, "Another cleanup is running."), None));
                        }
                        panel.change(cx, |known| known.hears(run));
                    }
                    Some(Err(error)) => panel.failed(NOT_DONE, &error, cx),
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Ends the run at work after the item that it is at.
    fn cancel(&mut self, run: String, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let link = self.link;
        let cancelling = core.spawn(ask::<StorageCleanCancelled>(core.client.clone(), "storage/cancelStorageClean", json!({ "runId": run })));
        cx.spawn(async move |this, cx| {
            // How it goes on is told with the run.
            if let Some(Err(error)) = cancelling.await {
                let _ = this.update(cx, |panel, cx| {
                    if panel.link == link {
                        panel.failed(NOT_DONE, &error, cx);
                    }
                });
            }
        })
        .detach();
    }
}

impl Render for StoragePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.place.drawn();
        if std::mem::take(&mut self.refocus) {
            let focus = self.focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
        let app = AppTheme::global(cx).clone();
        let error = self.error.clone().map(|(summary, detail)| widgets::error_notice(summary, detail, &app).flex_none());
        let page = v_flex().track_focus(&self.focus).w_full().gap(px(16.)).children(error);
        let page = page.when(self.fills(), |page| {
            page.h_full().on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if is_escape(event) {
                    cx.stop_propagation();
                    this.back(cx);
                } else {
                    this.key(event, window, cx);
                }
            }))
        });
        let core = self.core.clone();
        let sessions = self.sessions.get_or_insert_with(|| cx.new(|cx| SessionsGroup::new(core, window, cx))).clone();
        match &self.view {
            View::Overview => page.gap(px(24.)).child(self.overview(&app, cx)).child(sessions).child(self.folders.clone()),
            View::List(open) => page.child(self.list(open, &app, window, cx)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{NOT_DONE, NOTHING, UNREAD};
    use crate::strings::tests::untranslated;

    #[test]
    fn what_the_page_says_when_something_goes_wrong_is_in_the_catalogs() {
        let missing = untranslated([UNREAD, NOT_DONE, NOTHING]);
        assert!(missing.is_empty(), "{missing:#?}");
    }
}
