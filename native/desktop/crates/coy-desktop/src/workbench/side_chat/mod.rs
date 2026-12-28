//! The chat beside a conversation: a person asks a small model that knows the conversation's record what goes on, and the agent hears nothing of
//! it. It is a document of the work pane, so that it is never taken for the conversation itself. Which exchanges there are and what is on its
//! way is decided in `coy_presentation::side_chat`, which the phone has too.
//!
//! The pane is the folder's, and this chat is of one session of it. So it stays when another session of the folder is shown, and says then
//! which one it is about. When the session's own tab is closed the core tells nobody any more what happens there: while an answer is on its
//! way it is asked for once a second then, as long as somebody looks.
//!
//! What is typed here and not sent stays for as long as the window does, also when the tab goes. It is not written down.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use coy_presentation::mirror::{Batch, RowOp, edits};
use coy_presentation::side_chat::{SideExchange, SideModel, SideState, SideTalk, SideTrouble};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::Icon;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::component::message_scroller::MessageScrollerState;
use gpui_kit::*;
use mixdog_app_server_client::ClientError;

use super::Benches;
use super::document::{AnyDocument, Document, DocumentEvent, DocumentKey, Mark};
use super::folder::Folder;
use crate::composer::{EnterOutcome, on_enter};
use crate::confirm::{self, Question};
use crate::connection::{Core, LinkStatus};
use crate::notices::Called;
use crate::program::{Program, Told};
use crate::shell;
use crate::strings::t;

mod draw;
mod exchange;
mod menu;
mod words;

use exchange::ExchangeView;
use words::Asked;

/// The shortcut's name.
pub const OPEN: &str = "Open the side chat";
/// The lines that the field has at most.
const LINES: usize = 6;
/// How often a conversation is asked for that the core tells nothing of.
const AGAIN: Duration = Duration::from_secs(1);

/// Two bubbles: a session has one.
pub fn icon() -> Icon {
    Icon::new(Lucide::MessagesSquare)
}

/// The chat beside the session that a folder is looked at from; `None` for a new task that has not begun.
pub(super) fn key_beside(folder: &Folder) -> Option<DocumentKey> {
    Some(DocumentKey::SideChat { thread: folder.thread()?.to_owned().into() })
}

pub(super) fn open(thread: SharedString, core: Option<Core>, window: &mut Window, cx: &mut App) -> AnyDocument {
    AnyDocument::new(cx.new(|cx| SideChatDocument::new(thread, core, window, cx)))
}

/// What was typed and not sent, by the window and the conversation.
#[derive(Default)]
struct Typed(HashMap<(WindowId, SharedString), String>);

impl Global for Typed {}

/// Something that did not work, over the field.
struct Trouble {
    asked: Asked,
    trouble: SideTrouble,
}

struct SideChatDocument {
    thread: SharedString,
    core: Option<Core>,
    /// The core answers. While it does not, it is not known either whether an answer still comes.
    is_linked: bool,
    talk: SideTalk,
    rows: Vec<Entity<ExchangeView>>,
    /// What the rows were made of: the exchanges, and behind them a question that the core has not taken yet.
    drawn: Vec<Arc<SideExchange>>,
    scroller: Entity<MessageScrollerState>,
    /// The size of the text that the rows were last laid out for.
    laid_out: std::rc::Rc<std::cell::Cell<Option<Pixels>>>,
    field: Entity<TextareaState>,
    shown: bool,
    reading: Option<Task<()>>,
    /// Asks once more after a moment.
    again: Option<Task<()>>,
    /// The last reading failed. It is not tried again by itself before the link was away.
    unread: Option<SideTrouble>,
    trouble: Option<Trouble>,
    /// The person has stopped a question that the core has not taken yet.
    stops: bool,
    /// An answer has come while nobody looked.
    news: Option<Mark>,
    _hears: Vec<Subscription>,
}

impl EventEmitter<DocumentEvent> for SideChatDocument {}

impl Focusable for SideChatDocument {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

/// The question that is on its way to the core, as an exchange like the others. No other has an empty name.
fn sent(question: &str) -> SideExchange {
    SideExchange {
        id: String::new(),
        asked: question.to_owned(),
        asked_at: 0,
        answer: String::new(),
        state: SideState::Running,
        error: None,
        provider: String::new(),
        model: String::new(),
        usage: None,
    }
}

fn is_linked(program: &Program) -> bool {
    program.state().status == LinkStatus::Ready
}

/// Puts a text into the field, and the cursor behind it.
fn write(field: &mut TextareaState, text: String, window: &mut Window, cx: &mut Context<TextareaState>) {
    let end = text.len();
    field.set_value(text, window, cx);
    field.set_selected_range(end..end, cx);
}

/// Two texts of one field, the older one first.
fn joined(before: &str, after: &str) -> String {
    [before, after].into_iter().filter(|text| !text.trim().is_empty()).collect::<Vec<_>>().join("\n")
}

impl SideChatDocument {
    fn new(thread: SharedString, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) -> SideChatDocument {
        let placeholder = t(cx, "Ask about this task…");
        let typed = cx.default_global::<Typed>().0.remove(&(window.window_handle().window_id(), thread.clone())).unwrap_or_default();
        let field = cx.new(|cx| {
            let mut field = TextareaState::new(window, cx).auto_grow(1, LINES).submit_on_enter(true).placeholder(placeholder);
            write(&mut field, typed, window, cx);
            field
        });
        let mut hears = vec![
            cx.subscribe_in(&field, window, |this, field, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { secondary, shift } => {
                    let composing = field.update(cx, |field, cx| field.marked_text_range(window, cx)).is_some();
                    let text = field.read(cx).value().to_string();
                    if let EnterOutcome::Send(question) = on_enter(*shift, *secondary, composing, &text, false, this.may_ask()) {
                        this.send(question, window, cx);
                    }
                }
                _ => cx.notify(),
            }),
            // Another session of the folder is shown, or this one again.
            cx.observe_global::<Benches>(|_, cx| cx.notify()),
            // The models have got their names, or there are others.
            cx.observe_global::<Called>(|_, cx| cx.notify()),
        ];
        if let Some(program) = Program::there(cx) {
            hears.push(cx.subscribe_in(&program, window, |this, program, told: &Told, window, cx| {
                if matches!(told, Told::Status) {
                    this.is_linked = is_linked(program.read(cx));
                    cx.notify();
                }
                this.hear(told, window, cx);
            }));
        }
        SideChatDocument {
            thread,
            is_linked: core.is_some() && Program::now(cx).is_some_and(is_linked),
            core,
            talk: SideTalk::default(),
            rows: Vec::new(),
            drawn: Vec::new(),
            scroller: cx.new(|cx| MessageScrollerState::new(0, cx)),
            laid_out: Default::default(),
            field,
            shown: false,
            reading: None,
            again: None,
            unread: None,
            trouble: None,
            stops: false,
            news: None,
            _hears: hears,
        }
    }

    fn typed(&self, cx: &App) -> String {
        self.field.read(cx).value().to_string()
    }

    fn reaches(&self) -> bool {
        self.core.is_some() && self.is_linked
    }

    /// Nobody can answer, as far as is known.
    fn has_nobody(&self) -> bool {
        self.talk.is_read && self.talk.answers.is_none()
    }

    fn may_ask(&self) -> bool {
        self.reaches() && !self.talk.is_answering() && !self.has_nobody()
    }

    fn hear(&mut self, told: &Told, window: &mut Window, cx: &mut Context<Self>) {
        match told {
            Told::Changed(batch) => self.hear_changes(batch, window, cx),
            // Whatever was read before may be another now, and what could not be read is tried once more.
            Told::Relist if self.shown => self.read(cx),
            Told::App(notification) if notification.method == "thread/deleted" => {
                let gone = notification.params.as_ref().and_then(|params| params["threadId"].as_str());
                if gone == Some(self.thread.as_ref()) {
                    self.field.update(cx, |field, cx| field.set_value("", window, cx));
                    cx.emit(DocumentEvent::Close);
                }
            }
            _ => {}
        }
    }

    fn hear_changes(&mut self, batch: &Batch, window: &mut Window, cx: &mut Context<Self>) {
        if !batch.everything && !batch.side_chats.contains(self.thread.as_ref()) {
            return;
        }
        if self.shown {
            return self.take(window, cx);
        }
        // Nobody looks, so nothing is drawn or asked for. That an answer has come is said on the tab.
        let Some(talk) = self.core.as_ref().and_then(|core| core.model.side_chat(&self.thread)) else { return };
        let waited = self.talk.is_answering();
        if waited && !talk.is_answering() {
            let failed = talk.exchanges.last().is_some_and(|last| last.state == SideState::Failed);
            self.news = Some(if failed { Mark::Failed } else { Mark::News });
            cx.emit(DocumentEvent::Changed);
        }
        self.talk = talk;
    }

    /// Shows what the model knows now, and asks for the rest.
    fn take(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        for refused in core.model.take_refused(&self.thread) {
            self.give_back(&refused.question, window, cx);
            self.trouble = Some(Trouble { asked: Asked::Question, trouble: refused.trouble });
        }
        // Once the conversation's own tab is closed nothing of it is known any more. What was read stays until it is read anew.
        if let Some(talk) = core.model.side_chat(&self.thread) {
            self.talk = talk;
            self.draw_rows(cx);
        }
        if self.talk.sending.is_none() && std::mem::take(&mut self.stops) && self.talk.is_answering() {
            self.stop(cx);
        }
        self.settle(cx);
        cx.notify();
    }

    /// Asks for what is not known, now or in a moment.
    fn settle(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone().filter(|_| self.shown && self.reading.is_none() && self.unread.is_none()) else { return };
        let talk = core.model.side_chat(&self.thread);
        if talk.as_ref().is_none_or(|talk| talk.is_stale) {
            return self.read(cx);
        }
        let is_deaf = talk.is_some_and(|talk| talk.sending.is_none() && talk.is_answering()) && !core.model.is_heard(&self.thread);
        self.again = is_deaf.then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(AGAIN).await;
                let _ = this.update(cx, |this, cx| this.read(cx));
            })
        });
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let (model, thread) = (core.model.clone(), self.thread.clone());
        let asking = core.spawn(async move { model.read_side_chat(&thread).await });
        (self.unread, self.again) = (None, None);
        self.reading = Some(cx.spawn(async move |this, cx| {
            let result = asking.await;
            let _ = this.update(cx, |this, cx| {
                this.reading = None;
                if let Some(Err(error)) = result {
                    log::info!("sideChat/read: {error}");
                    this.unread = Some(SideTrouble::of(&error));
                }
                this.settle(cx);
                cx.notify();
            });
        }));
    }

    /// Brings the rows to what is known. One that says the same stays as it is, with what is selected in it.
    fn draw_rows(&mut self, cx: &mut Context<Self>) {
        let sending = self.talk.sending.as_deref().map(|question| Arc::new(sent(question)));
        let next: Vec<_> = self.talk.exchanges.iter().cloned().chain(sending).collect();
        let ops = edits(&self.drawn, &next, |a, b| a.id == b.id, |a, b| a == b);
        self.drawn = next;
        for op in ops {
            match op {
                RowOp::Splice { at, remove, insert } => {
                    let document = cx.weak_entity();
                    let fresh: Vec<_> = self.drawn[at..at + insert].iter().map(|it| cx.new(|cx| ExchangeView::new(it.clone(), document.clone(), cx))).collect();
                    self.rows.splice(at..at + remove, fresh);
                    let count = self.rows.len();
                    self.scroller.update(cx, |scroller, cx| {
                        if !scroller.splice(at..at + remove, insert, cx) {
                            scroller.reset(count, cx);
                        }
                    });
                }
                RowOp::Update(at) => {
                    let exchange = self.drawn[at].clone();
                    self.rows[at].update(cx, |row, cx| row.set(exchange, cx));
                    self.scroller.update(cx, |scroller, cx| scroller.remeasure_items(at..at + 1, cx));
                }
            }
        }
    }

    fn send_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let EnterOutcome::Send(question) = on_enter(false, false, false, &self.typed(cx), false, self.may_ask()) {
            self.send(question, window, cx);
        }
    }

    fn send(&mut self, question: String, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| field.set_value("", window, cx));
        self.ask(question, window, cx);
    }

    /// Asks this, and leaves alone what is typed.
    fn ask(&mut self, question: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone().filter(|_| self.may_ask()) else { return };
        (self.trouble, self.stops) = (None, false);
        drop(core.spawn(core.model.ask_beside(&self.thread, question)));
        self.scroller.update(cx, |scroller, cx| scroller.scroll_to_end(cx));
        // The model knows it already, and tells of it a moment later.
        self.take(window, cx);
    }

    /// Puts a question back above what was typed since.
    fn give_back(&mut self, question: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = joined(question, &self.typed(cx));
        self.field.update(cx, |field, cx| write(field, text, window, cx));
    }

    /// Ends the answer that is on its way. A question that the core has not taken yet is stopped once it has.
    fn stop(&mut self, cx: &mut Context<Self>) {
        if self.talk.sending.is_some() {
            self.stops = true;
            return;
        }
        if self.talk.is_answering() {
            self.change(async |model, thread| model.stop_side_chat(&thread).await, cx);
        }
    }

    fn choose(&mut self, model: Option<SideModel>, cx: &mut Context<Self>) {
        self.change(async move |known, _| known.choose_side_model(model).await, cx);
    }

    /// Asks whether everything here is to go.
    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let question = Question {
            title: t(cx, "Clear the side chat?"),
            about: t(cx, "All questions and answers in this side chat are deleted."),
            confirm: t(cx, "Clear"),
            look: ButtonVariant::Danger,
        };
        let this = cx.weak_entity();
        confirm::ask(question, window, cx, move |_, cx| {
            let _ = this.update(cx, |this, cx| {
                this.trouble = None;
                this.change(async |model, thread| model.clear_side_chat(&thread).await, cx);
            });
        });
    }

    /// Has the core change something of the chat, and says so when it does not.
    fn change<F>(&mut self, act: impl FnOnce(Arc<coy_presentation::PresentationModel>, SharedString) -> F, cx: &mut Context<Self>)
    where
        F: Future<Output = Result<(), ClientError>> + Send + 'static,
    {
        let Some(core) = self.core.clone() else { return };
        let changing = core.spawn(act(core.model.clone(), self.thread.clone()));
        cx.spawn(async move |this, cx| {
            if let Some(Err(error)) = changing.await {
                log::info!("the side chat: {error}");
                let _ = this.update(cx, |this, cx| {
                    this.trouble = Some(Trouble { asked: Asked::Change, trouble: SideTrouble::of(&error) });
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// The session that is looked at is another one.
    fn is_of_another(&self, cx: &App) -> bool {
        super::here(cx).is_none_or(|here| here.thread() != Some(self.thread.as_ref()))
    }
}

impl Document for SideChatDocument {
    fn title(&self, cx: &App) -> SharedString {
        t(cx, "Side chat")
    }

    fn icon(&self, _: &App) -> Icon {
        icon()
    }

    /// Two of them in one pane are told apart by this.
    fn tooltip(&self, cx: &App) -> Option<SharedString> {
        Some(shell::conversation_title(&self.thread, cx))
    }

    fn mark(&self, _: &App) -> Option<Mark> {
        self.news
    }

    fn closed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (typed, here) = (self.typed(cx), window.window_handle().window_id());
        // What was typed in a window that is gone is nobody's any more.
        let there: Vec<WindowId> = cx.windows().iter().map(|window| window.window_id()).chain([here]).collect();
        let kept = &mut cx.default_global::<Typed>().0;
        kept.retain(|(window, _), _| there.contains(window));
        if !typed.trim().is_empty() {
            kept.insert((here, self.thread.clone()), typed);
        }
        if let Some(core) = self.core.as_ref().filter(|core| !core.model.is_heard(&self.thread)) {
            core.model.forget_side_chat(&self.thread);
        }
    }

    fn shown(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = shown;
        if !shown {
            (self.reading, self.again) = (None, None);
            return;
        }
        if self.news.take().is_some() {
            cx.emit(DocumentEvent::Changed);
        }
        self.unread = None;
        self.take(window, cx);
        if self.reading.is_none() {
            self.read(cx);
        }
    }

    fn set_core(&mut self, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) {
        self.core = core;
        (self.reading, self.again, self.unread) = (None, None, None);
        if self.core.is_none() {
            // With the link went the one place that had it.
            if let Some(question) = self.talk.sending.take() {
                self.give_back(&question, window, cx);
                self.draw_rows(cx);
            }
        } else if self.shown {
            self.take(window, cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn a_question_that_comes_back_stands_above_what_was_typed_since() {
        assert_eq!(joined("why?", ""), "why?");
        assert_eq!(joined("why?", " \n"), "why?");
        assert_eq!(joined("why?", "and how?"), "why?\nand how?");
    }

    #[test]
    fn only_a_conversation_that_has_begun_has_one() {
        assert_eq!(key_beside(&Folder::new("/w/demo", None)), None);
        assert_eq!(key_beside(&Folder::new("/w/demo", Some("a"))), Some(DocumentKey::SideChat { thread: "a".into() }));
    }
}
