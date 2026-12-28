//! The message the phone knows by its row id, and what comes back to its field.

use base64::{Engine, engine::general_purpose::STANDARD};
use coy_presentation::prompt;
use coy_presentation::rewind::{self, Asked, Back, Left, Point, Told, Went};
use mixdog_app_protocol::v2::thread::{PendingUndoState, UndoOutcome};
use mixdog_app_server_client::{ClientError, engine::new_op_id};
use serde_json::Value;

use super::{Connection, ModelChoice, OpenTask, Place};
use crate::{PhoneError, Session};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoingBack {
    /// One choice per way, in the same order.
    Ask {
        asked: Asked,
        choices: Vec<Back>,
    },
    Refused(Told),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WentBack {
    pub prompt: Option<Returned>,
    pub left: Option<Left>,
    /// Only an undo that needs the person can be settled.
    pub operation: Option<String>,
    /// Nothing was undone. Ask again with this preview, not the old one.
    pub changed: Option<GoingBack>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Undo {
    pub operation: String,
    pub goes_on: bool,
    pub unfinished: bool,
    pub kept: Option<Left>,
}

impl Undo {
    pub(super) fn of(state: &PendingUndoState) -> Option<Self> {
        let unfinished = rewind::unfinished(state);
        let kept = rewind::kept(state);
        (unfinished || kept.is_some()).then(|| Self { operation: state.op_id.0.clone(), goes_on: rewind::goes_on(state), unfinished, kept })
    }
}

impl Connection {
    fn point(&self, session: &str, message: &str) -> Option<Point> {
        rewind::point(self.inner.model.row(session, message)?.as_ref())
    }

    /// What going back to a message of the person would take along.
    pub async fn outlook(&self, session: &str, message: &str) -> Result<GoingBack, PhoneError> {
        let Some(point) = self.point(session, message) else { return Ok(GoingBack::Refused(rewind::no_point())) };
        self.look(session, point, false).await
    }

    async fn look(&self, session: &str, point: Point, changed: bool) -> Result<GoingBack, PhoneError> {
        let client = self.inner.client().await?;
        let outlook = match rewind::outlook(client, session.into(), point.clone()).await {
            Ok(outlook) => outlook,
            Err(error @ ClientError::Rpc(_)) => return Ok(GoingBack::Refused(rewind::undo_refused(&error))),
            Err(error) => return Err(error.into()),
        };
        Ok(match rewind::question(&outlook, changed) {
            Ok(asked) => {
                let choices = asked.ways.iter().map(|way| outlook.back(&point, *way)).collect();
                GoingBack::Ask { asked, choices }
            }
            Err(told) => GoingBack::Refused(*told),
        })
    }

    /// Goes back to it. The text of the message comes back for the field.
    pub async fn go_back(&self, session: &str, back: &Back) -> Result<WentBack, PhoneError> {
        let client = self.inner.client().await?;
        let answer = rewind::go_back(client, session.into(), back.clone()).await;
        if let (Ok(Went::Undone { answer, .. }), Back::Undo { position, .. }) = (&answer, back)
            && answer.outcome == UndoOutcome::ScopeChanged
        {
            let point = Point { position: position.clone(), inherited: false };
            let changed = Some(self.look(session, point, true).await?);
            return Ok(WentBack { changed, ..Default::default() });
        }
        went(answer, false)
    }

    /// Goes on with an undo that needs the person, or gives it up.
    pub async fn settle_undo(&self, session: &str, operation: &str, go_on: bool) -> Result<WentBack, PhoneError> {
        let client = self.inner.client().await?;
        went(rewind::settle_undo(client, session.into(), operation.into(), go_on).await, !go_on)
    }
}

fn went(answer: Result<Went, ClientError>, cancel: bool) -> Result<WentBack, PhoneError> {
    let mut result = WentBack::default();
    match answer {
        Ok(Went::Rewound(value)) => result.prompt = Some(Returned::read(&value)),
        Ok(Went::Undone { operation, answer }) => {
            result.prompt = answer.restored_prompt.as_ref().map(|offer| Returned::read(&rewind::prompt_of(offer)));
            result.left = rewind::left(&answer);
            if matches!(result.left, Some(Left::Stuck(_))) {
                result.operation = Some(operation);
            }
        }
        Err(error @ ClientError::Rpc(_)) => {
            let told = if cancel { rewind::cancel_refused(&error) } else { rewind::undo_refused(&error) };
            result.left = Some(Left::Over(told));
        }
        Err(error) => return Err(error.into()),
    }
    Ok(result)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Returned {
    pub text: String,
    pub attachments: Vec<ReturnedFile>,
    pub lost: bool,
}

/// The app may put the bytes in its private folder for `send`. A path on the computer is never a path on the phone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReturnedFile {
    pub name: String,
    pub mime: String,
    /// None for a file that the phone cannot send again.
    pub bytes: Option<Vec<u8>>,
}

fn ordered(table: &Value) -> Vec<&Value> {
    let mut entries: Vec<_> = table.as_object().into_iter().flat_map(|table| table.values()).collect();
    entries.sort_by_key(|entry| (entry["order"].as_u64(), entry["id"].as_u64()));
    entries
}

impl Returned {
    fn read(answer: &Value) -> Self {
        let decode = |value: &Value| value.as_str().and_then(|data| STANDARD.decode(data).ok());
        let pictures = ordered(&answer["pastedImages"]).into_iter().map(|entry| {
            let bytes = decode(&entry["content"]);
            let mime = bytes.as_deref().and_then(prompt::picture_mime).or_else(|| entry["mediaType"].as_str());
            ReturnedFile::new(entry, "image", mime, bytes)
        });
        let documents = answer["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|part| part["type"] == "file")
            .map(|part| ReturnedFile::new(part, "file", part["mimeType"].as_str(), decode(&part["data"])));
        let texts = ordered(&answer["pastedTexts"]).into_iter().map(|entry| {
            let bytes = entry["text"].as_str().map(|text| text.as_bytes().to_vec());
            ReturnedFile::new(entry, "paste.txt", Some(entry["mimeType"].as_str().unwrap_or("text/plain")), bytes)
        });
        let attachments: Vec<_> = pictures.chain(documents).chain(texts).collect();
        let lost = answer["notice"].is_string() || attachments.iter().any(|file| file.bytes.is_none());
        let text = answer["text"].as_str().unwrap_or_default();
        let text = if attachments.is_empty() && !lost { text.to_owned() } else { prompt::returned_text(text, &answer["pastedTexts"]) };
        Self { text, attachments, lost }
    }
}

impl ReturnedFile {
    fn new(entry: &Value, fallback: &str, mime: Option<&str>, bytes: Option<Vec<u8>>) -> Self {
        let name = entry["filename"].as_str().unwrap_or(fallback).to_owned();
        let mime = mime.unwrap_or_default().to_owned();
        let bytes = bytes.filter(|bytes| prompt::can_send(&name, &mime, bytes));
        Self { name, mime, bytes }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Branch {
    Opened { session: Session, prompt: Returned },
    Refused(Told),
}

impl Connection {
    /// Go on in a new conversation. Only the copy goes back to the message.
    pub async fn branch_off(&self, session: &str, message: &str) -> Result<Branch, PhoneError> {
        let Some(point) = self.point(session, message) else { return Ok(Branch::Refused(rewind::no_point())) };
        let folder = Place::Session(session.into()).project(&self.inner).await?;
        let model =
            self.inner.model.route(session).and_then(|route| Some(ModelChoice { provider: route.provider?, model: route.model?, effort: route.effort }));
        let task = OpenTask { name: new_op_id(), folder, model, ultracode: self.inner.model.ultracode(session) };
        let client = self.inner.client().await?;
        let start = Self::start_thread(&client, task, None);
        let mut cleanup = None;
        let result = rewind::branch_off(client.clone(), session.into(), point.position, start, |error| cleanup = Some(error)).await;
        if let Some(error) = cleanup {
            return Err(error.into());
        }
        match result {
            Ok((summary, value)) => Ok(Branch::Opened { session: self.list_task(summary), prompt: Returned::read(&value) }),
            Err(why @ (rewind::NoBranch::Compacted | rewind::NoBranch::Call(ClientError::Rpc(_)))) => Ok(Branch::Refused(rewind::branch_refused(&why))),
            Err(rewind::NoBranch::Call(error)) => Err(error.into()),
        }
    }
}
