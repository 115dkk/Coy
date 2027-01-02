//! A file opened from an answer, without copying its contents into the conversation.

use std::borrow::Cow;

use core::presentation::file_links;
use coy_phone_core as core;

use crate::{CoreConnection, RUNTIME, types::place};

/// An answer with links on the files and the computer's pages that it names; `None` where it names none, and while it still grows.
pub(crate) fn linked(answer: &str, running: bool) -> Option<String> {
    match file_links::linked(answer, core::page::in_code) {
        Cow::Owned(linked) if !running => Some(linked),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FileLink {
    pub path: String,
    pub line: Option<u32>,
}

/// A numeric argument is still an address in Android schemes such as `tel:123`.
#[uniffi::export]
pub fn file_link(url: String) -> Option<FileLink> {
    let url = url.trim();
    let (mut path, at) = file_links::target(url)?;
    if url.starts_with("file://") && path.starts_with("localhost/") {
        path.drain(.."localhost".len());
    }
    if let Some((scheme, rest)) = url.split_once(':') {
        let drive = scheme.len() == 1 && rest.starts_with(['/', '\\']);
        let scheme = scheme.to_ascii_lowercase();
        let address =
            scheme.starts_with(|c: char| c.is_ascii_alphabetic()) && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '+' | '.'));
        let named = scheme.contains('.') || matches!(scheme.as_str(), "makefile" | "dockerfile" | "license" | "readme");
        if address && !drive && !url.starts_with("file://") && !(named && at.is_some()) {
            return None;
        }
    }
    if url.starts_with("file://") && !path.starts_with('/') && !path.get(1..3).is_some_and(|s| matches!(s, ":/" | ":\\")) {
        return None;
    }
    if core::page::in_code(url).is_some() {
        return None;
    }
    Some(FileLink { path, line: at.map(|at| place(at.line)) })
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum SeenFailure {
    #[error("this computer does not know the call")]
    OldComputer,
    #[error("no file at this path")]
    Gone,
    #[error("not a file")]
    NotAFile,
    #[error("outside the projects of this computer")]
    Outside,
    #[error("the computer denied access")]
    Denied,
    #[error("too large to show")]
    TooLarge,
    #[error("no office program")]
    NoOffice,
    #[error("the document needs its password")]
    Password { wrong: bool },
    #[error("the document cannot be unlocked")]
    Locked,
    #[error("no page could be made: {detail}")]
    Damaged { detail: String },
    #[error("the computer could not be reached")]
    Away,
    #[error("the file request failed")]
    Failed,
}

impl From<core::SeenFailure> for SeenFailure {
    fn from(why: core::SeenFailure) -> Self {
        use core::SeenFailure as No;
        match why {
            No::OldComputer => Self::OldComputer,
            No::Gone => Self::Gone,
            No::NotAFile => Self::NotAFile,
            No::Outside => Self::Outside,
            No::Denied => Self::Denied,
            No::TooLarge => Self::TooLarge,
            No::NoOffice => Self::NoOffice,
            No::Password { wrong } => Self::Password { wrong },
            No::Locked => Self::Locked,
            No::Damaged(detail) => Self::Damaged { detail },
            No::Away => Self::Away,
            No::Failed => Self::Failed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SeenKind {
    Text,
    Markdown,
    Picture,
    Document,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SeenFile {
    pub root: String,
    pub rel: String,
    pub path: String,
    pub name: String,
    pub folder: String,
    pub kind: SeenKind,
    pub size: u64,
    pub changed: Option<i64>,
}

impl From<core::SeenFile> for SeenFile {
    fn from(file: core::SeenFile) -> Self {
        let core::SeenFile { root, rel, path, name, folder, kind, size, changed } = file;
        let kind = match kind {
            core::SeenKind::Text => SeenKind::Text,
            core::SeenKind::Markdown => SeenKind::Markdown,
            core::SeenKind::Picture => SeenKind::Picture,
            core::SeenKind::Document => SeenKind::Document,
            core::SeenKind::Other => SeenKind::Other,
        };
        Self { root, rel, path, name, folder, kind, size, changed }
    }
}

impl From<SeenFile> for core::SeenFile {
    fn from(file: SeenFile) -> Self {
        let SeenFile { root, rel, path, name, folder, kind, size, changed } = file;
        let kind = match kind {
            SeenKind::Text => core::SeenKind::Text,
            SeenKind::Markdown => core::SeenKind::Markdown,
            SeenKind::Picture => core::SeenKind::Picture,
            SeenKind::Document => core::SeenKind::Document,
            SeenKind::Other => core::SeenKind::Other,
        };
        Self { root, rel, path, name, folder, kind, size, changed }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SeenText {
    pub text: String,
    pub next: Option<u32>,
    pub is_binary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SeenPicture {
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SeenPage {
    pub count: u32,
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
    pub revision: String,
}

async fn run<T: Send + 'static>(work: impl Future<Output = Result<T, core::SeenFailure>> + Send + 'static) -> Result<T, SeenFailure> {
    RUNTIME.spawn(work).await.map_err(|_| SeenFailure::Failed)?.map_err(Into::into)
}

#[uniffi::export]
impl CoreConnection {
    pub async fn find_file(&self, session: String, path: String) -> Result<SeenFile, SeenFailure> {
        let connection = self.connection.clone();
        Ok(run(async move { connection.find_file(&session, &path).await }).await?.into())
    }

    pub async fn file_text(&self, file: SeenFile, from: u32) -> Result<SeenText, SeenFailure> {
        let connection = self.connection.clone();
        let core::SeenText { text, next, is_binary } = run(async move { connection.file_text(&file.into(), from).await }).await?;
        Ok(SeenText { text, next, is_binary })
    }

    pub async fn file_picture(&self, file: SeenFile, width: u32, height: u32) -> Result<SeenPicture, SeenFailure> {
        let connection = self.connection.clone();
        let core::SeenPicture { bytes, width, height } = run(async move { connection.file_picture(&file.into(), width, height).await }).await?;
        Ok(SeenPicture { bytes, width, height })
    }

    pub async fn file_page(&self, file: SeenFile, page: u32, width: u32, password: Option<String>) -> Result<SeenPage, SeenFailure> {
        let connection = self.connection.clone();
        let shown = run(async move { connection.file_page(&file.into(), page, width, password.as_deref()).await }).await?;
        let core::SeenPage { count, width, height, bytes, revision } = shown;
        Ok(SeenPage { count, width, height, bytes, revision })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use coy_phone_core::presentation::{Row, RowMeta, side_chat};
    use mixdog_protocol::ItemStatus;

    #[test]
    fn android_and_web_addresses_are_not_files() {
        for url in ["tel:123", "sms:123", "intent:123#Intent", "content://docs/report.docx", "android.resource://pkg/1", "https://a.b", "localhost:3000"] {
            assert_eq!(file_link(url.into()), None, "{url}");
        }
        let at = |path: &str| Some(FileLink { path: path.into(), line: Some(12) });
        assert_eq!(file_link("file://remote/notes.md".into()), None);
        assert_eq!(file_link("file://localhost/work/notes.md:12".into()), at("/work/notes.md"));
        assert_eq!(file_link("a.rs:12:3".into()), at("a.rs"));
        assert_eq!(file_link(r"C:\work\a.rs:12".into()), at(r"C:\work\a.rs"));
        assert_eq!(file_link("file:///my%20notes.md#L12".into()), at("/my notes.md"));
    }

    #[test]
    fn only_finished_answers_in_either_conversation_have_links() {
        let text = "`a.rs:12` `localhost:3000` `report.docx`";
        let linked = "[`a.rs:12`](<a.rs:12>) [`localhost:3000`](<http://localhost:3000/>) [`report.docx`](<report.docx>)";
        for (running, expected) in [(true, None), (false, Some(linked.to_owned()))] {
            let status = running.then_some(ItemStatus::InProgress);
            let meta = RowMeta { id: "a".into(), status, label: None, at: None, detail: None, turn_id: None };
            let row = Row::AgentMessage { meta, text: text.into(), position: None };
            let item = crate::RowItem::of(&row, "phone", &|_| None);
            assert_eq!(item.content, crate::RowContent::Reply { text: text.into(), linked: expected.clone(), can_branch: false });
            let state = if running { side_chat::SideState::Running } else { side_chat::SideState::Done };
            let exchange = side_chat::SideExchange {
                id: "a".into(),
                asked: "".into(),
                asked_at: 1,
                answer: text.into(),
                state,
                error: None,
                provider: "".into(),
                model: "".into(),
                usage: None,
            };
            let side = crate::SideExchange::from(core::SideItem { exchange: exchange.into(), name: String::new() });
            assert_eq!((side.answer.as_str(), side.linked), (text, expected));
        }
    }
}
