//! Going back in a conversation (message-undo.tsx, turn-changes-model.ts): the calls that take it to before a message, go on
//! from a message in a new task, and take back what one turn did to files or bring it again; and what the person is told of
//! each, decided without a window. The core plans and carries out all of it, and names every reason by a code.

use std::sync::Arc;

use coy_i18n::{Arg, Strings};
use coy_presentation::Row;
use mixdog_app_protocol::v2::thread::{
    PendingUndoPhase, PendingUndoState, RewindTarget, ThreadContextEditUndoResponse, ThreadRewindTargetsListResponse, ThreadUndoPreviewResponse,
    ThreadUndoResponse, UndoAbandonReason, UndoAttentionReason, UndoChoiceReason, UndoFileReason, UndoFileState, UndoMode, UndoOutcome, UndoPromptOffer,
    UndoRefusal,
};
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClient, ProtocolClientExt, engine::Client};
use mixdog_protocol::{MessageSource, ThreadSummary};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::attachments::{self, Prompt};
use crate::connection::Core;

/// A message that the person can go back to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Point {
    /// Where it stands in the stored history.
    pub position: String,
    /// It came with the conversation that this one was made from, and the core knows no turn of it here.
    pub inherited: bool,
}

/// The point of a message that a person sent and that began a turn.
pub fn point(row: &Row) -> Option<Point> {
    let Row::UserMessage { meta, details, position, .. } = row else { return None };
    let began = details.steered != Some(true)
        && details.sender.is_none()
        && details.from_agent.is_none()
        && details.routine_trigger.is_none()
        && matches!(details.source, None | Some(MessageSource::Import));
    let position = position.clone().filter(|_| began)?;
    Some(Point { position, inherited: meta.turn_id.is_none() })
}

/// Numbers the questions that are on their way to the core. A person can ask for a second one before the first is answered, and
/// only the last one asked for may open a dialog.
#[derive(Default)]
pub struct Latest(u64);

impl Latest {
    pub fn ask(&mut self) -> u64 {
        self.0 += 1;
        self.0
    }

    pub fn is(&self, asked: u64) -> bool {
        self.0 == asked
    }
}

/// What the core says of going back to a message.
#[derive(Debug)]
pub enum Outlook {
    Undo(Box<ThreadUndoPreviewResponse>),
    /// The message is inherited: the conversation can go back, and nothing is known of files.
    ConversationOnly,
}

/// The way back that the person chose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Back {
    /// `token` names what the person was shown: the core does nothing once that is no longer how things are.
    Undo {
        position: String,
        token: String,
        files: bool,
    },
    ConversationOnly {
        position: String,
    },
}

/// What came of it.
#[derive(Debug)]
pub enum Went {
    Undone(Box<ThreadUndoResponse>),
    Rewound(Prompt),
}

/// Why no new task goes on from a message.
#[derive(Debug)]
pub enum NoBranch {
    /// The conversation was compacted after it, and a new task is given only what the agent still has.
    Compacted,
    Call(ClientError),
}

impl From<ClientError> for NoBranch {
    fn from(error: ClientError) -> Self {
        NoBranch::Call(error)
    }
}

/// A turn's files as `review/diff/get`, `thread/revertTurnChanges` and `thread/reapplyTurnChanges` answer them.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TurnFiles {
    status: String,
    revision: i64,
    can_undo: bool,
    can_reapply: bool,
    undo_result: Option<UndoResult>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct UndoResult {
    status: String,
    outcomes: Vec<FileOutcome>,
    not_covered_scopes: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct FileOutcome {
    path: String,
    status: String,
    excluded_reason: Option<String>,
}

/// Why nothing was done to a turn's files.
#[derive(Debug)]
pub enum NoChange {
    /// The core still writes down what the turn did.
    Unfinished,
    /// It no longer has that.
    Gone,
    /// It has it and can do nothing with it.
    Fixed,
    Call(ClientError),
}

impl From<ClientError> for NoChange {
    fn from(error: ClientError) -> Self {
        NoChange::Call(error)
    }
}

impl Core {
    /// `thread/contextEdit/undo`: whether what the head took out of its context is in it again. It is not where a compaction took
    /// the place of that context.
    pub async fn undo_context_edit(client: Arc<Client>, thread: String, edit: String) -> Result<ThreadContextEditUndoResponse, ClientError> {
        client.call_typed("thread/contextEdit/undo", &json!({ "threadId": thread, "itemId": edit }), CallOptions::default()).await
    }

    /// `thread/undo/preview`: what going back to the message would take along.
    pub async fn outlook(client: Arc<Client>, thread: String, point: Point) -> Result<Outlook, ClientError> {
        let params = json!({ "threadId": thread, "position": point.position });
        match client.call_typed("thread/undo/preview", &params, CallOptions::default()).await {
            Ok(preview) => Ok(Outlook::Undo(Box::new(preview))),
            // The core undoes only turns of the conversation's own. It still goes back over the others.
            Err(error) if point.inherited && code(&error).as_deref() == Some("notTurnStart") => Ok(Outlook::ConversationOnly),
            Err(error) => Err(error),
        }
    }

    /// `thread/undo`, or `thread/rewind` over inherited messages.
    pub async fn go_back(client: Arc<Client>, thread: String, back: Back) -> Result<Went, ClientError> {
        match back {
            Back::Undo { position, token, files } => {
                let mode = if files { UndoMode::ConversationAndFiles } else { UndoMode::ConversationOnly };
                let params = json!({ "threadId": thread, "position": position, "previewToken": token, "mode": mode });
                client.call_typed("thread/undo", &params, CallOptions::default()).await.map(|answer| Went::Undone(Box::new(answer)))
            }
            Back::ConversationOnly { position } => rewind(&client, &thread, &position).await.map(Went::Rewound),
        }
    }

    /// Goes on with an undo that needs the person, or gives it up: the core knows it by its operation alone.
    pub async fn settle_undo(client: Arc<Client>, thread: String, operation: String, go_on: bool) -> Result<Went, ClientError> {
        let method = if go_on { "thread/undo" } else { "thread/undo/abandon" };
        let options = CallOptions { op_id: Some(operation) };
        client.call_typed(method, &json!({ "threadId": thread }), options).await.map(|answer| Went::Undone(Box::new(answer)))
    }

    /// A new task in `folder` and on `route` with the conversation up to the message, and the message itself. `thread/fork` takes a
    /// whole conversation, so the copy goes back to the message, and the conversation it is from stays as it is. A copy that
    /// cannot be finished is deleted.
    pub async fn branch_off(
        client: Arc<Client>,
        thread: String,
        position: String,
        folder: Option<String>,
        route: Option<Value>,
        ultracode: Option<bool>,
    ) -> Result<(ThreadSummary, Prompt), NoBranch> {
        let mine = targets(&client, &thread).await?;
        let new = Core::start_thread(client.clone(), folder, route, ultracode).await?;
        let branch = new.id.0.clone();
        let done = async {
            let copied = client.call_raw("thread/fork", json!({ "threadId": thread, "intoThreadId": branch }), CallOptions::default()).await?;
            let same = twin(&mine, &targets(&client, &branch).await?, &position).ok_or(NoBranch::Compacted)?;
            let prompt = rewind(&client, &branch, &same).await?;
            Ok((serde_json::from_value(copied["thread"].clone()).unwrap_or(new), prompt))
        }
        .await;
        if done.is_err()
            && let Err(error) = Core::delete(client, branch).await
        {
            log::warn!("an unfinished copy of a session stays: {error}");
        }
        done
    }

    /// Takes back what the turn did to files, or does it `again`. Another device may have done so since the files were read:
    /// then they are read once more.
    pub async fn change_turn(client: Arc<Client>, thread: String, checkpoint: String, again: bool) -> Result<TurnFiles, NoChange> {
        let mut stale = false;
        loop {
            let asked = json!({ "scope": "turn", "threadId": thread, "checkpointId": checkpoint });
            let files: TurnFiles = client.call_typed("review/diff/get", &asked, CallOptions::default()).await?;
            match files.status.as_str() {
                "ready" if if again { files.can_reapply } else { files.can_undo } => {}
                "pending" => return Err(NoChange::Unfinished),
                "missing" => return Err(NoChange::Gone),
                _ => return Err(NoChange::Fixed),
            }
            let method = if again { "thread/reapplyTurnChanges" } else { "thread/revertTurnChanges" };
            let params = json!({ "threadId": thread, "checkpointId": checkpoint, "file": null, "revision": files.revision });
            match client.call_typed(method, &params, CallOptions::default()).await {
                Err(error) if !stale && code(&error).as_deref() == Some("staleRevision") => stale = true,
                answer => return answer.map_err(NoChange::Call),
            }
        }
    }
}

/// `thread/rewind`: the conversation ends before the message, which comes back with what was attached to it.
async fn rewind(client: &Client, thread: &str, position: &str) -> Result<Prompt, ClientError> {
    let answer = client.call_raw("thread/rewind", json!({ "threadId": thread, "itemId": position }), CallOptions::default()).await?;
    Ok(attachments::returned(&answer, "text"))
}

/// Every message that the thread can go back to, the newest first.
async fn targets(client: &Client, thread: &str) -> Result<Vec<RewindTarget>, ClientError> {
    let (mut all, mut params) = (Vec::new(), json!({ "threadId": thread, "limit": 200 }));
    loop {
        let page: ThreadRewindTargetsListResponse = client.call_typed("thread/rewindTargets/list", &params, CallOptions::default()).await?;
        all.extend(page.data);
        match page.next_cursor {
            Some(cursor) if params["cursor"] != json!(cursor) => params["cursor"] = json!(cursor),
            _ => return Ok(all),
        }
    }
}

/// The position in a copy of the message at `position`: a copy gives its messages positions of its own. They are matched from the
/// newest, for the copy begins where the conversation was last compacted, and every later one has to be the same.
fn twin(mine: &[RewindTarget], copied: &[RewindTarget], position: &str) -> Option<String> {
    let at = mine.iter().position(|target| target.position == position)?;
    let same = copied.len() > at && mine[..=at].iter().zip(copied).all(|(one, other)| one.text == other.text);
    same.then(|| copied[at].position.clone())
}

/// The prompt that an undo hands back.
pub fn prompt_of(offer: &UndoPromptOffer) -> Prompt {
    let mut answer = json!(offer);
    answer["content"] = answer["attachments"].take();
    attachments::returned(&answer, "text")
}

/// The code by which the core names a refusal: the closest one it gives.
fn code(error: &ClientError) -> Option<String> {
    let ClientError::Rpc(body) = error else { return None };
    let data = body.data.as_ref()?;
    let named = [&data["detail"]["reason"], &data["detail"]["cause"], &data["code"], &data["reason"]];
    named.into_iter().find_map(Value::as_str).map(str::to_owned)
}

/// What the person is told: one line, why it is so, and below it what it is about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Told {
    pub line: String,
    /// A few words that stand beside the line.
    pub why: Option<String>,
    pub about: Vec<About>,
}

/// A file or a piece of work, and what is with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct About {
    pub name: String,
    pub tag: Option<String>,
}

impl Told {
    fn because(strings: &Strings, what: &str, why: Option<&str>) -> Told {
        Told { line: strings.t(what).into_owned(), why: why.map(|why| strings.t(why).into_owned()), about: Vec::new() }
    }

    /// It in one line, for where there is no room for more.
    pub fn short(&self) -> String {
        let about = self.about.iter().map(|it| match (&it.tag, &self.why) {
            (Some(tag), None) => format!("{} ({tag})", it.name),
            (Some(tag), Some(_)) => format!("{}: {tag}", it.name),
            (None, _) => it.name.clone(),
        });
        let about = about.collect::<Vec<_>>().join(", ");
        match &self.why {
            Some(why) if about.is_empty() => format!("{}: {why}", self.line),
            Some(why) => format!("{}: {why} ({about})", self.line),
            None if about.is_empty() => self.line.clone(),
            None => format!("{}: {about}", self.line),
        }
    }
}

/// Why any of these calls was refused, after what did not happen; `None` for a cause that says nothing to a person.
fn cause(error: &ClientError) -> Option<&'static str> {
    if matches!(error, ClientError::ConnectionLost | ClientError::ClientClosed | ClientError::OpOutcomeUnknown { .. } | ClientError::OpNotApplied(_)) {
        return Some("connection lost");
    }
    Some(match code(error)?.as_str() {
        "turnRunning" | "preconditionFailed" => "the turn is still running",
        "undoPending" => "another undo is running",
        "undoNotPending" => "it already ended",
        "undoAlreadyCut" => "the conversation was already cut",
        "pendingQueue" => "it is still queued",
        "midTurnSteer" => "it was sent during a turn",
        "agentAuthored" => "an agent wrote it",
        "changedAfterTurn" => "a file changed after this turn",
        "fileMissing" => "a file is missing",
        "fileAlreadyExists" => "a file already exists",
        "conflict" => "the changes conflict",
        "notARepo" => "not a Git repository",
        "rootUnavailable" => "the project folder is unavailable",
        "staleRevision" => "the card was out of date",
        "alreadyInState" => "already done",
        "notRevertable" => "this change can’t be reverted",
        _ => return None,
    })
}

/// A refusal that no cause above words keeps the core's own sentence, as the other screens show it.
fn refused(strings: &Strings, what: &str, error: &ClientError) -> Told {
    let why = cause(error);
    let own = why.is_none().then(|| About { name: crate::account::error_text(error), tag: None });
    Told { about: own.into_iter().collect(), ..Told::because(strings, what, why) }
}

/// Why the conversation did not go back.
pub fn undo_refused(strings: &Strings, error: &ClientError) -> Told {
    let there = !matches!(code(error).as_deref(), Some("pendingQueue" | "midTurnSteer" | "agentAuthored"));
    match code(error).as_deref() {
        // The message is no longer there, or it is none that a person can go back to.
        Some("itemNotFound" | "notTurnStart" | "notUserPrompt" | "noLiveOccurrence" | "syntheticGitRequest" | "roomRow" | "wake" | "synthetic") => {
            Told::because(strings, "Can’t undo to this message", None)
        }
        _ => refused(strings, if there { "Couldn’t undo" } else { "Can’t undo to this message" }, error),
    }
}

/// Why an undo that needs the person was not given up.
pub fn cancel_refused(strings: &Strings, error: &ClientError) -> Told {
    let line = match code(error).as_deref() {
        Some("undoAlreadyCut") => "It can’t be cancelled now. Retry to finish it.",
        Some("undoPending") => "It can’t be cancelled now.",
        _ => return refused(strings, "Couldn’t cancel the undo", error),
    };
    Told::because(strings, line, None)
}

pub fn branch_refused(strings: &Strings, why: &NoBranch) -> Told {
    match why {
        NoBranch::Compacted => {
            let line = "The conversation was compacted after this message, so a new task can’t go on from it.";
            Told::because(strings, line, None)
        }
        NoBranch::Call(error) => refused(strings, "Couldn’t continue in a new task", error),
    }
}

/// A file's reason as a few words beside its name.
fn file_tag(reason: UndoFileReason) -> &'static str {
    match reason {
        UndoFileReason::RecordMissing => "No record",
        UndoFileReason::ReviewUnsealed => "Record still being written",
        UndoFileReason::ReviewStateUnknown => "Record unreadable",
        UndoFileReason::OutsideRoot => "Outside the workspace",
        UndoFileReason::BinaryOrOversized => "Binary or too large",
        UndoFileReason::ChangedByUser => "Changed by hand",
        UndoFileReason::PatchMismatch => "Contents differ",
        UndoFileReason::RenameDestinationExists => "Earlier name taken",
        UndoFileReason::MissingFingerprint => "No earlier state",
        UndoFileReason::Inherited => "Earlier session",
        UndoFileReason::RootUnavailable => "Folder unavailable",
        UndoFileReason::RootMismatch => "Different folder",
        UndoFileReason::UnsupportedFilesystem => "Unsupported filesystem",
        UndoFileReason::UnsafeReplacement => "Would overwrite other content",
        UndoFileReason::InvalidOperation => "Invalid record",
    }
}

/// Between a file's earlier path and the one it has now.
pub const RENAMED: &str = " \u{2192} ";

/// The question before the conversation goes back.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Asked {
    /// The files that were changed since the message.
    pub files: Vec<About>,
    /// What else ends with it: messages that wait and work beside the turns.
    pub ends: Vec<About>,
    /// What to know before choosing.
    pub notes: Vec<String>,
    pub ways: Vec<Way>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// There are files to choose about, and they stay.
    KeepFiles,
    UndoFiles,
    /// There is nothing to choose.
    Only,
}

impl Way {
    pub fn label(self) -> &'static str {
        match self {
            Way::KeepFiles => "Undo the conversation only",
            Way::UndoFiles => "Undo the files too",
            Way::Only => "Undo the conversation",
        }
    }
}

/// What to ask of `outlook`, or why there is nothing to ask. `changed`: it was asked before, and the conversation has gone on since.
pub fn question(strings: &Strings, outlook: &Outlook, changed: bool) -> Result<Asked, Told> {
    let mut asked = Asked::default();
    if changed {
        asked.notes.push(strings.t("The conversation has changed in the meantime. Look again at what would go.").into_owned());
    }
    let kept = "Files that were changed since then stay as they are.";
    let Outlook::Undo(preview) = outlook else {
        asked.notes.push(strings.t(kept).into_owned());
        asked.ways = vec![Way::Only];
        return Ok(asked);
    };
    let choice = |mode| preview.choices.iter().find(|choice| choice.mode == mode);
    let conversation = choice(UndoMode::ConversationOnly);
    if !conversation.is_some_and(|choice| choice.available) {
        let why = conversation.and_then(|choice| choice.reasons.iter().find_map(|reason| closed(*reason)));
        return Err(Told::because(strings, "Couldn’t undo", why));
    }
    let tag = |words: &str| Some(strings.t(words).into_owned());
    asked.files = preview
        .files
        .iter()
        .map(|file| About {
            name: file.old_path.as_ref().map_or_else(|| file.path.clone(), |old| format!("{old}{RENAMED}{}", file.path)),
            tag: match file.state {
                UndoFileState::Revertable => None,
                UndoFileState::AlreadyReverted => tag("Already reverted"),
                UndoFileState::NotRevertable => tag(file.reason.map_or("Cannot be reverted", file_tag)),
            },
        })
        .collect();
    // A reason of a whole turn: the core repeats a file's own on its turn.
    for (at, turn) in preview.turns.iter().enumerate() {
        if let Some(reason) = turn.reason.filter(|reason| turn.files.iter().all(|file| file.reason != Some(*reason))) {
            let number = turn.ordinal.unwrap_or(at as u32 + 1).to_string();
            let name = turn.label.clone().unwrap_or_else(|| strings.t_with("Turn {{number}}", &[("number", Arg::Str(&number))]));
            asked.files.push(About { name, tag: tag(file_tag(reason)) });
        }
    }
    // What stays stands first: a long list is cut off at its end.
    asked.files.sort_by_key(|file| file.tag.is_none());
    let work = &preview.stopped_work;
    let stopped = work.running_turn.iter().map(|_| strings.t("Running turn").into_owned());
    let stopped = stopped.chain(work.agent_tasks.iter().chain(&work.shell_jobs).map(|it| if it.label.is_empty() { it.id.clone() } else { it.label.clone() }));
    let waiting = preview.discarded_queued_messages.texts.iter().map(|text| About { name: text.clone(), tag: tag("Queued") });
    asked.ends = waiting.chain(stopped.map(|name| About { name, tag: tag("Will be stopped") })).collect();

    if choice(UndoMode::ConversationAndFiles).is_some_and(|choice| choice.available) {
        asked.ways = vec![Way::KeepFiles, Way::UndoFiles];
        if asked.files.iter().any(|file| file.tag.is_some()) {
            asked.notes.push(strings.t("Files with a reason beside them stay as they are.").into_owned());
        }
        asked.notes.push(strings.t("What commands did outside the project folder, and the Git history, stay as they are.").into_owned());
    } else {
        asked.ways = vec![Way::Only];
        if !asked.files.is_empty() {
            asked.notes.push(strings.t(kept).into_owned());
        }
    }
    if !preview.not_covered_scopes.is_empty() {
        asked.notes.push(strings.t(SHARED_FOLDER).into_owned());
    }
    Ok(asked)
}

const SHARED_FOLDER: &str = "Command changes in a folder shared with another session were not tracked and are not undone.";

fn closed(reason: UndoChoiceReason) -> Option<&'static str> {
    Some(match reason {
        UndoChoiceReason::ReviewUnsealed => "Record still being written",
        UndoChoiceReason::PendingUndo => "Another undo is running",
        UndoChoiceReason::StorageIndeterminate => "File state unknown",
        UndoChoiceReason::UnsupportedFilesystem => "Unsupported filesystem",
        UndoChoiceReason::Unsupported => "Not supported",
        UndoChoiceReason::NoFileChanges | UndoChoiceReason::NoRevertableFiles | UndoChoiceReason::SomeFilesNotRevertable => return None,
    })
}

/// Whether the undo is under way. It ends by itself.
pub fn goes_on(undo: &PendingUndoState) -> bool {
    undo.receipt.is_none() && undo.phase != PendingUndoPhase::NeedsAttention
}

/// Whether nothing else may change the conversation: the undo goes on or waits for the person.
pub fn unfinished(undo: &PendingUndoState) -> bool {
    undo.receipt.is_none() || undo.phase == PendingUndoPhase::NeedsAttention
}

/// What an undo left that the person has to know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Left {
    /// It stands still until the person tells it to go on or gives it up.
    Stuck(Told),
    /// It is over.
    Over(Told),
}

/// What an undo that the core keeps says beyond that it was done.
pub fn kept(strings: &Strings, undo: &PendingUndoState) -> Option<Left> {
    match &undo.receipt {
        Some(answer) => left(strings, answer),
        None if goes_on(undo) => None,
        None => Some(Left::Stuck(Told::because(strings, "Couldn’t finish the undo", None))),
    }
}

/// What the answer of an undo says beyond that it was done; `None` when that is all.
pub fn left(strings: &Strings, answer: &ThreadUndoResponse) -> Option<Left> {
    match &answer.outcome {
        UndoOutcome::ScopeChanged => None,
        UndoOutcome::Committed => {
            let mut about = files_left(strings, &answer.unreverted_paths, &answer.unreverted_refusals);
            if !answer.not_covered_scopes.is_empty() {
                about.push(About { name: strings.t(SHARED_FOLDER).into_owned(), tag: None });
            }
            let why = match () {
                _ if answer.files_state_unknown => Some("file state could not be verified"),
                _ if !answer.unreverted_paths.is_empty() => Some("some files were left as they are"),
                _ if about.is_empty() => return None,
                _ => None,
            };
            Some(Left::Over(Told { about, ..Told::because(strings, "Conversation undone", why) }))
        }
        UndoOutcome::Abandoned { reason, paths, refusals, .. } => {
            let about = files_left(strings, paths, refusals);
            let told = match reason {
                UndoAbandonReason::UserAbandoned if about.is_empty() => return None,
                UndoAbandonReason::UserAbandoned => Told::because(strings, "Undo cancelled", Some("some files were left as they are")),
                reason => Told::because(strings, "Couldn’t undo", Some(abandoned(*reason))),
            };
            Some(Left::Over(Told { about, ..told }))
        }
        UndoOutcome::NeedsAttention { reason, paths, refusals, jobs, .. } => {
            let mut about = files_left(strings, paths, refusals);
            about.extend(jobs.iter().map(|job| About { name: if job.label.is_empty() { job.id.clone() } else { job.label.clone() }, tag: None }));
            Some(Left::Stuck(Told { about, ..Told::because(strings, "Couldn’t finish the undo", attention(*reason)) }))
        }
    }
}

/// The files that stayed as they are, each with why when the core says so.
fn files_left(strings: &Strings, paths: &[String], refusals: &[UndoRefusal]) -> Vec<About> {
    let refused = refusals.iter().flat_map(|refusal| refusal.paths.iter().map(|path| (path, refusal.reason)));
    let mut files: Vec<About> = refused.map(|(path, reason)| About { name: path.clone(), tag: Some(strings.t(file_tag(reason)).into_owned()) }).collect();
    let bare = paths.iter().filter(|path| refusals.iter().all(|refusal| !refusal.paths.contains(path)));
    files.extend(bare.map(|path| About { name: path.clone(), tag: None }));
    files
}

fn abandoned(reason: UndoAbandonReason) -> &'static str {
    match reason {
        UndoAbandonReason::UserAbandoned => "Undo cancelled",
        UndoAbandonReason::InterruptedBeforeApply => "interrupted before it was applied",
        UndoAbandonReason::InterruptedRolledBack => "interrupted, files put back",
        UndoAbandonReason::NoFileChanges => "no files changed",
        UndoAbandonReason::NoRevertableFiles => "no file can be reverted",
        UndoAbandonReason::FileChanged => "a file changed in the meantime",
        UndoAbandonReason::UnsafeReplacement => "a file would overwrite other content",
        UndoAbandonReason::UnsupportedFilesystem => "this filesystem doesn’t support safe file restore",
        UndoAbandonReason::FilesNotRevertable => "some files can’t be reverted",
    }
}

fn attention(reason: UndoAttentionReason) -> Option<&'static str> {
    Some(match reason {
        UndoAttentionReason::BackgroundWorkNotStopped => "background work didn’t stop",
        UndoAttentionReason::FileConflict => "a file conflicts",
        UndoAttentionReason::UnsafeReplacement => "a file would overwrite other content",
        UndoAttentionReason::UnsupportedFilesystem => "this filesystem doesn’t support safe file restore",
        UndoAttentionReason::FilesNotRevertable => "some files can’t be reverted",
        UndoAttentionReason::RollbackConflict => "files couldn’t be put back",
        UndoAttentionReason::UnexpectedFileState => "a file is not as expected",
        UndoAttentionReason::RootChanged => "the project folder changed",
        UndoAttentionReason::ManifestMissing => "its record is missing",
        UndoAttentionReason::ManifestCorrupt => "its record is damaged",
        UndoAttentionReason::OperationalError => return None,
    })
}

/// What to say once a turn's files were to be taken back, or brought `again`; `None` when all of them were, which the card shows.
pub fn turn_told(strings: &Strings, again: bool, answer: &Result<TurnFiles, NoChange>) -> Option<Told> {
    let couldnt = if again { "Couldn’t reapply" } else { "Couldn’t undo" };
    let files = match answer {
        Ok(files) => files,
        Err(NoChange::Unfinished) => return Some(Told::because(strings, couldnt, Some("Record still being written"))),
        Err(NoChange::Gone) => return Some(Told::because(strings, "This turn’s change record is no longer kept.", None)),
        Err(NoChange::Fixed) => return Some(Told::because(strings, couldnt, Some("this change can’t be reverted"))),
        Err(NoChange::Call(error)) => {
            let mut told = refused(strings, couldnt, error);
            // Nothing was done then, and the file is why.
            if let ClientError::Rpc(body) = error
                && let Some(path) = body.data.as_ref().and_then(|data| data["detail"]["path"].as_str())
            {
                told.about = vec![About { name: path.to_owned(), tag: None }];
            }
            return Some(told);
        }
    };
    let result = files.undo_result.as_ref().filter(|result| result.status != "complete")?;
    let left = |outcome: &FileOutcome| {
        let why = outcome.excluded_reason.as_deref().and_then(excluded).or_else(|| left_alone(&outcome.status, again))?;
        Some(About { name: outcome.path.clone(), tag: Some(strings.t(why).into_owned()) })
    };
    let mut about: Vec<About> = result.outcomes.iter().filter_map(left).collect();
    let count = about.len() as i64;
    let counted = |key: &str| strings.t_with(key, &[("count", Arg::Int(count))]);
    let some = result.status == "partial";
    let line = match (some, again, count) {
        (true, false, 0) => strings.t("Partly undone").into_owned(),
        (true, true, 0) => strings.t("Partly reapplied").into_owned(),
        (true, false, _) => counted("Partly undone, and {{count}} files were left as they are"),
        (true, true, _) => counted("Partly reapplied, and {{count}} files were left as they are"),
        (false, false, 0) => strings.t("Nothing undone").into_owned(),
        (false, true, 0) => strings.t("Nothing reapplied").into_owned(),
        (false, false, _) => counted("Nothing was undone, and {{count}} files were left as they are"),
        (false, true, _) => counted("Nothing was reapplied, and {{count}} files were left as they are"),
    };
    if result.not_covered_scopes.iter().any(|scope| scope == "shared_folder_command_changes") {
        about.push(About { name: strings.t(SHARED_FOLDER).into_owned(), tag: None });
    }
    Some(Told { line, why: None, about })
}

fn left_alone(status: &str, again: bool) -> Option<&'static str> {
    Some(match status {
        "left_untouched_changed_after_turn" if again => "changed after the undo",
        "left_untouched_changed_after_turn" => "changed after this turn",
        "left_untouched_conflict" => "conflicts with a later change",
        "left_untouched_over_budget" => "too large to keep for undo",
        "not_captured" => "not captured",
        _ => return None,
    })
}

fn excluded(reason: &str) -> Option<&'static str> {
    Some(match reason {
        "over_size_limit" => "over the 2 MiB file limit",
        "ignored_rule_changed" => "ignore rules changed during the turn",
        "unreadable" => "unreadable at the time",
        "scan_failed" => "the scan failed",
        "capture_interrupted" => "interrupted",
        "budget_exceeded" => "over the undo storage limit",
        "unsafe_path" => "unsafe path or nested repository",
        "non_regular_file" => "not a regular file",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use coy_i18n::Locale;
    use coy_presentation::RowMeta;

    use super::*;

    fn en() -> Strings {
        Strings::new(Locale::En)
    }

    fn said(line: &str, why: Option<&str>) -> Told {
        Told { line: line.into(), why: why.map(str::to_owned), about: Vec::new() }
    }

    fn rpc(data: Value) -> ClientError {
        ClientError::Rpc(serde_json::from_value(json!({ "code": -32600, "message": "domainError", "data": data })).unwrap())
    }

    fn turn_refusal(cause: &str, path: Option<&str>) -> ClientError {
        let detail = json!({ "type": "turnReviewRefused", "cause": cause, "path": path });
        rpc(json!({ "reason": "domainError", "domain": "turnReview", "code": cause, "message": "error: patch failed: one.txt:1", "detail": detail }))
    }

    fn preview(files: Value, with_files: bool) -> Outlook {
        let choices = json!([{ "mode": "conversationOnly", "available": true }, { "mode": "conversationAndFiles", "available": with_files }]);
        let work = json!({ "agentTasks": [], "shellJobs": [{ "id": "j1", "label": "cargo watch" }] });
        let answer = json!({
            "position": "p", "previewToken": "t", "removedTurns": 2, "removedMessages": 5, "files": files, "turns": [], "stoppedWork": work,
            "fixedLimitations": [], "choices": choices,
        });
        Outlook::Undo(Box::new(serde_json::from_value(answer).unwrap()))
    }

    fn lines(about: &[About]) -> Vec<(&str, Option<&str>)> {
        about.iter().map(|it| (it.name.as_str(), it.tag.as_deref())).collect()
    }

    #[test]
    fn a_person_goes_back_to_what_they_sent_and_what_began_a_turn() {
        let row = |details: Value, position: Option<&str>, turn: Option<&str>| {
            let meta = RowMeta { id: "u".into(), turn_id: turn.map(str::to_owned), status: None, label: None, detail: None, at: None };
            Row::UserMessage {
                meta,
                text: "hello".into(),
                details: serde_json::from_value(details).unwrap(),
                position: position.map(str::to_owned),
                sent_as: Vec::new(),
            }
        };
        let at = |inherited| Some(Point { position: "h".into(), inherited });
        assert_eq!(point(&row(json!({ "typed": true }), Some("h"), Some("t"))), at(false));
        assert_eq!(point(&row(json!({}), Some("h"), None)), at(true), "a copy's messages have no turn");
        assert_eq!(point(&row(json!({}), None, Some("t"))), None, "it still waits");
        for other in [json!({ "steered": true }), json!({ "source": "steering" }), json!({ "sender": "lead" }), json!({ "fromAgent": "bot" })] {
            assert_eq!(point(&row(other.clone(), Some("h"), Some("t"))), None, "{other}");
        }
    }

    #[test]
    fn only_the_last_question_asked_for_may_open() {
        let mut latest = Latest::default();
        let (a, b) = (latest.ask(), latest.ask());
        assert!(!latest.is(a), "the answer to A comes first, and B is what the person waits for");
        assert!(latest.is(b));
    }

    #[test]
    fn a_copy_is_cut_at_the_same_message_and_not_at_another() {
        let list = |name: &str, texts: &[&str]| -> Vec<RewindTarget> {
            texts.iter().enumerate().map(|(at, text)| RewindTarget { position: format!("{name}{at}"), text: (*text).into() }).collect()
        };
        let mine = list("m", &["go on", "go on", "first"]);
        assert_eq!(twin(&mine, &list("c", &["go on", "go on", "first"]), "m1").as_deref(), Some("c1"), "the same words twice");
        assert_eq!(twin(&mine, &list("c", &["go on", "go on"]), "m1").as_deref(), Some("c1"), "what was compacted away is older");
        assert_eq!(twin(&mine, &list("c", &["go on", "go on"]), "m2"), None);
        assert_eq!(twin(&mine, &list("c", &["another", "go on", "first"]), "m1"), None, "somebody went on with it meanwhile");
        assert_eq!(twin(&mine, &mine, "gone"), None);
    }

    #[test]
    fn the_question_offers_the_files_only_when_the_core_can_take_them_back() {
        let files = json!([{ "path": "a.rs", "state": "revertable" }, { "path": "b.rs", "state": "notRevertable", "reason": "changedByUser", "forceRestorable": true }]);
        let both = question(&en(), &preview(files.clone(), true), false).unwrap();
        assert_eq!(both.ways, [Way::KeepFiles, Way::UndoFiles]);
        assert_eq!(lines(&both.files), [("b.rs", Some("Changed by hand")), ("a.rs", None)], "what stays stands first");
        assert_eq!(lines(&both.ends), [("cargo watch", Some("Will be stopped"))]);
        assert_eq!(both.notes[0], "Files with a reason beside them stay as they are.");

        let kept = question(&en(), &preview(files, false), false).unwrap();
        assert_eq!((kept.ways, kept.notes), (vec![Way::Only], vec!["Files that were changed since then stay as they are.".to_owned()]));
        let talk = question(&en(), &preview(json!([]), false), false).unwrap();
        assert!(talk.ways == [Way::Only] && talk.files.is_empty() && talk.notes.is_empty(), "a turn that only talked");
        assert_eq!(question(&en(), &preview(json!([]), false), true).unwrap().notes.len(), 1, "it says why it asks again");
        assert_eq!(question(&en(), &Outlook::ConversationOnly, false).unwrap().ways, [Way::Only]);
    }

    #[test]
    fn a_conversation_that_cannot_go_back_says_why() {
        let Outlook::Undo(mut closed) = preview(json!([]), false) else { unreachable!() };
        closed.choices[0] = serde_json::from_value(json!({ "mode": "conversationOnly", "available": false, "reasons": ["pendingUndo"] })).unwrap();
        assert_eq!(question(&en(), &Outlook::Undo(closed), false).unwrap_err().short(), "Couldn’t undo: Another undo is running");

        let ineligible = |reason: &str| {
            let detail = json!({ "type": "undoIneligible", "reason": reason });
            undo_refused(&en(), &rpc(json!({ "reason": "domainError", "domain": "session", "code": "x", "message": "raw", "detail": detail })))
        };
        assert_eq!(ineligible("midTurnSteer"), said("Can’t undo to this message", Some("it was sent during a turn")));
        assert_eq!(ineligible("notTurnStart"), said("Can’t undo to this message", None));
        let running = rpc(json!({ "reason": "preconditionFailed", "expected": "idle", "actual": "running" }));
        assert_eq!(undo_refused(&en(), &running), said("Couldn’t undo", Some("the turn is still running")));
        assert_eq!(undo_refused(&en(), &ClientError::ConnectionLost), said("Couldn’t undo", Some("connection lost")));
        let unknown = undo_refused(&en(), &rpc(json!({ "reason": "domainError", "domain": "session", "message": "The disk is full." })));
        assert_eq!(unknown.short(), "Couldn’t undo: The disk is full.");
    }

    #[test]
    fn an_undo_tells_what_it_left_and_is_silent_when_it_left_nothing() {
        let answer = |value: Value| -> ThreadUndoResponse {
            let mut whole = json!({ "removedTurns": 1, "removedMessages": 2 });
            whole.as_object_mut().unwrap().extend(value.as_object().unwrap().clone());
            serde_json::from_value(whole).unwrap()
        };
        assert_eq!(left(&en(), &answer(json!({ "outcome": { "kind": "committed" }, "revertedFiles": 2 }))), None);
        let refusals = json!([{ "reason": "changedByUser", "paths": ["two.txt"], "detail": "file on disk was modified after this turn" }]);
        let some = answer(json!({ "outcome": { "kind": "committed" }, "unrevertedPaths": ["two.txt", "three.txt"], "unrevertedRefusals": refusals }));
        let Some(Left::Over(told)) = left(&en(), &some) else { panic!("{some:?}") };
        assert_eq!((told.line.as_str(), told.why.as_deref()), ("Conversation undone", Some("some files were left as they are")));
        assert_eq!(told.short(), "Conversation undone: some files were left as they are (two.txt: Changed by hand, three.txt)");
        assert_eq!(lines(&told.about), [("two.txt", Some("Changed by hand")), ("three.txt", None)]);

        assert_eq!(left(&en(), &answer(json!({ "outcome": { "kind": "abandoned", "reason": "userAbandoned" } }))), None, "the person asked for that");
        let none = left(&en(), &answer(json!({ "outcome": { "kind": "abandoned", "reason": "noRevertableFiles" } })));
        assert_eq!(none, Some(Left::Over(said("Couldn’t undo", Some("no file can be reverted")))));
        let jobs = json!([{ "id": "j1", "label": "cargo watch" }]);
        let stuck = answer(json!({ "outcome": { "kind": "needsAttention", "reason": "backgroundWorkNotStopped", "jobs": jobs, "detail": "job j1" } }));
        let Some(Left::Stuck(told)) = left(&en(), &stuck) else { panic!("{stuck:?}") };
        assert_eq!(told.short(), "Couldn’t finish the undo: background work didn’t stop (cargo watch)");

        let state = |phase: &str| -> PendingUndoState {
            serde_json::from_value(json!({ "opId": "o", "position": "p", "mode": "conversationOnly", "phase": phase })).unwrap()
        };
        let (going, waiting) = (state("stopping"), state("needsAttention"));
        assert!(goes_on(&going) && unfinished(&going) && kept(&en(), &going).is_none());
        assert!(!goes_on(&waiting) && unfinished(&waiting) && matches!(kept(&en(), &waiting), Some(Left::Stuck(_))), "it can be told to go on");
    }

    #[test]
    fn a_turns_files_that_stayed_are_named_with_why() {
        let done = |status: &str, outcomes: Value| {
            let answer =
                json!({ "status": "ready", "revision": 2, "undoResult": { "status": status, "outcomes": outcomes, "notCoveredScopes": ["ignored_files"] } });
            Ok(serde_json::from_value::<TurnFiles>(answer).unwrap())
        };
        assert_eq!(turn_told(&en(), false, &done("complete", json!([{ "path": "a", "status": "restored_in_place" }]))), None);
        let some = json!([
            { "path": "a.rs", "status": "restored_in_place", "detail": "exact working-file bytes" },
            { "path": "b.rs", "status": "left_untouched_changed_after_turn", "detail": "changed after this turn" },
            { "path": "c.bin", "status": "not_captured", "excludedReason": "over_size_limit" },
        ]);
        let told = turn_told(&en(), false, &done("partial", some.clone())).unwrap();
        assert_eq!(told.line, "Partly undone, and 2 files were left as they are");
        assert_eq!(lines(&told.about), [("b.rs", Some("changed after this turn")), ("c.bin", Some("over the 2 MiB file limit"))]);
        let again = turn_told(&en(), true, &done("unchanged", json!([some[1]]))).unwrap();
        assert_eq!(
            (again.line.as_str(), lines(&again.about)),
            ("Nothing was reapplied, and 1 file was left as it is", vec![("b.rs", Some("changed after the undo"))])
        );

        let refused = turn_told(&en(), false, &Err(NoChange::Call(turn_refusal("changedAfterTurn", Some("one.txt"))))).unwrap();
        assert_eq!(refused.short(), "Couldn’t undo: a file changed after this turn (one.txt)", "and not what git printed");
        assert_eq!(turn_told(&en(), true, &Err(NoChange::Gone)).unwrap().line, "This turn’s change record is no longer kept.");
    }

    #[test]
    fn a_prompt_comes_back_from_an_undo_with_its_documents() {
        let part = json!({ "type": "file", "data": "JVBERi0=", "mimeType": "application/pdf", "filename": "plan.pdf" });
        let offer = json!({ "opId": "o", "device": "Coy", "text": "read this", "attachments": [part] });
        let prompt = prompt_of(&serde_json::from_value(offer).unwrap());
        assert_eq!((prompt.text.as_str(), prompt.attachments.len()), ("read this", 1));
        assert_eq!(prompt.attachments[0].name.as_ref(), "plan.pdf");
    }

    #[test]
    fn a_prompt_comes_back_from_an_undo_with_its_text_files_and_says_what_is_gone() {
        // The core's own answer over a message that Mixdog's composer sent, whose picture the store no longer had.
        let file = json!({ "id": 1, "text": "The number is 42.\n", "attachmentRef": "3096", "sizeBytes": 18, "filename": "notes.md", "mimeType": "text/markdown", "source": "file" });
        let notice = "1 attachment was no longer available and dropped.";
        let offer = json!({ "opId": "o", "device": "Coy", "text": "Compare them.\n\n[File #1: notes.md]\n[Image: image/png]", "pastedTexts": { "1": file }, "notice": notice });
        let prompt = prompt_of(&serde_json::from_value(offer).unwrap());
        assert_eq!((prompt.text.as_str(), prompt.attachments.len(), prompt.lost), ("Compare them.", 1, true));
        assert_eq!(prompt.attachments[0].name.as_ref(), "notes.md");
    }

    /// The words that stand in the tables above, which the look through the sources for `t(cx, "…")` does not see.
    #[test]
    fn every_reason_is_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        let source = include_str!("rewind.rs").split("#[cfg(test)]\nmod ").next().unwrap();
        let tables = ["fn cause(", "fn file_tag(", "fn closed(", "fn abandoned(", "fn attention(", "fn left_alone(", "fn excluded(", "pub fn label("];
        let mut found = 0;
        for table in tables {
            let body = source.split(table).nth(1).unwrap_or_else(|| panic!("{table}"));
            let body = body.split("\n}\n").next().unwrap();
            for words in body.split(" => \"").skip(1).filter_map(|rest| rest.split('"').next()) {
                assert_ne!(ko.t(words), words, "{table}: no translation");
                found += 1;
            }
        }
        assert!(found > 60, "{found} found");
        let heads =
            ["connection lost", "Couldn’t undo", "Couldn’t reapply", "Couldn’t cancel the undo", "Couldn’t finish the undo", "Couldn’t continue in a new task"];
        let more = ["Can’t undo to this message", "Conversation undone", "some files were left as they are", "file state could not be verified", SHARED_FOLDER];
        let notes = [
            "It can’t be cancelled now. Retry to finish it.",
            "It can’t be cancelled now.",
            "The conversation was compacted after this message, so a new task can’t go on from it.",
            "Files that were changed since then stay as they are.",
            "Record still being written",
            "Opening…",
            "Checking…",
        ];
        for words in heads.into_iter().chain(more).chain(notes) {
            assert_ne!(ko.t(words), words);
        }
    }
}
