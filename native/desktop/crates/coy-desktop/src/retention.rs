//! Settings, General, Sessions (session-retention-settings.tsx, ADR 0020): after how many days a session that nobody uses goes
//! to the archive, after how many an archived one is deleted, and whether its copies of files go with it. The core does all
//! three, while nobody uses the computer (`idle.rs`), and none of them until the person chooses days here.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, WindowExt, v_flex};
use gpui_kit::*;
use mixdog_app_server_client::engine::Client;
use mixdog_app_server_client::{CallOptions, ClientError, ConnectionStatus, ProtocolClient};
use mixdog_protocol::config::keys;
use serde_json::{Value, json};

use crate::account::error_text;
use crate::connection::Core;
use crate::idle;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets;

/// The part of the core's configuration that holds the three.
pub const SECTION: &str = keys::DESKTOP;

/// How long until a system that did not say how long nobody has used it is asked again.
const ASK_AGAIN: Duration = Duration::from_secs(60);

/// The choices, as the core has them (`SESSION_AUTO_ARCHIVE_DAY_CHOICES`, `SESSION_AUTO_DELETE_DAY_CHOICES`); it refuses others.
const ARCHIVE_AFTER: [i64; 6] = [0, 1, 7, 14, 30, 90];
const DELETE_AFTER: [i64; 4] = [0, 7, 30, 90];

const ARCHIVE: &str = "Auto-archive inactive sessions";
const DELETE: &str = "Delete archived sessions after";

fn label(days: i64) -> &'static str {
    match days {
        0 => "Never",
        1 => "1 day",
        7 => "7 days",
        14 => "14 days",
        30 => "30 days",
        _ => "90 days",
    }
}

#[derive(Clone)]
struct Days {
    days: i64,
    label: SharedString,
}

impl SelectItem for Days {
    type Value = i64;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.days
    }
}

type List = Entity<SelectState<Vec<Days>>>;

/// What the core keeps to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Kept {
    /// Days, 0 for never. `None` for a stored value that is none of the choices: the core then archives and deletes nothing.
    archive: Option<i64>,
    delete: Option<i64>,
    copies: bool,
}

impl Kept {
    /// From the stored values by their path. One that is missing has its default.
    fn read(stored: &Value) -> Self {
        let days = |path: &str, choices: &[i64]| match stored.get(path) {
            None => Some(0),
            Some(days) => days.as_i64().filter(|days| choices.contains(days)),
        };
        Kept {
            archive: days(keys::DESKTOP_SESSION_AUTO_ARCHIVE_DAYS, &ARCHIVE_AFTER),
            delete: days(keys::DESKTOP_SESSION_AUTO_DELETE_DAYS, &DELETE_AFTER),
            copies: stored.get(keys::DESKTOP_SESSION_AUTO_DELETE_CHECKPOINTS).is_none_or(|copies| *copies == true),
        }
    }

    fn deletes(self) -> bool {
        self.delete.is_some_and(|days| days > 0)
    }
}

impl Core {
    /// `config/read` of the three. The configuration's section would do, but where it is too long for the app feed it looks like
    /// one that holds nothing, and a page that says "never" while the core deletes is the one mistake this page must not make.
    async fn kept_sessions(client: Arc<Client>) -> Result<Kept, ClientError> {
        let paths = [keys::DESKTOP_SESSION_AUTO_ARCHIVE_DAYS, keys::DESKTOP_SESSION_AUTO_DELETE_DAYS, keys::DESKTOP_SESSION_AUTO_DELETE_CHECKPOINTS];
        let answer = client.call_raw("config/read", json!({ "keys": paths }), CallOptions::default()).await?;
        Ok(Kept::read(&answer["config"]))
    }
}

pub struct SessionsGroup {
    core: Option<Core>,
    /// `None` until it was read.
    kept: Option<Kept>,
    archive: List,
    delete: List,
    /// What was chosen and is not saved yet. One is saved after the other: "never" must not be overtaken by the days before it.
    waiting: VecDeque<(&'static str, Value)>,
    /// Whether this system says how long nobody has used it; `None` until it was asked.
    idle_known: Option<bool>,
    /// What went wrong, and the core's words for it.
    error: Option<(&'static str, SharedString)>,
    /// What runs for the group. A new read or question takes the place of the old one, and another core ends them all.
    saving: Option<Task<()>>,
    reading: Option<Task<()>>,
    asking: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

impl SessionsGroup {
    pub fn new(core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut list = |choices: &[i64], cx: &mut Context<Self>| {
            let items = choices.iter().map(|days| Days { days: *days, label: t(cx, label(*days)) }).collect();
            cx.new(|cx| SelectState::new(items, None, window, cx))
        };
        let (archive, delete) = (list(&ARCHIVE_AFTER, cx), list(&DELETE_AFTER, cx));
        let subscriptions = [
            cx.subscribe(&archive, |this, _, event: &SelectEvent<Vec<Days>>, cx| {
                if let SelectEvent::Confirm(Some(days)) = event {
                    this.archive_after(*days, cx);
                }
            }),
            cx.subscribe_in(&delete, window, |this, _, event: &SelectEvent<Vec<Days>>, window, cx| {
                if let SelectEvent::Confirm(Some(days)) = event {
                    this.choose_delete_after(*days, window, cx);
                }
            }),
        ];
        let mut group = SessionsGroup {
            core: None,
            kept: None,
            archive,
            delete,
            waiting: VecDeque::new(),
            idle_known: None,
            error: None,
            saving: None,
            reading: None,
            asking: None,
            _subscriptions: subscriptions,
        };
        group.set_core(core, cx);
        group
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        self.core = core;
        (self.kept, self.saving, self.reading, self.asking) = (None, None, None, None);
        self.waiting.clear();
        self.read(cx);
        self.ask_system(cx);
        cx.notify();
    }

    /// Reads the three anew. While a choice is being saved it waits for the read that follows.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.as_ref().filter(|_| self.waiting.is_empty()) else { return };
        let asked = core.spawn(Core::kept_sessions(core.client.clone()));
        self.reading = Some(cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |group, cx| {
                match answer {
                    Some(Ok(kept)) => group.kept = Some(kept),
                    Some(Err(error)) => {
                        log::warn!("reading how long sessions are kept failed: {error}");
                        group.kept = None;
                        group.error = Some(("Couldn't load settings.", error_text(&error).into()));
                    }
                    None => {}
                }
                cx.notify();
            });
        }));
    }

    /// Asks whether this system says how long nobody has used it, again and again until it does: one question may have come at a
    /// bad moment, and the core asks anew each time.
    fn ask_system(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        self.asking = Some(cx.spawn(async move |this, cx| {
            loop {
                let Some(idle) = core.spawn(idle::seconds()).await else { return };
                let told = this.update(cx, |group, cx| {
                    group.idle_known = Some(idle.is_some());
                    cx.notify();
                });
                if told.is_err() || idle.is_some() {
                    return;
                }
                cx.background_executor().timer(ASK_AGAIN).await;
            }
        }));
    }

    /// What holds, when it can be changed now.
    fn open(&self) -> Option<Kept> {
        let ready = self.core.as_ref().is_some_and(|core| matches!(core.client.status(), ConnectionStatus::Ready { .. }));
        self.kept.filter(|_| ready)
    }

    /// Shows `kept` at once and saves the one of the three that is new in it.
    fn change(&mut self, kept: Kept, path: &'static str, value: Value, cx: &mut Context<Self>) {
        self.kept = Some(kept);
        self.reading = None;
        self.error = None;
        self.waiting.push_back((path, value));
        if self.waiting.len() == 1 {
            self.save_next(cx);
        }
        cx.notify();
    }

    fn save_next(&mut self, cx: &mut Context<Self>) {
        let (Some(core), Some((path, value))) = (&self.core, self.waiting.front().cloned()) else { return };
        let writing = core.spawn(Core::write_config(core.client.clone(), path, value));
        self.saving = Some(cx.spawn(async move |this, cx| {
            let answer = writing.await;
            let _ = this.update(cx, |group, cx| {
                if let Some(Err(error)) = answer {
                    log::warn!("writing {path} failed: {error}");
                    group.error = Some(("The setting could not be saved.", error_text(&error).into()));
                }
                group.waiting.pop_front();
                if group.waiting.is_empty() {
                    // As it holds now, which is as before when that failed.
                    group.read(cx);
                } else {
                    group.save_next(cx);
                }
                cx.notify();
            });
        }));
    }

    fn archive_after(&mut self, days: i64, cx: &mut Context<Self>) {
        cx.notify();
        if let Some(kept) = self.open().filter(|kept| kept.archive != Some(days)) {
            self.change(Kept { archive: Some(days), ..kept }, keys::DESKTOP_SESSION_AUTO_ARCHIVE_DAYS, json!(days), cx);
        }
    }

    fn delete_after(&mut self, days: i64, cx: &mut Context<Self>) {
        cx.notify();
        if let Some(kept) = self.open().filter(|kept| kept.delete != Some(days)) {
            self.change(Kept { delete: Some(days), ..kept }, keys::DESKTOP_SESSION_AUTO_DELETE_DAYS, json!(days), cx);
        }
    }

    /// Deleting is turned on once the person has read what it does. Until then the list goes back to what holds.
    fn choose_delete_after(&mut self, days: i64, window: &mut Window, cx: &mut Context<Self>) {
        if days == 0 || self.open().is_none_or(Kept::deletes) {
            return self.delete_after(days, cx);
        }
        cx.notify();
        let title = t(cx, "Delete archived sessions automatically?");
        let about = t_with(
            cx,
            "A session is deleted for good {{days}} days after it was archived. Those archived longer ago are deleted the next time nobody uses the computer. This cannot be undone.",
            &[("days", coy_i18n::Arg::Int(days))],
        );
        let (ok, cancel) = (t(cx, "Turn on"), t(cx, "Cancel"));
        let group = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let group = group.clone();
            alert
                .confirm()
                .title(title.clone())
                .description(about.clone())
                .ok_text(ok.clone())
                .ok_variant(ButtonVariant::Danger)
                .cancel_text(cancel.clone())
                .on_ok(move |_, _, cx| {
                    let _ = group.update(cx, |group, cx| group.delete_after(days, cx));
                    true
                })
        });
    }
}

impl Render for SessionsGroup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let open = self.open().is_some();
        let (archive, delete) = self.kept.map_or((None, None), |kept| (kept.archive, kept.delete));
        // A list keeps what was chosen in it, also when that was taken back or could not be saved: it shows what holds.
        for (list, kept) in [(&self.archive, archive), (&self.delete, delete)] {
            if list.read(cx).selected_value().copied() != kept {
                list.update(cx, |list, cx| match &kept {
                    Some(days) => list.set_selected_value(days, window, cx),
                    None => list.set_selected_index(None, window, cx),
                });
            }
        }
        let empty = if open { t(cx, "Select…") } else { SharedString::default() };
        let list = |state: &List, name: &'static str, cx: &App| {
            let select = Select::new(state).id(name).accessibility_label(t(cx, name)).placeholder(empty.clone()).disabled(!open);
            div().w(px(130.)).child(select)
        };
        let deletes = self.kept.is_some_and(Kept::deletes);
        let copies = self.kept.is_some_and(|kept| kept.copies);
        let copies = Switch::new("delete-copies").checked(copies).disabled(!open || !deletes).on_click(cx.listener(|this, on: &bool, _, cx| {
            if let Some(kept) = this.open() {
                this.change(Kept { copies: *on, ..kept }, keys::DESKTOP_SESSION_AUTO_DELETE_CHECKPOINTS, json!(on), cx);
            }
        }));
        let about_copies = if deletes {
            t(cx, "Coy copies files before it changes them, so that a change can be undone. Copies that another session needs stay.")
        } else {
            t(cx, "Set a deletion period for archived sessions to enable cleanup.")
        };
        let rows = vec![
            widgets::setting(
                t(cx, ARCHIVE),
                Some(t(cx, "Moves idle sessions to the archive; restore anytime.")),
                list(&self.archive, ARCHIVE, cx),
                false,
                &app,
            ),
            widgets::setting(
                t(cx, DELETE),
                Some(t(cx, "Counted from the day a session was archived, even if you turn this on later. Deleted sessions cannot be restored.")),
                list(&self.delete, DELETE, cx),
                false,
                &app,
            ),
            widgets::setting(t(cx, "Delete their copies of changed files too"), Some(about_copies), copies, true, &app),
        ];
        let when = if self.idle_known == Some(false) {
            t(cx, "This system does not tell Coy whether anybody is using the computer, so Coy archives and deletes nothing by itself.")
        } else {
            t(cx, "Coy archives and deletes only after nobody has used the computer for 15 minutes.")
        };
        v_flex()
            .w_full()
            .gap(px(12.))
            .children(self.error.clone().map(|(what, detail)| widgets::error_notice(t(cx, what), Some(detail), &app)))
            .child(widgets::group(t(cx, "Sessions"), None, rows, &app))
            .child(
                v_flex()
                    .px(px(4.))
                    .gap(px(4.))
                    .child(widgets::muted(when, &app))
                    .child(widgets::muted(t(cx, "Sessions that are open or still working are left alone."), &app)),
            )
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use serde_json::json;

    use super::{ARCHIVE, ARCHIVE_AFTER, DELETE, DELETE_AFTER, Kept, label};

    #[test]
    fn nothing_is_archived_or_deleted_until_the_person_chooses() {
        let kept = Kept::read(&json!({}));
        assert_eq!(kept, Kept { archive: Some(0), delete: Some(0), copies: true });
        assert!(!kept.deletes());
        let chosen = json!({ "desktop.sessionAutoArchiveDays": 14, "desktop.sessionAutoDeleteDays": 90, "desktop.sessionAutoDeleteCheckpoints": false });
        let chosen = Kept::read(&chosen);
        assert_eq!(chosen, Kept { archive: Some(14), delete: Some(90), copies: false });
        assert!(chosen.deletes());
    }

    #[test]
    fn a_value_that_the_core_does_not_take_is_shown_as_no_choice() {
        let other = json!({ "desktop.sessionAutoArchiveDays": 13, "desktop.sessionAutoDeleteDays": "30", "desktop.sessionAutoDeleteCheckpoints": "yes" });
        let kept = Kept::read(&other);
        assert_eq!(kept, Kept { archive: None, delete: None, copies: false });
        assert!(!kept.deletes());
    }

    #[test]
    fn the_choices_are_named_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        let named: Vec<&str> = ARCHIVE_AFTER.map(label).into();
        assert_eq!(named, ["Never", "1 day", "7 days", "14 days", "30 days", "90 days"]);
        for text in named.into_iter().chain(DELETE_AFTER.map(label)).chain([ARCHIVE, DELETE, "Couldn't load settings.", "The setting could not be saved."]) {
            assert_ne!(ko.t(text), text);
        }
    }
}
