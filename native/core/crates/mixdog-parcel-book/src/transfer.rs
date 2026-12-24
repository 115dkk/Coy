//! One transfer as the book keeps it, and as each side sees it.

use mixdog_app_protocol_params::v2::files::FileFailure;
use mixdog_app_protocol_params::v2::files::FileFrom;
use mixdog_app_protocol_params::v2::files::FileState;
use mixdog_app_protocol_params::v2::files::FileTransfer;
use mixdog_app_protocol_params::v2::files::FileWay;
use mixdog_parcel::Facts;
use mixdog_parcel::Offer;
use mixdog_parcel::OfferId;
use mixdog_parcel::Stamp;
use mixdog_protocol::ThreadId;
use serde::Deserialize;
use serde::Serialize;
use sha2::Digest as _;
use sha2::Sha256;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transfer {
    pub id: OfferId,
    /// The association of the phone at the other end.
    pub phone: String,
    pub way: FileWay,
    pub name: String,
    pub size: u64,
    pub stamp: Stamp,
    pub from: FileFrom,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<ThreadId>,
    pub state: FileState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<FileFailure>,
    pub held: u64,
    /// The file that is sent, or the folder one is received into.
    pub path: String,
    /// Where a file for the computer landed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    /// Milliseconds since 1970.
    pub at: u64,
    pub changed_at: u64,
}

impl Transfer {
    /// Whether it may still come to its end by itself or by the phone's answer.
    pub fn is_open(&self) -> bool {
        self.state == FileState::Offered || self.waits()
    }

    /// Whether a connection of the phone would be for something.
    pub(crate) fn waits(&self) -> bool {
        matches!(self.state, FileState::Waiting | FileState::Moving | FileState::Paused)
    }

    /// Whether it failed for a reason a person can see to, with what came kept for that.
    pub(crate) fn may_go_on(&self) -> bool {
        let seen_to = matches!(self.why, Some(FileFailure::NoSpace | FileFailure::Unreadable | FileFailure::Unwritable | FileFailure::Protocol));
        self.state == FileState::Failed && seen_to
    }

    /// Whether the partial file in the folder is still of use.
    pub(crate) fn keeps_a_partial(&self) -> bool {
        self.way == FileWay::ToComputer && (self.waits() || self.may_go_on())
    }

    pub(crate) fn facts(&self) -> Facts {
        Facts { size: self.size, stamp: self.stamp.clone() }
    }

    /// The offer as the folder knows it. Its files are named by the phone as well: two phones that chose the same id must not meet in
    /// one partial file, where one would learn what the other sent.
    pub(crate) fn offer(&self) -> Offer {
        Offer {
            id: place_id(&self.phone, self.id),
            name: self.name.clone(),
            size: self.size,
            stamp: self.stamp.clone(),
            from: mixdog_parcel::From::Person,
            note: None,
        }
    }

    /// What a client of this computer sees.
    pub fn for_computer(&self) -> FileTransfer {
        FileTransfer { place: self.place.clone(), stamp: None, ..self.shown() }
    }

    /// What its phone sees.
    pub fn for_phone(&self) -> FileTransfer {
        FileTransfer { place: None, stamp: Some(self.stamp.as_str().to_owned()), ..self.shown() }
    }

    fn shown(&self) -> FileTransfer {
        FileTransfer {
            id: self.id.to_string(),
            phone: self.phone.clone(),
            way: self.way,
            name: self.name.clone(),
            size: self.size,
            from: self.from.clone(),
            note: self.note.clone(),
            thread_id: self.thread_id.clone(),
            state: self.state,
            why: self.why,
            held: self.held,
            place: None,
            stamp: None,
            at: self.at,
            changed_at: self.changed_at,
        }
    }
}

/// The id under which the files of a phone's offer stand in a folder.
pub(crate) fn place_id(phone: &str, id: OfferId) -> OfferId {
    let digest = Sha256::new().chain_update(b"coy parcel place\0").chain_update(id.as_bytes()).chain_update(phone.as_bytes()).finalize();
    OfferId::from_bytes(*digest.first_chunk().expect("a SHA-256 has 32 bytes"))
}
