//! Bringing conversations over from Claude Code, Codex and Cowork, in a dialog. The core finds them, and copies those that are chosen (`import/*`).
//! A whole folder of Mixdog's is another matter (`import_view.rs`).
//!
//! [`listing`] is what can come from one app and the choice in it, [`job`] what the core tells of an import, [`imports`] the one that runs, which
//! goes on without this dialog. This is the way to the core, and [`draw`] how it looks.

mod draw;
mod imports;
mod job;
mod listing;

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::WindowExt;
use gpui_kit::component::select::{SelectEvent, SelectItem, SelectState};
use gpui_kit::*;
use mixdog_app_server_client::ClientError;
use mixdog_app_server_client::engine::{Client, new_op_id};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::account::error_text;
use crate::connection::Core;
use crate::extensions::call;
use crate::search_field::{FieldEvent, SearchField};
use crate::shell::{self, Shell};
use crate::strings::{I18n, listed, t};

pub use imports::{Imports, PROGRESS};
pub use job::{Job, State, words};
use listing::{Listing, PAGE, Page, Row, Source, names};

const LIST: &str = "import/listImportableConversations";
const REGISTER: &str = "import/registerConversationImportFile";
const START: &str = "import/startConversationImport";

/// What the setting, the command and the page that an agent opens are called.
pub const FROM_OTHER_APPS: &str = "Import conversations from other apps";
const TITLE: &str = "Import conversations";
const UNREAD: &str = "Conversations could not be listed.";
const NOT_STARTED: &str = "Import failed";
const NO_FILES: &str = "Folder browsing is unavailable.";

/// After so long without another letter it is looked for what is typed.
const TYPED: Duration = Duration::from_millis(250);
/// The core looks at the files for the first time. The list is read again so often until it has seen all of them.
const LOOKS: Duration = Duration::from_millis(1_500);
/// The core forgets a list that nobody has asked for in half an hour, and the conversations with it. Before that it is read again.
const KEEPS: Duration = Duration::from_secs(25 * 60);
/// One conversation mostly has come before anybody could read how far it is. The core tells of its end up to 750 ms after that.
const AT_ONCE: Duration = Duration::from_millis(1_600);

/// The apps whose conversations can come, for the line below the setting.
pub fn apps(cx: &App) -> SharedString {
    listed(&cx.global::<I18n>().0, Source::HERE.iter().map(|source| source.label())).into()
}

async fn ask<T: DeserializeOwned>(client: Arc<Client>, method: &'static str, params: Value) -> Result<T, ClientError> {
    let answer = call(client, method, json!({ "params": params })).await?;
    serde_json::from_value(answer).map_err(|error| ClientError::ProtocolViolation(format!("{method}: {error}")))
}

/// The importer's word for why it has refused something.
fn code(error: &ClientError) -> Option<&str> {
    let ClientError::Rpc(body) = error else { return None };
    body.data.as_ref()?["code"].as_str()
}

/// It has forgotten the list that it was asked about.
fn has_expired(error: &ClientError) -> bool {
    matches!(code(error), Some("viewExpired" | "invalidCursor"))
}

/// A list from its beginning, a page or as many as it takes to have `least` rows.
async fn read_rows(client: Arc<Client>, question: Value, least: usize) -> Result<Page, ClientError> {
    let mut whole: Page = ask(client.clone(), LIST, question.clone()).await?;
    while let Some(cursor) = whole.next_cursor.clone().filter(|_| whole.rows.len() < least) {
        let page: Page = ask(client.clone(), LIST, after(&question, &cursor)).await?;
        if page.rows.is_empty() {
            break;
        }
        let rows = std::mem::take(&mut whole.rows);
        whole = Page { rows: rows.into_iter().chain(page.rows).collect(), ..page };
    }
    Ok(whole)
}

fn after(question: &Value, cursor: &str) -> Value {
    let mut question = question.clone();
    question["cursor"] = json!(cursor);
    question
}

/// Has the core read the file, first as one of the app that is open, and then as one of the other kind.
async fn read_file(client: Arc<Client>, open: Source, path: String) -> Result<(Source, Row), ClientError> {
    #[derive(Deserialize)]
    struct Registered {
        row: Row,
    }
    let read = async |source: Source| {
        let params = json!({ "source": source.id(), "path": path });
        ask::<Registered>(client.clone(), REGISTER, params).await.map(|registered| (source, registered.row))
    };
    match read(open).await {
        Err(error) if code(&error).is_some() => read(open.other()).await.map_err(|_| error),
        answer => answer,
    }
}

/// Starts the import of `selection`. A list that the core has forgotten meanwhile is read again, and the same is chosen in it.
async fn start(client: Arc<Client>, mut selection: Value, question: Value) -> Result<Job, ClientError> {
    let request = new_op_id();
    let begin = async |selection: &Value| ask::<Job>(client.clone(), START, json!({ "requestId": request, "selection": selection })).await;
    match begin(&selection).await {
        Err(error) if has_expired(&error) => {
            let page: Page = ask(client.clone(), LIST, question).await?;
            selection["viewId"] = json!(page.view_id);
            begin(&selection).await
        }
        answer => answer,
    }
}

/// One app, with what the core has found of it.
struct Tab {
    listing: Listing,
    scroll: UniformListScrollHandle,
    /// The list on its way from its beginning, or its next rows.
    reading: Option<Task<()>>,
    /// The rows that are shown answer what was looked for before.
    waits: bool,
    /// Reads the list again when its time has come.
    again: Option<Task<()>>,
    /// Why there is no list, in the words of whoever says it.
    failed: Option<SharedString>,
    /// The file that stands first in the list.
    file: Option<String>,
    /// Up to which row it was drawn last.
    drawn_to: usize,
}

impl Tab {
    fn new(source: Source) -> Self {
        let scroll = UniformListScrollHandle::new();
        Tab { listing: Listing::new(source), scroll, reading: None, waits: false, again: None, failed: None, file: None, drawn_to: 0 }
    }

    /// Whether it has something to show; `None` while that is not known.
    fn has_some(&self) -> Option<bool> {
        match self.listing.page() {
            _ if !self.listing.rows().is_empty() => Some(true),
            Some(page) => page.complete.then_some(false),
            None => self.failed.is_some().then_some(false),
        }
    }
}

/// The tab to begin with: the first that has something, once it is known that those before it have nothing.
fn first(has_some: impl IntoIterator<Item = Option<bool>>) -> Option<usize> {
    for (at, has) in has_some.into_iter().enumerate() {
        match has {
            None => return None,
            Some(true) => return Some(at),
            Some(false) => {}
        }
    }
    Some(0)
}

/// A project to choose; `None` is all of them.
#[derive(Clone, PartialEq)]
struct Place(Option<String>, SharedString);

impl SelectItem for Place {
    type Value = Option<String>;

    fn title(&self) -> SharedString {
        self.1.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.0
    }
}

/// The list of them, with what it has in it.
struct Projects {
    places: Vec<Place>,
    list: Entity<SelectState<Vec<Place>>>,
    _subscription: Subscription,
}

pub struct ImportTalks {
    core: Option<Core>,
    /// Why the core cannot be asked.
    away: Option<SharedString>,
    imports: Entity<Imports>,
    /// The import that was seen last, and whether it went on.
    stood: Option<(String, bool)>,
    tabs: Vec<Tab>,
    open: usize,
    /// The first tab was found, or the person has gone to another.
    is_settled: bool,
    field: Entity<SearchField>,
    typing: Option<Task<()>>,
    /// Made when the first app has more than one.
    projects: Option<Projects>,
    /// The core is asked to begin.
    starting: Option<Task<()>>,
    /// The core looks at a file.
    filing: Option<Task<()>>,
    /// The only conversation that comes: the person goes on with it once it is here.
    goes_on_with: Option<String>,
    /// That takes longer than a moment.
    takes_long: Option<Task<()>>,
    is_long: bool,
    trouble: Option<(SharedString, Option<SharedString>)>,
    focus: FocusHandle,
    /// Has the keys for the rows of the list, of which only those on the screen are there.
    rows_focus: FocusHandle,
    /// Another part is on the screen: the button that was pressed has gone, and the keys go to the beginning.
    refocus: bool,
    /// The end of the import was on the screen.
    end_was_seen: bool,
    _subscriptions: [Subscription; 4],
}

/// Shows the dialog in this window.
pub fn open(window: &mut Window, cx: &mut App) {
    // Whoever asks for it may be the window's own view.
    window.defer(cx, |window, cx| {
        let Some(shell) = Shell::of(window, cx) else { return };
        let view = cx.new(|cx| ImportTalks::new(&shell, window, cx));
        let (title, shown) = (t(cx, TITLE), view.clone());
        window.open_dialog(cx, move |dialog, _, cx| {
            let foot = shown.update(cx, |view, cx| view.foot(cx));
            // Enter presses what has the focus. The dialog would close by it.
            dialog.title(title.clone()).w(px(720.)).child(shown.clone()).footer(foot).on_ok(|_, _, cx| {
                cx.propagate();
                false
            })
        });
        view.update(cx, |view, cx| match view.shown(cx) {
            None => view.field.clone().update(cx, |field, cx| field.take_keys(window, cx)),
            // There is no field beside an import.
            Some(_) => view.refocus = true,
        });
    });
}

impl ImportTalks {
    fn new(shell: &Entity<Shell>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let words = t(cx, "Search conversations");
        let field = cx.new(|cx| SearchField::new(words, window, cx));
        let typing = cx.subscribe_in(&field, window, |this, field, event: &FieldEvent, window, cx| match event {
            FieldEvent::Typed => {
                this.typing = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(TYPED).await;
                    let _ = this.update(cx, |this, cx| this.look(cx));
                }));
            }
            FieldEvent::Enter { .. } => this.look(cx),
            FieldEvent::Escape if field.read(cx).text().is_empty() => window.close_dialog(cx),
            FieldEvent::Escape => field.update(cx, |field, cx| field.set_text("", window, cx)),
            FieldEvent::Move(by) if *by > 0 && !this.tab().listing.rows().is_empty() => window.focus(&this.rows_focus, cx),
            FieldEvent::Move(_) => {}
        });
        let link = cx.observe_in(shell, window, |this, shell, _, cx| {
            let away = shell.read(cx).blocked_reason(cx);
            if this.away != away {
                this.link(away, shell.read(cx).core(), cx);
            }
        });
        let imports = Imports::shared(cx);
        let follows = cx.observe_in(&imports, window, |this, _, window, cx| this.follow(window, cx));
        imports.update(cx, |imports, cx| imports.dialog_opens(cx));
        let closes = cx.on_release(|this, cx| {
            let seen = this.end_was_seen;
            this.imports.update(cx, |imports, cx| {
                if seen {
                    imports.is_seen(cx);
                }
                imports.dialog_closes(cx);
            });
        });
        let stood = imports.read(cx).job().map(|job| (job.job_id.clone(), job.goes_on()));
        let mut view = ImportTalks {
            core: None,
            away: None,
            imports,
            stood,
            tabs: Source::HERE.iter().map(|source| Tab::new(*source)).collect(),
            open: 0,
            is_settled: false,
            field,
            typing: None,
            projects: None,
            starting: None,
            filing: None,
            goes_on_with: None,
            takes_long: None,
            is_long: false,
            trouble: None,
            focus: cx.focus_handle(),
            rows_focus: cx.focus_handle().tab_stop(true),
            refocus: false,
            end_was_seen: false,
            _subscriptions: [typing, link, follows, closes],
        };
        let (away, core) = (shell.read(cx).blocked_reason(cx), shell.read(cx).core());
        view.link(away, core, cx);
        view
    }

    fn tab(&self) -> &Tab {
        &self.tabs[self.open]
    }

    /// Takes the connection that there is. What was read over an earlier one is read again.
    fn link(&mut self, away: Option<SharedString>, core: Option<Core>, cx: &mut Context<Self>) {
        self.core = core.filter(|_| away.is_none());
        self.away = away;
        if self.core.is_some() {
            self.read_all(cx);
        }
        cx.notify();
    }

    /// Nothing can be chosen while an import begins or goes on.
    fn is_free(&self) -> bool {
        self.core.is_some() && self.starting.is_none() && !self.stood.as_ref().is_some_and(|(_, goes_on)| *goes_on)
    }

    // ── the lists ──

    fn read_all(&mut self, cx: &mut Context<Self>) {
        for at in 0..self.tabs.len() {
            self.read(at, self.tabs[at].listing.held(), cx);
        }
    }

    /// Reads a list from its beginning.
    fn read(&mut self, at: usize, least: usize, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let tab = &mut self.tabs[at];
        let asked = core.spawn_while_wanted(read_rows(core.client.clone(), tab.listing.question(), least));
        tab.again = None;
        tab.reading = Some(cx.spawn(async move |this, cx| {
            let Some(answer) = asked.await else { return };
            let _ = this.update(cx, |this, cx| this.has_read(at, answer, cx));
        }));
        cx.notify();
    }

    fn has_read(&mut self, at: usize, answer: Result<Page, ClientError>, cx: &mut Context<Self>) {
        let tab = &mut self.tabs[at];
        tab.reading = None;
        match answer {
            Ok(page) => {
                let wait = if page.complete { KEEPS } else { LOOKS };
                tab.listing.renew(page);
                tab.failed = None;
                if std::mem::take(&mut tab.waits) {
                    tab.scroll.scroll_to_item(0, ScrollStrategy::Top);
                }
                tab.again = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(wait).await;
                    let _ = this.update(cx, |this, cx| this.read_in_time(at, wait == KEEPS, cx));
                }));
            }
            Err(error) => self.has_failed(at, &error, cx),
        }
        if !self.is_settled
            && let Some(first) = first(self.tabs.iter().map(Tab::has_some))
        {
            (self.open, self.is_settled) = (first, true);
        }
        self.read_on(at, cx);
        cx.notify();
    }

    fn has_failed(&mut self, at: usize, error: &ClientError, cx: &mut Context<Self>) {
        log::warn!("{LIST}: {error}");
        let why = code(error).map_or_else(|| error_text(error).into(), |code| t(cx, words(code)));
        self.tabs[at].failed = Some(why);
    }

    /// The core is still looking at the files, or would forget the list, and with it the file that was chosen.
    fn read_in_time(&mut self, at: usize, would_forget: bool, cx: &mut Context<Self>) {
        let tab = &self.tabs[at];
        if let (true, Some(core), Some(path)) = (would_forget, &self.core, &tab.file) {
            drop(core.spawn(read_file(core.client.clone(), tab.listing.source, path.clone())));
        }
        self.read(at, tab.listing.held(), cx);
    }

    /// Reads the next rows when there are too few below those on the screen.
    fn read_on(&mut self, at: usize, cx: &mut Context<Self>) {
        let (Some(core), tab) = (self.core.clone(), &mut self.tabs[at]) else { return };
        let Some(cursor) = tab.listing.wants(tab.drawn_to).filter(|_| tab.reading.is_none() && tab.failed.is_none()) else { return };
        let asked = core.spawn_while_wanted(ask::<Page>(core.client.clone(), LIST, after(&tab.listing.question(), cursor)));
        tab.reading = Some(cx.spawn(async move |this, cx| {
            let Some(answer) = asked.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.tabs[at].reading = None;
                match answer {
                    Ok(page) => {
                        this.tabs[at].listing.add(page);
                        this.read_on(at, cx);
                    }
                    Err(error) if has_expired(&error) => this.read(at, this.tabs[at].listing.held() + PAGE, cx),
                    Err(error) => this.has_failed(at, &error, cx),
                }
                cx.notify();
            });
        }));
    }

    /// Looks for what is typed now, in the project that is chosen.
    fn look(&mut self, cx: &mut Context<Self>) {
        self.typing = None;
        let project = self.tab().listing.project.clone();
        self.look_in(project, cx);
    }

    fn look_in(&mut self, project: Option<String>, cx: &mut Context<Self>) {
        let (at, query) = (self.open, self.field.read(cx).text().trim().to_owned());
        let tab = &mut self.tabs[at];
        if tab.listing.look_for(query, project) {
            (tab.waits, tab.failed) = (true, None);
            self.read(at, PAGE, cx);
        }
    }

    fn turn(&mut self, at: usize, cx: &mut Context<Self>) {
        if at < self.tabs.len() {
            (self.open, self.is_settled, self.trouble) = (at, true, None);
            self.look(cx);
            cx.notify();
        }
    }

    fn try_again(&mut self, cx: &mut Context<Self>) {
        self.tabs[self.open].failed = None;
        self.read(self.open, self.tab().listing.held(), cx);
    }

    /// The choice of a project for the tab that is open; none where there is only one.
    fn projects(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<SelectState<Vec<Place>>>> {
        let listing = &self.tabs[self.open].listing;
        if listing.projects.len() < 2 {
            return None;
        }
        let all = Place(None, t(cx, "All projects"));
        let each = listing.projects.iter().zip(names(&listing.projects)).map(|(folder, name)| Place(Some(folder.clone()), name.into()));
        let (places, chosen) = (std::iter::once(all).chain(each).collect::<Vec<_>>(), listing.project.clone());
        let projects = self.projects.get_or_insert_with(|| {
            let list = cx.new(|cx| SelectState::new(places.clone(), None, window, cx));
            let _subscription = cx.subscribe(&list, |this, _, event: &SelectEvent<Vec<Place>>, cx| {
                if let SelectEvent::Confirm(Some(project)) = event {
                    this.look_in(project.clone(), cx);
                }
            });
            Projects { places: places.clone(), list, _subscription }
        });
        projects.list.update(cx, |list, cx| {
            if projects.places != places {
                list.set_items(places.clone(), window, cx);
                list.set_selected_value(&chosen, window, cx);
            } else if list.selected_value() != Some(&chosen) {
                list.set_selected_value(&chosen, window, cx);
            }
        });
        projects.places = places;
        Some(projects.list.clone())
    }

    // ── a file ──

    /// Asks for a file with the system's dialog.
    fn pick_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
        self.trouble = None;
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            let _ = this.update_in(cx, |this, window, cx| match picked {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.first() {
                        this.take_file(path.display().to_string(), window, cx);
                    }
                }
                // A Linux session without a file dialog.
                Ok(Err(error)) => {
                    log::warn!("picking a file failed: {error}");
                    this.trouble = Some((t(cx, NO_FILES), Some(error.to_string().into())));
                    cx.notify();
                }
                _ => {}
            });
        })
        .detach();
        cx.notify();
    }

    /// Puts the conversation of a file before the others, in the list of the app that has written it.
    fn take_file(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone().filter(|_| self.is_free()) else { return };
        let reading = core.spawn_while_wanted(read_file(core.client.clone(), self.tab().listing.source, path.clone()));
        self.filing = Some(cx.spawn_in(window, async move |this, cx| {
            let Some(answer) = reading.await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                this.filing = None;
                match answer {
                    Ok((source, row)) => {
                        let at = this.tabs.iter().position(|tab| tab.listing.source == source).unwrap_or(this.open);
                        let tab = &mut this.tabs[at];
                        tab.listing.put_first(row);
                        tab.file = Some(path);
                        tab.scroll.scroll_to_item(0, ScrollStrategy::Top);
                        (this.open, this.is_settled) = (at, true);
                        window.focus(&this.rows_focus, cx);
                    }
                    Err(error) => {
                        log::warn!("{REGISTER}: {error}");
                        this.fail(words(code(&error).unwrap_or_default()), &error, cx);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn fail(&mut self, what: &str, error: &ClientError, cx: &App) {
        // What the importer says with a word of its own has a sentence here, and there is nothing to add to it.
        let detail = code(error).is_none().then(|| error_text(error).into());
        self.trouble = Some((t(cx, what), detail));
    }

    // ── the import ──

    fn import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let listing = &self.tab().listing;
        let (Some(core), Some(selection)) = (self.core.clone().filter(|_| self.is_free() && !self.tab().waits), listing.selection()) else { return };
        let (single, question) = (listing.single().map(|row| row.id.clone()), listing.question());
        // It goes on when nobody waits for the answer any more: the import is the program's.
        let starting = core.spawn(start(core.client.clone(), selection, question));
        self.trouble = None;
        self.starting = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = starting.await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.starting = None;
                match answer {
                    Some(Ok(job)) => {
                        this.is_long = false;
                        this.takes_long = single.is_some().then(|| {
                            cx.spawn(async move |this, cx| {
                                cx.background_executor().timer(AT_ONCE).await;
                                let _ = this.update(cx, |this, cx| {
                                    (this.is_long, this.refocus) = (true, this.goes_on_with.is_some());
                                    cx.notify();
                                });
                            })
                        });
                        this.goes_on_with = single;
                        this.imports.update(cx, |imports, cx| imports.begins(job, cx));
                    }
                    Some(Err(error)) => {
                        log::warn!("{START}: {error}");
                        this.fail(code(&error).map_or(NOT_STARTED, words), &error, cx);
                    }
                    None => {}
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// The import stands otherwise now, here or in another window.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let job = self.imports.read(cx).job();
        let stands = job.map(|job| (job.job_id.clone(), job.goes_on()));
        if self.stood == stands {
            return;
        }
        let (ended, went) = (matches!(stands, Some((_, false))), stands.is_none());
        let came: Vec<(String, String)> = job.filter(|_| ended).into_iter().flat_map(Job::came).map(|(id, session)| (id.into(), session.into())).collect();
        (self.stood, self.refocus) = (stands, true);
        if ended {
            for tab in &mut self.tabs {
                tab.listing.have_come(came.iter().map(|(id, session)| (id.as_str(), session.as_str())));
            }
            let candidate = self.goes_on_with.take();
            if let Some((_, session)) = candidate.and_then(|candidate| came.into_iter().find(|(id, _)| *id == candidate)) {
                self.go_to(session, window, cx);
            }
        } else if went {
            // Its end was seen in another window. What has come is not in the lists any more.
            self.read_all(cx);
        }
    }

    /// Opens a conversation that is here, in the place of the dialog.
    fn go_to(&mut self, session: String, window: &mut Window, cx: &mut Context<Self>) {
        self.imports.update(cx, |imports, cx| imports.is_seen(cx));
        window.close_dialog(cx);
        shell::open_session(session, window, cx);
    }

    fn show_sessions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.close_dialog(cx);
        shell::show_sessions(window, cx);
    }

    fn show_providers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.close_dialog(cx);
        shell::show_providers(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{FROM_OTHER_APPS, NO_FILES, NOT_STARTED, TITLE, UNREAD, first};
    use crate::strings::tests::untranslated;

    #[test]
    fn the_first_app_that_has_something_is_open() {
        assert_eq!(first([Some(true), None]), Some(0));
        assert_eq!(first([Some(false), Some(true)]), Some(1));
        assert_eq!(first([None, Some(true)]), None, "the one before it may still have something");
        assert_eq!(first([Some(false), Some(false)]), Some(0));
    }

    #[test]
    fn the_words_kept_in_tables_are_in_the_catalogs() {
        assert_eq!(untranslated([FROM_OTHER_APPS, TITLE, UNREAD, NOT_STARTED, NO_FILES]), [""; 0]);
    }
}
