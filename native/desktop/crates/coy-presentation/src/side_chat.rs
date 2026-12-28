//! The chat beside a conversation: a small model that knows the conversation's record answers questions about it. The core keeps the
//! exchanges, one row of them for each conversation, and tells of each as a whole (`sideChat/updated`), but only to whoever has the
//! conversation open. What the next question sends and who answers it stands only in the answer to `sideChat/read`.
//!
//! That answer may come later than what the feed has said since it was asked for. So what is asked has a number, and all that is known has
//! the number of the last question before it, as for the runs of ultracode.

use std::future::Future;
use std::sync::Arc;

use mixdog_app_protocol::v2::side_chat::{SideChat, SideChatSendResponse};
pub use mixdog_app_protocol::v2::side_chat::{SideExchange, SideModel, SideNext, SideState};
use mixdog_app_server_client::{ClientError, ProtocolClientExt};
use serde_json::{Value, json};

use crate::{ChangeSet, PresentationModel};

/// Above so many tokens it is worth a word how much the next question sends.
const WORTH_A_WORD: u64 = 20_000;

/// What there is to show of the chat beside a conversation.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SideTalk {
    /// Oldest first.
    pub exchanges: Vec<Arc<SideExchange>>,
    /// A question that the core has not taken yet. It stands behind the others.
    pub sending: Option<String>,
    /// Whom the person has chosen to answer in every side chat; `None` while Coy chooses.
    pub model: Option<SideModel>,
    /// Who would answer now; `None` when nobody can.
    pub answers: Option<SideModel>,
    next: SideNext,
    /// The core has said all of this once. Before that an empty chat may only not be known, and so may the model.
    pub is_read: bool,
    /// Something has happened since the core said what the next question sends and who answers it.
    pub is_stale: bool,
}

impl SideTalk {
    /// An answer is on its way, so no other question can be asked.
    pub fn is_answering(&self) -> bool {
        self.sending.is_some() || self.exchanges.last().is_some_and(|last| last.state == SideState::Running)
    }

    /// How many tokens the next question sends, and whether most of them were sent before. `None` where they are not worth a word.
    pub fn next(&self) -> Option<(i64, bool)> {
        let SideNext { tokens, again } = self.next;
        (tokens > WORTH_A_WORD).then(|| (i64::try_from(tokens).unwrap_or(i64::MAX), again > tokens / 2))
    }
}

/// Why something was not done. The core has no codes for it and says it in English, so the kinds go by its sentences.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideWhy {
    /// The conversation is there no more.
    NoConversation,
    NoModel,
    /// An answer is still on its way.
    Busy,
    TooLong,
    /// Another version of Coy has written what is kept.
    OtherVersion,
    /// The connection was lost, or there is none.
    Unreachable,
    /// The answer reached the most that one may have.
    CutOff,
    /// The model has said nothing.
    NoWords,
    /// It is only to be read in the core's or the provider's own words.
    Other,
}

/// The core's sentences (`mixdog-core`, `run_host/side_chat`).
const SENTENCES: [(&str, SideWhy); 7] = [
    ("There is no such conversation.", SideWhy::NoConversation),
    ("No model is available for this side chat. Choose a model or sign in first.", SideWhy::NoModel),
    ("Wait for the answer, or stop it.", SideWhy::Busy),
    ("The question is too long for this model.", SideWhy::TooLong),
    ("This side chat was written by another version of Coy.", SideWhy::OtherVersion),
    ("The answer was cut off.", SideWhy::CutOff),
    ("The model did not give a text answer.", SideWhy::NoWords),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SideTrouble {
    pub why: SideWhy,
    /// In the words of the core or the provider, where the kind says less than they do.
    pub detail: Option<String>,
}

impl SideTrouble {
    fn plain(why: SideWhy) -> Self {
        Self { why, detail: None }
    }

    fn said(words: &str) -> Self {
        let words = words.trim();
        match SENTENCES.iter().find(|(sentence, _)| *sentence == words) {
            Some((_, why)) => Self::plain(*why),
            None => Self { why: SideWhy::Other, detail: Some(words.to_owned()).filter(|words| !words.is_empty()) },
        }
    }

    /// Why a call was refused.
    pub fn of(error: &ClientError) -> Self {
        match error {
            ClientError::Rpc(body) => Self::said(body.data.as_ref().and_then(|data| data["message"].as_str()).unwrap_or(&body.message)),
            ClientError::ConnectionLost
            | ClientError::ClientClosed
            | ClientError::Connector(_)
            | ClientError::StaleAttachment
            | ClientError::OpNotApplied(_)
            | ClientError::OpOutcomeUnknown { .. } => Self::plain(SideWhy::Unreachable),
            other => Self::said(&other.to_string()),
        }
    }

    /// Why an exchange has failed; `None` for one that has not.
    pub fn in_exchange(exchange: &SideExchange) -> Option<Self> {
        (exchange.state == SideState::Failed).then(|| Self::said(exchange.error.as_deref().unwrap_or_default()))
    }
}

/// A question that was not taken, for the field that it came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    pub question: String,
    pub trouble: SideTrouble,
}

struct Held {
    exchange: Arc<SideExchange>,
    /// The number of the last question to the core before this was known.
    known: u64,
}

struct Sending {
    question: String,
    /// An exchange has begun since. It is this one, or that of another device, and then the core refuses this one.
    has_begun: bool,
    /// All exchanges were taken away since, this one perhaps among them.
    is_cleared: bool,
}

/// What is known of the chat beside one conversation.
#[derive(Default)]
pub(crate) struct Talk {
    held: Vec<Held>,
    sending: Option<Sending>,
    refused: Vec<Refused>,
    model: Option<SideModel>,
    answers: Option<SideModel>,
    /// The number of the last question before the model was known.
    model_known: u64,
    next: SideNext,
    questions: u64,
    /// The question whose answer was taken last.
    read: Option<u64>,
    /// The last question before the exchanges were taken away, and before something happened that makes an earlier answer old.
    cleared: Option<u64>,
    moved: u64,
}

fn has_ended(exchange: &SideExchange) -> bool {
    exchange.state != SideState::Running
}

impl Talk {
    fn view(&self) -> SideTalk {
        SideTalk {
            exchanges: self.held.iter().map(|held| held.exchange.clone()).collect(),
            sending: self.sending.as_ref().filter(|sending| !sending.has_begun).map(|sending| sending.question.clone()),
            model: self.model.clone(),
            answers: self.answers.clone(),
            next: self.next,
            is_read: self.read.is_some(),
            is_stale: self.read.is_none_or(|read| self.moved >= read),
        }
    }

    /// Numbers a question to the core for all of it.
    fn ask(&mut self) -> u64 {
        self.questions += 1;
        self.questions
    }

    /// The feed says how an exchange stands now, or that all are gone. Answers whether that is news.
    pub(crate) fn tell(&mut self, exchange: Option<SideExchange>) -> bool {
        let Some(exchange) = exchange else {
            self.held.clear();
            self.sending.iter_mut().for_each(|sending| sending.is_cleared = true);
            (self.cleared, self.moved) = (Some(self.questions), self.questions);
            return true;
        };
        let ended = has_ended(&exchange);
        let news = match self.held.iter_mut().find(|held| held.exchange.id == exchange.id) {
            Some(held) => take(held, exchange, self.questions),
            None => {
                self.held.push(Held { exchange: Arc::new(exchange), known: self.questions });
                self.sending.iter_mut().for_each(|sending| sending.has_begun = true);
                true
            }
        };
        if news && ended {
            self.moved = self.questions;
        }
        news
    }

    /// What was answered to the question `asked`. The feed has perhaps said more since, or the answer to a later question has come first.
    fn answer(&mut self, asked: u64, chat: SideChat) {
        if self.read.is_some_and(|read| read > asked) {
            return;
        }
        if self.cleared.is_none_or(|cleared| cleared < asked) {
            let mut before = std::mem::take(&mut self.held);
            for exchange in chat.exchanges {
                let held = match before.iter().position(|held| held.exchange.id == exchange.id) {
                    Some(at) => {
                        let mut held = before.remove(at);
                        if held.known < asked {
                            take(&mut held, exchange, asked);
                        }
                        held
                    }
                    None => Held { exchange: Arc::new(exchange), known: asked },
                };
                self.held.push(held);
            }
            // The core keeps a number of them, and those that it has no more go here too. One that has begun since is not among its own yet.
            self.held.extend(before.into_iter().filter(|held| held.known >= asked));
        }
        if self.model_known < asked {
            (self.model, self.answers, self.model_known) = (chat.model, chat.answers, asked);
        }
        (self.next, self.read) = (chat.next, Some(asked));
    }

    /// Shows a question from now on, unless there is one to wait for. Then it goes back to its field at once.
    fn begin(&mut self, question: &str) -> bool {
        if self.sending.is_some() || self.view().is_answering() {
            self.refused.push(Refused { question: question.to_owned(), trouble: SideTrouble::plain(SideWhy::Busy) });
            return false;
        }
        self.sending = Some(Sending { question: question.to_owned(), has_begun: false, is_cleared: false });
        true
    }

    /// The core has taken the question. Where it tells nobody of the conversation, this is all that is known of the exchange.
    fn taken(&mut self, id: String, question: &str) {
        let is_cleared = self.sending.take().is_some_and(|sending| sending.is_cleared);
        if is_cleared || self.held.iter().any(|held| held.exchange.id == id) {
            return;
        }
        let asked_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis();
        let SideModel { provider, model } = self.answers.clone().unwrap_or_else(|| SideModel { provider: String::new(), model: String::new() });
        let exchange = SideExchange {
            id,
            asked: question.to_owned(),
            asked_at: i64::try_from(asked_at).unwrap_or(i64::MAX),
            answer: String::new(),
            state: SideState::Running,
            error: None,
            provider,
            model,
            usage: None,
        };
        self.held.push(Held { exchange: Arc::new(exchange), known: self.questions });
        self.moved = self.questions;
    }

    fn refuse(&mut self, question: String, trouble: SideTrouble) {
        self.sending = None;
        self.refused.push(Refused { question, trouble });
    }

    fn choose(&mut self, model: Option<&SideModel>) {
        self.model = model.cloned();
        if model.is_some() {
            self.answers = model.cloned();
        }
        (self.model_known, self.moved) = (self.questions, self.questions);
    }
}

/// Takes what is newer than what is held. An exchange that has ended does not go on.
fn take(held: &mut Held, exchange: SideExchange, known: u64) -> bool {
    if has_ended(&held.exchange) && !has_ended(&exchange) {
        return false;
    }
    held.known = known;
    let news = *held.exchange != exchange;
    if news {
        held.exchange = Arc::new(exchange);
    }
    news
}

impl PresentationModel {
    /// What is known of the chat beside a conversation, `None` before anything is; a change of it comes as `side_chat_changed`.
    pub fn side_chat(&self, thread_id: &str) -> Option<SideTalk> {
        self.state().side_chats.get(thread_id).map(Talk::view)
    }

    /// Whether the core tells what happens in a conversation. Of one that nobody has open it tells nothing, and what goes on in its side chat
    /// has to be read again and again.
    pub fn is_heard(&self, thread_id: &str) -> bool {
        self.state().threads.contains_key(thread_id)
    }

    /// Asks for all of the chat beside a conversation. To be asked when it comes to be shown, and whenever what is known of it is stale
    /// ([`SideTalk::is_stale`]).
    pub async fn read_side_chat(&self, thread_id: &str) -> Result<(), ClientError> {
        let client = self.client()?;
        let asked = self.state().side_chats.entry(thread_id.into()).or_default().ask();
        let chat: SideChat = client.call_typed("sideChat/read", &json!({ "threadId": thread_id }), Default::default()).await?;
        self.side_chat_changes(thread_id, |talk| talk.answer(asked, chat));
        Ok(())
    }

    /// Puts a question to the side chat, which shows it from this moment on. What the core does not take is in [`Self::take_refused`] then,
    /// whoever has asked and whether they are still there.
    pub fn ask_beside(self: &Arc<Self>, thread_id: &str, question: String) -> impl Future<Output = ()> + Send + 'static + use<> {
        let (model, thread) = (self.clone(), thread_id.to_owned());
        let begun = model.side_chat_changes(&thread, |talk| talk.begin(&question));
        async move {
            if !begun {
                return;
            }
            let sent = match model.client() {
                Ok(client) => client.call_typed("sideChat/send", &json!({ "threadId": thread, "text": question }), Default::default()).await,
                Err(error) => Err(error),
            };
            // The conversation may have been closed meanwhile, and the question is nowhere else.
            model.side_chat_changes(&thread, |talk| match sent {
                Ok(SideChatSendResponse { exchange_id }) => talk.taken(exchange_id, &question),
                Err(error) => talk.refuse(question, SideTrouble::of(&error)),
            });
        }
    }

    /// The questions that were not taken since this was last asked, oldest first; that there are some comes as `side_chat_changed`.
    pub fn take_refused(&self, thread_id: &str) -> Vec<Refused> {
        self.state().side_chats.get_mut(thread_id).map(|talk| std::mem::take(&mut talk.refused)).unwrap_or_default()
    }

    /// Ends the answer that is on its way. What has come of it stays.
    pub async fn stop_side_chat(&self, thread_id: &str) -> Result<(), ClientError> {
        self.call_side_chat("sideChat/stop", json!({ "threadId": thread_id })).await?;
        if !self.is_heard(thread_id) {
            self.side_chat_changes(thread_id, |talk| talk.moved = talk.questions);
        }
        Ok(())
    }

    /// Takes every exchange away, for good.
    pub async fn clear_side_chat(&self, thread_id: &str) -> Result<(), ClientError> {
        self.call_side_chat("sideChat/clear", json!({ "threadId": thread_id })).await?;
        if !self.is_heard(thread_id) {
            self.side_chat_changes(thread_id, |talk| talk.tell(None));
        }
        Ok(())
    }

    /// Has a model answer in every side chat, or leaves the choice to Coy.
    pub async fn choose_side_model(&self, model: Option<SideModel>) -> Result<(), ClientError> {
        self.call_side_chat("sideChat/setModel", json!({ "model": model })).await?;
        self.all_side_chats(|talk| talk.choose(model.as_ref()));
        Ok(())
    }

    /// Drops what is known of a chat that nobody shows any more. The core still has it.
    pub fn forget_side_chat(&self, thread_id: &str) {
        self.state().side_chats.remove(thread_id);
    }

    /// The link was away, and what happened meanwhile was not heard.
    pub(crate) fn side_chats_may_have_moved(&self) {
        self.all_side_chats(|talk| talk.moved = talk.questions);
    }

    async fn call_side_chat(&self, method: &str, params: Value) -> Result<(), ClientError> {
        self.client()?.call_raw(method, params, Default::default()).await.map(drop)
    }

    fn all_side_chats(&self, change: impl Fn(&mut Talk)) {
        let mut state = self.state();
        for (thread, talk) in &mut state.side_chats {
            change(talk);
            self.changes.send(ChangeSet { side_chat_changed: true, ..ChangeSet::thread(thread) });
        }
    }

    fn side_chat_changes<T>(&self, thread_id: &str, change: impl FnOnce(&mut Talk) -> T) -> T {
        let mut state = self.state();
        let answer = change(state.side_chats.entry(thread_id.into()).or_default());
        self.changes.send(ChangeSet { side_chat_changed: true, ..ChangeSet::thread(thread_id) });
        answer
    }
}

#[cfg(test)]
mod tests {
    use mixdog_app_server_client::ThreadId;

    use super::*;

    fn exchange(id: &str, state: SideState, answer: &str) -> SideExchange {
        SideExchange {
            id: id.into(),
            asked: format!("{id}?"),
            asked_at: 1,
            answer: answer.into(),
            state,
            error: None,
            provider: "openai-oauth".into(),
            model: "luna".into(),
            usage: None,
        }
    }

    fn chat(exchanges: &[SideExchange], tokens: u64) -> SideChat {
        let answers = Some(SideModel { provider: "openai-oauth".into(), model: "luna".into() });
        SideChat { thread_id: ThreadId::from("t"), exchanges: exchanges.to_vec(), model: None, answers, next: SideNext { tokens, again: 0 } }
    }

    fn said(talk: &Talk) -> Vec<(String, String)> {
        talk.held.iter().map(|held| (held.exchange.id.clone(), held.exchange.answer.clone())).collect()
    }

    fn pairs(said: &[(&str, &str)]) -> Vec<(String, String)> {
        said.iter().map(|(id, answer)| ((*id).to_owned(), (*answer).to_owned())).collect()
    }

    #[test]
    fn a_read_that_comes_late_undoes_nothing() {
        let (done, running) = (|id: &str| exchange(id, SideState::Done, "all"), |id: &str, answer: &str| exchange(id, SideState::Running, answer));
        let mut talk = Talk::default();
        assert!(!talk.view().is_read && talk.view().is_stale);
        let asked = talk.ask();
        assert!(talk.tell(Some(running("b", "so far"))));
        talk.answer(asked, chat(&[done("a"), running("b", "so")], 5));
        assert_eq!(said(&talk), pairs(&[("a", "all"), ("b", "so far")]), "the feed has said more since, and the first one comes from the read");
        assert!(talk.view().is_read && talk.view().is_answering());

        // One that began after the question is not in its answer, and is there still.
        let asked = talk.ask();
        assert!(talk.tell(Some(done("b"))) && talk.tell(Some(running("c", ""))));
        talk.answer(asked, chat(&[done("a"), running("b", "so far")], 5));
        assert_eq!(said(&talk), pairs(&[("a", "all"), ("b", "all"), ("c", "")]));
        assert!(talk.view().is_stale, "what the next question sends has changed with the end of b");

        // The core has let the first one go.
        let asked = talk.ask();
        talk.answer(asked, chat(&[done("b"), running("c", "x")], 6));
        assert_eq!(said(&talk), pairs(&[("b", "all"), ("c", "x")]));
        assert!(!talk.view().is_stale);
        assert!(!talk.tell(Some(running("b", "x"))), "one that has ended does not go on");
        assert!(!talk.tell(Some(running("c", "x"))), "and the same once more is no news");
    }

    #[test]
    fn an_answer_that_overtakes_another_is_the_one_that_counts() {
        let mut talk = Talk::default();
        let (first, second) = (talk.ask(), talk.ask());
        talk.answer(second, chat(&[exchange("a", SideState::Done, "all")], 2));
        talk.answer(first, chat(&[exchange("a", SideState::Running, "")], 1));
        assert_eq!((said(&talk), talk.next.tokens), (pairs(&[("a", "all")]), 2));
    }

    #[test]
    fn what_was_cleared_stays_away() {
        let mut talk = Talk::default();
        talk.tell(Some(exchange("a", SideState::Done, "all")));
        let asked = talk.ask();
        assert!(talk.tell(None) && said(&talk).is_empty());
        assert!(talk.tell(Some(exchange("b", SideState::Running, ""))));
        talk.answer(asked, chat(&[exchange("a", SideState::Done, "all")], 9));
        assert_eq!(said(&talk), pairs(&[("b", "")]));
        assert!(talk.view().is_stale, "it was asked before");
        let asked = talk.ask();
        talk.answer(asked, chat(&[exchange("b", SideState::Running, "")], 3));
        assert!(!talk.view().is_stale);
    }

    #[test]
    fn a_question_is_shown_at_once_and_only_once() {
        let mut talk = Talk::default();
        assert!(talk.begin("why?"));
        assert_eq!(talk.view().sending.as_deref(), Some("why?"));
        assert!(talk.view().is_answering());
        // The feed is faster than the answer. The core masks what is secret, so the two are not the same text.
        talk.tell(Some(SideExchange { asked: "[masked]".into(), ..exchange("a", SideState::Running, "") }));
        assert!(talk.view().sending.is_none() && talk.view().is_answering());
        talk.taken("a".into(), "why?");
        assert_eq!(said(&talk).len(), 1);

        // Nobody tells of the conversation, or the answer is faster.
        let mut talk = Talk::default();
        assert!(talk.begin("why?"));
        talk.taken("a".into(), "why?");
        let view = talk.view();
        assert!(view.sending.is_none() && view.is_answering() && view.is_stale);
        assert_eq!((view.exchanges[0].id.as_str(), view.exchanges[0].asked.as_str()), ("a", "why?"));
        talk.tell(Some(exchange("a", SideState::Done, "so")));
        assert_eq!(said(&talk), pairs(&[("a", "so")]));

        // It was asked, answered and cleared before its own answer came.
        let mut talk = Talk::default();
        talk.begin("why?");
        talk.tell(Some(exchange("a", SideState::Done, "so")));
        talk.tell(None);
        talk.taken("a".into(), "why?");
        assert!(said(&talk).is_empty() && !talk.view().is_answering());
    }

    #[test]
    fn a_question_that_is_not_taken_goes_back() {
        let mut talk = Talk::default();
        assert!(talk.begin("first"));
        assert!(!talk.begin("second"), "one is on its way");
        assert_eq!(talk.view().sending.as_deref(), Some("first"));
        // Another device was faster, so what is shown is its question.
        talk.tell(Some(exchange("other", SideState::Running, "")));
        talk.refuse("first".into(), SideTrouble::said("Wait for the answer, or stop it."));
        let refused: Vec<_> = talk.refused.iter().map(|refused| (refused.question.as_str(), refused.trouble.why)).collect();
        assert_eq!(refused, [("second", SideWhy::Busy), ("first", SideWhy::Busy)]);
        assert!(!talk.begin("third"), "the other one is still answered");
    }

    #[test]
    fn a_choice_counts_against_an_older_answer() {
        let mut talk = Talk::default();
        let asked = talk.ask();
        let opus = SideModel { provider: "anthropic".into(), model: "opus".into() };
        talk.choose(Some(&opus));
        talk.answer(asked, chat(&[], 1));
        assert_eq!((talk.view().model, talk.view().answers), (Some(opus.clone()), Some(opus)));
        assert!(talk.view().is_stale, "whether it can answer is not known yet");
        let asked = talk.ask();
        talk.answer(asked, chat(&[], 1));
        assert_eq!(talk.view().model, None);
    }

    #[test]
    fn a_large_question_is_worth_a_word() {
        let next = |tokens, again| SideTalk { next: SideNext { tokens, again }, ..SideTalk::default() }.next();
        assert_eq!([next(20_000, 0), next(52_300, 0)], [None, Some((52_300, false))]);
        assert_eq!([next(52_000, 26_000), next(52_000, 26_001)], [Some((52_000, false)), Some((52_000, true))]);
    }

    #[test]
    fn the_cores_sentences_are_told_apart() {
        // It has no codes for them. Whoever writes one of them anew finds out here.
        let core = concat!(
            include_str!("../../../../core/crates/mixdog-core/src/run_host/side_chat/mod.rs"),
            include_str!("../../../../core/crates/mixdog-core/src/run_host/side_chat/prompt.rs"),
            include_str!("../../../../core/crates/mixdog-core/src/run_host/side_chat/files.rs"),
        );
        for (sentence, why) in SENTENCES {
            assert!(core.contains(&format!("\"{sentence}\"")), "{sentence}");
            assert_eq!(SideTrouble::said(sentence), SideTrouble::plain(why));
        }
        let limit = SideTrouble::said("429: the limit is reached");
        assert_eq!((limit.why, limit.detail.as_deref()), (SideWhy::Other, Some("429: the limit is reached")));
        let failed = SideExchange { error: Some("The answer was cut off.".into()), ..exchange("a", SideState::Failed, "half") };
        assert_eq!(SideTrouble::in_exchange(&failed).map(|trouble| trouble.why), Some(SideWhy::CutOff));
        assert_eq!(SideTrouble::in_exchange(&exchange("a", SideState::Stopped, "")), None);
        assert_eq!(SideTrouble::of(&ClientError::ConnectionLost).why, SideWhy::Unreachable);
    }
}
