//! One tool-free conversation beside each thread. A slot serializes that file and its notifications, never a main turn.

mod files;
mod prompt;
mod record;
mod route;
pub mod service;
#[cfg(test)]
pub(super) mod tests;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use async_trait::async_trait;
use mixdog_agent::compact::redact::redact_raw_secret_string;
use mixdog_agent::one_shot::OneShotOutput;
use mixdog_ai::registry::accounting::random_uuid;
use mixdog_app_protocol::v2::side_chat::{SideChat, SideExchange, SideModel, SideNext, SideState, SideUsage};
use mixdog_core_api::ids::ThreadId;
use mixdog_core_config::config::{Config, normalize_profile, side_chat::picked};
use mixdog_core_ports::ports::threads::Section;
use mixdog_core_session::session::SessionDirectory;
use mixdog_core_session::session::thread_settings::ArchivedWorktrees;
use mixdog_rt::{DurabilityIo, TaskClass};
use tokio::sync::{Semaphore, SemaphorePermit, watch};
use tokio_util::sync::CancellationToken;

use self::files::{Book, Exchange, File};
use self::prompt::Input;
use self::route::Route;
use super::summary_host::SummaryServices;

const WAIT: &str = "Wait for the answer, or stop it.";
const NO_MODEL: &str = "No model is available for this side chat. Choose a model or sign in first.";

struct Live {
    book: Book,
    cancel: CancellationToken,
    draft: watch::Receiver<String>,
}

impl Live {
    fn current(&mut self) -> &mut SideExchange {
        let exchange = &mut self.book.exchanges.last_mut().expect("a live question").view;
        exchange.answer.clone_from(&self.draft.borrow());
        exchange
    }
}

struct Slot {
    file: File,
    // One writer of this file at a time, including its start/stop announcements. Never lock a main thread.
    writes: Semaphore,
    live: Mutex<Option<Live>>,
}

impl Slot {
    async fn writer(&self) -> SemaphorePermit<'_> {
        self.writes.acquire().await.expect("the file queue is never closed")
    }

    fn live(&self) -> std::sync::MutexGuard<'_, Option<Live>> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Constructed before the directory, so its delete hook does not keep a directory alive.
pub struct Store {
    root: PathBuf,
    lane: DurabilityIo,
    slots: Mutex<HashMap<ThreadId, Weak<Slot>>>,
}

impl Store {
    pub fn new(root: PathBuf, lane: DurabilityIo) -> Arc<Self> {
        Arc::new(Self { root, lane, slots: Mutex::default() })
    }

    fn slot(&self, thread: &ThreadId) -> Result<Arc<Slot>, String> {
        let path = files::path(&self.root, thread)?;
        let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(slot) = slots.get(thread).and_then(Weak::upgrade) {
            return Ok(slot);
        }
        if slots.len() >= 64 {
            slots.retain(|_, slot| slot.strong_count() != 0);
        }
        let slot = Arc::new(Slot { file: File(path, self.lane), writes: Semaphore::new(1), live: Mutex::default() });
        slots.insert(thread.clone(), Arc::downgrade(&slot));
        Ok(slot)
    }

    pub fn forget(&self, id: &str) {
        let Ok(slot) = self.slot(&ThreadId::from(id)) else { return };
        drop(mixdog_rt::spawn("side-chat-delete", TaskClass::Work, async move {
            let _writer = slot.writer().await;
            if let Some(old) = slot.live().take() {
                old.cancel.cancel();
            }
            if let Err(why) = slot.file.delete().await {
                tracing::warn!(why, "could not delete the side chat");
            }
        }));
    }
}

#[derive(Clone)]
pub struct Chats {
    pub store: Arc<Store>,
    pub directory: Arc<SessionDirectory>,
    pub services: Arc<SummaryServices>,
    pub config: Config,
}

struct Snapshot {
    rows: Vec<record::Row>,
    now: String,
    working: bool,
    compacted: bool,
    language: String,
    model: Option<SideModel>,
    route: Option<Route>,
}

impl Snapshot {
    fn input(&self) -> Result<Input<'_>, String> {
        let route = self.route.as_ref().ok_or(NO_MODEL)?;
        Ok(Input { rows: &self.rows, compacted: self.compacted, model: &route.model, language: &self.language, window: route.window })
    }

    fn question(&self, asked: String, asked_at: i64) -> Result<Exchange, String> {
        let model = self.input()?.model;
        Ok(Exchange::new(
            SideExchange {
                id: random_uuid(),
                asked,
                asked_at,
                answer: String::new(),
                state: SideState::Running,
                error: None,
                provider: model.provider.clone(),
                model: model.model.clone(),
                usage: None,
            },
            self.working,
            self.now.clone(),
        ))
    }

    fn estimate(&self, book: &Book) -> SideNext {
        let Ok(question) = self.question(String::new(), 0) else { return SideNext::default() };
        let last = book.exchanges.last().filter(|last| last.included()).and_then(|last| Some((last.view.usage?, &last.view.answer)));
        let Ok(request) = self.input().and_then(|input| input.prepare(&mut book.clone(), question)) else { return SideNext::default() };
        match last {
            // Counted by the provider as far as it was sent. Only what has come since is an estimate.
            Some((usage, answer)) if request.restart.is_none() && usage.input + usage.cached > 0 => {
                let sent = usage.input + usage.cached;
                let since = request.next.tokens.saturating_sub(request.next.again + prompt::weight(answer));
                SideNext { tokens: sent + usage.output + since, again: sent }
            }
            _ => request.next,
        }
    }
}

impl Chats {
    async fn snapshot(&self, thread: &ThreadId) -> Result<Snapshot, String> {
        let header = self.directory.stored_header(thread).await.ok_or("There is no such conversation.")?;
        let doc = self.config.full();
        let model = picked(&doc);
        let profile = normalize_profile(doc.get("agent").and_then(|a| a.get("profile")));
        let language = profile["language"].as_str().unwrap_or_default().to_owned();
        let route = Route::choose(&self.services, thread, &header, model.as_ref()).await;
        let context = self.directory.model_context(thread);
        let working = self.directory.handle(thread).is_some_and(|h| h.turn_running());
        let raw = context.read().await.map_err(|e| e.to_string())?;
        let compacted = raw.iter().any(|(_, row)| mixdog_protocol::message_class::meta_source(row) == Some("compact-summary"));
        let sensitive = &*self.directory.deps().sensitive;
        let (rows, now) = (record::render(&raw, sensitive, thread, working), record::pending(&raw, sensitive, thread, working));
        Ok(Snapshot { rows, now, working, compacted, language, model, route })
    }

    async fn tell(&self, thread: &ThreadId, exchange: Option<SideExchange>) {
        // ThreadState::publish would open a closed thread, including on a race with unload.
        if let Some(handle) = self.directory.handle(thread) {
            let _ = handle.set_section(Section::SideChat(exchange.map(Box::new))).await;
        }
    }

    async fn read(&self, thread: &ThreadId) -> Result<SideChat, String> {
        let slot = self.store.slot(thread)?;
        let snapshot = self.snapshot(thread).await?;
        let book = {
            let _writer = slot.writer().await;
            let running = slot.live().as_mut().map(|live| {
                live.current();
                live.book.clone()
            });
            match running {
                Some(book) => book,
                None => slot.file.read().await?,
            }
        };
        let next = snapshot.estimate(&book);
        Ok(SideChat {
            thread_id: thread.clone(),
            exchanges: book.exchanges.into_iter().map(|x| x.view).collect(),
            model: snapshot.model,
            answers: snapshot.route.map(|r| r.model),
            next,
        })
    }

    async fn send(&self, thread: ThreadId, text: String) -> Result<String, String> {
        if text.trim().is_empty() {
            return Err("The question is empty.".into());
        }
        let slot = self.store.slot(&thread)?;
        let _writer = slot.writer().await;
        if slot.live().is_some() {
            return Err(WAIT.into());
        }
        let mut book = slot.file.read().await?;
        let snapshot = self.snapshot(&thread).await?;
        let asked = redact_raw_secret_string(&self.directory.model_context(&thread).redact_text(&text));
        let question = snapshot.question(asked, self.services.deps.clock.now_ms())?;
        let start = question.view.clone();
        let request = snapshot.input()?.prepare(&mut book, question)?;
        let route = snapshot.route.ok_or(NO_MODEL)?;
        let cancel = CancellationToken::new();
        let (shot, call) = route.call(&self.services, &thread, cancel.clone());
        let (sink, draft) = watch::channel(String::new());
        let shot = shot.with_text(Arc::new(move |delta| {
            sink.send_modify(|text| match delta {
                Some(s) => text.push_str(s),
                None => text.clear(),
            })
        }));
        slot.file.keep(&book).await?;
        if let Some(reason) = request.restart {
            tracing::info!(reason, thread = thread.as_str(), "side chat started over");
        }
        *slot.live() = Some(Live { book, cancel: cancel.clone(), draft: draft.clone() });
        let (chats, owner, id, notify) = (self.clone(), slot.clone(), start.id.clone(), thread.clone());
        // Own the request before acknowledging it. Losing the connection that asked does not lose its answer.
        drop(mixdog_rt::spawn("side-chat", TaskClass::Work, async move {
            let answer = shot.call(&call, request.messages);
            tokio::pin!(answer);
            let mut changed = draft;
            loop {
                tokio::select! {
                    biased;
                    // Let the provider observe cancellation and settle its usage before retiring this task.
                    () = cancel.cancelled() => { let _ = answer.await; return; },
                    result = &mut answer => {
                        let _writer = owner.writer().await;
                        if cancel.is_cancelled() { return; }
                        let done = owner.live().take();
                        if let Some(mut current) = done {
                            let view = current.current();
                            finish(view, result.map_err(|e| e.to_string()));
                            if let Err(why) = chats.end(&thread, &owner.file, current.book).await {
                                tracing::warn!(why, "could not save the side chat answer");
                            }
                        }
                        return;
                    }
                    () = mixdog_rt::time::sleep(Duration::from_millis(250)) => {
                        if changed.has_changed().unwrap_or(false) {
                            changed.borrow_and_update();
                            let _writer = owner.writer().await;
                            if cancel.is_cancelled() { return; }
                            let update = owner.live().as_mut().map(|live| live.current().clone());
                            if update.is_some() { chats.tell(&thread, update).await; }
                        }
                    }
                }
            }
        }));
        self.tell(&notify, Some(start)).await;
        Ok(id)
    }

    async fn end(&self, thread: &ThreadId, file: &File, mut book: Book) -> Result<(), String> {
        let exchange = book.exchanges.last().expect("the answer").view.clone();
        self.tell(thread, Some(exchange)).await;
        if let Ok(snapshot) = self.snapshot(thread).await {
            book.next = snapshot.estimate(&book);
        }
        file.keep(&book).await
    }

    async fn stop(&self, thread: &ThreadId, clear: bool) -> Result<(), String> {
        let slot = self.store.slot(thread)?;
        let _writer = slot.writer().await;
        let mut live = slot.live().take();
        if let Some(old) = &live {
            old.cancel.cancel();
        }
        if clear {
            slot.file.delete().await?;
            self.tell(thread, None).await;
        } else if let Some(mut old) = live.take() {
            old.current().state = SideState::Stopped;
            self.end(thread, &slot.file, old.book).await?;
        }
        Ok(())
    }
}

fn finish(view: &mut SideExchange, result: Result<OneShotOutput, String>) {
    view.error = match result {
        Ok(output) => {
            let usage = output.usage;
            // What is written to the cache was sent as well, and paid for.
            view.usage = Some(SideUsage { input: usage.input_tokens + usage.cache_write_tokens, cached: usage.cache_read_tokens, output: usage.output_tokens });
            view.answer = output.text;
            if output.cut {
                Some("The answer was cut off.".into())
            } else if output.tool_call || view.answer.trim().is_empty() {
                Some("The model did not give a text answer.".into())
            } else {
                None
            }
        }
        Err(why) => Some(redact_raw_secret_string(&why)),
    };
    view.state = if view.error.is_some() { SideState::Failed } else { SideState::Done };
}

pub struct ArchivedChats {
    pub chats: Chats,
    pub others: Arc<dyn ArchivedWorktrees>,
}

#[async_trait]
impl ArchivedWorktrees for ArchivedChats {
    async fn set_archived(&self, ids: &[String], archived: bool) -> Result<(), String> {
        if archived {
            for id in ids {
                self.chats.stop(&ThreadId::from(id.as_str()), false).await?;
            }
        }
        self.others.set_archived(ids, archived).await
    }
}
