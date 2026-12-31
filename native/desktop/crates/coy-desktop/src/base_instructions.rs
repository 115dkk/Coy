//! Settings, Instructions, Global instructions (ADR 0011): the texts that Coy gives to every model, and the person's own beside them.
//! Each of Coy's is a rule file of the core. A changed one is a copy in the person's folder that the core reads in place of Coy's, so it
//! can always be put back. One of the person's own is a layer for every model (`layers.rs`), or a rule file from before there were these. The output style is one text as well, with several kinds of default: a changed one
//! is the person's own kind. What is switched off stands in the core's `harness.json`. The texts of the
//! single agents are on the page Agents, and those of Mixdog's bots reach nothing that Coy shows.

use coy_presentation::settings::words as settings_words;
use std::sync::Arc;

use coy_i18n::{Arg, Strings};
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::input::{InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_server_client::{ClientError, engine::Client};
use mixdog_protocol::SectionName;
use serde_json::{Value, json};

use crate::account::error_text;
use crate::confirm::{Question, ask};
use crate::connection::Core;
use crate::copy_button::CopyButton;
use crate::extensions::{at_hand, call, head, is_escape, title};
use crate::fonts::CodeText;
use crate::layers::LayersPanel;
use crate::model_picker::Models;
use crate::prompt_cache::is_missing;
use crate::provider_model::{ProviderPage, Tone};
use crate::settings::Place;
use crate::skills::back_button;
use crate::strings::{I18n, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

use coy_presentation::settings::files::{Style, Text, *};
use coy_presentation::settings::layers::Layer;

const UNREAD: &str = "Couldn't load settings.";

/// The provider of Anthropic's sign-in.
const ANTHROPIC_SIGN_IN: &str = "anthropic-oauth";
/// What the core puts before the prompt for that provider, whose server asks for the first line, and the sentences that take it back
/// (`OAUTH_SYSTEM_PREFIX` and `OAUTH_SYSTEM_CORRECTION`).
const DEMANDED: &str = "You are Claude Code, Anthropic's official CLI for Claude.";
const TAKEN_BACK: &str = "The line above only names the sign-in that this request uses. You do not run in Claude Code: who you are, which tools you have \
    and how this program works is said below. Do not take what you know of Claude Code for true of this program.";

trait TextWords {
    fn name(&self, strings: &Strings) -> String;
    fn about(&self, strings: &Strings) -> String;
}
impl TextWords for Text {
    fn name(&self, strings: &Strings) -> String {
        self.known().map_or_else(|| self.title.clone(), |(_, title, _)| strings.t(title).into_owned())
    }

    /// What one of Coy's governs, or how one of the person's own begins.
    fn about(&self, strings: &Strings) -> String {
        match self.known() {
            Some((.., about)) => strings.t(about).into_owned(),
            None if self.own => first_line(&self.body).to_owned(),
            None => String::new(),
        }
    }
}

/// The prompt of `instructions/previewHarness` with what the provider's sign-in puts before it, which the core adds only to a request.
/// The core names that provider also while nobody has `signed_in` anywhere.
fn as_sent(answer: &Value, signed_in: bool) -> String {
    let text = answer["text"].as_str().unwrap_or_default();
    if signed_in && answer["provider"] == ANTHROPIC_SIGN_IN { format!("{DEMANDED}\n\n{TAKEN_BACK}\n\n{text}") } else { text.to_owned() }
}

impl Core {
    /// All but the texts of the person's that are layers.
    pub async fn base_instructions(client: Arc<Client>) -> Result<Held, ClientError> {
        let list = |group: &'static str| call(client.clone(), "instructions/listInstructionFiles", json!({ "group": group }));
        let (shared, roles) = (list("shared").await?, list("role").await?);
        let introduction = call(client.clone(), "instructions/getInstructionFile", json!({ "group": "role", "id": "lead-identity" })).await?;
        let switches = call(client.clone(), "instructions/getHarnessMeta", json!({})).await?;
        let style = match call(client.clone(), "instructions/getOutputStyle", json!({})).await {
            Ok(style) => Style::read(&style),
            Err(error) if is_missing(&error) => None,
            Err(error) => return Err(error),
        };
        let files = files_read(&Self::tool_settings(client).await?);
        Ok(Held { files, style, ..Held::read(&shared, &roles, &introduction, &switches) })
    }

    async fn tool_settings(client: Arc<Client>) -> Result<Value, ClientError> {
        call(client, "config/getToolModuleSettings", json!({})).await
    }

    /// Reads one kind of the files that people write for agents, or leaves it out: the other stays as it is now.
    async fn switch_instruction_file(client: Arc<Client>, at: usize, on: bool) -> Result<Value, ClientError> {
        let mut files = files_read(&Self::tool_settings(client.clone()).await?);
        files[at] = on;
        let (method, params) = reading(files);
        call(client, method, params).await
    }

    /// Switches one text, in the list as it is now.
    async fn switch_base_instruction(client: Arc<Client>, key: String, on: bool) -> Result<Value, ClientError> {
        let held = call(client.clone(), "instructions/getHarnessMeta", json!({})).await?;
        call(client, "instructions/saveHarnessMeta", json!({ "input": { "disabledBlocks": switched(off(&held), &key, on) } })).await
    }
}

/// A text that is open.
struct Editor {
    /// What the core has.
    held: Text,
    /// Of one of the person's own.
    name: Option<Entity<InputState>>,
    body: Entity<TextareaState>,
    saving: bool,
    _subscriptions: Vec<Subscription>,
}

impl Editor {
    /// The title and the text that the fields hold.
    fn draft(&self, cx: &App) -> (String, String) {
        let name = self.name.as_ref().map(|name| name.read(cx).value().split_whitespace().collect::<Vec<_>>().join(" "));
        (name.unwrap_or_default(), self.body.read(cx).value().trim().to_owned())
    }

    /// Something was typed that is not saved.
    fn typed(&self, cx: &App) -> bool {
        let (name, body) = self.draft(cx);
        (self.name.is_some() && name != self.held.title) || !body.lines().eq(self.held.body.trim().lines())
    }

    fn complete(&self, cx: &App) -> bool {
        let (name, body) = self.draft(cx);
        !body.is_empty() && (self.name.is_none() || !name.is_empty())
    }

    /// Puts what the core has into the fields.
    fn show(&mut self, text: Text, window: &mut Window, cx: &mut App) {
        if let Some(name) = &self.name {
            name.update(cx, |name, cx| name.set_value(text.title.clone(), window, cx));
        }
        self.body.update(cx, |body, cx| body.set_value(text.body.clone(), window, cx));
        self.held = text;
    }
}

/// The whole prompt, for the model that a new conversation starts with.
struct Whole {
    /// Its provider and its id.
    model: (String, String),
    text: Entity<TextareaState>,
}

enum View {
    List,
    Editing(Editor),
    /// One of the person's that is a layer, which has its own form.
    Layer,
    /// `None` until the core has put it together.
    Whole(Option<Whole>),
}

/// What becomes of the open text once the core has made a change.
#[derive(Clone, Copy, PartialEq)]
enum Then {
    /// It stays, with what was typed since.
    Stays,
    /// It is shown as the core has it now.
    Shows,
    /// The list comes back.
    Closes,
}

pub struct BasePanel {
    core: Option<Core>,
    /// `None` until the core has answered.
    held: Option<Held>,
    /// The person's texts that are layers for every model.
    own: Entity<LayersPanel>,
    /// Anthropic's sign-in is in use, with the line that its server asks for.
    demanded: bool,
    models: Models,
    view: View,
    place: Place,
    /// A switch on its way to the core, as it will stand.
    switching: Option<(String, bool)>,
    /// Numbers what is asked for the list: only the answer to the last question is taken.
    asked: usize,
    /// The page was opened again since the texts were read.
    shown: bool,
    focus: FocusHandle,
    /// Another part of the page is on the screen: the focus goes to its start.
    refocus: bool,
    /// What went wrong, and the core's words for it.
    error: Option<(SharedString, Option<SharedString>)>,
    _subscription: Subscription,
}

impl BasePanel {
    pub fn new(core: Option<Core>, place: Place, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let own = cx.new(|cx| LayersPanel::new(None, true, cx));
        let subscription = cx.observe(&own, |panel, own, cx| match (&panel.view, own.read(cx).is_editing()) {
            (View::List, true) => {
                panel.turn(View::Layer, cx);
                // Its first field has the focus already.
                panel.refocus = false;
            }
            (View::Layer, false) => panel.turn(View::List, cx),
            _ => cx.notify(),
        });
        let mut panel = BasePanel {
            core: None,
            held: None,
            own,
            demanded: false,
            models: Models::default(),
            view: View::List,
            place,
            switching: None,
            asked: 0,
            shown: false,
            focus: cx.focus_handle(),
            refocus: false,
            error: None,
            _subscription: subscription,
        };
        panel.set_core(core, window, cx);
        panel
    }

    pub fn set_core(&mut self, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) {
        self.own.update(cx, |own, cx| own.set_core(core.clone(), cx));
        self.core = core;
        self.switching = None;
        if let View::Editing(editor) = &mut self.view {
            editor.saving = false;
        }
        self.read(window, cx);
        cx.notify();
    }

    pub fn set_models(&mut self, models: Models, cx: &mut Context<Self>) {
        self.models = models;
        cx.notify();
    }

    /// The page is shown again. The texts are files, which another program may have changed.
    pub fn shown(&mut self, cx: &mut Context<Self>) {
        self.shown = true;
        self.own.update(cx, |own, cx| own.read(cx));
        // The list leaves the keys to the page, whose first control is above it.
        self.refocus = !matches!(self.view, View::List);
        cx.notify();
    }

    /// Reads the texts anew. The one that is being written stays as it is typed.
    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.asked += 1;
        let Some(core) = self.core.clone() else { return };
        let setup = core.section(SectionName::ProviderSetup, None);
        let connected = setup.as_ref().and_then(ProviderPage::from_setup).map(|page| page.connected()).unwrap_or_default();
        self.demanded = connected.iter().any(|(provider, _)| provider == ANTHROPIC_SIGN_IN);
        let asked = self.asked;
        let reading = core.spawn(Core::base_instructions(core.client.clone()));
        cx.spawn_in(window, async move |this, cx| {
            let answer = reading.await;
            let _ = this.update_in(cx, |panel, window, cx| {
                if panel.asked != asked {
                    return;
                }
                match answer {
                    Some(Ok(held)) => {
                        let unread = t(cx, UNREAD);
                        panel.error.take_if(|(what, _)| *what == unread);
                        panel.take(held, window, cx);
                    }
                    Some(Err(error)) => {
                        log::warn!("reading the base instructions: {error}");
                        panel.error = Some((t(cx, UNREAD), Some(error_text(&error).into())));
                    }
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn take(&mut self, held: Held, window: &mut Window, cx: &mut Context<Self>) {
        if let View::Editing(editor) = &mut self.view
            && !editor.saving
            && !editor.typed(cx)
        {
            match held.text(&editor.held.key) {
                Some(text) if *text == editor.held => {}
                Some(text) => editor.show(text.clone(), window, cx),
                // It was deleted elsewhere.
                None => self.turn(View::List, cx),
            }
        }
        self.held = Some(held);
    }

    /// Says what went wrong: in Coy's words where the core gives a code for it, else in the core's.
    fn failed(&mut self, error: &ClientError, cx: &App) {
        log::warn!("the base instructions: {error}");
        let text = error_text(error);
        self.error = Some(if text.contains("INSTRUCTION_FILE_CONFLICT") {
            (t(cx, settings_words::THE_FILE_CHANGED_ELSEWHERE_WHILE_THIS_EDIT), None)
        } else {
            (t(cx, settings_words::THE_SETTING_COULD_NOT_BE_SAVED), Some(text.into()))
        });
    }

    // ── from one view to another ──

    fn turn(&mut self, view: View, cx: &mut Context<Self>) {
        match (&self.view, &view) {
            (View::List, View::List) => {}
            (_, View::List) => self.place.close(),
            (View::List, _) => self.place.open(),
            _ => self.place.go_on(),
        }
        (self.view, self.refocus, self.error) = (view, true, None);
        cx.notify();
    }

    fn open(&mut self, text: Text, window: &mut Window, cx: &mut Context<Self>) {
        let hint = t(cx, settings_words::ENTER_INSTRUCTIONS);
        let name = text.own.then(|| cx.new(|cx| InputState::new(window, cx)));
        let body = cx.new(|cx| TextareaState::new(window, cx).auto_grow(8, 24).placeholder(hint));
        fn typing<F: EventEmitter<InputEvent>>(field: &Entity<F>, cx: &mut Context<BasePanel>) -> Subscription {
            cx.subscribe(field, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
        }
        let mut _subscriptions = vec![typing(&body, cx)];
        _subscriptions.extend(name.as_ref().map(|name| typing(name, cx)));
        let mut editor = Editor { held: text.clone(), name, body, saving: false, _subscriptions };
        editor.show(text, window, cx);
        self.turn(View::Editing(editor), cx);
    }

    /// Opens the form of a layer, or that of a new one.
    fn open_layer(&mut self, layer: Option<Layer>, window: &mut Window, cx: &mut Context<Self>) {
        self.own.update(cx, |own, cx| own.edit(layer, window, cx));
    }

    /// Goes back to the list, and asks first when something typed would be lost.
    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.view, View::Layer) {
            let own = self.own.clone();
            if !own.read(cx).typed(cx) {
                return own.update(cx, |own, cx| own.close(cx));
            }
            return ask(Self::losing(cx), window, cx, move |_, cx| own.update(cx, |own, cx| own.close(cx)));
        }
        if let View::Editing(editor) = &self.view {
            if editor.saving {
                return;
            }
            if editor.typed(cx) {
                let panel = cx.entity().downgrade();
                return ask(Self::losing(cx), window, cx, move |_, cx| {
                    let _ = panel.update(cx, |panel, cx| panel.turn(View::List, cx));
                });
            }
        }
        self.turn(View::List, cx);
    }

    fn losing(cx: &App) -> Question {
        let about = t(cx, "What you typed is not saved, and will be lost.");
        Question { title: t(cx, "Discard your changes?"), about, confirm: t(cx, "Discard"), look: ButtonVariant::Danger }
    }

    /// Back to what the core has, as it is there now.
    fn discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let View::Editing(editor) = &mut self.view {
            let now = self.held.as_ref().and_then(|held| held.text(&editor.held.key)).cloned();
            editor.show(now.unwrap_or_else(|| editor.held.clone()), window, cx);
        }
        self.error = None;
        self.read(window, cx);
        cx.notify();
    }

    // ── changes ──

    fn switch(&mut self, key: &str, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone().filter(|_| self.switching.is_none()) else { return };
        let (client, switched) = (core.client.clone(), key.to_owned());
        let file = FILE_KINDS.iter().position(|(kind, ..)| *kind == key);
        let writing = core.spawn(async move {
            match file {
                Some(at) => Core::switch_instruction_file(client, at, on).await,
                None => Core::switch_base_instruction(client, switched, on).await,
            }
        });
        (self.switching, self.error) = (Some((key.to_owned(), on)), None);
        cx.spawn_in(window, async move |this, cx| {
            let answer = writing.await;
            let _ = this.update_in(cx, |panel, window, cx| {
                panel.switching = None;
                match answer {
                    Some(Ok(answer)) => {
                        if let Some(held) = &mut panel.held {
                            match file {
                                Some(_) => held.files = files_read(&answer),
                                None => held.off = off(&answer),
                            }
                        }
                    }
                    Some(Err(error)) => panel.failed(&error, cx),
                    None => {}
                }
                panel.read(window, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let View::Editing(editor) = &self.view else { return };
        let (name, body) = editor.draft(cx);
        let change = self.style_of(&editor.held).map_or_else(|| editor.held.saving(&name, &body), |style| style.saving(&body));
        self.change(change, Then::Stays, window, cx);
    }

    /// The output style, if `text` is the one of it.
    fn style_of(&self, text: &Text) -> Option<&Style> {
        self.held.as_ref()?.style.as_ref().filter(|style| style.text.key == text.key)
    }

    /// Has the output style be of another kind, and asks first when something typed would be lost.
    fn choose(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let View::Editing(editor) = &self.view else { return };
        if self.style_of(&editor.held).is_none_or(|style| style.kind == id) {
            return;
        }
        let change = Style::choosing(id);
        if !editor.typed(cx) {
            return self.change(change, Then::Shows, window, cx);
        }
        let panel = cx.entity().downgrade();
        ask(Self::losing(cx), window, cx, move |window, cx| {
            let _ = panel.update(cx, |panel, cx| {
                if let View::Editing(editor) = &mut panel.view
                    && editor.held.key == STYLE
                {
                    editor.show(editor.held.clone(), window, cx);
                    panel.change(change, Then::Shows, window, cx);
                }
            });
        });
    }

    /// Changes the open text, and reads all of them anew.
    fn change(&mut self, (method, params): (&'static str, Value), then: Then, window: &mut Window, cx: &mut Context<Self>) {
        let View::Editing(editor) = &mut self.view else { return };
        let Some(core) = self.core.clone().filter(|_| !editor.saving) else { return };
        editor.saving = true;
        self.error = None;
        // An answer that was on its way may be older than the change.
        self.asked += 1;
        let (changing, link) = (core.spawn(call(core.client.clone(), method, params)), core.client.clone());
        cx.spawn_in(window, async move |this, cx| {
            let answer = changing.await;
            let _ = this.update_in(cx, |panel, window, cx| {
                // Connected anew, the form was freed already.
                if !panel.core.as_ref().is_some_and(|core| Arc::ptr_eq(&core.client, &link)) {
                    return;
                }
                let here = at_hand(&panel.focus, window, cx);
                if let View::Editing(editor) = &mut panel.view {
                    editor.saving = false;
                    match answer {
                        Some(Ok(_)) if then == Then::Closes => {
                            panel.turn(View::List, cx);
                            panel.refocus = here;
                        }
                        Some(Ok(state)) => match Text::read(&state) {
                            Some(text) if then == Then::Shows => editor.show(text, window, cx),
                            // The person may have gone on typing.
                            Some(text) => editor.held = text,
                            None => {}
                        },
                        Some(Err(error)) => panel.failed(&error, cx),
                        None => {}
                    }
                }
                panel.read(window, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Asks before Coy's text comes back, or before one of the person's own is deleted.
    fn ask_remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let View::Editing(Editor { held: text, .. }) = &self.view else { return };
        let (own, name) = (text.own, text.name(&cx.global::<I18n>().0));
        let question = if own {
            let about = t_with(cx, settings_words::DELETE_NAME_PERMANENTLY_THIS_CANNOT_BE_UNDONE, &[("name", Arg::Str(&name))]);
            Question { title: t(cx, settings_words::DELETE), about, confirm: t(cx, settings_words::DELETE), look: ButtonVariant::Danger }
        } else {
            let about = t_with(cx, settings_words::NAME_SAYS_AGAIN_WHAT_COY_SHIPS_YOUR, &[("name", Arg::Str(&name))]);
            Question { title: t(cx, settings_words::RESET_TO_DEFAULT), about, confirm: t(cx, settings_words::RESET), look: ButtonVariant::Danger }
        };
        let (panel, asked) = (cx.entity().downgrade(), text.key.clone());
        ask(question, window, cx, move |window, cx| {
            let _ = panel.update(cx, |panel, cx| {
                // The one that is open may be another one by now, and its revision a later one.
                let change = match &panel.view {
                    View::Editing(Editor { held: text, .. }) if text.key == asked => text.removing(),
                    _ => return,
                };
                panel.change(change, if own { Then::Closes } else { Then::Shows }, window, cx);
            });
        });
    }

    // ── the whole prompt ──

    fn open_whole(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        self.turn(View::Whole(None), cx);
        let asking = core.spawn(call(core.client.clone(), "instructions/previewHarness", json!({})));
        cx.spawn_in(window, async move |this, cx| {
            let answer = asking.await;
            let _ = this.update_in(cx, |panel, window, cx| {
                if !matches!(panel.view, View::Whole(None)) {
                    return;
                }
                match answer {
                    Some(Ok(answer)) => {
                        let signed_in = panel.demanded;
                        let word = |key: &str| answer[key].as_str().unwrap_or_default().to_owned();
                        let text = cx.new(|cx| {
                            let mut state = TextareaState::new(window, cx).auto_grow(8, 28);
                            state.set_value(as_sent(&answer, signed_in), window, cx);
                            state
                        });
                        panel.view = View::Whole(Some(Whole { model: (word("provider"), word("model")), text }));
                    }
                    answer => {
                        panel.turn(View::List, cx);
                        if let Some(Err(error)) = answer {
                            log::warn!("the whole prompt: {error}");
                            panel.error = Some((t(cx, "Couldn't load the prompt."), Some(error_text(&error).into())));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ── what is on the page ──

    /// A line of the prompt that nobody can change here, and why it is there.
    fn fixed(line: &str, why: Option<SharedString>, last: bool, app: &AppTheme, cx: &App) -> AnyElement {
        let line = div().text_size(app.font_code).line_height(app.line_ui).text_color(app.text).code_font(cx).child(SharedString::from(line.to_owned()));
        let row = v_flex().w_full().py(px(12.)).gap(px(4.)).when(!last, |row| row.border_b_1().border_color(app.border_muted));
        row.child(line).children(why.map(|why| widgets::muted(why, app))).into_any_element()
    }

    fn list(&self, held: &Held, app: &AppTheme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let connected = self.core.is_some();
        let add = widgets::button("add-instruction", t(cx, "Add instruction"), Look::Primary, connected, app)
            .when(connected, |button| button.on_click(cx.listener(|this, _, window, cx| this.open_layer(None, window, cx))));
        let mut fixed = Vec::new();
        if self.demanded {
            let why = t(cx, "Anthropic's server asks for this line when its sign-in is used.");
            fixed.push(Self::fixed(DEMANDED, Some(why), held.introduction.is_empty(), app, cx));
        }
        if !held.introduction.is_empty() {
            fixed.push(Self::fixed(&held.introduction, None, true, app, cx));
        }
        type Belongs = fn(&Text) -> bool;
        let parts: [(SharedString, Option<SharedString>, Option<AnyElement>, Belongs); 3] = [
            (t(cx, settings_words::YOUR_OWN), Some(t(cx, settings_words::SUB_AGENTS_GET_THEM_TOO)), Some(add.into_any_element()), |text| text.own),
            (t(cx, settings_words::WAY_OF_WORKING), None, None, |text| !text.own && !text.tools),
            (t(cx, settings_words::FOR_SINGLE_TOOLS), Some(t(cx, settings_words::A_CONVERSATION_GETS_ONE_OF_THESE_ONLY)), None, |text| !text.own && text.tools),
        ];
        let group = |name: SharedString, help: Option<SharedString>, action: Option<AnyElement>, rows: Vec<AnyElement>| {
            let copy = v_flex().flex_1().min_w_0().gap(px(4.)).child(head(name, app)).children(help.map(|help| widgets::muted(help, app)));
            let top = h_flex().w_full().gap(px(24.)).child(copy).children(action);
            v_flex().w_full().gap(px(12.)).child(top).child(widgets::card(rows, app)).into_any_element()
        };
        let mut groups = Vec::new();
        if !fixed.is_empty() {
            groups.push(group(
                t(cx, settings_words::HOW_THE_MODEL_IS_INTRODUCED),
                Some(t(cx, settings_words::THESE_LINES_CANNOT_BE_CHANGED_HERE)),
                None,
                fixed,
            ));
        }
        for (at, (name, help, action, belongs)) in parts.into_iter().enumerate() {
            let style = held.style.as_ref().filter(|_| at == 1).map(|style| &style.text);
            let texts: Vec<&Text> = style.into_iter().chain(held.texts.iter().filter(|text| belongs(text))).collect();
            let layers = if at == 0 { self.own.read(cx).layers().to_vec() } else { Vec::new() };
            let count = layers.len() + texts.len();
            let mut rows: Vec<AnyElement> = layers.iter().enumerate().map(|(at, layer)| self.layer_row(layer, at + 1 == count, app, cx)).collect();
            for text in texts {
                rows.push(self.row(text, held, rows.len() + 1 == count, app, cx));
            }
            if rows.is_empty() {
                rows.push(div().w_full().py(px(20.)).child(widgets::muted(t(cx, "No instructions added yet."), app)).into_any_element());
            }
            groups.push(group(name, help, action, rows));
        }
        let files = FILE_KINDS.iter().zip(held.files).enumerate().map(|(at, (kind, on))| self.file(kind, on, at + 1 == FILE_KINDS.len(), app, cx)).collect();
        // Behind the person's own: these are written by people as well.
        let place = groups.len() - 2;
        groups.insert(place, group(t(cx, settings_words::INSTRUCTION_FILES), None, None, files));
        groups
    }

    /// A kind of the files that people write for agents.
    fn file(
        &self,
        (kind, name, about): &(&'static str, &'static str, &'static str),
        on: bool,
        last: bool,
        app: &AppTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let on = self.stands(kind, on);
        let name = title(SharedString::from(*name), app).when(!on, |name| name.text_color(app.text_muted));
        let copy = v_flex().flex_1().min_w_0().gap(px(4.)).child(name).child(widgets::muted(t(cx, about), app));
        Self::line(last, app).child(copy).child(h_flex().flex_none().min_h(px(28.)).child(self.switch_of(kind, (*kind).into(), on, cx))).into_any_element()
    }

    /// How a switch stands: as it will once the core has answered.
    fn stands(&self, key: &str, held: bool) -> bool {
        self.switching.as_ref().filter(|(switching, _)| switching == key).map_or(held, |(_, on)| *on)
    }

    fn switch_of(&self, key: &str, name: SharedString, on: bool, cx: &mut Context<Self>) -> Switch {
        let switched = key.to_owned();
        Switch::new(SharedString::from(format!("on-{key}")))
            .checked(on)
            .accessibility_label(name)
            .disabled(self.core.is_none() || self.switching.is_some())
            .on_click(cx.listener(move |this, on: &bool, window, cx| this.switch(&switched, *on, window, cx)))
    }

    fn line(last: bool, app: &AppTheme) -> Div {
        h_flex().w_full().items_start().py(px(12.)).gap(px(16.)).when(!last, |row| row.border_b_1().border_color(app.border_muted))
    }

    /// The way back to the list. The arrow, not the button around it, stands on the page's edge.
    fn way_back(app: &AppTheme, cx: &mut Context<Self>) -> Div {
        div().ml(px(-6.)).child(back_button(cx.listener(|this, _, window, cx| this.back(window, cx)), app, cx))
    }

    fn pills(text: &Text, app: &AppTheme, cx: &App) -> Vec<Div> {
        let changed = (text.changed && !text.own).then(|| widgets::pill(t(cx, settings_words::MODIFIED), Tone::Neutral, app));
        let broken = text.broken.then(|| widgets::pill(t(cx, settings_words::UNAVAILABLE), Tone::Warning, app));
        changed.into_iter().chain(broken).collect()
    }

    /// A text in the list: its name with its signs, a line about it, and what can be done with it.
    fn entry(name: SharedString, signs: Vec<Div>, about: Option<Div>, on: bool, actions: Vec<AnyElement>, last: bool, app: &AppTheme) -> AnyElement {
        let name = title(name, app).min_w_0().truncate().when(!on, |name| name.text_color(app.text_muted));
        let copy = v_flex().flex_1().min_w_0().gap(px(4.)).child(h_flex().min_w_0().gap(px(8.)).child(name).children(signs)).children(about);
        Self::line(last, app).child(copy).child(h_flex().flex_none().min_h(px(28.)).gap(px(12.)).children(actions)).into_any_element()
    }

    fn row(&self, text: &Text, held: &Held, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let strings = cx.global::<I18n>().0;
        let (name, about) = (SharedString::from(text.name(&strings)), text.about(&strings));
        let on = self.stands(&text.key, held.is_on(&text.key));
        let kind = self.style_of(text).and_then(Style::chosen).map(|kind| widgets::pill(t(cx, &kind.label), Tone::Neutral, app));
        let signs = Self::pills(text, app, cx).into_iter().chain(kind).collect();
        let about = (!about.is_empty()).then(|| {
            let about = widgets::muted(about, app);
            if text.own { about.truncate() } else { about }
        });
        let edit = text.clone();
        let edit = widgets::button(SharedString::from(format!("edit-{}", text.key)), t(cx, "Edit"), Look::Plain, true, app)
            .on_click(cx.listener(move |this, _, window, cx| this.open(edit.clone(), window, cx)));
        let switch = self.switch_of(&text.key, name.clone(), on, cx);
        Self::entry(name, signs, about, on, vec![edit.into_any_element(), switch.into_any_element()], last, app)
    }

    /// One of the person's that is a layer for every model.
    fn layer_row(&self, layer: &Layer, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let own = self.own.read(cx);
        let (ready, folder) = (own.is_ready(), own.folder().cloned());
        let about = own.skill_words(layer, cx).unwrap_or_else(|| first_line(&layer.body).to_owned());
        let sign = match () {
            _ if layer.problem.is_some() => Some(settings_words::UNAVAILABLE),
            _ if own.lacks_skill(layer) => Some("Skill not found"),
            _ => None,
        };
        let signs = sign.map(|sign| widgets::pill(t(cx, sign), Tone::Warning, app)).into_iter().collect();
        let name = SharedString::from(layer.id.clone());
        let key = layer.key();
        // A block that never ends is written anew when the text is saved; other files are for another program to correct.
        let broken = layer.problem.as_ref().is_some_and(|problem| problem != "unclosed");
        let act = widgets::button(SharedString::from(format!("edit-{key}")), t(cx, if broken { "Open folder" } else { "Edit" }), Look::Plain, true, app);
        let act = match folder.filter(|_| broken) {
            Some(folder) => act.on_click(move |_, _, cx| cx.reveal_path(&folder)),
            None => {
                let layer = layer.clone();
                act.on_click(cx.listener(move |this, _, window, cx| this.open_layer(Some(layer.clone()), window, cx)))
            }
        };
        let switch = layer.problem.is_none().then(|| {
            let (layer, own) = (layer.clone(), self.own.clone());
            Switch::new(SharedString::from(format!("on-{key}")))
                .checked(layer.enabled)
                .accessibility_label(name.clone())
                .disabled(!ready)
                .on_click(move |on: &bool, _, cx| own.update(cx, |own, cx| own.turn(&layer, *on, cx)))
                .into_any_element()
        });
        let about = (!about.is_empty()).then(|| widgets::muted(about, app).truncate());
        Self::entry(name, signs, about, layer.enabled, [act.into_any_element()].into_iter().chain(switch).collect(), last, app)
    }

    fn editor(&self, editor: &Editor, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let strings = cx.global::<I18n>().0;
        let (idle, typed) = (self.core.is_some() && !editor.saving, editor.typed(cx));
        let ready = idle && editor.complete(cx);
        let text = &editor.held;
        let name = SharedString::from(text.name(&strings));
        let delete = text.own.then(|| {
            widgets::button("delete-instruction", t(cx, settings_words::DELETE), Look::Danger, idle, app)
                .when(idle, |button| button.on_click(cx.listener(|this, _, window, cx| this.ask_remove(window, cx))))
        });
        let discard = typed.then(|| {
            widgets::button("discard-instruction", t(cx, "Discard"), Look::Plain, !editor.saving, app)
                .when(!editor.saving, |button| button.on_click(cx.listener(|this, _, window, cx| this.discard(window, cx))))
        });
        let save = typed.then(|| {
            let label = if editor.saving { "Saving…" } else { "Save" };
            widgets::button("save-instruction", t(cx, label), Look::Primary, ready, app)
                .when(ready, |button| button.on_click(cx.listener(|this, _, window, cx| this.save(window, cx))))
        });
        let named = h_flex().flex_1().min_w_0().gap(px(8.)).child(head(name, app)).children(Self::pills(text, app, cx));
        let top = h_flex().w_full().min_h(px(28.)).gap(px(8.)).child(Self::way_back(app, cx));
        let top = top.child(named).children(delete).children(discard).children(save);
        let page = v_flex().w_full().gap(px(16.)).child(top);
        let plate = widgets::text_plate("instruction-text", &editor.body, app);
        if text.own {
            let title = editor.name.as_ref().map(|name| widgets::section(t(cx, settings_words::TITLE), None, false, app).child(widgets::field(name, app)));
            let text = widgets::section(t(cx, settings_words::INSTRUCTION_CONTENT), None, true, app).child(plate);
            return page.child(widgets::card(title.into_iter().chain([text]).map(IntoElement::into_any_element).collect(), app)).into_any_element();
        }
        let about = text.about(&strings);
        // Below the text: beside the title it would come up under the pointer that has just pressed Save.
        let reset = text.copied.then(|| {
            let reset = widgets::button("reset-instruction", t(cx, settings_words::RESET_TO_DEFAULTS), Look::Plain, idle, app);
            h_flex().child(reset.when(idle, |button| button.on_click(cx.listener(|this, _, window, cx| this.ask_remove(window, cx)))))
        });
        page.children((!about.is_empty()).then(|| widgets::muted(about, app)))
            .children(self.style_of(text).map(|style| Self::kinds(style, idle, app, cx)))
            .child(plate.bg(app.bg_layer_1).rounded(app.radius_lg).border_color(app.border_muted).py(px(10.)))
            .children(reset)
            .into_any_element()
    }

    /// The kinds of default that the output style can begin with, and the person's own.
    fn kinds(style: &Style, idle: bool, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let ids: Vec<String> = style.kinds.iter().map(|kind| kind.id.clone()).collect();
        let tabs = TabBar::new("style-kinds")
            .segmented()
            .when_some(ids.iter().position(|id| *id == style.kind), |tabs, at| tabs.selected_index(at))
            .on_click(cx.listener(move |this, at: &usize, window, cx| this.choose(&ids[*at], window, cx)))
            .children(style.kinds.iter().map(|kind| Tab::new().label(t(cx, &kind.label)).disabled(!idle)));
        let about = style.chosen().map(|kind| kind.description.as_str()).filter(|about| !about.is_empty()).map(|about| t(cx, about));
        v_flex().w_full().gap(px(8.)).child(h_flex().flex_wrap().child(tabs)).children(about.map(|about| widgets::muted(about, app)))
    }

    fn whole(&self, whole: Option<&Whole>, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let copy = whole.map(|whole| {
            let text = whole.text.clone();
            CopyButton::new("copy-prompt", t(cx, "Copy"), move |cx| Some(text.read(cx).value().to_string())).says_before()
        });
        let name = h_flex().flex_1().min_w_0().child(head(t(cx, "The whole prompt"), app));
        let top = h_flex().w_full().min_h(px(28.)).gap(px(8.)).child(Self::way_back(app, cx));
        let page = v_flex().w_full().gap(px(16.)).child(top.child(name).children(copy));
        let Some(whole) = whole else { return page.child(widgets::muted(t(cx, "Loading…"), app)).into_any_element() };
        let (provider, model) = &whole.model;
        let known = self.models.known.iter().find(|known| known.provider == *provider && known.id == *model).map(|known| known.name.clone());
        let model = known.unwrap_or_else(|| model.clone());
        // A core without a default model names none.
        let whose = (!model.is_empty()).then(|| t_with(cx, "What {{model}} gets at the start of a new conversation.", &[("model", Arg::Str(&model))]));
        let text = Textarea::new(&whole.text).readonly(true).appearance(false).bordered(false).text_size(app.font_ui).line_height(app.line_ui);
        let plate = div().w_full().px(px(10.)).py(px(10.)).rounded(app.radius_lg).bg(app.bg_layer_1).border_1().border_color(app.border_muted).child(text);
        page.children(whose.map(|whose| widgets::muted(whose, app))).child(plate).into_any_element()
    }
}

impl Render for BasePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.shown) {
            self.read(window, cx);
        }
        self.place.drawn();
        if std::mem::take(&mut self.refocus) {
            let focus = self.focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
        let app = AppTheme::global(cx).clone();
        // The form of a layer says itself what went wrong with it.
        let of_a_layer = self.own.read(cx).error().filter(|_| matches!(self.view, View::List)).cloned();
        let error = self.error.clone().or(of_a_layer).map(|(summary, detail)| widgets::error_notice(summary, detail, &app));
        let page = v_flex().track_focus(&self.focus).w_full().gap(px(16.)).on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            if is_escape(event) && !matches!(this.view, View::List) {
                cx.stop_propagation();
                this.back(window, cx);
            }
        }));
        let page = page.children(error);
        match &self.view {
            View::Editing(editor) => return page.child(self.editor(editor, &app, cx)),
            View::Whole(whole) => return page.child(self.whole(whole.as_ref(), &app, cx)),
            View::Layer => return page.child(self.own.clone()),
            View::List => {}
        }
        let connected = self.core.is_some();
        let whole = widgets::button("whole-prompt", t(cx, "Show the whole prompt"), Look::Plain, connected, &app)
            .when(connected, |button| button.on_click(cx.listener(|this, _, window, cx| this.open_whole(window, cx))));
        let about = t(cx, "Some of these texts name tools and marks that the model needs, so a change can make it work worse.");
        let when = t(cx, "A new conversation takes a change at once, an open one when it is compacted or its prompt cache has run out.");
        let intro = v_flex().flex_1().min_w(px(300.)).gap(px(6.)).child(widgets::muted(about, &app)).child(widgets::muted(when, &app));
        // In a narrow window the button goes under the words.
        let page = page.gap(px(24.)).child(h_flex().w_full().flex_wrap().items_start().gap_x(px(24.)).gap_y(px(12.)).child(intro).child(whole));
        match &self.held {
            Some(held) => page.children(self.list(held, &app, cx)),
            None if self.error.is_some() => page,
            None => page.child(widgets::muted(t(cx, if connected { "Loading…" } else { settings_words::NOT_CONNECTED }), &app)),
        }
    }
}

#[allow(clippy::disallowed_methods, reason = "a test may wait")]
#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use serde_json::{Value, json};

    use super::{AGENT, DEMANDED, FILE_KINDS, Held, KNOWN, LEAD, STYLE, TAKEN_BACK, Text, TextWords, as_sent, files_read, off, reading, switched};
    use crate::strings::tests::untranslated;

    const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../..");

    fn state(group: &str, id: &str, more: Value) -> Value {
        let mut state = json!({ "group": group, "id": id, "label": "Heading", "body": "# Heading\n\n- Do it.", "userOverride": false, "modified": false,
            "revision": "r1" });
        state.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        state
    }

    fn text(group: &str, id: &str, more: Value) -> Text {
        Text::read(&state(group, id, more)).unwrap()
    }

    #[test]
    fn the_persons_own_come_first_and_one_that_the_page_does_not_know_last() {
        let shared = json!([
            state("shared", "05-tool-calls", json!({})),
            state("shared", "25-editing", json!({ "userOverride": true, "modified": true })),
            state("shared", "50-skills", json!({ "tools": ["Skill"] })),
            state("shared", "90-bot-mode", json!({ "for": ["bots"] })),
            state("shared", "95-new", json!({})),
            state("shared", "user-mine", json!({ "custom": true, "label": "Mine", "userOverride": true, "modified": true })),
        ]);
        let roles = json!([state("role", "lead", json!({})), state("role", "agent", json!({}))]);
        let held = Held::read(&shared, &roles, &json!({ "body": "You are Coy.\n" }), &json!({ "disabledBlocks": ["shared/25-editing", "model/x"] }));
        let keys: Vec<&str> = held.texts.iter().map(|text| text.key.as_str()).collect();
        assert_eq!(keys, ["shared/user-mine", LEAD, "shared/25-editing", "shared/05-tool-calls", AGENT, "shared/50-skills", "shared/95-new"]);
        assert_eq!(held.introduction, "You are Coy.");
        assert!(!held.is_on("shared/25-editing") && held.is_on(LEAD));
        let ko = Strings::new(Locale::Ko);
        assert_eq!((held.texts[0].name(&ko), held.texts[0].about(&ko)), ("Mine".to_owned(), "Heading".to_owned()), "its own title, and how it begins");
        assert_eq!((held.texts[6].name(&ko), held.texts[6].about(&ko)), ("Heading".to_owned(), String::new()));
        assert!(held.text("shared/50-skills").unwrap().tools && !held.text(LEAD).unwrap().tools);
    }

    #[test]
    fn a_switch_leaves_those_of_other_pages_alone() {
        let held = off(&json!({ "disabledBlocks": ["model/x", "shared/25-editing"] }));
        assert_eq!(switched(held.clone(), LEAD, false), ["model/x", "shared/25-editing", LEAD]);
        assert_eq!(switched(held.clone(), "shared/25-editing", true), ["model/x"]);
        assert_eq!(switched(held.clone(), "shared/25-editing", false), ["model/x", "shared/25-editing"], "once");
        assert!(off(&json!({})).is_empty());
    }

    #[test]
    fn each_kind_of_instruction_file_is_read_or_not() {
        for (mode, files) in [("off", [false; 2]), ("agents", [true, false]), ("claude", [false, true]), ("all", [true; 2])] {
            assert_eq!(files_read(&json!({ "instructionFiles": mode })), files);
            assert_eq!(reading(files), ("instructions/setInstructionFiles", json!({ "mode": mode })));
        }
        assert_eq!(files_read(&json!({})), [false; 2], "a core that does not say it reads none");
    }

    #[test]
    fn a_change_names_the_text_it_replaces() {
        let (coys, own) = (text("shared", "25-editing", json!({})), text("shared", "user-mine", json!({ "custom": true })));
        assert_eq!(
            coys.saving("", "New."),
            ("instructions/saveInstructionFile", json!({ "input": { "group": "shared", "id": "25-editing", "body": "New.", "expectedRevision": "r1" } }))
        );
        assert_eq!(
            own.saving("Mine", "New."),
            ("instructions/saveSystemRule", json!({ "input": { "id": "user-mine", "label": "Mine", "body": "New.", "expectedRevision": "r1" } }))
        );
        assert_eq!(coys.removing(), ("instructions/resetInstructionFile", json!({ "group": "shared", "id": "25-editing", "expectedRevision": "r1" })));
        assert_eq!(own.removing(), ("instructions/deleteSystemRule", json!({ "id": "user-mine", "expectedRevision": "r1" })));
    }

    /// The core writes these two only into the request, so the page has them a second time.
    #[test]
    fn the_whole_prompt_begins_as_the_core_sends_it() {
        let file = format!("{ROOT}/native/core/crates/mixdog-ai/src/providers/anthropic/body.rs");
        let source = std::fs::read_to_string(file).unwrap().replace("\r\n", "\n").replace("\\\n", "");
        for line in [DEMANDED, TAKEN_BACK] {
            assert!(source.contains(&format!("\"{line}\"")), "the core says something else now: {line}");
        }
        let answer = json!({ "provider": "anthropic-oauth", "text": "# Rules" });
        let sent = as_sent(&answer, true);
        assert_eq!(sent, format!("{DEMANDED}\n\n{TAKEN_BACK}\n\n# Rules"));
        assert_eq!(as_sent(&answer, false), "# Rules", "the provider that a core without any names");
        assert_eq!(as_sent(&json!({ "provider": "anthropic", "text": "# Rules" }), true), "# Rules", "a key asks for no such line");
    }

    /// One that upstream adds or renames would else stand on the page under its heading for the model, without a word about it.
    #[test]
    fn the_table_has_every_text_that_comes_with_coy() {
        let folder = std::fs::read_dir(format!("{ROOT}/src/rules/shared")).unwrap().map(|entry| entry.unwrap().path());
        let bots = |path: &std::path::PathBuf| std::fs::read_to_string(path).unwrap().replace("\r\n", "\n").starts_with("---\nfor: bots\n");
        let shared = folder.filter(|path| !bots(path)).map(|path| format!("shared/{}", path.file_stem().unwrap().to_string_lossy()));
        let mut there: Vec<String> = shared.chain([LEAD.to_owned(), AGENT.to_owned(), STYLE.to_owned()]).collect();
        let mut table: Vec<String> = KNOWN.iter().map(|(key, ..)| (*key).to_owned()).collect();
        there.sort();
        table.sort();
        assert_eq!(there, table);
    }

    #[test]
    fn the_words_kept_in_tables_are_in_the_catalogs() {
        let own_words = ["Skills", "Worktrees", "Memory"];
        let missing = untranslated(KNOWN.iter().flat_map(|(_, title, about)| [*title, *about]).filter(|text| !own_words.contains(text)));
        assert!(missing.is_empty(), "{missing:?}");
        assert!(untranslated(FILE_KINDS.map(|(.., about)| about)).is_empty());
    }
}
