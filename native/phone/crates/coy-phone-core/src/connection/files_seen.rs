//! Files named in an answer. The host checks the project and the open file on every read.

pub(super) mod paths;
mod picture;

use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::time::Duration;

use base64::{Engine, engine::general_purpose::STANDARD};
use mixdog_app_protocol::error::METHOD_NOT_FOUND;
use mixdog_app_server_client::{CallOptions, ClientError, ConnectionStatus, Json, ProtocolClient};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;
use tokio::sync::watch;
use tokio::time::timeout;

use super::{Connection, Place, lock};
use crate::{LinkState, PhoneError};
use SeenFailure::*;

const PATIENCE: Duration = Duration::from_secs(20);
const OFFICE: Duration = Duration::from_secs(120);
const WINDOW: u32 = 200_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SeenFailure {
    OldComputer,
    Gone,
    NotAFile,
    Outside,
    Denied,
    TooLarge,
    NoOffice,
    Password { wrong: bool },
    Locked,
    Damaged(String),
    Away,
    Failed,
}

impl From<PhoneError> for SeenFailure {
    fn from(error: PhoneError) -> Self {
        match error {
            PhoneError::Lost | PhoneError::Closed => Away,
            PhoneError::Refused { code, message } => refusal(code.as_deref(), &message, false),
            _ => Failed,
        }
    }
}

fn refusal(code: Option<&str>, message: &str, document: bool) -> SeenFailure {
    match code {
        Some("methodNotFound") => OldComputer,
        // The host hides a secret file with the same ENOENT as a missing one.
        Some("ENOENT" | "ENOTDIR" | "notFound" | "pathMissing" | "notADirectory") => Gone,
        Some("EISDIR" | "notAFile" | "NOT_A_FILE") => NotAFile,
        None if message == "The preview target is not a file." => NotAFile,
        Some("PROJECT_UNAVAILABLE" | "PATH_OUTSIDE_PROJECT" | "MIXDOG_LOCAL_ACCESS_DENIED" | "permissionDenied") => Outside,
        None if matches!(message, "Path is outside the project." | "Path resolves outside the project.") => Outside,
        None if message == "This file is too large to preview remotely." => TooLarge,
        Some("EPERM" | "EACCES") => Denied,
        Some("tooLarge") => TooLarge,
        Some("OFFICE_PREVIEW_UNAVAILABLE") => NoOffice,
        Some("OFFICE_PREVIEW_PASSWORD_PROTECTED") => Password { wrong: false },
        Some("OFFICE_PREVIEW_WRONG_PASSWORD") => Password { wrong: true },
        Some("OFFICE_PREVIEW_PASSWORD_UNSUPPORTED" | "OFFICE_PREVIEW_PASSWORD_NEEDS_OFFICE") => Locked,
        Some("FAILED") if message == "No password given" => Locked,
        Some("FAILED" | "OFFICE_PREVIEW_PASSWORD_CORRUPT") if document => Damaged(message.to_owned()),
        _ => Failed,
    }
}

fn failure(error: ClientError, protected: bool) -> SeenFailure {
    match error {
        ClientError::Rpc(body) if body.code == METHOD_NOT_FOUND => OldComputer,
        ClientError::Rpc(body) => {
            let data = body.data.unwrap_or_default();
            let code = match data["reason"].as_str() {
                Some("domainError") => data["code"].as_str(),
                other => other,
            };
            let message = data["message"].as_str().unwrap_or_default();
            // Do not pass on any of the program's words about a password-bearing call.
            match refusal(code, message, data["domain"] == "document") {
                Damaged(_) if protected => Damaged(String::new()),
                other => other,
            }
        }
        ClientError::UnknownMethod(_) => OldComputer,
        ClientError::ConnectionLost | ClientError::ClientClosed | ClientError::StaleAttachment | ClientError::VersionRefused { .. } => Away,
        _ => Failed,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeenKind {
    Text,
    Markdown,
    Picture,
    Document,
    Other,
}

/// A file of the computer, found from an answer in one session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenFile {
    pub root: String,
    pub rel: String,
    pub path: String,
    pub name: String,
    pub folder: String,
    pub kind: SeenKind,
    pub size: u64,
    /// Modification time in milliseconds since the Unix epoch.
    pub changed: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenText {
    pub text: String,
    pub next: Option<u32>,
    pub is_binary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenPicture {
    pub bytes: Vec<u8>,
    /// The original dimensions, even when the computer made a smaller picture.
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenPage {
    pub count: u32,
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
    pub revision: String,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Stat {
    size: u64,
    mtime_ms: f64,
    directory: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Text {
    content: String,
    binary: bool,
    too_large: bool,
    next_char: Option<u32>,
    read_id: Option<String>,
}

/// The host holds up to sixteen reads per connection. Only the id travels back, not another copy of the text.
#[derive(Default)]
pub(super) struct Reads(VecDeque<(SeenFile, String)>);

impl Reads {
    fn remember(&mut self, file: &SeenFile, id: Option<String>) {
        self.0.retain(|(known, _)| known != file);
        if let Some(id) = id {
            self.0.push_front((file.clone(), id));
            self.0.truncate(16);
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pages {
    page_count: u32,
    mtime_ms: f64,
    size: u64,
    pages: Vec<Page>,
}

#[derive(Deserialize)]
struct Page {
    page: u32,
    width: u32,
    height: u32,
    base64: String,
}

impl Connection {
    async fn seen_call<T: DeserializeOwned>(&self, method: &str, params: Json) -> Result<T, SeenFailure> {
        let client = self.inner.client.borrow().clone().ok_or(Away)?;
        if !matches!(client.status(), ConnectionStatus::Ready { .. }) {
            return Err(Away);
        }
        let protected = params.pointer("/options/password").is_some();
        let wait = if method == "document/previewPages" { OFFICE } else { PATIENCE };
        let call = client.call_raw(method, params, CallOptions::default());
        let value = timeout(wait, call).await.map_err(|_| Failed)?.map_err(|error| failure(error, protected))?;
        serde_json::from_value(value).map_err(|_| Failed)
    }

    pub async fn find_file(&self, session: &str, path: &str) -> Result<SeenFile, SeenFailure> {
        if !matches!(self.link(), LinkState::Online(_)) {
            return Err(Away);
        }
        let place = Place::Session(session.to_owned());
        let (root, mut rel) = timeout(PATIENCE, self.locate(&place, path)).await.map_err(|_| Away)??;
        let stat = async |rel: &str| self.seen_call::<Stat>("projectFs/stat", json!({"root": root, "rel": rel})).await;
        let mut found = stat(&rel).await;
        if found == Err(Gone)
            && let Some(below) = paths::below_repository(&root, &rel)
        {
            rel = below.to_owned();
            found = stat(&rel).await;
        }
        let stat = found?;
        if stat.directory {
            return Err(NotAFile);
        }
        Ok(paths::file(root, rel, stat))
    }

    /// `from` counts Unicode code points, not bytes or UTF-16 units.
    pub async fn file_text(&self, file: &SeenFile, from: u32) -> Result<SeenText, SeenFailure> {
        if !matches!(self.link(), LinkState::Online(_)) {
            return Err(Away);
        }
        let mut params = json!({"root": file.root, "rel": file.rel, "authorized": true, "fromChar": from, "maxChars": WINDOW});
        if from != 0 {
            // Without the id the core would start at zero, even with fromChar. Never silently splice two revisions.
            let reads = lock(&self.reads);
            let (_, id) = reads.0.iter().find(|(known, _)| known == file).ok_or(Failed)?;
            params["readId"] = json!(id);
        }
        let text: Text = self.seen_call("projectFs/readText", params).await?;
        if text.too_large {
            return Err(TooLarge);
        }
        if text.next_char.is_some() != text.read_id.is_some()
            || text.next_char.is_some_and(|next| next <= from || (next - from) as usize != text.content.chars().count())
        {
            return Err(Failed);
        }
        lock(&self.reads).remember(file, text.read_id);
        Ok(SeenText { text: text.content, next: text.next_char, is_binary: text.binary })
    }

    /// The app counts pages from zero, the renderer from one.
    pub async fn file_page(&self, file: &SeenFile, page: u32, width: u32, password: Option<&str>) -> Result<SeenPage, SeenFailure> {
        let number = page.checked_add(1).ok_or(Failed)?;
        let read = self.draw_page(file, number, width.clamp(320, 2400), password);
        timeout(OFFICE, read).await.map_err(|_| Failed)?
    }

    async fn draw_page(&self, file: &SeenFile, number: u32, mut width: u32, password: Option<&str>) -> Result<SeenPage, SeenFailure> {
        // The direct phone socket carries 16 MiB including base64. A page cannot be read in ranges.
        let oversized = || self.pinned.as_ref().map(|host| host.oversized.load(Ordering::Relaxed));
        loop {
            let link = self.inner.link.subscribe();
            let before = oversized();
            match self.page_at(file, number, width, password).await {
                Err(Away) if before != oversized() => {
                    if width == 320 {
                        return Err(TooLarge);
                    }
                    width = (width / 2).max(320);
                    timeout(PATIENCE, back_online(link)).await.map_err(|_| Away)??;
                }
                other => return other,
            }
        }
    }

    async fn page_at(&self, file: &SeenFile, number: u32, width: u32, password: Option<&str>) -> Result<SeenPage, SeenFailure> {
        let mut options = json!({"pages": [number], "maxWidth": width});
        if let Some(password) = password {
            options["password"] = json!(password);
        }
        let params = json!({"root": file.root, "rel": file.rel, "options": options});
        let answer: Pages = self.seen_call("document/previewPages", params).await?;
        let one = answer.pages.into_iter().find(|p| p.page == number).ok_or(Failed)?;
        let bytes = STANDARD.decode(one.base64).map_err(|_| Failed)?;
        if bytes.is_empty() || one.width == 0 || one.height == 0 || number > answer.page_count {
            return Err(Failed);
        }
        let revision = format!("{}:{}", answer.mtime_ms, answer.size);
        Ok(SeenPage { count: answer.page_count, width: one.width, height: one.height, bytes, revision })
    }
}

/// The lost call can wake before the client has left Ready. Wait for a new report, not the old Ready.
async fn back_online(mut link: watch::Receiver<LinkState>) -> Result<(), SeenFailure> {
    loop {
        link.changed().await.map_err(|_| Away)?;
        match *link.borrow_and_update() {
            LinkState::Online(_) => return Ok(()),
            LinkState::Closed(_) => return Err(Away),
            _ => (),
        }
    }
}
