//! Settings, Skills and plugins (ExtensionsView.tsx, extension-panels.tsx): the page with its two lists, and what both stand on. The
//! core reads the skills and plugins from their folders; the page asks for them again and again while it is on the screen, and
//! after every change, for a change of one often moves others: a plugin takes its skills along, and of two skills with one name
//! only one is in use.

use coy_presentation::settings::layers::Layer;
use coy_presentation::settings::words as settings_words;
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClient, engine::Client};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::account::error_text;
use crate::allotment::Who;
use crate::connection::Core;
use crate::fonts;
use crate::model_scope::ScopeWords;
use crate::plugins::marketplaces::Marketplaces;
use crate::plugins::{self, Plugin, PluginsPanel};
use crate::settings::Place;
use crate::skills::{Skill, SkillsPanel};
use crate::strings::{I18n, t};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

/// How long the page waits before it reads the lists again: while a server of a plugin connects, and otherwise.
const SOON: Duration = Duration::from_secs(1);
const LATER: Duration = Duration::from_secs(4);

/// How often a change is asked for again while somebody else has the core's list of marketplaces, and the pause before each time.
const AGAIN: usize = 20;
const PAUSE: Duration = Duration::from_millis(1_500);

/// Why something did not work, and the core's words for it.
pub type Words = (SharedString, Option<SharedString>);

/// What became of a call; `None` when the link ended first.
pub type Answer = Option<Result<Value, ClientError>>;

pub async fn call(client: Arc<Client>, method: &'static str, params: Value) -> Result<Value, ClientError> {
    client.call_raw(method, params, CallOptions::default()).await
}

/// The skills, the plugins and the marketplaces as the core has them at one time.
struct Lists {
    skills: Value,
    plugins: Value,
    /// The instructions for models, which can hold a plugin to theirs (ADR 0046).
    layers: Option<Value>,
    /// They stand in a file of their own. When that cannot be read, the others are there all the same.
    marketplaces: Result<Value, ClientError>,
}

async fn read(client: Arc<Client>) -> Result<Lists, ClientError> {
    let skills = call(client.clone(), "skills/skillsStatus", json!({})).await?;
    let plugins = call(client.clone(), "plugins/pluginsStatus", json!({})).await?;
    let layers = call(client.clone(), "instructions/listPromptLayers", json!({})).await.ok();
    Ok(Lists { skills, plugins, layers, marketplaces: call(client, "plugins/listMarketplaces", json!({})).await })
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

/// Where a change stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    /// Others are before it.
    Waiting,
    Running,
}

/// The changes that need the core's list of marketplaces. The core makes one at a time and refuses a second, so they stand in line
/// here, in the order they were asked for.
#[derive(Default)]
struct Line {
    running: Option<String>,
    waiting: VecDeque<(String, oneshot::Sender<()>)>,
}

impl Line {
    /// `key` gets in line, and hears when it is its turn.
    fn enter(&mut self, key: &str) -> oneshot::Receiver<()> {
        let (begin, begins) = oneshot::channel();
        self.waiting.push_back((key.to_owned(), begin));
        if self.running.is_none() {
            self.next();
        }
        begins
    }

    /// The one that ran is done.
    fn next(&mut self) {
        self.running = None;
        while let Some((key, begin)) = self.waiting.pop_front() {
            if begin.send(()).is_ok() {
                self.running = Some(key);
                return;
            }
        }
    }

    fn waits(&self, key: &str) -> bool {
        self.waiting.iter().any(|(waiting, _)| waiting == key)
    }
}

/// Who shall have a plugin, as the person last put it.
struct Wish {
    who: Who,
    /// What the core was asked for last.
    sent: Who,
}

/// The lists, which both panels show, and the page Agents too.
pub struct Extensions {
    core: Option<Core>,
    /// `None` until the core has listed them.
    pub skills: Option<Vec<Skill>>,
    pub plugins: Option<Vec<Plugin>>,
    pub marketplaces: Option<Marketplaces>,
    layers: Vec<Layer>,
    turns: Turns,
    /// By the id of the plugin, until the lists show it.
    wishes: BTreeMap<String, Wish>,
    line: Line,
    /// Counts the cores: who stood in line for an earlier one is not in this line.
    cores: usize,
    /// What went wrong with the lists or something in them.
    pub error: Option<Words>,
    /// The page was drawn since the lists were last asked for.
    drawn: bool,
    following: Option<Task<()>>,
}

impl Extensions {
    pub fn new(core: Option<Core>) -> Self {
        Extensions {
            core,
            skills: None,
            plugins: None,
            marketplaces: None,
            layers: Vec::new(),
            turns: Turns::default(),
            wishes: BTreeMap::new(),
            line: Line::default(),
            cores: 0,
            error: None,
            drawn: false,
            following: None,
        }
    }

    pub fn core(&self) -> Option<&Core> {
        self.core.as_ref()
    }

    /// The models that `plugin` is held to, in words; `None` where no instructions name it. Those that are switched off are for no model.
    pub fn models_of(&self, plugin: &str, cx: &App) -> Option<SharedString> {
        let strings = &cx.global::<I18n>().0;
        let mut naming = self.layers.iter().filter(|layer| layer.plugins.iter().any(|id| id == plugin)).peekable();
        naming.peek()?;
        let mut scopes: Vec<String> = Vec::new();
        for words in naming.filter(|layer| layer.enabled).map(|layer| layer.scope.words(strings)) {
            if !scopes.contains(&words) {
                scopes.push(words);
            }
        }
        Some(if scopes.is_empty() { t(cx, "No model") } else { scopes.join(", ").into() })
    }

    /// The number of the read that is shown; another number is another list.
    pub fn shown(&self) -> usize {
        self.turns.shown
    }

    /// Another number is another core, or another link to it.
    pub fn link(&self) -> usize {
        self.cores
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        self.core = core;
        (self.skills, self.plugins, self.marketplaces, self.following) = (None, None, None, None);
        self.turns.forget();
        self.wishes.clear();
        (self.line, self.cores) = (Line::default(), self.cores + 1);
        cx.notify();
    }

    /// Whether `key` waits for a change.
    pub fn changing(&self, key: &str) -> bool {
        self.turns.changing.contains_key(key)
    }

    pub fn phase(&self, key: &str) -> Phase {
        match self.changing(key) {
            true if self.line.waits(key) => Phase::Waiting,
            true => Phase::Running,
            false => Phase::Idle,
        }
    }

    /// How the switch of `key` stands: as the person put it while that is on its way, else as it `holds`.
    pub fn on(&self, key: &str, holds: bool) -> bool {
        self.turns.changing.get(key).and_then(|change| change.on).unwrap_or(holds)
    }

    /// Reads the lists again and again while the page is on the screen: other programs change these folders, and the core does not
    /// tell when a server connects. It stops once the page was not drawn since the last answer.
    pub fn follow(&mut self, cx: &mut Context<Self>) {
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

    fn answered(&mut self, number: usize, answer: Option<Result<Lists, ClientError>>, cx: &mut Context<Self>) -> Duration {
        if self.turns.answered(number) {
            match answer {
                Some(Ok(Lists { skills, plugins, layers, marketplaces })) => {
                    if self.skills.is_none() {
                        self.error = None;
                    }
                    self.skills = Some(Skill::list(&skills));
                    self.plugins = Some(Plugin::list(&plugins));
                    if let Some(layers) = layers {
                        self.layers = layers["layers"].as_array().into_iter().flatten().filter_map(Layer::read).collect();
                    }
                    match marketplaces {
                        Ok(marketplaces) => self.marketplaces = Some(Marketplaces::read(&marketplaces)),
                        Err(error) => {
                            log::warn!("reading the marketplaces: {error}");
                            if self.marketplaces.is_none() {
                                let why = plugins::words::told(&error_text(&error), cx);
                                self.error = Some((t(cx, "Couldn't load your setup."), Some(why)));
                            }
                        }
                    }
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
        if self.plugins.iter().flatten().any(|plugin| plugin.connecting() || plugin.allotment.asking) { SOON } else { LATER }
    }

    /// Asks the core for a change of `key`, and reads the lists anew. The answer comes back once they show it.
    pub fn change(&mut self, key: &str, on: Option<bool>, method: &'static str, params: Value, cx: &mut Context<Self>) -> Task<Answer> {
        self.ask(key, on, method, params, None, cx)
    }

    /// The same for a change that needs the core's list of marketplaces: it waits until those before it are made.
    pub fn queue(&mut self, key: &str, on: Option<bool>, method: &'static str, params: Value, cx: &mut Context<Self>) -> Task<Answer> {
        let turn = self.core.is_some().then(|| self.line.enter(key));
        self.ask(key, on, method, params, turn, cx)
    }

    fn ask(
        &mut self,
        key: &str,
        on: Option<bool>,
        method: &'static str,
        params: Value,
        turn: Option<oneshot::Receiver<()>>,
        cx: &mut Context<Self>,
    ) -> Task<Answer> {
        let Some(core) = self.core.clone() else { return Task::ready(None) };
        self.error = None;
        self.turns.begin(key, on);
        cx.notify();
        let (key, cores) = (key.to_owned(), self.cores);
        cx.spawn(async move |this, cx| {
            let in_line = turn.is_some();
            // Without a word the link to the core ended, and the line with it.
            if let Some(turn) = turn
                && turn.await.is_err()
            {
                return None;
            }
            let _ = this.update(cx, |_, cx| cx.notify());
            let mut answer = core.spawn(call(core.client.clone(), method, params.clone())).await;
            for _ in 0..AGAIN {
                // The core's daily check has the list for as long as it fetches, and so has another window or a phone.
                let busy = matches!(&answer, Some(Err(error)) if plugins::words::is_busy(&error_text(error)));
                if !in_line || !busy {
                    break;
                }
                cx.background_executor().timer(PAUSE).await;
                answer = core.spawn(call(core.client.clone(), method, params.clone())).await;
            }
            if let Some(Err(error)) = &answer {
                log::warn!("{method}: {error}: {}", error_text(error));
            }
            let number = this.update(cx, |this, _| {
                if this.cores != cores {
                    return None;
                }
                if in_line {
                    this.line.next();
                }
                this.turns.made(&key);
                Some(this.turns.read())
            });
            if let Ok(Some(number)) = number {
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
                let _ = this.update(cx, |this, cx| this.fail(t(cx, settings_words::THE_SETTING_COULD_NOT_BE_SAVED), Some(error_text(&error).into()), cx));
            }
        })
        .detach();
    }

    /// Who has `plugin`: as the person put it while that is on its way, else as the core has it.
    pub fn who<'a>(&'a self, plugin: &'a Plugin) -> &'a Who {
        self.wishes.get(&plugin.id).map_or(&plugin.allotment.who, |wish| &wish.who)
    }

    /// Whether the person has just decided about the plugin `id`.
    pub fn is_wished(&self, id: &str) -> bool {
        self.wishes.contains_key(id)
    }

    /// Gives the plugin `id` to `who`. Several ticks in a row are not waited for one by one: while the core makes one change the next are
    /// only noted, and it hears how all of them left it.
    pub fn give(&mut self, id: &str, who: Who, cx: &mut Context<Self>) {
        cx.notify();
        if let Some(wish) = self.wishes.get_mut(id) {
            wish.who = who;
            return;
        }
        self.wishes.insert(id.to_owned(), Wish { sent: who.clone(), who: who.clone() });
        self.send_wish(id.to_owned(), who, cx);
    }

    fn send_wish(&mut self, id: String, who: Who, cx: &mut Context<Self>) {
        let cores = self.cores;
        let params = json!({ "plugin": id, "agents": who.value() });
        let asked = self.change(&format!("agents of {id}"), None, "config/setExtensionAgents", params, cx);
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |this, cx| {
                if this.cores != cores {
                    return;
                }
                if let Some(Err(error)) = &answer {
                    this.wishes.remove(&id);
                    return this.fail(t(cx, settings_words::THE_SETTING_COULD_NOT_BE_SAVED), Some(error_text(error).into()), cx);
                }
                let Some(wish) = this.wishes.get_mut(&id) else { return };
                if wish.who == wish.sent {
                    this.wishes.remove(&id);
                    return cx.notify();
                }
                wish.sent = wish.who.clone();
                let who = wish.who.clone();
                this.send_wish(id, who, cx);
            });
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
    pub fn new(lists: Entity<Extensions>, scroll: ScrollHandle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        ExtensionsPage {
            skills: cx.new(|cx| SkillsPanel::new(lists.clone(), Place::new(scroll.clone()), window, cx)),
            plugins: cx.new(|cx| PluginsPanel::new(lists.clone(), scroll.clone(), cx)),
            _subscription: cx.observe(&lists, |_, _, cx| cx.notify()),
            lists,
            on_plugins: false,
            scroll,
        }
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
            .children([Tab::new().label(t(cx, settings_words::SKILLS)), Tab::new().label(t(cx, settings_words::PLUGINS))]);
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

/// The field that searches a list, as one types.
pub fn search_field(state: &Entity<InputState>, app: &AppTheme) -> Div {
    let search = Input::new(state).cleanable(true).prefix(Icon::new(IconName::Search).size(px(14.)).text_color(app.icon_muted));
    let search = search.appearance(false).bordered(false).h(px(30.)).text_size(app.font_ui);
    div().h(px(32.)).rounded(app.radius_md).bg(app.bg_base).border_1().border_color(app.border).child(search)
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

pub use coy_presentation::settings::extensions::*;

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Line, Turns, folder_name, projects};

    #[test]
    fn what_needs_the_list_of_marketplaces_goes_one_after_another() {
        let mut line = Line::default();
        let (mut a, mut b, mut c) = (line.enter("a"), line.enter("b"), line.enter("c"));
        assert!(a.try_recv().is_ok() && b.try_recv().is_err(), "the first begins at once, the second waits");
        assert!(!line.waits("a") && line.waits("b") && line.waits("c"));
        // The one behind it was given up.
        drop(b);
        line.next();
        assert!(c.try_recv().is_ok() && !line.waits("c"));
        assert_eq!(line.running.as_deref(), Some("c"));
        line.next();
        assert!(line.running.is_none());
        assert!(line.enter("d").try_recv().is_ok(), "an empty line lets the next begin at once");
    }

    #[test]
    fn another_core_has_a_line_of_its_own() {
        let mut line = Line::default();
        let (_a, mut b) = (line.enter("a"), line.enter("b"));
        line = Line::default();
        assert!(matches!(b.try_recv(), Err(tokio::sync::oneshot::error::TryRecvError::Closed)), "it does not wait for ever");
        assert!(line.enter("c").try_recv().is_ok());
    }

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
