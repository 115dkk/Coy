//! Settings, Instructions, Base instructions (ADR 0011): the texts that Coy gives to every model, and the person's own beside them.
//! Each is a rule file of the core. A changed one is a copy in the person's folder that the core reads in place of Coy's, so it can
//! always be put back; one of the person's own joins them. What is switched off stands in the core's `harness.json`. The texts of the
//! single agents are on the page Agents, and those of Mixdog's bots reach nothing that Coy shows.

use coy_presentation::settings::words as settings_words;
use std::sync::Arc;

use coy_i18n::{Arg, Strings};
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::input::{InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::switch::Switch;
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
use crate::model_picker::Models;
use crate::provider_model::{ProviderPage, Tone};
use crate::settings::Place;
use crate::skills::back_button;
use crate::strings::{I18n, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

use coy_presentation::settings::files::{Text, *};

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
    async fn base_instructions(client: Arc<Client>) -> Result<Held, ClientError> {
        let list = |group: &'static str| call(client.clone(), "instructions/listInstructionFiles", json!({ "group": group }));
        let (shared, roles) = (list("shared").await?, list("role").await?);
        let introduction = call(client.clone(), "instructions/getInstructionFile", json!({ "group": "role", "id": "lead-identity" })).await?;
        let switches = call(client.clone(), "instructions/getHarnessMeta", json!({})).await?;
        let files = files_read(&Self::tool_settings(client).await?);
        Ok(Held { files, ..Held::read(&shared, &roles, &introduction, &switches) })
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

/// A text that is open, or a new one.
struct Editor {
    /// What the core has; `None` for a new one.
    held: Option<Text>,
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
        let (held_name, held_body) = self.held.as_ref().map(|text| (text.title.as_str(), text.body.trim())).unwrap_or_default();
        (self.name.is_some() && name != held_name) || !body.lines().eq(held_body.lines())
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
        self.held = Some(text);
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
}

impl BasePanel {
    pub fn new(core: Option<Core>, place: Place, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut panel = BasePanel {
            core: None,
            held: None,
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
        };
        panel.set_core(core, window, cx);
        panel
    }

    pub fn set_core(&mut self, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) {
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
            && let Some(open) = editor.held.as_ref().filter(|_| !editor.saving && !editor.typed(cx))
        {
            match held.text(&open.key) {
                Some(text) if text == open => {}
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

    fn open(&mut self, text: Option<Text>, window: &mut Window, cx: &mut Context<Self>) {
        let own = text.as_ref().is_none_or(|text| text.own);
        let hint = t(cx, settings_words::ENTER_INSTRUCTIONS);
        let name = own.then(|| cx.new(|cx| InputState::new(window, cx)));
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
        let mut editor = Editor { held: None, name, body, saving: false, _subscriptions };
        match text {
            Some(text) => {
                editor.show(text, window, cx);
                self.turn(View::Editing(editor), cx);
            }
            None => {
                let name = editor.name.clone();
                self.turn(View::Editing(editor), cx);
                self.refocus = false;
                if let Some(name) = name {
                    name.update(cx, |name, cx| name.focus(window, cx));
                }
            }
        }
    }

    /// Goes back to the list, and asks first when something typed would be lost.
    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let View::Editing(editor) = &self.view {
            if editor.saving {
                return;
            }
            if editor.typed(cx) {
                let about = t(cx, "What you typed is not saved, and will be lost.");
                let question = Question { title: t(cx, "Discard your changes?"), about, confirm: t(cx, "Discard"), look: ButtonVariant::Danger };
                let panel = cx.entity().downgrade();
                return ask(question, window, cx, move |_, cx| {
                    let _ = panel.update(cx, |panel, cx| panel.turn(View::List, cx));
                });
            }
        }
        self.turn(View::List, cx);
    }

    /// Back to what the core has, as it is there now.
    fn discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let View::Editing(editor) = &mut self.view
            && let Some(open) = editor.held.clone()
        {
            let now = self.held.as_ref().and_then(|held| held.text(&open.key)).cloned();
            editor.show(now.unwrap_or(open), window, cx);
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
        let (change, then) = match &editor.held {
            Some(text) => (text.saving(&name, &body), Then::Stays),
            None => (("instructions/saveSystemRule", json!({ "input": { "label": name, "body": body } })), Then::Closes),
        };
        self.change(change, then, window, cx);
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
                            text => editor.held = text.or(editor.held.take()),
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
        let View::Editing(Editor { held: Some(text), .. }) = &self.view else { return };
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
                    View::Editing(Editor { held: Some(text), .. }) if text.key == asked => text.removing(),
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
    fn fixed(line: &str, why: SharedString, last: bool, app: &AppTheme, cx: &App) -> AnyElement {
        let line = div().text_size(app.font_code).line_height(app.line_ui).text_color(app.text).code_font(cx).child(SharedString::from(line.to_owned()));
        let row = v_flex().w_full().py(px(12.)).gap(px(4.)).when(!last, |row| row.border_b_1().border_color(app.border_muted));
        row.child(line).child(widgets::muted(why, app)).into_any_element()
    }

    fn list(&self, held: &Held, app: &AppTheme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let connected = self.core.is_some();
        let add = widgets::button("add-instruction", t(cx, "Add instruction"), Look::Primary, connected, app)
            .when(connected, |button| button.on_click(cx.listener(|this, _, window, cx| this.open(None, window, cx))));
        let mut fixed = Vec::new();
        if self.demanded {
            let why = t(
                cx,
                "Anthropic's server asks for this line when its sign-in is used. The next sentence takes it back: the model does not run in Claude Code.",
            );
            fixed.push(Self::fixed(DEMANDED, why, held.introduction.is_empty(), app, cx));
        }
        if !held.introduction.is_empty() {
            fixed.push(Self::fixed(&held.introduction, t(cx, settings_words::BY_THIS_LINE_THE_MODEL_KNOWS_THAT), true, app, cx));
        }
        type Belongs = fn(&Text) -> bool;
        let parts: [(SharedString, Option<SharedString>, Option<AnyElement>, Belongs); 3] = [
            (t(cx, settings_words::YOUR_OWN), Some(t(cx, settings_words::THEY_COME_AFTER_THOSE_OF_COY_FOR)), Some(add.into_any_element()), |text| text.own),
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
        for (name, help, action, belongs) in parts {
            let texts: Vec<&Text> = held.texts.iter().filter(|text| belongs(text)).collect();
            let mut rows: Vec<AnyElement> = texts.iter().enumerate().map(|(at, text)| self.row(text, held, at + 1 == texts.len(), app, cx)).collect();
            if rows.is_empty() {
                rows.push(div().w_full().py(px(20.)).child(widgets::muted(t(cx, "No instructions added yet."), app)).into_any_element());
            }
            groups.push(group(name, help, action, rows));
        }
        let files = FILE_KINDS.iter().zip(held.files).enumerate().map(|(at, (kind, on))| self.file(kind, on, at + 1 == FILE_KINDS.len(), app, cx)).collect();
        let about = t(cx, settings_words::FILES_WITH_RULES_FOR_AGENTS_WHAT_THEY);
        // Behind the person's own: these are written by people as well.
        let place = groups.len() - 2;
        groups.insert(place, group(t(cx, settings_words::INSTRUCTION_FILES), Some(about), None, files));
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

    fn row(&self, text: &Text, held: &Held, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let strings = cx.global::<I18n>().0;
        let (name, about) = (SharedString::from(text.name(&strings)), text.about(&strings));
        let on = self.stands(&text.key, held.is_on(&text.key));
        let copy = v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(4.))
            .child(
                h_flex()
                    .min_w_0()
                    .gap(px(8.))
                    .child(title(name.clone(), app).min_w_0().truncate().when(!on, |name| name.text_color(app.text_muted)))
                    .children(Self::pills(text, app, cx)),
            )
            .children((!about.is_empty()).then(|| {
                let about = widgets::muted(about, app);
                if text.own { about.truncate() } else { about }
            }));
        let edit = text.clone();
        let edit = widgets::button(SharedString::from(format!("edit-{}", text.key)), t(cx, "Edit"), Look::Plain, true, app)
            .on_click(cx.listener(move |this, _, window, cx| this.open(Some(edit.clone()), window, cx)));
        let switch = self.switch_of(&text.key, name, on, cx);
        Self::line(last, app).child(copy).child(h_flex().flex_none().min_h(px(28.)).gap(px(12.)).child(edit).child(switch)).into_any_element()
    }

    fn editor(&self, editor: &Editor, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let strings = cx.global::<I18n>().0;
        let (idle, typed) = (self.core.is_some() && !editor.saving, editor.typed(cx));
        let ready = idle && editor.complete(cx);
        let held = editor.held.as_ref();
        let name = held.map_or_else(|| t(cx, "New instruction"), |text| text.name(&strings).into());
        let delete = held.filter(|text| text.own).map(|_| {
            widgets::button("delete-instruction", t(cx, settings_words::DELETE), Look::Danger, idle, app)
                .when(idle, |button| button.on_click(cx.listener(|this, _, window, cx| this.ask_remove(window, cx))))
        });
        let discard = (typed && held.is_some()).then(|| {
            widgets::button("discard-instruction", t(cx, "Discard"), Look::Plain, !editor.saving, app)
                .when(!editor.saving, |button| button.on_click(cx.listener(|this, _, window, cx| this.discard(window, cx))))
        });
        let save = (typed || held.is_none()).then(|| {
            let label = if editor.saving { "Saving…" } else { "Save" };
            widgets::button("save-instruction", t(cx, label), Look::Primary, ready, app)
                .when(ready, |button| button.on_click(cx.listener(|this, _, window, cx| this.save(window, cx))))
        });
        let named = h_flex().flex_1().min_w_0().gap(px(8.)).child(head(name, app)).children(held.map(|text| Self::pills(text, app, cx)).unwrap_or_default());
        let top = h_flex().w_full().min_h(px(28.)).gap(px(8.)).child(Self::way_back(app, cx));
        let top = top.child(named).children(delete).children(discard).children(save);
        let page = v_flex().w_full().gap(px(16.)).child(top);
        let plate = widgets::text_plate("instruction-text", &editor.body, app);
        let Some(text) = held.filter(|text| !text.own) else {
            let title = editor.name.as_ref().map(|name| widgets::section(t(cx, settings_words::TITLE), None, false, app).child(widgets::field(name, app)));
            let text = widgets::section(t(cx, settings_words::INSTRUCTION_CONTENT), None, true, app).child(plate);
            return page.child(widgets::card(title.into_iter().chain([text]).map(IntoElement::into_any_element).collect(), app)).into_any_element();
        };
        let about = text.about(&strings);
        // Below the text: beside the title it would come up under the pointer that has just pressed Save.
        let reset = text.copied.then(|| {
            let reset = widgets::button("reset-instruction", t(cx, settings_words::RESET_TO_DEFAULTS), Look::Plain, idle, app);
            h_flex().child(reset.when(idle, |button| button.on_click(cx.listener(|this, _, window, cx| this.ask_remove(window, cx)))))
        });
        page.children((!about.is_empty()).then(|| widgets::muted(about, app)))
            .child(plate.bg(app.bg_layer_1).rounded(app.radius_lg).border_color(app.border_muted).py(px(10.)))
            .children(reset)
            .into_any_element()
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
        let differs = t(cx, "The folder and the project's own files differ from one conversation to the next, and the tools are described apart from it.");
        let about = v_flex().w_full().gap(px(6.)).children(whose.map(|whose| widgets::muted(whose, app))).child(widgets::muted(differs, app));
        let text = Textarea::new(&whole.text).readonly(true).appearance(false).bordered(false).text_size(app.font_ui).line_height(app.line_ui);
        let plate = div().w_full().px(px(10.)).py(px(10.)).rounded(app.radius_lg).bg(app.bg_layer_1).border_1().border_color(app.border_muted).child(text);
        page.child(about).child(plate).into_any_element()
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
        let error = self.error.clone().map(|(summary, detail)| widgets::error_notice(summary, detail, &app));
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
            View::List => {}
        }
        let connected = self.core.is_some();
        let whole = widgets::button("whole-prompt", t(cx, "Show the whole prompt"), Look::Plain, connected, &app)
            .when(connected, |button| button.on_click(cx.listener(|this, _, window, cx| this.open_whole(window, cx))));
        let about = t(
            cx,
            "Coy gives these texts to every model. Some name tools and marks that the model needs, so a change can make it work worse. Everything can be \
            put back.",
        );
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

    use super::{AGENT, DEMANDED, FILE_KINDS, Held, KNOWN, LEAD, TAKEN_BACK, Text, TextWords, as_sent, files_read, off, reading, switched};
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
        let mut there: Vec<String> = shared.chain([LEAD.to_owned(), AGENT.to_owned()]).collect();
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
