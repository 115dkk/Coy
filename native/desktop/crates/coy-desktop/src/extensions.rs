//! Settings, Skills and plugins (ExtensionsView.tsx, extension-panels.tsx): the page with its two lists, and what both stand on. The
//! core reads the skills and plugins from their folders; the page asks for them again and again while it is on the screen, and
//! after every change, for a change of one often moves others: a plugin takes its skills along, and of two skills with one name
//! only one is in use.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClient, engine::Client};
use serde_json::{Value, json};

use crate::account::error_text;
use crate::connection::Core;
use crate::fonts;
use crate::plugins::{Plugin, PluginsPanel};
use crate::settings::Place;
use crate::skills::{Skill, SkillsPanel};
use crate::strings::t;
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

/// How long the page waits before it reads the lists again: while a server of a plugin connects, and otherwise.
const SOON: Duration = Duration::from_secs(1);
const LATER: Duration = Duration::from_secs(4);

/// Why something did not work, and the core's words for it.
pub type Words = (SharedString, Option<SharedString>);

/// What became of a call; `None` when the link ended first.
pub type Answer = Option<Result<Value, ClientError>>;

pub async fn call(client: Arc<Client>, method: &'static str, params: Value) -> Result<Value, ClientError> {
    client.call_raw(method, params, CallOptions::default()).await
}

/// The skills and the plugins as the core has them at one time.
async fn read(client: Arc<Client>) -> Result<(Value, Value), ClientError> {
    let skills = call(client.clone(), "skills/skillsStatus", json!({})).await?;
    Ok((skills, call(client, "plugins/pluginsStatus", json!({})).await?))
}

/// A change on its way.
#[derive(Debug, PartialEq)]
struct Change {
    /// How its switch will stand.
    on: Option<bool>,
    /// The first read that shows it, once the core has made it.
    shown_by: Option<usize>,
}

/// The reads and the changes on their way. Answers come in any order: a read counts unless a later one was answered before it, and
/// a switch stays as the person put it until a read that began after the change is there.
#[derive(Default)]
struct Turns {
    reads: usize,
    /// The last read that counted.
    shown: usize,
    changing: BTreeMap<String, Change>,
}

impl Turns {
    /// The number of a read that begins.
    fn read(&mut self) -> usize {
        self.reads += 1;
        self.reads
    }

    fn begin(&mut self, key: &str, on: Option<bool>) {
        self.changing.insert(key.to_owned(), Change { on, shown_by: None });
    }

    /// The core has made the change, or refused it. The next read shows which.
    fn made(&mut self, key: &str) {
        if let Some(change) = self.changing.get_mut(key) {
            change.shown_by = Some(self.reads + 1);
        }
    }

    /// `read` is answered; `false` when the answer to a later one is there already.
    fn answered(&mut self, read: usize) -> bool {
        if read <= self.shown {
            return false;
        }
        self.shown = read;
        self.changing.retain(|_, change| change.shown_by.is_none_or(|shown_by| shown_by > read));
        true
    }

    /// Drops the changes, and what the reads so far still answer.
    fn forget(&mut self) {
        self.changing.clear();
        self.shown = self.reads;
    }
}

/// The two lists, which both panels show.
pub struct Extensions {
    core: Option<Core>,
    /// `None` until the core has listed them.
    pub skills: Option<Vec<Skill>>,
    pub plugins: Option<Vec<Plugin>>,
    turns: Turns,
    /// What went wrong with the lists or something in them.
    pub error: Option<Words>,
    /// The page was drawn since the lists were last asked for.
    drawn: bool,
    following: Option<Task<()>>,
}

impl Extensions {
    fn new(core: Option<Core>) -> Self {
        Extensions { core, skills: None, plugins: None, turns: Turns::default(), error: None, drawn: false, following: None }
    }

    pub fn core(&self) -> Option<&Core> {
        self.core.as_ref()
    }

    /// The number of the read that is shown; another number is another list.
    pub fn shown(&self) -> usize {
        self.turns.shown
    }

    fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        self.core = core;
        (self.skills, self.plugins, self.following) = (None, None, None);
        self.turns.forget();
        cx.notify();
    }

    /// Whether `key` waits for a change.
    pub fn changing(&self, key: &str) -> bool {
        self.turns.changing.contains_key(key)
    }

    /// How the switch of `key` stands: as the person put it while that is on its way, else as it `holds`.
    pub fn on(&self, key: &str, holds: bool) -> bool {
        self.turns.changing.get(key).and_then(|change| change.on).unwrap_or(holds)
    }

    /// Reads the lists again and again while the page is on the screen: other programs change these folders, and the core does not
    /// tell when a server connects. It stops once the page was not drawn since the last answer.
    fn follow(&mut self, cx: &mut Context<Self>) {
        self.drawn = true;
        let Some(core) = self.core.clone().filter(|_| self.following.is_none()) else { return };
        self.following = Some(cx.spawn(async move |this, cx| {
            loop {
                let number = this.update(cx, |this, _| {
                    if !std::mem::take(&mut this.drawn) {
                        this.following = None;
                        return None;
                    }
                    Some(this.turns.read())
                });
                let Ok(Some(number)) = number else { break };
                let answer = core.spawn(read(core.client.clone())).await;
                let Ok(pause) = this.update(cx, |this, cx| this.answered(number, answer, cx)) else { break };
                cx.background_executor().timer(pause).await;
            }
        }));
    }

    fn answered(&mut self, number: usize, answer: Option<Result<(Value, Value), ClientError>>, cx: &mut Context<Self>) -> Duration {
        if self.turns.answered(number) {
            match answer {
                Some(Ok((skills, plugins))) => {
                    if self.skills.is_none() {
                        self.error = None;
                    }
                    self.skills = Some(Skill::list(&skills));
                    self.plugins = Some(Plugin::list(&plugins));
                }
                Some(Err(error)) => {
                    log::warn!("reading the skills and plugins: {error}");
                    if self.skills.is_none() {
                        self.error = Some((t(cx, "Couldn't load your setup."), Some(error_text(&error).into())));
                    }
                }
                None => {}
            }
        }
        // It also has the page drawn again, by which the next read knows that it is on the screen.
        cx.notify();
        if self.plugins.iter().flatten().any(Plugin::connecting) { SOON } else { LATER }
    }

    /// Asks the core for a change of `key`, and reads the lists anew. The answer comes back once they show it.
    pub fn change(&mut self, key: &str, on: Option<bool>, method: &'static str, params: Value, cx: &mut Context<Self>) -> Task<Answer> {
        let Some(core) = self.core.clone() else { return Task::ready(None) };
        self.error = None;
        self.turns.begin(key, on);
        cx.notify();
        let key = key.to_owned();
        cx.spawn(async move |this, cx| {
            let answer = core.spawn(call(core.client.clone(), method, params)).await;
            if let Some(Err(error)) = &answer {
                log::warn!("{method}: {error}");
            }
            let number = this.update(cx, |this, _| {
                this.turns.made(&key);
                this.turns.read()
            });
            if let Ok(number) = number {
                let lists = core.spawn(read(core.client.clone())).await;
                let _ = this.update(cx, |this, cx| this.answered(number, lists, cx));
            }
            answer
        })
    }

    /// A change whose failure is told above the list.
    pub fn switch(&mut self, key: &str, on: bool, method: &'static str, params: Value, cx: &mut Context<Self>) {
        let changed = self.change(key, Some(on), method, params, cx);
        cx.spawn(async move |this, cx| {
            if let Some(Err(error)) = changed.await {
                let _ = this.update(cx, |this, cx| this.fail(t(cx, "The setting could not be saved."), Some(error_text(&error).into()), cx));
            }
        })
        .detach();
    }

    pub fn fail(&mut self, summary: SharedString, detail: Option<SharedString>, cx: &mut Context<Self>) {
        self.error = Some((summary, detail));
        cx.notify();
    }

    pub fn clear_error(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        cx.notify();
    }
}

/// The page: a tab for each list.
pub struct ExtensionsPage {
    lists: Entity<Extensions>,
    skills: Entity<SkillsPanel>,
    plugins: Entity<PluginsPanel>,
    on_plugins: bool,
    scroll: ScrollHandle,
    _subscription: Subscription,
}

impl ExtensionsPage {
    /// `scroll` moves the page: a long list and what is opened from it share it.
    pub fn new(core: Option<Core>, scroll: ScrollHandle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let lists = cx.new(|_| Extensions::new(core));
        ExtensionsPage {
            skills: cx.new(|cx| SkillsPanel::new(lists.clone(), Place::new(scroll.clone()), window, cx)),
            plugins: cx.new(|cx| PluginsPanel::new(lists.clone(), Place::new(scroll.clone()), cx)),
            _subscription: cx.observe(&lists, |_, _, cx| cx.notify()),
            lists,
            on_plugins: false,
            scroll,
        }
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        self.lists.update(cx, |lists, cx| lists.set_core(core, cx));
    }

    /// The page, or another of its lists, comes on the screen.
    pub fn shown(&mut self, cx: &mut Context<Self>) {
        match self.on_plugins {
            true => self.plugins.update(cx, |panel, cx| panel.shown(cx)),
            false => self.skills.update(cx, |panel, cx| panel.shown(cx)),
        }
    }
}

impl Render for ExtensionsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.lists.update(cx, |lists, cx| lists.follow(cx));
        let tabs = TabBar::new("extensions")
            .segmented()
            .selected_index(self.on_plugins.into())
            .on_click(cx.listener(|this, index: &usize, _, cx| {
                this.on_plugins = *index == 1;
                this.scroll.set_offset(Point::default());
                this.lists.update(cx, |lists, cx| lists.clear_error(cx));
                this.shown(cx);
            }))
            .children([Tab::new().label(t(cx, "Skills")), Tab::new().label(t(cx, "Plugins"))]);
        let shown = if self.on_plugins { self.plugins.clone().into_any_element() } else { self.skills.clone().into_any_element() };
        v_flex().w_full().gap(px(20.)).child(h_flex().child(tabs)).child(shown)
    }
}

// ── what the two panels are drawn from ──

/// A button that Tab reaches, and Enter or Space presses.
pub fn button(id: impl Into<ElementId>, label: SharedString, look: Look, enabled: bool, app: &AppTheme) -> Stateful<Div> {
    let ring = app.border_strong;
    widgets::action(id, label, look, enabled, app)
        .border_1()
        .border_color(transparent_black())
        .when(enabled, |button| button.tab_index(0).focus_visible(move |style| style.border_color(ring)))
}

/// A title in the page: a row's, a form's, a field's.
pub fn title(text: impl Into<SharedString>, app: &AppTheme) -> Div {
    div().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::LABEL).text_color(app.text).child(text.into())
}

/// The name over what is opened.
pub fn head(text: impl Into<SharedString>, app: &AppTheme) -> Div {
    title(text, app).text_size(app.font_body).font_weight(fonts::TITLE).min_w_0().truncate()
}

/// A part of a form, or of what is opened: its title, its help, and what the caller puts under them.
pub fn section(name: SharedString, help: Vec<(SharedString, Hsla)>, last: bool, app: &AppTheme) -> Div {
    let help = help.into_iter().map(|(help, ink)| widgets::muted(help, app).text_color(ink));
    let head = v_flex().gap(px(4.)).child(title(name, app)).children(help);
    v_flex().w_full().py(px(14.)).gap(px(8.)).when(!last, |section| section.border_b_1().border_color(app.border_muted)).child(head)
}

/// A text field of more lines on the plate the one-line fields have.
pub fn area(name: SharedString, state: &Entity<TextareaState>, app: &AppTheme) -> Div {
    let field = Textarea::new(state).aria_label(name).appearance(false).bordered(false).small().text_size(app.font_ui).line_height(app.line_ui);
    div().w_full().px(px(2.)).py(px(3.)).rounded(app.radius_md).bg(app.bg_base).border_1().border_color(app.border).child(field)
}

/// A named fact of what is opened.
pub fn fact(name: SharedString, value: impl IntoElement, app: &AppTheme) -> Div {
    h_flex()
        .w_full()
        .items_start()
        .gap(px(16.))
        .text_size(app.font_ui)
        .line_height(app.line_ui)
        .child(div().w(px(104.)).flex_none().text_color(app.text_muted).child(name))
        .child(div().flex_1().min_w_0().text_color(app.text).child(value))
}

/// A line of a list: what opens it on the left, its switch on the right.
pub fn line(opens: impl IntoElement, control: Option<AnyElement>, last: bool, app: &AppTheme) -> Div {
    h_flex()
        .w_full()
        .items_start()
        .py(px(6.))
        .gap(px(12.))
        .when(!last, |row| row.border_b_1().border_color(app.border_muted))
        .child(opens)
        .children(control.map(|control| h_flex().flex_none().min_h(px(32.)).child(control)))
}

/// The left side of a [`line`], a button as wide as the line leaves room for.
pub fn opener(id: SharedString, app: &AppTheme) -> Stateful<Div> {
    let (hover, ring) = (app.hover, app.border_strong);
    v_flex()
        .id(id)
        .flex_1()
        .min_w_0()
        // The plate under the pointer reaches past the text, which stays in line with the page.
        .mx(px(-9.))
        .px(px(8.))
        .py(px(6.))
        .gap(px(4.))
        .rounded(app.radius_md)
        .border_1()
        .border_color(transparent_black())
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .tab_index(0)
        .focus_visible(move |style| style.border_color(ring))
}

/// Whether the person is still at the panel that `focus` stands for when an answer comes for it. Copying a plugin may take minutes, in
/// which one writes in the chat or searches the skills, and the keys stay there. The button that asked may have lost its focus
/// meanwhile, so that nothing has the keys: then they are free.
pub fn at_hand(focus: &FocusHandle, window: &Window, cx: &App) -> bool {
    let elsewhere = |other: FocusHandle| other.is_rendered(window) && !focus.contains(&other, window) && !other.contains(focus, window);
    focus.is_rendered(window) && !window.focused(cx).is_some_and(elsewhere)
}

/// Escape alone, by which one leaves what is opened.
pub fn is_escape(event: &KeyDownEvent) -> bool {
    event.keystroke.key == "escape" && !event.keystroke.modifiers.modified()
}

/// The last part of a path, by which people know a folder.
pub fn folder_name(path: &str) -> &str {
    path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(path)
}

/// The projects that a skill or plugin is only for, by the names of their folders; empty when it is for all.
pub fn projects(row: &Value) -> Vec<String> {
    let of = |key: &str| row[key].as_array().into_iter().flatten().filter_map(Value::as_str).map(|path| folder_name(path).to_owned());
    of("scope").chain(of("inheritedScope")).fold(Vec::new(), |mut names, name| {
        if !names.contains(&name) {
            names.push(name);
        }
        names
    })
}

/// A text field of the core's answer, trimmed.
pub fn text(row: &Value, key: &str) -> String {
    row[key].as_str().unwrap_or_default().trim().to_owned()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Turns, folder_name, projects};

    #[test]
    fn a_switch_waits_for_the_read_that_shows_it_in_whatever_order_the_answers_come() {
        // Change a is made and its read is asked for, then the same for b, while a read from before both is still on its way.
        let begun = || {
            let mut turns = Turns::default();
            let early = turns.read();
            turns.begin("a", Some(false));
            turns.begin("b", Some(true));
            turns.made("a");
            let after_a = turns.read();
            turns.made("b");
            let after_b = turns.read();
            (turns, early, after_a, after_b)
        };
        let waits = |turns: &Turns| turns.changing.keys().cloned().collect::<Vec<_>>();

        let (mut turns, early, after_a, after_b) = begun();
        assert!(turns.answered(early), "it is still newer than what is shown");
        assert_eq!(waits(&turns), ["a", "b"], "but it began before the changes, and cannot show them");
        assert!(turns.answered(after_a));
        assert_eq!(waits(&turns), ["b"]);
        assert!(turns.answered(after_b) && turns.changing.is_empty());

        let (mut turns, early, after_a, after_b) = begun();
        assert!(turns.answered(after_b) && turns.changing.is_empty(), "the later read shows both");
        assert!(!turns.answered(after_a) && !turns.answered(early), "the earlier ones are no news any more");
    }

    #[test]
    fn a_change_that_is_not_made_yet_outlasts_the_reads_of_another() {
        let mut turns = Turns::default();
        turns.begin("a", Some(false));
        turns.begin("b", Some(true));
        turns.made("a");
        let after_a = turns.read();
        assert!(turns.answered(after_a));
        assert_eq!(turns.changing.keys().collect::<Vec<_>>(), ["b"]);
        turns.forget();
        assert!(turns.changing.is_empty() && !turns.answered(after_a), "another core: nothing of the old one is waited for");
    }

    #[test]
    fn a_folder_is_known_by_its_last_part() {
        assert_eq!([folder_name("/home/me/내 프로젝트/"), folder_name(r"C:\work\coy"), folder_name("coy")], ["내 프로젝트", "coy", "coy"]);
        let row = json!({ "scope": ["/a/one", "/b/two"], "inheritedScope": ["/a/one"] });
        assert_eq!(projects(&row), ["one", "two"]);
        assert!(projects(&json!({ "scope": null })).is_empty());
    }
}
