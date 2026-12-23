//! Finding a session again (SessionSearchDialog.tsx, session-search.ts): by its title, with every letter that is typed, and by what was
//! said in it, once that is asked for with Enter or the button. The core knows the best passage of each session (`thread/search`), not who
//! said it: the message is read for that. `shell/session_panel.rs` draws what was found and goes there.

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
use crate::workbench::side::reachable;

/// A message in which it was said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub thread: String,
    /// The message, as its row in the conversation is called; `None` in a session that the core has written down before it kept that.
    pub item: Option<String>,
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

/// What came of a question.
pub struct Answered {
    /// `None` when the core could not search.
    pub hits: Option<Vec<Said>>,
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

struct Kept(Entity<SessionSearch>);

impl Global for Kept {}

impl SessionSearch {
    /// The one of the window.
    pub fn of(cx: &mut App) -> Entity<SessionSearch> {
        if let Some(Kept(search)) = cx.try_global::<Kept>() {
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
        cx.set_global(Kept(search.clone()));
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
        let asking = core.spawn(search_said(core.client.clone(), self.typed.to_string()));
        (self.answered, self.marked) = (None, None);
        self.asking = Some(cx.spawn(async move |this, cx| {
            let hits = match asking.await {
                Some(Ok(hits)) => Some(hits),
                Some(Err(error)) => {
                    log::warn!("thread/search: {error}");
                    None
                }
                None => None,
            };
            let _ = this.update(cx, |this, cx| {
                (this.asking, this.answered) = (None, Some(Answered { hits }));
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
async fn search_said(client: Arc<Client>, typed: String) -> Result<Vec<Said>, ClientError> {
    // The core compares the letters as they are, and what is typed on a Mac may come in parts.
    let query: String = typed.trim().nfc().collect();
    let answer = client.call_raw("thread/search", json!({ "query": query }), CallOptions::default()).await?;
    let mut hits = passages(&answer);
    for hit in &mut hits {
        let Some(item) = &hit.item else { continue };
        let params = json!({ "threadId": hit.thread, "itemIds": [item] });
        match client.call_raw("thread/items/read", params, CallOptions::default()).await {
            Ok(answer) => hit.message = message(&answer["items"][0]),
            Err(error) => log::debug!("thread/items/read: {error}"),
        }
    }
    Ok(hits)
}

fn passages(answer: &Value) -> Vec<Said> {
    let hits = answer.as_array().into_iter().flatten();
    let said = |hit: &Value| {
        let snippet = hit["snippet"].as_str()?.trim();
        let item = hit["position"].as_str().and_then(item_of).map(str::to_owned);
        (!snippet.is_empty()).then(|| Said { thread: hit["sessionId"].as_str().unwrap_or_default().to_owned(), item, snippet: plain(snippet), message: None })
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

/// The message that a position in the history names (`h1:0:<item>`). The core calls a position opaque, and has no other name for a hit;
/// one that is written in another way names none, and its session opens at its end.
fn item_of(position: &str) -> Option<&str> {
    let (_, item) = position.strip_prefix("h1:")?.split_once(':')?;
    Some(item).filter(|item| !item.is_empty())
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
    let about: SharedString = [who.to_string()].into_iter().chain(when).collect::<Vec<_>>().join(" \u{b7} ").into();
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
        dialog.w(px(640.)).title(title.clone()).child(v_flex().w_full().gap(px(10.)).child(muted(about.clone())).child(text).child(why))
    });
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn a_hit_names_its_session_its_message_and_the_passage() {
        let answer = json!([
            { "sessionId": "s1", "snippet": "설정 화면의 간격", "rank": 0.1, "position": "h1:0:01a2-b" },
            { "sessionId": "s2", "snippet": "older", "rank": 0.1 },
            { "sessionId": "s3", "snippet": " ", "rank": 0.1 },
            { "sessionId": "s4", "snippet": "written otherwise", "position": "h2/7" },
        ]);
        let hits = passages(&answer);
        let shown: Vec<_> = hits.iter().map(|hit| (hit.thread.as_str(), hit.item.as_deref(), hit.snippet.as_str())).collect();
        assert_eq!(shown, [("s1", Some("01a2-b"), "설정 화면의 간격"), ("s2", None, "older"), ("s4", None, "written otherwise")]);
        assert!(passages(&json!({ "error": 1 })).is_empty());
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
