//! Automations: tasks that begin by themselves at a time. The page lists them, says when each runs next and how the last run ended, and has the
//! form to write one. The core runs them (`mixdog-services`, `scheduler`), only while it runs itself: without a Coy that is open or waits in the tray it
//! ends after a few seconds, whatever is due.

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use coy_i18n::Arg;
use coy_presentation::Row as Item;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::*;
use mixdog_app_server_client::ClientError;

use crate::account::error_text;
use crate::composer::RouteLabel;
use crate::confirm::{Question, ask};
use crate::connection::Core;
use crate::model_picker::{Models, Names};
use crate::notices;
use crate::prefs::Prefs;
use crate::project::Place;
use crate::strings::{I18n, t, t_with};

mod calls;
// The core's own source, so that the times that the page tells are the core's.
#[allow(dead_code, clippy::unwrap_used, clippy::items_after_test_module, reason = "the core's file, of which the app needs a part")]
#[path = "../../../../core/crates/mixdog-services/src/scheduler/cron.rs"]
mod cron;
mod draw;
mod editor;
pub mod row;
pub mod when;
#[allow(dead_code, reason = "the core's file, of which the app needs a part")]
#[path = "../../../../core/crates/mixdog-services/src/scheduler/zone.rs"]
mod zone;

use editor::Editor;
use row::{Now, Row, Stands, await_next};

/// While the page is seen the list is read again after so long: the core says nothing when a time has come.
const AGAIN: Duration = Duration::from_secs(30);
/// The core notes how a run ended a moment after it says so of the session, and when one runs next a moment after it has answered that it is
/// saved.
const SETTLES: Duration = Duration::from_millis(900);
/// How often it is asked again for a time that it has not noted. A line that never comes due gets none.
const TRIES: usize = 3;

pub enum AutomationsEvent {
    /// Shows the session with the runs of an automation.
    Open(String),
    /// The list of the models was opened.
    ReadModels,
    /// Shows the page on which providers are connected.
    Providers,
}

/// What the window knows that the form offers.
#[derive(Clone, Default)]
pub struct Offers {
    pub models: Models,
    pub names: Names,
    /// What a new task starts on.
    pub route: Option<RouteLabel>,
    pub place: Option<Place>,
    pub recent: Rc<Vec<String>>,
}

pub struct AutomationsView {
    core: Option<Core>,
    /// `None` until the core has listed them.
    rows: Option<Vec<Row>>,
    /// What the sessions of the agents do now, as far as they do anything.
    sessions: HashMap<String, Now>,
    /// Why the last run of an automation failed, by its name, and when that was. The core's list does not have it.
    reasons: HashMap<String, (DateTime<Utc>, SharedString)>,
    /// What the core answered when it could not run one at once, where the session has nothing of that.
    refusals: HashMap<String, SharedString>,
    /// Those that were told to run, until the core has said how that ended.
    started: BTreeSet<String>,
    /// Those that are switched on or off, or deleted.
    changing: BTreeSet<String>,
    offers: Offers,
    editor: Option<Editor>,
    /// What went wrong, and the core's words for it.
    error: Option<(SharedString, Option<SharedString>)>,
    /// The page is on the screen.
    seen: bool,
    /// The lines that are on it stay where they are.
    settled: bool,
    scroll: ScrollHandle,
    focus: FocusHandle,
    reading: Option<Task<()>>,
}

impl EventEmitter<AutomationsEvent> for AutomationsView {}

impl AutomationsView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        AutomationsView {
            core: None,
            rows: None,
            sessions: HashMap::new(),
            reasons: HashMap::new(),
            refusals: HashMap::new(),
            started: BTreeSet::new(),
            changing: BTreeSet::new(),
            offers: Offers::default(),
            editor: None,
            error: None,
            seen: false,
            settled: false,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            reading: None,
        }
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        self.core = core;
        self.started.clear();
        self.changing.clear();
        if let Some(editor) = &mut self.editor {
            editor.connected(self.core.as_ref(), cx);
        }
        self.read_after(Duration::ZERO, cx);
        cx.notify();
    }

    /// The page comes on the screen.
    pub fn entered(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.seen, self.settled) = (true, false);
        let focus = self.focus.clone();
        window.defer(cx, move |window, cx| window.focus(&focus, cx));
        self.read_after(Duration::ZERO, cx);
        cx.notify();
    }

    pub fn left(&mut self) {
        self.seen = false;
    }

    pub fn offer(&mut self, offers: Offers, cx: &mut Context<Self>) {
        self.offers = offers;
        if let Some(editor) = &self.editor {
            editor.offer(&self.offers, self.core.as_ref(), cx);
        }
    }

    /// What the sessions of agents do now. The core's list does not say that a run goes on, and a run that has ended is noted there.
    pub fn set_sessions(&mut self, sessions: HashMap<String, Now>, cx: &mut Context<Self>) {
        if self.sessions != sessions {
            self.sessions = sessions;
            self.read_after(SETTLES, cx);
            cx.notify();
        }
    }

    /// The automation whose runs are in the session of `agent`.
    pub fn of_agent(&self, agent: &str) -> Option<&Row> {
        self.rows.iter().flatten().find(|row| row.agent == agent && row.is_own())
    }

    pub fn reread(&mut self, cx: &mut Context<Self>) {
        self.read_after(Duration::ZERO, cx);
    }

    /// How many need somebody to look at them.
    pub fn troubles(&self, cx: &App) -> usize {
        self.rows.iter().flatten().filter(|row| self.stands(row, cx).is_trouble()).count()
    }

    fn now(&self, row: &Row) -> Now {
        let now = self.sessions.get(&row.session()).copied().unwrap_or_default();
        if now == Now::Rests && self.started.contains(&row.name) { Now::Runs } else { now }
    }

    fn stands(&self, row: &Row, cx: &App) -> Stands {
        Stands::of(row, self.now(row), Prefs::get(cx).automations.get(&row.name).and_then(|awaited| awaited.missed))
    }

    /// Reads the list after `wait`, and again and again while it is seen.
    fn read_after(&mut self, wait: Duration, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else {
            self.reading = None;
            return;
        };
        self.reading = Some(cx.spawn(async move |this, cx| {
            let (mut wait, mut tries) = (wait, 0);
            loop {
                if !wait.is_zero() {
                    cx.background_executor().timer(wait).await;
                }
                let Some(read) = core.spawn(Core::automations(core.client.clone())).await else { break };
                let look = this.update(cx, |view, cx| (view.listed(read, cx), view.rows.iter().flatten().any(Row::is_unarmed)));
                let Ok((seen, unarmed)) = look else { break };
                tries += 1;
                wait = match unarmed && tries <= TRIES {
                    true => SETTLES,
                    false if seen => AGAIN,
                    false => break,
                };
            }
        }));
    }

    /// Takes the list over, and answers whether to look again.
    fn listed(&mut self, read: Result<Vec<Row>, ClientError>, cx: &mut Context<Self>) -> bool {
        match read {
            Ok(mut rows) => {
                if let Some(shown) = self.rows.as_ref().filter(|_| self.settled) {
                    Row::keep_order(&mut rows, shown);
                }
                self.settled = self.seen;
                let awaited = await_next(&Prefs::get(cx).automations, &rows, |row| self.now(row) != Now::Rests, Utc::now());
                if awaited != Prefs::get(cx).automations {
                    Prefs::update(cx, |prefs| prefs.automations = awaited);
                }
                self.reasons.retain(|name, (at, _)| rows.iter().any(|row| row.name == *name && row.failed.is_some_and(|failed| failed <= *at)));
                self.rows = Some(rows);
                self.read_reasons(cx);
            }
            Err(error) => {
                log::warn!("the automations: {error}");
                if self.rows.is_none() {
                    self.error = Some((t(cx, "The automations could not be loaded."), Some(error_text(&error).into())));
                }
            }
        }
        cx.notify();
        self.seen
    }

    /// Asks why those failed that say only that they did.
    fn read_reasons(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        for row in self.rows.iter().flatten() {
            let Some(failed) = row.failed.filter(|failed| Some(*failed) > row.ended && !self.reasons.contains_key(&row.name)) else { continue };
            let (name, asked) = (row.name.clone(), core.spawn(Core::failed_run(core.client.clone(), row.session(), failed.timestamp_millis())));
            cx.spawn(async move |this, cx| {
                let end = asked.await.flatten().and_then(|item| Item::read(&item));
                let Some(Item::TurnEnd { failure: Some(failure), .. }) = end else { return };
                let _ = this.update(cx, |view, cx| {
                    let mut why = notices::failure(&cx.global::<I18n>().0, &failure);
                    if !failure.details.is_empty() {
                        why = format!("{why}\n{}", failure.details);
                    }
                    view.reasons.insert(name, (failed, why.into()));
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn fail(&mut self, what: &str, error: &ClientError, cx: &mut Context<Self>) {
        log::warn!("the automations: {error}");
        self.error = Some((t(cx, what), Some(error_text(error).into())));
    }

    /// Makes a change to the automation `name`, during which its line takes no other.
    fn change(&mut self, name: String, what: &'static str, change: impl Future<Output = Result<(), ClientError>> + Send + 'static, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone().filter(|_| self.changing.insert(name.clone())) else { return };
        self.error = None;
        let changing = core.spawn(change);
        cx.spawn(async move |this, cx| {
            let answer = changing.await;
            let _ = this.update(cx, |view, cx| {
                view.changing.remove(&name);
                if let Some(Err(error)) = answer {
                    view.fail(what, &error, cx);
                }
                view.read_after(Duration::ZERO, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn switch(&mut self, name: &str, on: bool, cx: &mut Context<Self>) {
        let Some(client) = self.core.as_ref().map(|core| core.client.clone()) else { return };
        if let Some(row) = self.rows.iter_mut().flatten().find(|row| row.name == name) {
            // The core counts the failures anew.
            (row.on, row.failures) = (on, if on { 0 } else { row.failures });
        }
        let changing = Core::switch_automation(client, name.to_owned(), on);
        self.change(name.to_owned(), if on { "The automation could not be turned on." } else { "The automation could not be turned off." }, changing, cx);
    }

    fn run_now(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone().filter(|_| self.started.insert(name.to_owned())) else { return };
        self.error = None;
        self.refusals.remove(name);
        let (name, begun) = (name.to_owned(), Utc::now());
        let running = core.spawn(Core::run_automation(core.client.clone(), name.clone()));
        cx.spawn(async move |this, cx| {
            // It answers when the run has ended, which may take an hour.
            let answer = running.await;
            let listed = core.spawn(Core::automations(core.client.clone())).await;
            let _ = this.update(cx, |view, cx| {
                view.started.remove(&name);
                if let Some(Err(error)) = answer {
                    // A run that failed is told of in its line. Else it did not begin.
                    let failed = listed.iter().flatten().flatten().any(|row| row.name == name && row.failed.is_some_and(|failed| failed >= begun));
                    if failed {
                        view.refusals.insert(name, error_text(&error).into());
                    } else {
                        view.fail("The automation could not be run.", &error, cx);
                    }
                }
                view.read_after(Duration::ZERO, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Why the last run failed, as far as anybody says it.
    fn reason(&self, row: &Row) -> Option<SharedString> {
        self.reasons.get(&row.name).map(|(_, why)| why.clone()).or_else(|| self.refusals.get(&row.name).cloned())
    }

    fn ask_delete(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.rows.iter().flatten().find(|row| row.name == name).cloned() else { return };
        let about = if row.is_own() {
            "“{{name}}” is deleted. Its runs stay in the archive to read, and nobody can write there any more."
        } else {
            "“{{name}}” is deleted. The conversation in which it ran stays."
        };
        let about = t_with(cx, about, &[("name", Arg::Str(name))]);
        let view = cx.entity().downgrade();
        let question = Question { title: t(cx, "Delete automation"), about, confirm: t(cx, "Delete"), look: ButtonVariant::Danger };
        ask(question, window, cx, move |_, cx| {
            let _ = view.update(cx, |view, cx| {
                let Some(client) = view.core.as_ref().map(|core| core.client.clone()) else { return };
                view.editor = None;
                view.change(row.name.clone(), "The automation could not be deleted.", Core::delete_automation(client, row), cx);
            });
        });
    }

    /// Opens the form: for the automation `name`, or for a new one.
    pub fn edit(&mut self, name: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let row = name.and_then(|name| self.rows.iter().flatten().find(|row| row.name == name).cloned());
        if name.is_some() && row.is_none() {
            return;
        }
        self.error = None;
        self.scroll.set_offset(Point::default());
        let editor = Editor::new(row, &self.offers, self.core.as_ref(), window, cx);
        self.editor = Some(editor);
        cx.notify();
    }

    fn close_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor = None;
        self.error = None;
        self.scroll.set_offset(Point::default());
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let names: Vec<String> = self.rows.iter().flatten().map(|row| row.name.clone()).collect();
        let Some((draft, before)) = self.editor.as_mut().and_then(|editor| editor.draft(&names, cx)) else { return cx.notify() };
        self.error = None;
        let saving = core.spawn(Core::save_automation(core.client.clone(), draft, before));
        cx.spawn_in(window, async move |this, cx| {
            let answer = saving.await;
            let _ = this.update_in(cx, |view, window, cx| {
                if let Some(editor) = &mut view.editor {
                    editor.saving = false;
                }
                match answer {
                    Some(Ok(())) => view.close_editor(window, cx),
                    Some(Err(error)) => view.fail("The automation could not be saved.", &error, cx),
                    None => {}
                }
                view.read_after(Duration::ZERO, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
