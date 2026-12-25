//! Finding a session again (SessionSearchDialog.tsx, session-search.ts): by its title, with every letter that is typed, and by what was
//! said in it, once that is asked for with Enter or the button. The core knows the best passage of each session and who said it
//! (`thread/search`); its message is read for when that was, and to show it where the conversation does not reach back to it.
//! `shell/session_panel.rs` draws what was found and goes there.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::component::text::{RangeHighlight, TextViewState};
use gpui_kit::component::{IconName, WindowExt, v_flex};
use gpui_kit::*;
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClient, engine::Client};
use mixdog_protocol::{MaybeBlob, ThreadItem};
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;

use crate::connection::Core;
use crate::found::{self, Needle};
use crate::prompt_rail;
use crate::search_field::{FieldEvent, SearchField, clear_button, focus_message, plate, switch};
use crate::shell::Shell;
use crate::strings::{self, I18n, t};
use crate::theme::AppTheme;
use crate::transcript::markdown_text;
use crate::widgets::{self, fact};
use crate::windows;
use crate::workbench::side::reachable;

/// A message in which it was said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub thread: String,
    /// The message, as its row in the conversation is called; `None` in a session that the core has written down before it kept that. Of a
    /// reply in several parts it is the first.
    pub item: Option<String>,
    /// The person said it, or the agent.
    pub own: Option<bool>,
    /// The passage, in one line.
    pub snippet: String,
    pub message: Option<Message>,
}

/// What the message says of itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    /// The person wrote it. The others are the agent's.
    pub own: bool,
    pub at: Option<i64>,
    pub text: String,
}

/// Why a search finds nothing, whatever was said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsearchable {
    TooCommon,
    TooShort,
}

/// What came of a question.
pub struct Answered {
    /// `None` when the core could not search.
    pub hits: Option<Vec<Said>>,
    pub why: Option<Unsearchable>,
}

impl Answered {
    /// What is said when there is nothing to show.
    pub fn nothing(&self) -> &'static str {
        match self.why {
            None => "No results found.",
            Some(Unsearchable::TooCommon) => "These words are so common that they are not searched for. Type a rarer one.",
            Some(Unsearchable::TooShort) => "This is too short to be searched for. Type a longer word.",
        }
    }
}

pub struct SessionSearch {
    /// Made when it is first drawn.
    field: Option<Entity<SearchField>>,
    typed: SharedString,
    needles: Vec<Needle>,
    /// The archived sessions are looked through as well.
    archived: bool,
    /// They are all that is listed, so there is nothing to include.
    pub in_archive: bool,
    asking: Option<Task<()>>,
    answered: Option<Answered>,
    /// The line that the arrows stand on: the titles are counted first, then what was said.
    pub marked: Option<usize>,
    pub titles: UniformListScrollHandle,
    pub passages: ScrollHandle,
    _typing: Option<Subscription>,
}

/// By the window that each belongs to.
#[derive(Default)]
struct Kept(HashMap<Option<WindowId>, Entity<SessionSearch>>);

impl Global for Kept {}

impl SessionSearch {
    /// The one of the window.
    pub fn of(cx: &mut App) -> Entity<SessionSearch> {
        let window = windows::in_hand(cx);
        if let Some(search) = cx.default_global::<Kept>().0.get(&window) {
            return search.clone();
        }
        let search = cx.new(|_| SessionSearch {
            field: None,
            typed: SharedString::default(),
            needles: Vec::new(),
            archived: false,
            in_archive: false,
            asking: None,
            answered: None,
            marked: None,
            titles: UniformListScrollHandle::new(),
            passages: ScrollHandle::new(),
            _typing: None,
        });
        let open: Vec<_> = windows::all(cx).into_iter().map(|(window, _)| Some(window.window_id())).collect();
        let kept = &mut cx.global_mut::<Kept>().0;
        kept.retain(|window, _| open.contains(window));
        kept.insert(window, search.clone());
        search
    }

    /// The words to find; none while nothing is typed.
    pub fn needles(&self) -> &[Needle] {
        &self.needles
    }

    pub fn has_keys(&self, window: &Window, cx: &App) -> bool {
        self.field.as_ref().is_some_and(|field| field.read(cx).has_keys(window, cx))
    }

    pub fn typed(&self) -> &SharedString {
        &self.typed
    }

    pub fn with_archived(&self) -> bool {
        self.archived
    }

    pub fn is_asking(&self) -> bool {
        self.asking.is_some()
    }

    pub fn answered(&self) -> Option<&Answered> {
        self.answered.as_ref()
    }

    /// Asks the core for what was said. Another question, or another letter, makes the answer to this one forgotten.
    pub fn ask(&mut self, core: &Core, cx: &mut Context<Self>) {
        if self.needles.is_empty() {
            return;
        }
        let asking = core.spawn(search_said(core.client.clone(), self.typed.to_string(), self.needles.clone()));
        (self.answered, self.marked) = (None, None);
        self.asking = Some(cx.spawn(async move |this, cx| {
            let answered = match asking.await {
                Some(Ok(answered)) => answered,
                Some(Err(error)) => {
                    log::warn!("thread/search: {error}");
                    Answered { hits: None, why: None }
                }
                None => Answered { hits: None, why: None },
            };
            let _ = this.update(cx, |this, cx| {
                (this.asking, this.answered) = (None, Some(answered));
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn follow(&mut self, field: &Entity<SearchField>, event: &FieldEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            FieldEvent::Typed => {
                self.typed = field.read(cx).text().clone();
                self.needles = found::words(&self.typed);
                (self.asking, self.answered, self.marked) = (None, None, None);
                cx.notify();
            }
            FieldEvent::Enter { .. } if self.marked.is_some() => in_shell(window, cx, Shell::open_marked),
            FieldEvent::Enter { .. } => in_shell(window, cx, |shell, _, cx| shell.search_said(cx)),
            FieldEvent::Escape if self.typed.is_empty() => window.defer(cx, focus_message),
            FieldEvent::Escape => field.update(cx, |field, cx| field.set_text("", window, cx)),
            FieldEvent::Move(by) => {
                let by = *by;
                in_shell(window, cx, move |shell, _, cx| shell.mark_session(by, cx));
            }
        }
    }
}

/// Only the shell knows the lines that are listed.
fn in_shell(window: &mut Window, cx: &mut App, act: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) + 'static) {
    window.defer(cx, move |window, cx| {
        if let Some(shell) = Shell::of(window, cx) {
            shell.update(cx, |shell, cx| act(shell, window, cx));
        }
    });
}

impl Render for SessionSearch {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let field = match &self.field {
            Some(field) => field.clone(),
            None => {
                let placeholder = t(cx, "Search sessions…");
                let field = cx.new(|cx| SearchField::new(placeholder, window, cx));
                self._typing = Some(cx.subscribe_in(&field, window, Self::follow));
                self.field.insert(field).clone()
            }
        };
        let archive = gpui_kit::component::Icon::new(gpui_kit::assets::IconName::Archive).size(px(14.));
        let archived = (!self.in_archive).then(|| {
            let archived = switch("search-archived", archive, t(cx, "Include archived sessions"), self.archived, &app);
            let archived = reachable(archived, &app).on_click(cx.listener(|this, _, _, cx| {
                (this.archived, this.marked) = (!this.archived, None);
                cx.notify();
            }));
            archived.into_any_element()
        });
        let after = clear_button(&field, &app, cx).into_iter().chain(archived);
        plate(&field, Some(IconName::Search), after, &app)
    }
}

/// The best passage of each session, in the order of the core, each with its message.
async fn search_said(client: Arc<Client>, typed: String, words: Vec<Needle>) -> Result<Answered, ClientError> {
    // The core compares the letters as they are, and what is typed on a Mac may come in parts.
    let query: String = typed.trim().nfc().collect();
    let answer = client.call_raw("thread/search", json!({ "query": query, "includeReason": true }), CallOptions::default()).await?;
    let mut hits = passages(&answer);
    for hit in &mut hits {
        let Some(item) = &hit.item else { continue };
        let params = json!({ "threadId": hit.thread, "itemIds": [item] });
        match client.call_raw("thread/items/read", params, CallOptions::default()).await {
            Ok(answer) => hit.message = of_hit(message(&answer["items"][0]), hit, &words),
            Err(error) => log::debug!("thread/items/read: {error}"),
        }
    }
    Ok(Answered { hits: Some(hits), why: unsearchable(&answer) })
}

fn unsearchable(answer: &Value) -> Option<Unsearchable> {
    match answer["reason"].as_str()? {
        "tooCommon" => Some(Unsearchable::TooCommon),
        "tooShort" => Some(Unsearchable::TooShort),
        _ => None,
    }
}

/// What is shown of a hit whose conversation does not reach back to it: the message, or the passage alone when that stands in a later part
/// of the reply than the one that was read.
fn of_hit(read: Option<Message>, hit: &Said, words: &[Needle]) -> Option<Message> {
    let (own, at) = read.as_ref().map_or((hit.own, None), |read| (Some(read.own), read.at));
    read.filter(|read| !found::marks(&read.text, words).is_empty()).or_else(|| Some(Message { own: own?, at, text: hit.snippet.clone() }))
}

fn passages(answer: &Value) -> Vec<Said> {
    let hits = answer["hits"].as_array().into_iter().flatten();
    let said = |hit: &Value| {
        let snippet = hit["snippet"].as_str()?.trim();
        let thread = hit["sessionId"].as_str().unwrap_or_default().to_owned();
        let item = hit["itemId"].as_str().filter(|item| !item.is_empty()).map(str::to_owned);
        let own = hit["role"].as_str().map(|role| role == "user");
        (!snippet.is_empty()).then(|| Said { thread, item, own, snippet: plain(snippet), message: None })
    };
    hits.filter_map(said).collect()
}

/// A passage without the signs of Markdown that stand around words: it is cut out of its message, and a list has no room for code blocks.
fn plain(passage: &str) -> String {
    let mut plain = String::with_capacity(passage.len());
    // What stands between two back quotes is code, where every sign counts.
    for (at, part) in passage.split('`').enumerate() {
        if at % 2 == 1 { plain.push_str(part) } else { plain.push_str(&part.replace("**", "")) }
    }
    plain
}

fn message(item: &Value) -> Option<Message> {
    match serde_json::from_value(item.clone()).ok()? {
        ThreadItem::UserMessage { display_text, details, meta, .. } => {
            Some(Message { own: prompt_rail::is_own(&details), at: meta.at, text: String::from(display_text) })
        }
        ThreadItem::AgentMessage { text: MaybeBlob::Inline(text), meta, .. } => Some(Message { own: false, at: meta.at, text }),
        // A reply that began with a thought or a call: what was found stands further on in it.
        _ => None,
    }
}

/// Shows a message that its conversation does not reach back to any more, in a dialog.
pub fn show_passage(title: SharedString, message: Message, words: Vec<Needle>, window: &mut Window, cx: &mut App) {
    let who = t(cx, if message.own { "You" } else { "Agent" });
    let when = message.at.and_then(|at| strings::local_time(&cx.global::<I18n>().0, at)).map(|time| time.full);
    let about: Vec<SharedString> = [who].into_iter().chain(when.map(SharedString::from)).collect();
    let wash = AppTheme::global(cx).warning.opacity(0.18);
    // The person's own words are no Markdown.
    let (own, text) = if message.own { (Some(SharedString::from(message.text)), String::new()) } else { (None, message.text) };
    let marks = own.as_ref().map(|own| found::marks(own, &words)).unwrap_or_default();
    let text = cx.new(|cx| TextViewState::markdown(&text, cx));
    text.update(cx, |text, cx| {
        let marks = found::marks(text.rendered_text().as_str(), &words);
        let _ = text.set_range_highlights(marks.into_iter().map(|range| RangeHighlight::new(range, wash)), cx);
    });
    let scroll = ScrollHandle::new();
    window.open_dialog(cx, move |dialog, _, cx| {
        let app = AppTheme::global(cx).clone();
        let muted = |words: SharedString| div().text_size(app.font_meta).line_height(app.line_meta).text_color(app.text_muted).child(words);
        let text = match &own {
            Some(own) => {
                let marked = marks.iter().map(|range| (range.clone(), HighlightStyle { background_color: Some(wash), ..HighlightStyle::default() }));
                StyledText::new(own.clone()).with_highlights(marked).into_any_element()
            }
            None => markdown_text(&text, cx).into_any_element(),
        };
        let text = div().text_size(app.font_reply).line_height(app.line_prose).text_color(app.text).child(text);
        let text = div().id("passage").w_full().max_h(px(420.)).overflow_y_scroll().track_scroll(&scroll).child(text);
        let why = muted(t(cx, "Only the latest part of the conversation is loaded, and this message is further back."));
        dialog
            .w(px(640.))
            .title(title.clone())
            .child(v_flex().w_full().gap(px(10.)).child(widgets::quiet(widgets::facts(about.iter().cloned().map(fact)), &app)).child(text).child(why))
    });
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn a_hit_names_its_session_its_message_and_the_passage() {
        let answer = json!({ "hits": [
            { "sessionId": "s1", "snippet": "설정 화면의 간격", "rank": 0.1, "role": "user", "position": "h1:0:01a2-b", "itemId": "01a2-b" },
            { "sessionId": "s2", "snippet": "older", "rank": 0.1, "role": "assistant" },
            { "sessionId": "s3", "snippet": " ", "rank": 0.1 },
        ] });
        let hits = passages(&answer);
        let shown: Vec<_> = hits.iter().map(|hit| (hit.thread.as_str(), hit.item.as_deref(), hit.own, hit.snippet.as_str())).collect();
        assert_eq!(shown, [("s1", Some("01a2-b"), Some(true), "설정 화면의 간격"), ("s2", None, Some(false), "older")]);
        assert!(passages(&json!({ "error": 1 })).is_empty());
    }

    #[test]
    fn an_empty_answer_says_why() {
        let nothing = |answer: Value| Answered { hits: Some(passages(&answer)), why: unsearchable(&answer) }.nothing();
        let keys = [json!({ "hits": [] }), json!({ "hits": [], "reason": "tooCommon" }), json!({ "hits": [], "reason": "tooShort" })].map(nothing);
        assert!(keys[0] != keys[1] && keys[1] != keys[2]);
        let missing = crate::strings::tests::untranslated(keys);
        assert!(missing.is_empty(), "{missing:?}");
    }

    #[test]
    fn the_passage_stands_in_for_a_part_that_does_not_have_the_words() {
        let hit = Said { thread: "s".into(), item: Some("a".into()), own: Some(false), snippet: "the cluster is up".into(), message: None };
        let read = |text: &str| Message { own: false, at: Some(7), text: text.into() };
        let words = found::words("cluster");
        assert_eq!(of_hit(Some(read("a cluster")), &hit, &words), Some(read("a cluster")));
        assert_eq!(of_hit(Some(read("I will look")), &hit, &words), Some(read("the cluster is up")));
        assert_eq!(of_hit(None, &hit, &words), Some(Message { at: None, ..read("the cluster is up") }), "the reply began with a call");
    }

    #[test]
    fn a_passage_loses_the_signs_around_its_words() {
        assert_eq!(plain("간격을 **8px**로 맞췄습니다. `src/**/*.rs`를 보세요."), "간격을 8px로 맞췄습니다. src/**/*.rs를 보세요.");
        assert_eq!(plain("so: ```rust const GAP: f32 = 8.; ```"), "so: rust const GAP: f32 = 8.; ");
        assert_eq!(plain("2 * 3 * 4"), "2 * 3 * 4");
    }

    #[test]
    fn a_message_says_who_wrote_it() {
        let own = json!({ "type": "userMessage", "id": "a", "content": [], "displayText": "간격을 맞춰 주세요", "countsForPromptHistory": true, "details": { "typed": true }, "meta": { "at": 7 } });
        assert_eq!(message(&own), Some(Message { own: true, at: Some(7), text: "간격을 맞춰 주세요".into() }));
        let mut sent = own.clone();
        sent["details"] = json!({ "fromAgent": "bot" });
        assert_eq!(message(&sent).map(|message| message.own), Some(false), "another agent speaks to this one in the person's place");
        let reply = json!({ "type": "agentMessage", "id": "b", "text": "맞췄습니다", "meta": {} });
        assert_eq!(message(&reply), Some(Message { own: false, at: None, text: "맞췄습니다".into() }));
        assert_eq!(message(&json!({ "type": "reasoning", "id": "c" })), None);
        assert_eq!(message(&Value::Null), None);
    }
}
