//! The files that pass between this phone and a core, as the app calls them (docs/adr/0027). No byte of a file crosses the border of the
//! languages: the app opens a file, and this library reads or writes its descriptor.

use std::collections::HashSet;
use std::fs::File;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, PoisonError, RwLock};

use coy_phone_core::files::{self as core, Drawer, DrawerShelf, Files, FilesOptions, Landed, Shelf};
use coy_phone_core::{Connection, Edit};
use tokio::sync::watch;

use crate::types::place;
use crate::{ObserverFailure, PhoneFailure, RUNTIME, run};

/// The app's side of the files: it makes and opens them where the person finds them. The calls come from native threads that may wait, and
/// several at a time. As for `PhoneObserver`, the callbacks of the generated `vtable` have to be told not to detach before the first use.
///
/// A descriptor that is answered belongs to this library from then on: the app detaches it (`ParcelFileDescriptor.detachFd`).
#[uniffi::export(foreign)]
pub trait FileDrawer: Send + Sync {
    /// Makes an empty file for the offer `id`, which no other app shows before it has landed, and answers its address.
    fn create(&self, id: String) -> Result<String, DrawerFailure>;

    /// A descriptor of the file at `place`, to be read and written. `Gone` when it is not there any more or has landed.
    fn open(&self, place: String) -> Result<i32, DrawerFailure>;

    /// Gives the file at `place` its name and shows it to everybody, never in the place of another file. None when the name is taken.
    fn land(&self, place: String, name: String) -> Result<Option<LandedFile>, DrawerFailure>;

    /// Removes the file at `place`. One that has landed stays, and one that is not there is no failure.
    fn discard(&self, place: String) -> Result<(), DrawerFailure>;

    /// These addresses are still wanted, and every other one that has not landed may go. Told once, before anything else.
    fn keep(&self, places: Vec<String>) -> Result<(), DrawerFailure>;

    /// A descriptor of a file to send, to be read. `reference` is what the app gave it as.
    fn source(&self, reference: String) -> Result<i32, DrawerFailure>;
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum DrawerFailure {
    #[error("it is not there")]
    Gone,
    #[error("there is no room")]
    Full,
    #[error("{why}")]
    Failed { why: String },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for DrawerFailure {
    fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Failed { why: error.reason }
    }
}

impl From<DrawerFailure> for io::Error {
    fn from(failure: DrawerFailure) -> Self {
        let kind = match failure {
            DrawerFailure::Gone => io::ErrorKind::NotFound,
            DrawerFailure::Full => io::ErrorKind::StorageFull,
            DrawerFailure::Failed { .. } => io::ErrorKind::Other,
        };
        Self::new(kind, failure.to_string())
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct LandedFile {
    /// The name it has now.
    pub name: String,
    /// Its address, which stays the same.
    pub place: String,
}

struct App(Arc<dyn FileDrawer>);

/// Takes a descriptor over from the app.
fn owned(descriptor: i32) -> io::Result<File> {
    #[cfg(unix)]
    {
        use std::os::fd::{FromRawFd, OwnedFd};
        if descriptor < 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "no descriptor"));
        }
        // SAFETY: the app has detached it for this, so nobody else closes it.
        Ok(File::from(unsafe { OwnedFd::from_raw_fd(descriptor) }))
    }
    #[cfg(not(unix))]
    {
        let _ = descriptor;
        Err(io::ErrorKind::Unsupported.into())
    }
}

impl Drawer for App {
    fn create(&self, id: &str) -> io::Result<String> {
        Ok(self.0.create(id.to_owned())?)
    }

    fn open(&self, place: &str) -> io::Result<File> {
        owned(self.0.open(place.to_owned())?)
    }

    fn land(&self, place: &str, name: &str) -> io::Result<Option<Landed>> {
        let landed = self.0.land(place.to_owned(), name.to_owned())?;
        Ok(landed.map(|landed| Landed { name: landed.name, place: landed.place }))
    }

    fn discard(&self, place: &str) -> io::Result<()> {
        Ok(self.0.discard(place.to_owned())?)
    }

    fn keep(&self, places: Vec<String>) {
        // Then nothing was thrown away, and the next start says it again.
        let _ = self.0.keep(places);
    }

    fn source(&self, reference: &str) -> io::Result<File> {
        owned(self.0.source(reference.to_owned())?)
    }
}

/// Which files may move now, of those that were agreed to.
#[derive(Default)]
struct Rule {
    all: bool,
    these: HashSet<String>,
}

/// What the files of all cores share: where they lie, and which may move now. An app has one, and makes it off its main thread.
#[derive(uniffi::Object)]
pub struct FileDesk {
    shelf: DrawerShelf,
    notes: PathBuf,
    rule: watch::Sender<Rule>,
}

#[uniffi::export]
impl FileDesk {
    /// `folder` is the app's own, and the same one every time. Nothing moves before [`let_move`](Self::let_move).
    #[uniffi::constructor]
    pub fn open(folder: String, drawer: Arc<dyn FileDrawer>) -> Result<Arc<Self>, PhoneFailure> {
        let folder = PathBuf::from(folder);
        let shelf = DrawerShelf::open(folder.join("places"), Arc::new(App(drawer))).map_err(|error| failed(&error))?;
        Ok(Arc::new(Self { shelf, notes: folder.join("notes"), rule: watch::Sender::default() }))
    }

    /// `all`: every file may move, else `these` alone, by their ids. It holds from now on for the files of all cores: a line that is not
    /// allowed any more is let go of, and what it brought stays.
    pub fn let_move(&self, all: bool, these: Vec<String>) {
        let next = Rule { all, these: these.into_iter().collect() };
        self.rule.send_if_modified(|rule| {
            let is_other = (rule.all, &rule.these) != (next.all, &next.these);
            *rule = next;
            is_other
        });
    }

    /// Forgets the files of a core that the phone is not connected with any more. Its [`CoreFiles`] have to be closed before.
    pub async fn forget(self: Arc<Self>, core: String) -> Result<(), PhoneFailure> {
        blocking(move || core::forget(&self.notes, &core, &self.shelf).map_err(|error| failed(&error))).await
    }
}

fn failed(error: &io::Error) -> PhoneFailure {
    PhoneFailure::Refused { code: Some("file".into()), why: error.to_string() }
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, PhoneFailure> + Send + 'static) -> Result<T, PhoneFailure> {
    RUNTIME.spawn_blocking(work).await.unwrap_or_else(|error| Err(PhoneFailure::Protocol { why: error.to_string() }))
}

/// It is told how the files stand.
#[uniffi::export(foreign)]
pub trait FilesObserver: Send + Sync {
    /// The calls come one after the other from a thread of their own, as those of `PhoneObserver` do. `known`: the core has said what there is.
    /// Before that the list has only what this phone sends. An exception ends the news: the app closes the files and opens them again.
    fn updated(&self, edits: Vec<FileEdit>, known: bool) -> Result<(), ObserverFailure>;
}

/// One edit of the list of files, the newest first; the edits of an update are made in their order.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum FileEdit {
    /// `remove` entries at `at` go, and `insert` comes in their place.
    Splice { at: u32, remove: u32, insert: Vec<FileItem> },
    /// The entry at `at` says something else now.
    Replace { at: u32, item: FileItem },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FileWay {
    ToPhone,
    ToComputer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FileState {
    /// To be sent, and the core has not heard of it. It will.
    Unheard,
    /// The core offers it, and waits for an answer.
    Offered,
    /// Agreed, and not on its way yet.
    Waiting,
    Moving,
    /// By either side, until it is resumed.
    Paused,
    Done,
    Refused,
    Cancelled,
    /// `why` says for what reason.
    Failed,
}

/// Why a file does not go on by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FileProblem {
    /// It is not what was offered any more.
    Changed,
    /// The receiving side has no room.
    NoSpace,
    /// The sending side cannot read it.
    Unreadable,
    /// The receiving side cannot write it.
    Unwritable,
    /// The sending side does not know it any more.
    UnknownOffer,
    PhoneRemoved,
    Protocol,
    /// The session it was for is gone or archived.
    NoSession,
    /// The core's device has no folder for downloads.
    NoDownloads,
    /// The core is from before there were files.
    TooOld,
    /// The core does not take it, for another reason.
    Refused,
}

/// One file on its way, or one that was.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FileItem {
    pub id: String,
    pub way: FileWay,
    pub name: String,
    /// 0 for a file that is sent and that nobody has looked at yet.
    pub size: i64,
    /// The session whose agent sends it. None: the person does.
    pub agent: Option<String>,
    pub note: Option<String>,
    /// The session that a file for the core goes to. None: its downloads.
    pub session: Option<String>,
    pub state: FileState,
    pub why: Option<FileProblem>,
    /// The core knows of the file, and of everything the person did to it. The state is as it will be then.
    pub told: bool,
    /// The bytes that have passed.
    pub held: i64,
    /// Where it landed on this phone: the address that the drawer gave.
    pub place: Option<String>,
    /// When it was offered, and when its state last changed (epoch ms).
    pub at: i64,
    pub changed_at: i64,
}

fn signed(number: u64) -> i64 {
    i64::try_from(number).unwrap_or(i64::MAX)
}

impl From<core::FileTransfer> for FileItem {
    fn from(file: core::FileTransfer) -> Self {
        use core::{FileFailure as Why, FileState as State};
        let state = match file.state {
            State::Unheard => FileState::Unheard,
            State::Offered => FileState::Offered,
            State::Waiting => FileState::Waiting,
            State::Moving => FileState::Moving,
            State::Paused => FileState::Paused,
            State::Done => FileState::Done,
            State::Refused => FileState::Refused,
            State::Cancelled => FileState::Cancelled,
            State::Failed => FileState::Failed,
        };
        let why = file.why.map(|why| match why {
            Why::Changed => FileProblem::Changed,
            Why::NoSpace => FileProblem::NoSpace,
            Why::Unreadable => FileProblem::Unreadable,
            Why::Unwritable => FileProblem::Unwritable,
            Why::UnknownOffer => FileProblem::UnknownOffer,
            Why::PhoneRemoved => FileProblem::PhoneRemoved,
            Why::Protocol => FileProblem::Protocol,
            Why::NoSession => FileProblem::NoSession,
            Why::NoDownloads => FileProblem::NoDownloads,
            Why::TooOld => FileProblem::TooOld,
            Why::Refused => FileProblem::Refused,
        });
        Self {
            id: file.id,
            way: if file.way == core::FileWay::ToPhone { FileWay::ToPhone } else { FileWay::ToComputer },
            name: file.name,
            size: signed(file.size),
            agent: if let core::FileFrom::Agent { session } = file.from { Some(session) } else { None },
            note: file.note,
            session: file.session,
            state,
            why,
            told: file.is_told,
            held: signed(file.held),
            place: file.place,
            at: signed(file.at),
            changed_at: signed(file.changed_at),
        }
    }
}

impl From<Edit<core::FileTransfer>> for FileEdit {
    fn from(edit: Edit<core::FileTransfer>) -> Self {
        match edit {
            Edit::Splice { at, remove, insert } => Self::Splice { at: place(at), remove: place(remove), insert: insert.into_iter().map(Into::into).collect() },
            Edit::Replace { at, item } => Self::Replace { at: place(at), item: item.into() },
        }
    }
}

/// A file to send.
#[derive(Debug, Clone, uniffi::Record)]
pub struct NewFile {
    /// Made by [`new_file_id`]. The same one again is the same file.
    pub id: String,
    /// What the drawer knows it by, also after the app was ended.
    pub source: String,
    pub name: String,
    /// The session it is for. None puts it into the downloads of the core's device.
    pub session: Option<String>,
}

#[uniffi::export]
pub fn new_file_id() -> Result<String, PhoneFailure> {
    Ok(core::new_file_id()?)
}

/// The files between this phone and one core, until they are [closed](Self::close) or the app lets go of this. What a person does is seen
/// in the list at once and told to the core when it is there.
#[derive(uniffi::Object)]
pub struct CoreFiles(Arc<RwLock<Option<Files>>>);

impl CoreFiles {
    pub(crate) fn open(connection: &Arc<Connection>, desk: Arc<FileDesk>, observer: Arc<dyn FilesObserver>) -> Result<Arc<Self>, PhoneFailure> {
        let rule = desk.clone();
        let carries = move |file: &core::FileTransfer| {
            let rule = rule.rule.borrow();
            rule.all || rule.these.contains(&file.id)
        };
        let shelf: Arc<dyn Shelf> = Arc::new(desk.shelf.clone());
        let files = connection.files(FilesOptions { shelf, notes: desk.notes.clone(), carries: Box::new(carries) })?;
        let (lists, rules, connection) = (files.watch(), desk.rule.subscribe(), Arc::downgrade(connection));
        // A thread of its own: the news of a thousand files hold up no conversation.
        let telling = move || RUNTIME.block_on(tell(lists, rules, &connection, &*observer));
        std::thread::Builder::new().name("coy-phone-files".to_owned()).spawn(telling).map_err(|error| failed(&error))?;
        Ok(Arc::new(Self(Arc::new(RwLock::new(Some(files))))))
    }

    fn with(&self, work: impl FnOnce(&Files)) {
        if let Some(files) = &*self.0.read().unwrap_or_else(PoisonError::into_inner) {
            work(files);
        }
    }
}

async fn tell(
    mut lists: watch::Receiver<core::FileList>,
    mut rules: watch::Receiver<Rule>,
    connection: &std::sync::Weak<Connection>,
    observer: &dyn FilesObserver,
) {
    lists.mark_changed();
    let (mut told, mut known) = (Vec::new(), None);
    loop {
        tokio::select! {
            // The files are closed.
            changed = lists.changed() => if changed.is_err() { return },
            Ok(()) = rules.changed() => {
                if let Some(connection) = connection.upgrade() {
                    connection.network_changed();
                }
                continue;
            }
        }
        let list = lists.borrow_and_update().clone();
        let edits = list.edits_from(&told);
        if (edits.is_empty() && known == Some(list.known)) || observer.updated(edits.into_iter().map(Into::into).collect(), list.known).is_ok() {
            (told, known) = (list.items, Some(list.known));
        } else {
            return;
        }
    }
}

#[uniffi::export]
impl CoreFiles {
    /// Sends files, in their order. They are in the list when this returns, and nothing has to be repeated for them, also when the app ends.
    pub async fn send(&self, files: Vec<NewFile>) -> Result<(), PhoneFailure> {
        let all = self.0.clone();
        blocking(move || {
            let all = all.read().unwrap_or_else(PoisonError::into_inner);
            let to = all.as_ref().ok_or(PhoneFailure::Closed)?;
            for NewFile { id, source, name, session } in files {
                to.send(core::NewFile { id, source, name, note: None, session })?;
            }
            Ok(())
        })
        .await
    }

    /// The person wants a file that was offered.
    pub fn accept(&self, id: String) {
        self.with(|files| files.accept(&id));
    }

    pub fn refuse(&self, id: String) {
        self.with(|files| files.refuse(&id));
    }

    pub fn pause(&self, id: String) {
        self.with(|files| files.pause(&id));
    }

    /// Goes on with one that was paused, or that failed for a reason the person has seen to.
    pub fn resume(&self, id: String) {
        self.with(|files| files.resume(&id));
    }

    /// Ends a transfer and throws away what came of it, on both sides.
    pub fn cancel(&self, id: String) {
        self.with(|files| files.cancel(&id));
    }

    /// Stops moving files and writes down what has come, within five seconds. What was begun goes on when the files of this core are opened
    /// again.
    pub async fn close(&self) -> Result<(), PhoneFailure> {
        let files = self.0.write().unwrap_or_else(PoisonError::into_inner).take();
        run(async move {
            if let Some(files) = files {
                files.close().await;
            }
            Ok(())
        })
        .await
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::fs;
    use std::os::fd::IntoRawFd;
    use std::path::Path;
    use std::sync::Mutex;

    use super::*;

    /// A folder that hands out descriptors, as the app does.
    struct Folder {
        path: PathBuf,
        kept: Mutex<Vec<String>>,
    }

    impl Folder {
        fn at(&self, place: &str) -> PathBuf {
            self.path.join(format!(".pending-{place}"))
        }
    }

    fn descriptor(opened: io::Result<File>) -> Result<i32, DrawerFailure> {
        match opened {
            Ok(file) => Ok(file.into_raw_fd()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Err(DrawerFailure::Gone),
            Err(error) => Err(DrawerFailure::Failed { why: error.to_string() }),
        }
    }

    impl FileDrawer for Folder {
        fn create(&self, id: String) -> Result<String, DrawerFailure> {
            File::create_new(self.at(&id)).map(|_| id).map_err(|error| DrawerFailure::Failed { why: error.to_string() })
        }

        fn open(&self, place: String) -> Result<i32, DrawerFailure> {
            descriptor(File::options().read(true).write(true).open(self.at(&place)))
        }

        fn land(&self, place: String, name: String) -> Result<Option<LandedFile>, DrawerFailure> {
            let target = self.path.join(&name);
            if target.exists() {
                return Ok(None);
            }
            fs::rename(self.at(&place), &target).map_err(|error| DrawerFailure::Failed { why: error.to_string() })?;
            Ok(Some(LandedFile { name, place: target.to_string_lossy().into_owned() }))
        }

        fn discard(&self, place: String) -> Result<(), DrawerFailure> {
            let _ = fs::remove_file(self.at(&place));
            Ok(())
        }

        fn keep(&self, places: Vec<String>) -> Result<(), DrawerFailure> {
            self.kept.lock().unwrap().extend(places);
            Ok(())
        }

        fn source(&self, reference: String) -> Result<i32, DrawerFailure> {
            descriptor(File::open(reference))
        }
    }

    fn drawer(path: &Path) -> Arc<Folder> {
        Arc::new(Folder { path: path.to_owned(), kept: Mutex::default() })
    }

    fn descriptors() -> usize {
        fs::read_dir("/proc/self/fd").map_or(0, Iterator::count)
    }

    #[test]
    fn what_the_app_opens_is_a_store_and_is_closed_again() {
        let folder = tempfile::tempdir().unwrap();
        let shelf = DrawerShelf::open(folder.path().join("places"), Arc::new(App(drawer(folder.path())))).unwrap();
        mixdog_parcel::testing::store_kit(|offer| shelf.store(offer), |landed| fs::read(&landed.place));
        // Other tests open some meanwhile, but none opens hundreds.
        let before = descriptors();
        let path = folder.path().join("whole.bin");
        for _ in 0..300 {
            let mut source = shelf.source(&path.to_string_lossy()).unwrap();
            source.facts().unwrap();
        }
        assert!(descriptors() < before + 200);
        assert!(shelf.source(&folder.path().to_string_lossy()).is_err(), "a folder is no file");
    }

    #[test]
    fn a_failure_of_the_app_keeps_its_meaning() {
        let kind = |failure| io::Error::from(failure).kind();
        assert_eq!(kind(DrawerFailure::Gone), io::ErrorKind::NotFound);
        assert_eq!(kind(DrawerFailure::Full), io::ErrorKind::StorageFull);
        assert!(owned(-1).is_err());
    }

    #[test]
    fn a_rule_is_told_when_it_is_another_one() {
        let folder = tempfile::tempdir().unwrap();
        let desk = FileDesk::open(folder.path().to_string_lossy().into_owned(), drawer(folder.path())).unwrap();
        let mut rules = desk.rule.subscribe();
        for (all, these, is_other) in [(false, vec![], false), (false, vec!["a"], true), (false, vec!["a"], false), (true, vec!["a"], true)] {
            desk.let_move(all, these.into_iter().map(str::to_owned).collect());
            assert_eq!(rules.has_changed().unwrap(), is_other);
            rules.mark_unchanged();
        }
    }
}
