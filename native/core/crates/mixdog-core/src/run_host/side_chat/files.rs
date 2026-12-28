//! Only the questions, answers and instructions for reconstructing their prefixes live here. Never copy the main record to disk.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use mixdog_app_protocol::v2::side_chat::{SideExchange, SideNext, SideState};
use mixdog_core_api::ids::{ItemId, ThreadId};
use mixdog_core_base::support::{on_lane_wait, write_atomic};
use mixdog_rt::{CancellationToken, DurabilityIo};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Piece {
    pub through: Option<ItemId>,
    pub digest: String,
    pub working: bool,
    /// What went on when the question was asked ([`super::record::pending`]). Kept, for what was once sent stays as it was.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub now: String,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Exchange {
    #[serde(flatten)]
    pub view: SideExchange,
    pub piece: Piece,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl Exchange {
    pub fn new(view: SideExchange, working: bool, now: String) -> Self {
        Self { view, piece: Piece { working, now, ..Piece::default() }, extra: Map::new() }
    }

    pub fn included(&self) -> bool {
        self.view.state != SideState::Failed && !self.view.answer.trim().is_empty()
    }
}

/// The omissions of a size restart stay fixed as rows and exchanges arrive.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Omitted {
    pub tools: usize,
    pub exchanges: usize,
    pub letters: usize,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Book {
    version: u32,
    pub exchanges: Vec<Exchange>,
    #[serde(default)]
    pub omitted: Omitted,
    #[serde(default)]
    pub system: String,
    #[serde(default)]
    pub first_row: Option<ItemId>,
    #[serde(default)]
    pub next: SideNext,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl Default for Book {
    fn default() -> Self {
        Self {
            version: 1,
            exchanges: vec![],
            omitted: Omitted::default(),
            system: String::new(),
            first_row: None,
            next: SideNext::default(),
            extra: Map::new(),
        }
    }
}

pub(super) fn path(root: &Path, thread: &ThreadId) -> Result<PathBuf, String> {
    if !mixdog_core_goal::goal::state::is_session_id(thread.as_str()) {
        return Err("Invalid conversation id.".into());
    }
    Ok(root.join(format!("{}.json", thread.as_str())))
}

#[derive(Clone)]
pub(super) struct File(pub PathBuf, pub DurabilityIo);

impl File {
    /// The caller holds the conversation's side-chat lock. No live question: a running one belonged to a previous process.
    pub async fn read(&self) -> Result<Book, String> {
        let path = self.0.clone();
        let mut book: Book = on_lane_wait(self.1, &CancellationToken::new(), move |lane| match mixdog_fsio::read(lane, path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Book::default()),
            Err(e) => Err(e.to_string()),
        })
        .await
        .map_err(|e| e.to_string())??;
        if book.version != 1 {
            return Err("This side chat was written by another version of Coy.".into());
        }
        let mut recovered = false;
        for exchange in &mut book.exchanges {
            if exchange.view.state == SideState::Running {
                exchange.view.state = SideState::Stopped;
                recovered = true;
            }
        }
        if recovered {
            self.keep(&book).await?;
        }
        Ok(book)
    }

    pub async fn keep(&self, book: &Book) -> Result<(), String> {
        let (path, book) = (self.0.clone(), book.clone());
        on_lane_wait(self.1, &CancellationToken::new(), move |lane| {
            let bytes = serde_json::to_vec(&book).map_err(|e| e.to_string())?;
            // No backup: clearing or deleting must not leave a second copy of a conversation.
            write_atomic(lane, &path, &bytes, false).map_err(|e| e.error.to_string())
        })
        .await
        .map_err(|e| e.to_string())?
    }

    pub async fn delete(&self) -> Result<(), String> {
        let path = self.0.clone();
        on_lane_wait(self.1, &CancellationToken::new(), move |lane| match mixdog_statefile::remove_file(lane, &path) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        })
        .await
        .map_err(|e| e.to_string())?
    }
}
