//! The files that pass between this computer and its phones (ADR 0027), as the core has them: what the book of them
//! (`mixdog-parcel-book`) needs of the core, and the calls `files/*`.

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use mixdog_app_protocol::v2::files::*;
use mixdog_app_server::Outgoing;
use mixdog_core_api::host::ConnectionNotifier;
use mixdog_core_api::ids::{ConnectionId, Method};
use mixdog_core_api::service::Admit;
use mixdog_core_api::{Caller, CoreError, CoreRequest, DomainService, Reply};
use mixdog_core_base::support::{OpScopes, coded, decode, wrong_method};
use mixdog_core_session::session::SessionDirectory;
use mixdog_parcel_book::{Act, Around, Book, BookError, BookIn, Offered, Transfer};
use mixdog_protocol::{Origin, ThreadId};
use mixdog_remote::registry::DeviceRegistry;
use mixdog_rt::DurabilityIo;
use serde_json::{Value, json};

use crate::reach::{Reach, Slot};

struct Core {
    gateway: Slot,
    directory: Arc<SessionDirectory>,
    registry: Arc<DeviceRegistry>,
    outgoing: Arc<Outgoing>,
}

/// Whether the gateway lets a phone of this id in.
fn is_paired(gateway: &Slot, phone: &str) -> bool {
    let gateway = gateway.get().and_then(std::sync::Weak::upgrade);
    gateway.is_some_and(|gateway| gateway.read().phones.iter().any(|known| known.id == phone))
}

#[async_trait]
impl Around for Core {
    async fn session_folder(&self, session: &ThreadId) -> Result<Option<String>, BookError> {
        let read = self.directory.try_listed_fields_of(std::slice::from_ref(session), &["cwd", "archivedAt"]).await;
        // One that could not be read now is no better than none: nothing is agreed on a guess.
        let header = read.ok().and_then(|mut headers| headers.pop().flatten()).ok_or(BookError::NoSession)?;
        if self.directory.archive_state(session.as_str(), &header).archived() {
            return Err(BookError::SessionArchived);
        }
        Ok(header.get("cwd").and_then(Value::as_str).filter(|folder| !folder.is_empty()).map(str::to_owned))
    }

    /// Where the system has it, else where it would be: a Linux without a desktop names none.
    fn downloads(&self) -> Option<PathBuf> {
        dirs::download_dir().or_else(|| Some(std::env::home_dir()?.join("Downloads")))
    }

    fn knows_phone(&self, phone: &str) -> bool {
        is_paired(&self.gateway, phone)
    }

    fn changed(&self, transfer: &Transfer) {
        let news = Method("files/changed");
        self.outgoing.notify_local(news, &json!(FileNews { transfer: transfer.for_computer() }));
        let seen = json!(FileNews { transfer: transfer.for_phone() });
        for connection in self.registry.connections_of(&transfer.phone) {
            let _ = ConnectionNotifier::notify(&*self.outgoing, ConnectionId(connection), news, seen.clone());
        }
    }
}

pub(crate) async fn open(
    data: PathBuf,
    io: DurabilityIo,
    gateway: Slot,
    directory: Arc<SessionDirectory>,
    registry: Arc<DeviceRegistry>,
    outgoing: Arc<Outgoing>,
) -> Arc<Book> {
    let around = Arc::new(Core { gateway, directory, registry, outgoing });
    Book::open(BookIn { data, io, around, options: Default::default() }).await
}

pub(crate) struct Service {
    pub reach: Arc<Reach>,
    pub ops: OpScopes,
}

fn refused(error: BookError) -> CoreError {
    let code = match error {
        BookError::Invalid(path, expected) => return CoreError::InvalidParams { path: path.into(), expected: expected.into() },
        BookError::Unknown => "noSuchTransfer",
        BookError::NoSuchPhone => "noSuchPhone",
        BookError::IdTaken => "idTaken",
        BookError::TooMany => "tooMany",
        BookError::NoSession => "noSuchSession",
        BookError::SessionArchived => "sessionArchived",
        BookError::NoDownloads => "noDownloads",
        BookError::NoSpace => "noSpace",
        BookError::Unwritable(_) => "unwritable",
        BookError::NoFile => "noSuchFile",
        BookError::NotAFile => "notAFile",
        BookError::Unreadable(_) => "unreadable",
        BookError::Storage => "storage",
        BookError::Stopping => "stopping",
    };
    coded("files", code, error.to_string())
}

/// Who asks: somebody at this computer (`None`), or a phone, by the association its key proved.
fn asker(req: &CoreRequest, gateway: &Slot) -> Result<Option<String>, CoreError> {
    let denied = || CoreError::PermissionDenied { method: req.method.as_str().into(), origin: req.ctx.origin };
    // Internal producers have the local origin too, and are nobody at this computer.
    if !matches!(req.ctx.caller, Caller::Connection(_)) {
        return Err(denied());
    }
    match (req.ctx.origin, &req.ctx.replay_principal) {
        (Origin::Local, _) => Ok(None),
        // The old remote access has phones as well, and their connections come to none of these files.
        (Origin::Relay, Some(phone)) if is_paired(gateway, phone) => Ok(Some(phone.to_string())),
        _ => Err(denied()),
    }
}

async fn change(book: &Book, phone: Option<&str>, req: &CoreRequest) -> Result<Transfer, CoreError> {
    let changed = match (req.method.as_str(), phone) {
        ("files/send", None) => {
            let FilesSendParams { phone, path, note, .. } = decode(req)?;
            book.send(&phone, &path, note, FileFrom::Person).await
        }
        ("files/offer", Some(phone)) => {
            let FilesOfferParams { id, name, size, stamp, note, thread_id, .. } = decode(req)?;
            book.offer(phone, Offered { id, name, size, stamp, note, thread_id }).await
        }
        ("files/answer", Some(_)) => {
            let FilesAnswerParams { id, accept, .. } = decode(req)?;
            book.act(phone, &id, if accept { Act::Accept } else { Act::Refuse }).await
        }
        (method, _) => {
            let act = match method {
                "files/pause" => Act::Pause,
                "files/resume" => Act::Resume,
                "files/cancel" => Act::Cancel,
                other => return Err(wrong_method("files", other)),
            };
            let FilesTransferParams { id, .. } = decode(req)?;
            book.act(phone, &id, act).await
        }
    };
    changed.map_err(refused)
}

#[async_trait]
impl DomainService for Service {
    fn methods(&self) -> &'static [&'static str] {
        &["files/list", "files/send", "files/offer", "files/answer", "files/pause", "files/resume", "files/cancel"]
    }

    async fn call(&self, req: CoreRequest) -> Result<Reply, CoreError> {
        let phone = asker(&req, &self.reach.gateway)?;
        let phone = phone.as_deref();
        let book = self.reach.files().ok_or_else(|| refused(BookError::Stopping))?;
        let seen = |transfer: &Transfer| if phone.is_some() { transfer.for_phone() } else { transfer.for_computer() };
        if req.method.as_str() == "files/list" {
            return Ok(Reply::Value(json!(FilesListResponse { transfers: book.list(phone).iter().map(seen).collect() })));
        }
        // A call that names a thread is an operation of that thread's log to the gate. A file is no part of the log.
        let operation = CoreRequest { params: json!({ "file": req.params }), ..req.clone() };
        let changed = || async { Ok(json!(FileNews { transfer: seen(&change(&book, phone, &req).await?) })) };
        // A transfer is far smaller than what an operation keeps of its answer.
        self.ops.run(&operation, None, changed, || async { Err(refused(BookError::Unknown)) }).await
    }

    fn notify(&self, _: Method, _: Value, _: ConnectionId) -> Admit {
        Admit::Accepted
    }
}
