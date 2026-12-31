//! Going back in a conversation (message-undo.tsx, turn-changes-model.ts): the calls that take it to before a message, go on
//! from a message or a reply in a new task, and take back what one turn did to files or bring it again; and what the person is told of
//! each, decided without a window. The core plans and carries out all of it, and names every reason by a code.

use std::sync::Arc;

use mixdog_app_protocol::v2::thread::{
    PendingUndoPhase, PendingUndoState, ThreadUndoPreviewResponse, ThreadUndoResponse, UndoAbandonReason, UndoAttentionReason, UndoChoiceReason,
    UndoFileReason, UndoFileState, UndoMode, UndoOutcome, UndoPromptOffer, UndoRefusal,
};
use mixdog_app_server_client::{
    CallOptions, ClientError, ProtocolClient, ProtocolClientExt,
    engine::{Client, new_op_id},
};
use mixdog_protocol::{MessageSource, ThreadSummary};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Row;
use crate::reading::{replies, turn_rows};
use crate::settings::{Say, own};

pub mod words;
use words::*;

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
        && details.from_session.is_none()
        && details.routine_trigger.is_none()
        && matches!(details.source, None | Some(MessageSource::Import));
    let position = position.clone().filter(|_| began)?;
    Some(Point { position, inherited: meta.turn_id.is_none() })
}

/// Where a new task goes on from a conversation: what stands before it there comes along.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cut {
    /// Ahead of the message at this position, which comes back.
    Before(String),
    /// Where the turn of the reply at this position ends.
    Through(String),
}

/// Where a new task goes on from the row at `at`: from a message of the person, or from the last reply of the turn that the row ends.
pub fn cut(rows: &[Arc<Row>], at: usize) -> Option<Cut> {
    if !matches!(rows[at].as_ref(), Row::TurnEnd { .. }) {
        return point(&rows[at]).map(|point| Cut::Before(point.position));
    }
    let Row::AgentMessage { position, .. } = turn_rows(rows, at).rfind(|row| replies(row))? else { return None };
    position.clone().map(Cut::Through)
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
    Undone { operation: String, answer: Box<ThreadUndoResponse> },
    Rewound(Value),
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

impl NoChange {
    /// A refused change can name the file that stopped it instead of giving a sentence.
    pub fn path(&self) -> Option<&str> {
        let Self::Call(ClientError::Rpc(body)) = self else { return None };
        body.data.as_ref()?["detail"]["path"].as_str()
    }
}

impl From<ClientError> for NoChange {
    fn from(error: ClientError) -> Self {
        NoChange::Call(error)
    }
}

impl Outlook {
    /// An inherited message has no preview token. The others must use the exact preview the person saw.
    pub fn back(&self, point: &Point, way: Way) -> Back {
        match self {
            Self::Undo(preview) => Back::Undo { position: preview.position.clone(), token: preview.preview_token.clone(), files: way == Way::UndoFiles },
            Self::ConversationOnly => Back::ConversationOnly { position: point.position.clone() },
        }
    }
}

impl TurnFiles {
    pub fn done(&self) -> bool {
        self.undo_result.as_ref().is_none_or(|result| matches!(result.status.as_str(), "partial" | "complete"))
    }
}

/// `thread/undo/preview`: what going back to the message would take along.
pub async fn outlook(client: Arc<Client>, thread: String, point: Point) -> Result<Outlook, ClientError> {
    let params = json!({ "threadId": thread, "position": point.position });
    match client.call_typed("thread/undo/preview", &params, CallOptions::default()).await {
        Ok(preview) => Ok(Outlook::Undo(Box::new(preview))),
        // The core undoes only turns of the conversation's own. It still goes back over the others.
        Err(error) if point.inherited && code(&error) == Some("notTurnStart") => Ok(Outlook::ConversationOnly),
        Err(error) => Err(error),
    }
}

/// `thread/undo`, or `thread/rewind` over inherited messages.
pub async fn go_back(client: Arc<Client>, thread: String, back: Back) -> Result<Went, ClientError> {
    match back {
        Back::Undo { position, token, files } => {
            let mode = if files { UndoMode::ConversationAndFiles } else { UndoMode::ConversationOnly };
            let params = json!({ "threadId": thread, "position": position, "previewToken": token, "mode": mode });
            undo(&client, "thread/undo", params, new_op_id()).await
        }
        Back::ConversationOnly { position } => rewind(&client, &thread, &position).await.map(Went::Rewound),
    }
}

/// Goes on with an undo that needs the person, or gives it up: the core knows it by its operation alone.
pub async fn settle_undo(client: Arc<Client>, thread: String, operation: String, go_on: bool) -> Result<Went, ClientError> {
    let method = if go_on { "thread/undo" } else { "thread/undo/abandon" };
    undo(&client, method, json!({ "threadId": thread }), operation).await
}

async fn undo(client: &Client, method: &str, params: Value, operation: String) -> Result<Went, ClientError> {
    let options = CallOptions { op_id: Some(operation.clone()) };
    let answer = client.call_typed(method, &params, options).await?;
    Ok(Went::Undone { operation, answer: Box::new(answer) })
}

/// A new task with the conversation up to the cut, and the message that it was cut ahead of. The core makes it with all that the
/// conversation runs on, and leaves that one as it is.
pub async fn branch_off(client: Arc<Client>, thread: String, cut: Cut) -> Result<(ThreadSummary, Option<Value>), ClientError> {
    let broken = |what: String| ClientError::ProtocolViolation(format!("thread/fork: {what}"));
    let (params, asks_back) = match cut {
        Cut::Before(position) => (json!({ "threadId": thread, "beforePosition": position }), true),
        Cut::Through(position) => (json!({ "threadId": thread, "throughPosition": position }), false),
    };
    let mut answer = client.call_raw("thread/fork", params, CallOptions::default()).await?;
    let prompt = Some(answer["restoredPrompt"].take()).filter(|prompt| asks_back && prompt.is_object());
    // A core that does not know the cut has copied all of the conversation.
    if asks_back && prompt.is_none() {
        return Err(broken("the message did not come back".into()));
    }
    let new = serde_json::from_value(answer["thread"].take()).map_err(|error| broken(error.to_string()))?;
    Ok((new, prompt))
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
            Err(error) if !stale && code(&error) == Some("staleRevision") => stale = true,
            answer => return answer.map_err(NoChange::Call),
        }
    }
}

/// `thread/rewind`: the conversation ends before the message, which comes back with what was attached to it.
async fn rewind(client: &Client, thread: &str, position: &str) -> Result<Value, ClientError> {
    client.call_raw("thread/rewind", json!({ "threadId": thread, "itemId": position }), CallOptions::default()).await
}

/// The prompt that an undo hands back.
pub fn prompt_of(offer: &UndoPromptOffer) -> Value {
    let mut answer = json!(offer);
    answer["content"] = answer["attachments"].take();
    answer
}

/// The code by which the core names a refusal: the closest one it gives.
fn code(error: &ClientError) -> Option<&str> {
    let ClientError::Rpc(body) = error else { return None };
    let data = body.data.as_ref()?;
    let named = [&data["detail"]["reason"], &data["detail"]["cause"], &data["code"], &data["reason"]];
    named.into_iter().find_map(Value::as_str)
}

/// What the person is told: one line, why it is so, and below it what it is about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Told<T = Say> {
    pub line: T,
    /// A few words that stand beside the line.
    pub why: Option<T>,
    pub about: Vec<About<T>>,
}

/// A file or a piece of work, and what is with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct About<T = Say> {
    pub name: T,
    pub tag: Option<T>,
}

impl Told {
    fn because(what: &'static str, why: Option<&'static str>) -> Told {
        Told { line: Say::from(what), why: why.map(Say::from), about: Vec::new() }
    }
}

impl Told<String> {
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
        return Some(CONNECTION_LOST);
    }
    Some(match code(error)? {
        "turnRunning" | "preconditionFailed" => THE_TURN_IS_STILL_RUNNING,
        "undoPending" => ANOTHER_UNDO_IS_RUNNING_REASON,
        "undoNotPending" => IT_ALREADY_ENDED,
        "undoAlreadyCut" => THE_CONVERSATION_WAS_ALREADY_CUT,
        "pendingQueue" => IT_IS_STILL_QUEUED,
        "midTurnSteer" => IT_WAS_SENT_DURING_A_TURN,
        "agentAuthored" => AN_AGENT_WROTE_IT,
        "changedAfterTurn" => A_FILE_CHANGED_AFTER_THIS_TURN,
        "fileMissing" => A_FILE_IS_MISSING,
        "fileAlreadyExists" => A_FILE_ALREADY_EXISTS,
        "conflict" => THE_CHANGES_CONFLICT,
        "notARepo" => NOT_A_GIT_REPOSITORY,
        "rootUnavailable" => THE_PROJECT_FOLDER_IS_UNAVAILABLE,
        "staleRevision" => THE_CARD_WAS_OUT_OF_DATE,
        "alreadyInState" => ALREADY_DONE,
        "notRevertable" => THIS_CHANGE_CANT_BE_REVERTED,
        _ => return None,
    })
}

fn error_text(error: &ClientError) -> Say {
    if let Some(key) = crate::settings::failure::not_written(error) {
        return key.into();
    }
    let ClientError::Rpc(body) = error else { return own(error.to_string()) };
    let data = body.data.as_ref().unwrap_or(&Value::Null);
    let said = |key: &str| data[key].as_str().filter(|text| !text.trim().is_empty());
    let message = said("message").or_else(|| said("expected").filter(|_| data["reason"] == "invalidParams"));
    own(message.unwrap_or("The core refused this and gave no reason."))
}

/// A refusal that no cause above words keeps the core's own sentence, as the other screens show it.
fn refused(what: &'static str, error: &ClientError) -> Told {
    let why = cause(error);
    let own = why.is_none().then(|| About { name: error_text(error), tag: None });
    Told { about: own.into_iter().collect(), ..Told::because(what, why) }
}

/// Why the conversation did not go back.
pub fn no_point() -> Told {
    Told::because(CANT_UNDO_TO_THIS_MESSAGE, None)
}

pub fn undo_refused(error: &ClientError) -> Told {
    let there = !matches!(code(error), Some("pendingQueue" | "midTurnSteer" | "agentAuthored"));
    match code(error) {
        // The message is no longer there, or it is none that a person can go back to.
        Some("itemNotFound" | "notTurnStart" | "notUserPrompt" | "noLiveOccurrence" | "syntheticGitRequest" | "roomRow" | "wake" | "synthetic") => no_point(),
        _ => refused(if there { COULDNT_UNDO } else { CANT_UNDO_TO_THIS_MESSAGE }, error),
    }
}

/// Why an undo that needs the person was not given up.
pub fn cancel_refused(error: &ClientError) -> Told {
    let line = match code(error) {
        Some("undoAlreadyCut") => IT_CANT_BE_CANCELLED_NOW_RETRY_TO,
        Some("undoPending") => IT_CANT_BE_CANCELLED_NOW,
        _ => return refused(COULDNT_CANCEL_THE_UNDO, error),
    };
    Told::because(line, None)
}

/// Why no new task goes on from there.
pub fn branch_refused(error: &ClientError) -> Told {
    refused(COULDNT_CONTINUE_IN_A_NEW_TASK, error)
}

/// The same where the row is one that nothing goes on from.
pub fn no_cut() -> Told {
    Told::because(COULDNT_CONTINUE_IN_A_NEW_TASK, None)
}

/// A file's reason as a few words beside its name.
fn file_tag(reason: UndoFileReason) -> &'static str {
    match reason {
        UndoFileReason::RecordMissing => NO_RECORD,
        UndoFileReason::ReviewUnsealed => RECORD_STILL_BEING_WRITTEN,
        UndoFileReason::ReviewStateUnknown => RECORD_UNREADABLE,
        UndoFileReason::OutsideRoot => OUTSIDE_THE_WORKSPACE,
        UndoFileReason::BinaryOrOversized => BINARY_OR_TOO_LARGE,
        UndoFileReason::ChangedByUser => CHANGED_BY_HAND,
        UndoFileReason::PatchMismatch => CONTENTS_DIFFER,
        UndoFileReason::RenameDestinationExists => EARLIER_NAME_TAKEN,
        UndoFileReason::MissingFingerprint => NO_EARLIER_STATE,
        UndoFileReason::Inherited => EARLIER_SESSION,
        UndoFileReason::RootUnavailable => FOLDER_UNAVAILABLE,
        UndoFileReason::RootMismatch => DIFFERENT_FOLDER,
        UndoFileReason::UnsupportedFilesystem => UNSUPPORTED_FILESYSTEM,
        UndoFileReason::UnsafeReplacement => WOULD_OVERWRITE_OTHER_CONTENT,
        UndoFileReason::InvalidOperation => INVALID_RECORD,
    }
}

/// Between a file's earlier path and the one it has now.
pub const RENAMED: &str = " \u{2192} ";

/// The question before the conversation goes back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked<T = Say> {
    /// The files that were changed since the message.
    pub files: Vec<About<T>>,
    /// What else ends with it: messages that wait and work beside the turns.
    pub ends: Vec<About<T>>,
    /// What to know before choosing.
    pub notes: Vec<T>,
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
            Way::KeepFiles => UNDO_THE_CONVERSATION_ONLY,
            Way::UndoFiles => UNDO_THE_FILES_TOO,
            Way::Only => UNDO_THE_CONVERSATION,
        }
    }
}

/// What to ask of `outlook`, or why there is nothing to ask. `changed`: it was asked before, and the conversation has gone on since.
pub fn question(outlook: &Outlook, changed: bool) -> Result<Asked, Box<Told>> {
    let mut asked = Asked { files: vec![], ends: vec![], notes: vec![], ways: vec![] };
    if changed {
        asked.notes.push(Say::from(THE_CONVERSATION_HAS_CHANGED_IN_THE_MEANTIME));
    }
    let kept = FILES_THAT_WERE_CHANGED_SINCE_THEN_STAY;
    let Outlook::Undo(preview) = outlook else {
        asked.notes.push(Say::from(kept));
        asked.ways = vec![Way::Only];
        return Ok(asked);
    };
    let choice = |mode| preview.choices.iter().find(|choice| choice.mode == mode);
    let conversation = choice(UndoMode::ConversationOnly);
    if !conversation.is_some_and(|choice| choice.available) {
        let why = conversation.and_then(|choice| choice.reasons.iter().find_map(|reason| closed(*reason)));
        return Err(Box::new(Told::because(COULDNT_UNDO, why)));
    }
    let tag = |words: &'static str| Some(Say::from(words));
    asked.files = preview
        .files
        .iter()
        .map(|file| About {
            name: own(file.old_path.as_ref().map_or_else(|| file.path.clone(), |old| format!("{old}{RENAMED}{}", file.path))),
            tag: match file.state {
                UndoFileState::Revertable => None,
                UndoFileState::AlreadyReverted => tag(ALREADY_REVERTED),
                UndoFileState::NotRevertable => tag(file.reason.map_or(CANNOT_BE_REVERTED, file_tag)),
            },
        })
        .collect();
    // A reason of a whole turn: the core repeats a file's own on its turn.
    for (at, turn) in preview.turns.iter().enumerate() {
        if let Some(reason) = turn.reason.filter(|reason| turn.files.iter().all(|file| file.reason != Some(*reason))) {
            let number = turn.ordinal.unwrap_or(at as u32 + 1).to_string();
            let name = turn.label.clone().map(own).unwrap_or_else(|| Say::from(TURN_NUMBER).with("number", number));
            asked.files.push(About { name, tag: tag(file_tag(reason)) });
        }
    }
    // What stays stands first: a long list is cut off at its end.
    asked.files.sort_by_key(|file| file.tag.is_none());
    let work = &preview.stopped_work;
    let stopped = work.running_turn.iter().map(|_| Say::from(RUNNING_TURN));
    let stopped = stopped.chain(work.agent_tasks.iter().chain(&work.shell_jobs).map(|it| own(if it.label.is_empty() { &it.id } else { &it.label })));
    let waiting = preview.discarded_queued_messages.texts.iter().map(|text| About { name: own(text), tag: tag(QUEUED) });
    asked.ends = waiting.chain(stopped.map(|name| About { name, tag: tag(WILL_BE_STOPPED) })).collect();

    if choice(UndoMode::ConversationAndFiles).is_some_and(|choice| choice.available) {
        asked.ways = vec![Way::KeepFiles, Way::UndoFiles];
        if asked.files.iter().any(|file| file.tag.is_some()) {
            asked.notes.push(Say::from(FILES_WITH_A_REASON_BESIDE_THEM_STAY));
        }
        asked.notes.push(Say::from(WHAT_COMMANDS_DID_OUTSIDE_THE_PROJECT_FOLDER));
    } else {
        asked.ways = vec![Way::Only];
        if !asked.files.is_empty() {
            asked.notes.push(Say::from(kept));
        }
    }
    if !preview.not_covered_scopes.is_empty() {
        asked.notes.push(Say::from(SHARED_FOLDER));
    }
    Ok(asked)
}

const SHARED_FOLDER: &str = COMMAND_CHANGES_IN_A_FOLDER_SHARED_WITH;

fn closed(reason: UndoChoiceReason) -> Option<&'static str> {
    Some(match reason {
        UndoChoiceReason::ReviewUnsealed => RECORD_STILL_BEING_WRITTEN,
        UndoChoiceReason::PendingUndo => ANOTHER_UNDO_IS_RUNNING,
        UndoChoiceReason::StorageIndeterminate => FILE_STATE_UNKNOWN,
        UndoChoiceReason::UnsupportedFilesystem => UNSUPPORTED_FILESYSTEM,
        UndoChoiceReason::Unsupported => NOT_SUPPORTED,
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
pub enum Left<T = Say> {
    /// It stands still until the person tells it to go on or gives it up.
    Stuck(Told<T>),
    /// It is over.
    Over(Told<T>),
}

/// What an undo that the core keeps says beyond that it was done.
pub fn kept(undo: &PendingUndoState) -> Option<Left> {
    match &undo.receipt {
        Some(answer) => left(answer),
        None if goes_on(undo) => None,
        None => Some(Left::Stuck(Told::because(COULDNT_FINISH_THE_UNDO, None))),
    }
}

/// What the answer of an undo says beyond that it was done; `None` when that is all.
pub fn left(answer: &ThreadUndoResponse) -> Option<Left> {
    match &answer.outcome {
        UndoOutcome::ScopeChanged => None,
        UndoOutcome::Committed => {
            let mut about = files_left(&answer.unreverted_paths, &answer.unreverted_refusals);
            if !answer.not_covered_scopes.is_empty() {
                about.push(About { name: Say::from(SHARED_FOLDER), tag: None });
            }
            let why = match () {
                _ if answer.files_state_unknown => Some(FILE_STATE_COULD_NOT_BE_VERIFIED),
                _ if !answer.unreverted_paths.is_empty() => Some(SOME_FILES_WERE_LEFT_AS_THEY_ARE),
                _ if about.is_empty() => return None,
                _ => None,
            };
            Some(Left::Over(Told { about, ..Told::because(CONVERSATION_UNDONE, why) }))
        }
        UndoOutcome::Abandoned { reason, paths, refusals, .. } => {
            let about = files_left(paths, refusals);
            let told = match reason {
                UndoAbandonReason::UserAbandoned if about.is_empty() => return None,
                UndoAbandonReason::UserAbandoned => Told::because(UNDO_CANCELLED, Some(SOME_FILES_WERE_LEFT_AS_THEY_ARE)),
                reason => Told::because(COULDNT_UNDO, Some(abandoned(*reason))),
            };
            Some(Left::Over(Told { about, ..told }))
        }
        UndoOutcome::NeedsAttention { reason, paths, refusals, jobs, .. } => {
            let mut about = files_left(paths, refusals);
            about.extend(jobs.iter().map(|job| About { name: own(if job.label.is_empty() { &job.id } else { &job.label }), tag: None }));
            Some(Left::Stuck(Told { about, ..Told::because(COULDNT_FINISH_THE_UNDO, attention(*reason)) }))
        }
    }
}

/// The files that stayed as they are, each with why when the core says so.
fn files_left(paths: &[String], refusals: &[UndoRefusal]) -> Vec<About> {
    let refused = refusals.iter().flat_map(|refusal| refusal.paths.iter().map(|path| (path, refusal.reason)));
    let mut files: Vec<About> = refused.map(|(path, reason)| About { name: own(path), tag: Some(Say::from(file_tag(reason))) }).collect();
    let bare = paths.iter().filter(|path| refusals.iter().all(|refusal| !refusal.paths.contains(path)));
    files.extend(bare.map(|path| About { name: own(path), tag: None }));
    files
}

fn abandoned(reason: UndoAbandonReason) -> &'static str {
    match reason {
        UndoAbandonReason::UserAbandoned => UNDO_CANCELLED,
        UndoAbandonReason::InterruptedBeforeApply => INTERRUPTED_BEFORE_IT_WAS_APPLIED,
        UndoAbandonReason::InterruptedRolledBack => INTERRUPTED_FILES_PUT_BACK,
        UndoAbandonReason::NoFileChanges => NO_FILES_CHANGED,
        UndoAbandonReason::NoRevertableFiles => NO_FILE_CAN_BE_REVERTED,
        UndoAbandonReason::FileChanged => A_FILE_CHANGED_IN_THE_MEANTIME,
        UndoAbandonReason::UnsafeReplacement => A_FILE_WOULD_OVERWRITE_OTHER_CONTENT,
        UndoAbandonReason::UnsupportedFilesystem => THIS_FILESYSTEM_DOESNT_SUPPORT_SAFE_FILE_RESTORE,
        UndoAbandonReason::FilesNotRevertable => SOME_FILES_CANT_BE_REVERTED,
    }
}

fn attention(reason: UndoAttentionReason) -> Option<&'static str> {
    Some(match reason {
        UndoAttentionReason::BackgroundWorkNotStopped => BACKGROUND_WORK_DIDNT_STOP,
        UndoAttentionReason::FileConflict => A_FILE_CONFLICTS,
        UndoAttentionReason::UnsafeReplacement => A_FILE_WOULD_OVERWRITE_OTHER_CONTENT,
        UndoAttentionReason::UnsupportedFilesystem => THIS_FILESYSTEM_DOESNT_SUPPORT_SAFE_FILE_RESTORE,
        UndoAttentionReason::FilesNotRevertable => SOME_FILES_CANT_BE_REVERTED,
        UndoAttentionReason::RollbackConflict => FILES_COULDNT_BE_PUT_BACK,
        UndoAttentionReason::UnexpectedFileState => A_FILE_IS_NOT_AS_EXPECTED,
        UndoAttentionReason::RootChanged => THE_PROJECT_FOLDER_CHANGED,
        UndoAttentionReason::ManifestMissing => ITS_RECORD_IS_MISSING,
        UndoAttentionReason::ManifestCorrupt => ITS_RECORD_IS_DAMAGED,
        UndoAttentionReason::OperationalError => return None,
    })
}

/// What to say once a turn's files were to be taken back, or brought `again`; `None` when all of them were, which the card shows.
pub fn turn_told(again: bool, answer: &Result<TurnFiles, NoChange>) -> Option<Told> {
    let couldnt = if again { COULDNT_REAPPLY } else { COULDNT_UNDO };
    let files = match answer {
        Ok(files) => files,
        Err(NoChange::Unfinished) => return Some(Told::because(couldnt, Some(RECORD_STILL_BEING_WRITTEN))),
        Err(NoChange::Gone) => return Some(Told::because(THIS_TURNS_CHANGE_RECORD_IS_NO_LONGER, None)),
        Err(NoChange::Fixed) => return Some(Told::because(couldnt, Some(THIS_CHANGE_CANT_BE_REVERTED))),
        Err(why @ NoChange::Call(error)) => {
            let mut told = refused(couldnt, error);
            // Nothing was done then, and the file is why.
            if let Some(path) = why.path() {
                told.about = vec![About { name: own(path), tag: None }];
            }
            return Some(told);
        }
    };
    let result = files.undo_result.as_ref().filter(|result| result.status != "complete")?;
    let left = |outcome: &FileOutcome| {
        let why = outcome.excluded_reason.as_deref().and_then(excluded).or_else(|| left_alone(&outcome.status, again))?;
        Some(About { name: own(&outcome.path), tag: Some(Say::from(why)) })
    };
    let mut about: Vec<About> = result.outcomes.iter().filter_map(left).collect();
    let count = about.len() as i64;
    let counted = |key: &'static str| Say::from(key).with("count", count);
    let some = result.status == "partial";
    let line = match (some, again, count) {
        (true, false, 0) => Say::from(PARTLY_UNDONE),
        (true, true, 0) => Say::from(PARTLY_REAPPLIED),
        (true, false, _) => counted(PARTLY_UNDONE_AND_COUNT_FILES_WERE_LEFT),
        (true, true, _) => counted(PARTLY_REAPPLIED_AND_COUNT_FILES_WERE_LEFT),
        (false, false, 0) => Say::from(NOTHING_UNDONE),
        (false, true, 0) => Say::from(NOTHING_REAPPLIED),
        (false, false, _) => counted(NOTHING_WAS_UNDONE_AND_COUNT_FILES_WERE),
        (false, true, _) => counted(NOTHING_WAS_REAPPLIED_AND_COUNT_FILES_WERE),
    };
    if result.not_covered_scopes.iter().any(|scope| scope == "shared_folder_command_changes") {
        about.push(About { name: Say::from(SHARED_FOLDER), tag: None });
    }
    Some(Told { line, why: None, about })
}

fn left_alone(status: &str, again: bool) -> Option<&'static str> {
    Some(match status {
        "left_untouched_changed_after_turn" if again => CHANGED_AFTER_THE_UNDO,
        "left_untouched_changed_after_turn" => CHANGED_AFTER_THIS_TURN,
        "left_untouched_conflict" => CONFLICTS_WITH_A_LATER_CHANGE,
        "left_untouched_over_budget" => TOO_LARGE_TO_KEEP_FOR_UNDO,
        "not_captured" => NOT_CAPTURED,
        _ => return None,
    })
}

fn excluded(reason: &str) -> Option<&'static str> {
    Some(match reason {
        "over_size_limit" => OVER_THE_2_MIB_FILE_LIMIT,
        "ignored_rule_changed" => IGNORE_RULES_CHANGED_DURING_THE_TURN,
        "unreadable" => UNREADABLE_AT_THE_TIME,
        "scan_failed" => THE_SCAN_FAILED,
        "capture_interrupted" => INTERRUPTED,
        "budget_exceeded" => OVER_THE_UNDO_STORAGE_LIMIT,
        "unsafe_path" => UNSAFE_PATH_OR_NESTED_REPOSITORY,
        "non_regular_file" => NOT_A_REGULAR_FILE,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RowMeta;

    fn said(line: &'static str, why: Option<&'static str>) -> Told {
        Told { line: line.into(), why: why.map(Into::into), about: Vec::new() }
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
        about.iter().map(|it| (it.name.text.as_str(), it.tag.as_ref().map(|tag| tag.text.as_str()))).collect()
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
                skills: Vec::new(),
            }
        };
        let at = |inherited| Some(Point { position: "h".into(), inherited });
        assert_eq!(point(&row(json!({ "typed": true }), Some("h"), Some("t"))), at(false));
        assert_eq!(point(&row(json!({}), Some("h"), None)), at(true), "a copy's messages have no turn");
        assert_eq!(point(&row(json!({}), None, Some("t"))), None, "it still waits");
        for other in [
            json!({ "steered": true }),
            json!({ "source": "steering" }),
            json!({ "sender": "lead" }),
            json!({ "fromAgent": "bot" }),
            json!({ "fromSession": "sess_other" }),
        ] {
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
    fn a_new_task_goes_on_from_a_message_or_from_the_last_reply_of_a_turn() {
        let row = |value: Value| Arc::new(Row::read(&value).unwrap());
        let meta = |turn: &str, position: Option<&str>| json!({ "turnId": turn, "ext": { "historyPosition": position } });
        let ask = |turn: &str, position: &str| {
            row(json!({ "type": "userMessage", "id": position, "content": [], "displayText": "go", "countsForPromptHistory": true,
                "meta": meta(turn, Some(position)) }))
        };
        let say =
            |turn: &str, text: &str, position: Option<&str>| row(json!({ "type": "agentMessage", "id": text, "text": text, "meta": meta(turn, position) }));
        let end = |turn: &str| row(json!({ "type": "turnEnd", "id": turn, "status": "done", "elapsedMs": 1, "meta": meta(turn, Some("end")) }));
        let through = |position: &str| Some(Cut::Through(position.into()));

        let rows = [
            ask("a", "p1"),
            say("a", "first", Some("r1")),
            say("a", "last", Some("r2")),
            say("a", " ", Some("blank")),
            end("a"),
            say("lost", "cut off", Some("r3")),
            say("b", "of its own", Some("r4")),
            end("b"),
        ];
        assert_eq!(cut(&rows, 0), Some(Cut::Before("p1".into())));
        assert_eq!(cut(&rows, 2), None, "a turn is gone on from at its end");
        assert_eq!(cut(&rows, 4), through("r2"), "the last one that says something");
        assert_eq!(cut(&rows, 7), through("r4"));
        assert_eq!(cut(&[rows[4].clone(), rows[5].clone(), end("b")], 2), None, "what a turn before it left is not its reply");
        assert_eq!(cut(&[say("a", "saved", Some("r1")), say("a", "unsaved", None), end("a")], 2), None);
        assert_eq!(cut(&[ask("a", "p1"), end("a")], 1), None, "nothing was replied");
    }

    #[test]
    fn the_question_offers_the_files_only_when_the_core_can_take_them_back() {
        let files = json!([
            { "path": "a.rs", "state": "revertable" },
            { "path": "b.rs", "state": "notRevertable", "reason": "changedByUser", "forceRestorable": true }
        ]);
        let both = question(&preview(files.clone(), true), false).unwrap();
        assert_eq!(both.ways, [Way::KeepFiles, Way::UndoFiles]);
        assert_eq!(lines(&both.files), [("b.rs", Some("Changed by hand")), ("a.rs", None)], "what stays stands first");
        assert_eq!(lines(&both.ends), [("cargo watch", Some("Will be stopped"))]);
        assert_eq!(both.notes[0].text, "Files with a reason beside them stay as they are.");

        let kept = question(&preview(files, false), false).unwrap();
        assert_eq!((kept.ways, kept.notes), (vec![Way::Only], vec!["Files that were changed since then stay as they are.".into()]));
        let talk = question(&preview(json!([]), false), false).unwrap();
        assert!(talk.ways == [Way::Only] && talk.files.is_empty() && talk.notes.is_empty(), "a turn that only talked");
        assert_eq!(question(&preview(json!([]), false), true).unwrap().notes.len(), 1, "it says why it asks again");
        assert_eq!(question(&Outlook::ConversationOnly, false).unwrap().ways, [Way::Only]);
    }

    #[test]
    fn a_conversation_that_cannot_go_back_says_why() {
        let Outlook::Undo(mut closed) = preview(json!([]), false) else { unreachable!() };
        closed.choices[0] = serde_json::from_value(json!({ "mode": "conversationOnly", "available": false, "reasons": ["pendingUndo"] })).unwrap();
        assert_eq!(*question(&Outlook::Undo(closed), false).unwrap_err(), said("Couldn’t undo", Some("Another undo is running")));

        let ineligible = |reason: &str| {
            let detail = json!({ "type": "undoIneligible", "reason": reason });
            undo_refused(&rpc(json!({ "reason": "domainError", "domain": "session", "code": "x", "message": "raw", "detail": detail })))
        };
        assert_eq!(ineligible("midTurnSteer"), said("Can’t undo to this message", Some("it was sent during a turn")));
        assert_eq!(ineligible("notTurnStart"), said("Can’t undo to this message", None));
        let running = rpc(json!({ "reason": "preconditionFailed", "expected": "idle", "actual": "running" }));
        assert_eq!(undo_refused(&running), said("Couldn’t undo", Some("the turn is still running")));
        assert_eq!(undo_refused(&ClientError::ConnectionLost), said("Couldn’t undo", Some("connection lost")));
        let unknown = undo_refused(&rpc(json!({ "reason": "domainError", "domain": "session", "message": "The disk is full." })));
        assert_eq!(unknown.about[0].name, own("The disk is full."));
    }

    #[test]
    fn an_undo_tells_what_it_left_and_is_silent_when_it_left_nothing() {
        let answer = |value: Value| -> ThreadUndoResponse {
            let mut whole = json!({ "removedTurns": 1, "removedMessages": 2 });
            whole.as_object_mut().unwrap().extend(value.as_object().unwrap().clone());
            serde_json::from_value(whole).unwrap()
        };
        assert_eq!(left(&answer(json!({ "outcome": { "kind": "committed" }, "revertedFiles": 2 }))), None);
        let refusals = json!([{ "reason": "changedByUser", "paths": ["two.txt"], "detail": "file on disk was modified after this turn" }]);
        let some = answer(json!({ "outcome": { "kind": "committed" }, "unrevertedPaths": ["two.txt", "three.txt"], "unrevertedRefusals": refusals }));
        let Some(Left::Over(told)) = left(&some) else { panic!("{some:?}") };
        assert_eq!(
            (told.line.text.as_str(), told.why.as_ref().map(|why| why.text.as_str())),
            ("Conversation undone", Some("some files were left as they are"))
        );
        assert!(told.about.iter().all(|file| file.name.own));
        assert_eq!(lines(&told.about), [("two.txt", Some("Changed by hand")), ("three.txt", None)]);

        assert_eq!(left(&answer(json!({ "outcome": { "kind": "abandoned", "reason": "userAbandoned" } }))), None, "the person asked for that");
        let none = left(&answer(json!({ "outcome": { "kind": "abandoned", "reason": "noRevertableFiles" } })));
        assert_eq!(none, Some(Left::Over(said("Couldn’t undo", Some("no file can be reverted")))));
        let jobs = json!([{ "id": "j1", "label": "cargo watch" }]);
        let stuck = answer(json!({ "outcome": { "kind": "needsAttention", "reason": "backgroundWorkNotStopped", "jobs": jobs, "detail": "job j1" } }));
        let Some(Left::Stuck(told)) = left(&stuck) else { panic!("{stuck:?}") };
        assert_eq!(told.why.unwrap().text, "background work didn’t stop");
        assert_eq!(told.about[0].name, own("cargo watch"));

        let state = |phase: &str| -> PendingUndoState {
            serde_json::from_value(json!({ "opId": "o", "position": "p", "mode": "conversationOnly", "phase": phase })).unwrap()
        };
        let (going, waiting) = (state("stopping"), state("needsAttention"));
        assert!(goes_on(&going) && unfinished(&going) && kept(&going).is_none());
        assert!(!goes_on(&waiting) && unfinished(&waiting) && matches!(kept(&waiting), Some(Left::Stuck(_))), "it can be told to go on");
    }

    #[test]
    fn a_turns_files_that_stayed_are_named_with_why() {
        let done = |status: &str, outcomes: Value| {
            let answer =
                json!({ "status": "ready", "revision": 2, "undoResult": { "status": status, "outcomes": outcomes, "notCoveredScopes": ["ignored_files"] } });
            Ok(serde_json::from_value::<TurnFiles>(answer).unwrap())
        };
        assert_eq!(turn_told(false, &done("complete", json!([{ "path": "a", "status": "restored_in_place" }]))), None);
        let some = json!([
            { "path": "a.rs", "status": "restored_in_place", "detail": "exact working-file bytes" },
            { "path": "b.rs", "status": "left_untouched_changed_after_turn", "detail": "changed after this turn" },
            { "path": "c.bin", "status": "not_captured", "excludedReason": "over_size_limit" },
        ]);
        let told = turn_told(false, &done("partial", some.clone())).unwrap();
        assert_eq!(told.line.text, "Partly undone, and {{count}} files were left as they are");
        assert_eq!(lines(&told.about), [("b.rs", Some("changed after this turn")), ("c.bin", Some("over the 2 MiB file limit"))]);
        assert_eq!(told.line.given, [("count".into(), "2".into())]);
        let again = turn_told(true, &done("unchanged", json!([some[1]]))).unwrap();
        assert_eq!(
            (again.line.text.as_str(), lines(&again.about)),
            ("Nothing was reapplied, and {{count}} files were left as they are", vec![("b.rs", Some("changed after the undo"))])
        );

        let refused = turn_told(false, &Err(NoChange::Call(turn_refusal("changedAfterTurn", Some("one.txt"))))).unwrap();
        assert_eq!(refused.why.unwrap().text, "a file changed after this turn", "and not what git printed");
        assert_eq!(turn_told(true, &Err(NoChange::Gone)).unwrap().line.text, "This turn’s change record is no longer kept.");
    }
}
