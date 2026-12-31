//! Settings, Memory (docs/memory-cycles.md): what every new conversation knows from the beginning, for all projects and for each one. The
//! person writes, changes, moves and deletes it here. Agents do the same with their tool, so the page reads again whenever it changes.

use std::sync::Arc;

use coy_i18n::Arg;
use coy_presentation::settings::words as settings_words;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::input::{Escape, InputEvent, TextareaState};
use gpui_kit::component::select::{Select, SelectItem, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_protocol::v2::memory::{MemoryEntries, MemoryEntry, MemoryGroup, MemoryState};
use mixdog_app_server_client::engine::Client;
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClient};
use serde_json::{Value, json};

use crate::account::error_text;
use crate::connection::Core;
use crate::extensions::{line, title};
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};
use crate::workbench::side::small_button;

/// Somebody has changed a memory, or the database is there now.
pub const CHANGED: &str = "memory/entriesChanged";

const ALL_PROJECTS: &str = "All projects";
const ADD: &str = "Add memory";
const TEXT: &str = "Memory text";
const UNREAD: &str = "Couldn't load settings.";
const UNSAVED: &str = "The memory could not be saved.";
const NOT_DELETED: &str = "The memory could not be deleted.";
const TOO_LONG: &str = "A memory can have up to {{limit}} characters.";

/// Why the core has not done it, where the person can do something about it.
fn refusal(code: &str) -> Option<&'static str> {
    Some(match code {
        "memoryChanged" => "This memory has changed in the meantime.",
        "memoryExists" => "This memory is saved already.",
        "memoryTooLong" => TOO_LONG,
        "memoryOff" | "memoryStarting" => "Memory is temporarily unavailable.",
        _ => return None,
    })
}

/// What memory does before it can be read.
fn begins(step: Option<&str>) -> &'static str {
    match step {
        Some("MEMORY_RUNTIME_INSTALLING") => "Downloading the memory database for the first time. This can take a few minutes.",
        _ => "Starting memory…",
    }
}

/// Where a memory holds: in one project, or everywhere.
#[derive(Clone)]
struct Place {
    project: Option<String>,
    label: SharedString,
}

impl SelectItem for Place {
    type Value = Option<String>;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.project
    }
}

/// An entry, with the group and the revision that its number belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Kept {
    project: Option<String>,
    revision: String,
    entry: MemoryEntry,
}

impl Kept {
    /// The same entry as it is numbered now. `None` if it is gone or says something else.
    fn now(&self, held: &MemoryEntries) -> Option<Kept> {
        let group = held.groups.iter().find(|group| group.project == self.project)?;
        let entry = group.entries.iter().find(|entry| (&entry.text, &entry.topic) == (&self.entry.text, &self.entry.topic))?;
        Some(Kept { project: group.project.clone(), revision: group.revision.clone(), entry: entry.clone() })
    }
}

/// The memory that is being written: a new one, or one that is there.
struct Editor {
    of: Option<Kept>,
    text: Entity<TextareaState>,
    place: Entity<SelectState<Vec<Place>>>,
    _subscription: Subscription,
}

/// What a change means for the page once the core has made it.
enum After {
    Saved,
    Deleted(Kept),
    BroughtBack,
}

pub struct MemoryPanel {
    core: Option<Core>,
    held: Option<MemoryEntries>,
    editor: Option<Editor>,
    /// The one that was deleted last, to be brought back.
    gone: Option<Kept>,
    /// What went wrong, and the core's words for it.
    error: Option<(SharedString, Option<SharedString>)>,
    reading: Option<Task<()>>,
    changing: Option<Task<()>>,
    /// Something has changed since what is shown was read.
    stale: bool,
}

impl MemoryPanel {
    pub fn new(core: Option<Core>, cx: &mut Context<Self>) -> Self {
        let mut panel = MemoryPanel { core: None, held: None, editor: None, gone: None, error: None, reading: None, changing: None, stale: false };
        panel.set_core(core, cx);
        panel
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        self.core = core;
        (self.held, self.error, self.reading, self.changing) = (None, None, None, None);
        self.read(cx);
        cx.notify();
    }

    /// While a change of its own is on the way, it waits for that.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        self.stale = self.changing.is_some();
        let Some(core) = self.core.as_ref().filter(|_| !self.stale) else { return };
        let asked = core.spawn(call(core.client.clone(), "memory/readEntries", json!({})));
        self.reading = Some(cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |panel, cx| {
                match answer {
                    Some(Ok(held)) => {
                        panel.hold(held);
                        panel.error.take_if(|(what, _)| *what == t(cx, UNREAD));
                    }
                    Some(Err(error)) => {
                        log::warn!("reading the memories failed: {error}");
                        panel.error = Some((t(cx, UNREAD), Some(error_text(&error).into())));
                    }
                    None => {}
                }
                cx.notify();
            });
        }));
    }

    fn hold(&mut self, held: MemoryEntries) {
        // Others may have changed something meanwhile. The one that is being written has another number then, or, if it is the one that was
        // changed, what is written is kept as a new one.
        if let Some(editor) = &mut self.editor {
            editor.of = editor.of.take().and_then(|of| of.now(&held));
        }
        self.held = Some(held);
    }

    /// Switches memory, or what it makes of past sessions by itself.
    fn switch(&mut self, method: &'static str, on: bool, cx: &mut Context<Self>) {
        let Some(core) = &self.core else { return };
        let client = core.client.clone();
        let asked = core.spawn(async move {
            client.call_raw(method, json!({ "enabled": on }), CallOptions::default()).await?;
            call(client, "memory/readEntries", json!({})).await
        });
        self.wait(asked, settings_words::THE_SETTING_COULD_NOT_BE_SAVED, None, cx);
    }

    fn change(&mut self, change: Value, failed: &'static str, after: After, cx: &mut Context<Self>) {
        let Some(core) = &self.core else { return };
        let asked = core.spawn(call(core.client.clone(), "memory/changeEntry", json!({ "change": change })));
        self.wait(asked, failed, Some(after), cx);
    }

    fn wait(
        &mut self,
        asked: impl Future<Output = Option<Result<MemoryEntries, ClientError>>> + 'static,
        failed: &'static str,
        after: Option<After>,
        cx: &mut Context<Self>,
    ) {
        (self.error, self.reading) = (None, None);
        self.changing = Some(cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |panel, cx| {
                panel.changing = None;
                match answer {
                    Some(Ok(held)) => {
                        panel.hold(held);
                        match after {
                            Some(After::Saved) => panel.editor = None,
                            Some(After::Deleted(kept)) => panel.gone = Some(kept),
                            Some(After::BroughtBack) => panel.gone = None,
                            None => {}
                        }
                    }
                    Some(Err(error)) => {
                        panel.error = Some(told(&error, failed, cx));
                        // It shows what holds, which is as before, or what somebody else has made of it.
                        panel.stale = true;
                    }
                    None => {}
                }
                if panel.stale {
                    panel.read(cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn places(held: &MemoryEntries, cx: &App) -> Vec<Place> {
        held.groups.iter().map(|group| Place { project: group.project.clone(), label: name(group, cx) }).collect()
    }

    fn write(&mut self, of: Option<Kept>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(held) = &self.held else { return };
        let places = Self::places(held, cx);
        let project = of.as_ref().and_then(|kept| kept.project.clone());
        let place = cx.new(|cx| SelectState::new(places, None, window, cx));
        place.update(cx, |place, cx| place.set_selected_value(&project, window, cx));
        let text = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).auto_grow(2, 10).submit_on_enter(true);
            state.set_value(of.as_ref().map(|kept| kept.entry.text.clone()).unwrap_or_default(), window, cx);
            state
        });
        let subscription = cx.subscribe_in(&text, window, |this, _, event: &InputEvent, _, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { shift: false, .. } => this.save(cx),
            _ => {}
        });
        text.update(cx, |text, cx| {
            let end = text.text().len();
            text.set_selected_range(end..end, cx);
            text.focus(window, cx);
        });
        (self.gone, self.error) = (None, None);
        self.editor = Some(Editor { of, text, place, _subscription: subscription });
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.as_ref().filter(|_| self.changing.is_none()) else { return };
        let text = editor.text.read(cx).value().trim().to_owned();
        let project = editor.place.read(cx).selected_value().cloned().flatten();
        let Some(change) = change_of(editor.of.as_ref(), &text, project) else {
            // Nothing was written, or nothing is different.
            if !text.is_empty() {
                self.editor = None;
                cx.notify();
            }
            return;
        };
        self.change(change, UNSAVED, After::Saved, cx);
    }

    fn delete(&mut self, kept: Kept, cx: &mut Context<Self>) {
        let change = json!({ "type": "delete", "project": kept.project, "revision": kept.revision, "id": kept.entry.id });
        self.change(change, NOT_DELETED, After::Deleted(kept), cx);
    }

    fn bring_back(&mut self, cx: &mut Context<Self>) {
        let (Some(core), Some(gone)) = (&self.core, self.gone.clone()) else { return };
        let asked = core.spawn(bring_back(core.client.clone(), gone));
        self.wait(asked, UNSAVED, Some(After::BroughtBack), cx);
    }

    fn editor(&self, editor: &Editor, window: &Window, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let state = editor.text.clone();
        let field = crate::command_rules::text_field("memory-text", &editor.text, t(cx, TEXT), window, app, cx);
        let field = field.capture_action(cx.listener(move |this, _: &Escape, _, cx| {
            // The first one gives up a syllable that is being composed, not the memory.
            if !state.read(cx).is_composing() {
                cx.stop_propagation();
                this.editor = None;
                cx.notify();
            }
        }));
        let ready = self.changing.is_none() && !editor.text.read(cx).value().trim().is_empty();
        let place = Select::new(&editor.place).id("memory-place").accessibility_label(t(cx, "Memory scope"));
        let cancel = widgets::button("cancel-memory", t(cx, "Cancel"), Look::Plain, true, app).on_click(cx.listener(|this, _, _, cx| {
            this.editor = None;
            cx.notify();
        }));
        let save = widgets::button("save-memory", t(cx, "Save"), Look::Primary, ready, app)
            .when(ready, |button| button.on_click(cx.listener(|this, _, _, cx| this.save(cx))));
        v_flex()
            .w_full()
            .py(px(12.))
            .gap(px(10.))
            .child(field)
            .child(h_flex().w_full().flex_wrap().gap(px(8.)).child(div().w(px(220.)).child(place)).child(div().flex_1()).child(cancel).child(save))
            .into_any_element()
    }

    fn row(&self, kept: Kept, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let (entry, idle) = (&kept.entry, self.changing.is_none());
        let id = |what: &str| SharedString::from(format!("{what}-{}-{}", kept.project.as_deref().unwrap_or_default(), entry.id));
        let said = div().text_size(app.font_ui).line_height(app.line_ui).text_color(app.text).child(SharedString::from(entry.text.clone()));
        let text = v_flex().flex_1().min_w_0().py(px(6.)).gap(px(2.)).children(entry.topic.clone().map(|topic| title(topic, app))).child(said);
        let (edited, deleted) = (kept.clone(), kept.clone());
        let edit = small_button(id("edit-memory"), Lucide::Pencil, t(cx, "Edit"), idle, app)
            .when(idle, |button| button.tab_index(0).on_click(cx.listener(move |this, _, window, cx| this.write(Some(edited.clone()), window, cx))));
        let delete = small_button(id("delete-memory"), Lucide::Trash, t(cx, "Delete"), idle, app)
            .when(idle, |button| button.tab_index(0).on_click(cx.listener(move |this, _, _, cx| this.delete(deleted.clone(), cx))));
        line(text, Some(h_flex().gap(px(4.)).child(edit).child(delete).into_any_element()), last, app).into_any_element()
    }

    fn undo_line(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let gone = self.gone.as_ref()?;
        let idle = self.changing.is_none();
        let text = widgets::muted(gone.entry.text.clone(), app).flex_1().min_w_0().truncate().line_through();
        let undo = widgets::button("undo-memory", t(cx, "Undo"), Look::Plain, idle, app)
            .when(idle, |button| button.on_click(cx.listener(|this, _, _, cx| this.bring_back(cx))));
        Some(h_flex().w_full().px(px(4.)).gap(px(8.)).child(widgets::muted(t(cx, "Memory deleted"), app).flex_none()).child(text).child(undo))
    }

    fn group(&self, group: &MemoryGroup, window: &Window, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let written = self.editor.as_ref().filter(|editor| editor.of.as_ref().is_some_and(|of| of.project == group.project));
        let last = group.entries.len();
        let rows = group.entries.iter().enumerate().map(|(at, entry)| {
            let kept = Kept { project: group.project.clone(), revision: group.revision.clone(), entry: entry.clone() };
            match written.filter(|editor| editor.of.as_ref() == Some(&kept)) {
                Some(editor) => self.editor(editor, window, app, cx),
                None => self.row(kept, at + 1 == last, app, cx),
            }
        });
        let rows: Vec<_> = rows.collect();
        (!rows.is_empty()).then(|| widgets::group(name(group, cx), None, rows, app).gap(px(10.)))
    }

    /// The entries, or what there is instead of them.
    fn entries(&self, held: &MemoryEntries, window: &Window, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let page = v_flex().w_full().gap(px(20.));
        match held.state {
            MemoryState::Off => return None,
            MemoryState::Starting => return Some(page.child(widgets::muted(t(cx, begins(held.step.as_deref())), app).px(px(4.)))),
            MemoryState::Failed => {
                let detail = held.failure.as_ref().map(|failure| failure.detail.clone().into());
                return Some(page.child(widgets::error_notice(t(cx, "Memory could not start."), detail, app)));
            }
            MemoryState::Ready => {}
        }
        let new = self.editor.as_ref().filter(|editor| editor.of.is_none());
        let idle = self.changing.is_none();
        let add = widgets::button("add-memory", t(cx, ADD), Look::Plain, idle, app)
            .when(idle, |button| button.on_click(cx.listener(|this, _, window, cx| this.write(None, window, cx))));
        let new = match new {
            Some(editor) => widgets::card(vec![self.editor(editor, window, app, cx)], app),
            None => h_flex().w_full().child(add),
        };
        let groups: Vec<_> = held.groups.iter().filter_map(|group| self.group(group, window, app, cx)).collect();
        let none = groups.is_empty().then(|| widgets::muted(t(cx, "No saved memories"), app).px(px(4.)));
        Some(page.child(new).children(self.undo_line(app, cx)).children(none).children(groups))
    }
}

/// The group's name for the person: the project's, or what it is known by where the project is not on this computer.
fn name(group: &MemoryGroup, cx: &App) -> SharedString {
    match (&group.project, &group.name) {
        (None, _) => t(cx, ALL_PROJECTS),
        (Some(_), Some(name)) => name.clone().into(),
        (Some(project), None) => project.clone().into(),
    }
}

async fn call(client: Arc<Client>, method: &'static str, params: Value) -> Result<MemoryEntries, ClientError> {
    let answer = client.call_raw(method, params, CallOptions::default()).await?;
    serde_json::from_value(answer).map_err(|error| ClientError::ProtocolViolation(format!("{method}: {error}")))
}

/// Writes it once more. It stands at the end of its group then, and its topic comes in a second step.
async fn bring_back(client: Arc<Client>, gone: Kept) -> Result<MemoryEntries, ClientError> {
    let change = json!({ "type": "add", "project": gone.project, "text": gone.entry.text });
    let held = call(client.clone(), "memory/changeEntry", json!({ "change": change })).await?;
    let plain = Kept { entry: MemoryEntry { topic: None, ..gone.entry.clone() }, ..gone.clone() };
    let (Some(topic), Some(now)) = (gone.entry.topic, plain.now(&held)) else { return Ok(held) };
    let change = json!({ "type": "edit", "project": now.project, "revision": now.revision, "id": now.entry.id, "text": now.entry.text, "topic": topic });
    call(client, "memory/changeEntry", json!({ "change": change })).await
}

/// What the core is asked for to make `of` say `text` in `project`. `None` if there is nothing to do.
fn change_of(of: Option<&Kept>, text: &str, project: Option<String>) -> Option<Value> {
    if text.is_empty() {
        return None;
    }
    let Some(of) = of else { return Some(json!({ "type": "add", "project": project, "text": text })) };
    let mut change = json!({ "type": "edit", "project": of.project, "revision": of.revision, "id": of.entry.id });
    let (other_text, other_place) = (text != of.entry.text, project != of.project);
    if other_text {
        change["text"] = text.into();
    }
    if other_place {
        change["to"] = json!({ "project": project });
    }
    (other_text || other_place).then_some(change)
}

fn told(error: &ClientError, failed: &'static str, cx: &App) -> (SharedString, Option<SharedString>) {
    log::warn!("{failed} {error}");
    let data = if let ClientError::Rpc(body) = error { body.data.as_ref() } else { None };
    let known = data.and_then(|data| Some((refusal(data["code"].as_str()?)?, data)));
    match known {
        Some((says, data)) => (t_with(cx, says, &[("limit", Arg::Int(data["detail"]["limit"].as_i64().unwrap_or_default()))]), None),
        None => (t(cx, failed), Some(data.and_then(|data| data["message"].as_str()).map_or_else(|| error_text(error).into(), |said| said.to_owned().into()))),
    }
}

impl Render for MemoryPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let page = v_flex().w_full().gap(px(20.));
        let error = self.error.clone().map(|(what, detail)| widgets::error_notice(what, detail, &app));
        let Some(held) = self.held.clone() else {
            let waits = t(cx, if self.core.is_some() { "Loading…" } else { settings_words::NOT_CONNECTED });
            return page.children(error.is_none().then(|| widgets::muted(waits, &app).px(px(4.)))).children(error);
        };
        let idle = self.core.is_some() && self.changing.is_none();
        let switch = |id: &'static str, on: bool, method: &'static str, cx: &mut Context<Self>| {
            Switch::new(id).checked(on).disabled(!idle).on_click(cx.listener(move |this, on: &bool, _, cx| this.switch(method, *on, cx)))
        };
        let enabled = switch("memory-enabled", held.enabled, "config/setMemoryToolsEnabled", cx);
        let recap = held.enabled.then(|| {
            let control = switch("memory-recap", !held.history_paused, "config/setRecapEnabled", cx);
            widgets::setting(t(cx, "Summarize recent sessions"), None, control, true, &app)
        });
        let switches = [widgets::setting(t(cx, "Memory enabled"), None, enabled, recap.is_none(), &app)].into_iter().chain(recap).collect();
        page.child(widgets::card(switches, &app)).children(error).children(self.entries(&held, window, &app, cx))
    }
}

#[cfg(test)]
mod tests {
    use mixdog_app_protocol::v2::memory::{MemoryEntries, MemoryEntry};
    use serde_json::json;

    use super::{ADD, ALL_PROJECTS, Kept, NOT_DELETED, TEXT, TOO_LONG, UNREAD, UNSAVED, begins, change_of, refusal};
    use crate::strings::tests::untranslated;

    fn held(entries: serde_json::Value) -> MemoryEntries {
        serde_json::from_value(json!({ "enabled": true, "state": "ready", "failure": null, "historyPaused": false, "groups": [
            { "project": null, "revision": "r2", "entries": entries }] }))
        .unwrap()
    }

    fn kept(id: u32, text: &str) -> Kept {
        Kept { project: None, revision: "r1".into(), entry: MemoryEntry { id, text: text.into(), topic: None } }
    }

    #[test]
    fn only_what_is_different_is_changed() {
        let of = kept(2, "Uses Rust");
        assert_eq!(change_of(None, "Uses Rust", Some("coy".into())), Some(json!({ "type": "add", "project": "coy", "text": "Uses Rust" })));
        assert_eq!(change_of(Some(&of), "Uses Rust", None), None);
        assert_eq!(change_of(Some(&of), "", None), None);
        let (text, place) = (json!({ "type": "edit", "project": null, "revision": "r1", "id": 2, "text": "Uses Go" }), json!({ "project": "coy" }));
        assert_eq!(change_of(Some(&of), "Uses Go", None), Some(text));
        let moved = json!({ "type": "edit", "project": null, "revision": "r1", "id": 2, "to": place });
        assert_eq!(change_of(Some(&of), "Uses Rust", Some("coy".into())), Some(moved));
    }

    #[test]
    fn the_one_that_is_written_keeps_its_number_when_others_change() {
        let now = held(json!([{ "id": 1, "text": "Uses Rust" }, { "id": 2, "text": "Speaks Korean" }]));
        let of = kept(2, "Uses Rust").now(&now).unwrap();
        assert_eq!((of.entry.id, of.revision.as_str()), (1, "r2"));
        assert_eq!(kept(1, "Uses Go").now(&now), None);
    }

    #[test]
    fn the_words_kept_in_tables_are_in_the_catalogs() {
        let refusals = ["memoryChanged", "memoryExists", "memoryTooLong", "memoryOff", "memoryStarting"].map(|code| refusal(code).unwrap());
        let words = [ALL_PROJECTS, ADD, TEXT, UNREAD, UNSAVED, NOT_DELETED, TOO_LONG, begins(None), begins(Some("MEMORY_RUNTIME_INSTALLING"))];
        assert_eq!(untranslated(words.into_iter().chain(refusals)), [""; 0]);
        assert_eq!(refusal("memoryRefused"), None, "the core says why");
    }
}
