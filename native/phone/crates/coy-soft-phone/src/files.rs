//! Files in the console. What a script reads goes to stdout, a line for each: the state, the id and the name, or where a file landed.
//! How far one is goes to stderr.

use std::collections::BTreeSet;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use coy_phone_core::files::{
    FileList, FileSource, FileState, FileTransfer, FileWay, Files, FilesOptions, Folder, NewFile, Offer, Shelf, Source, Store, new_file_id,
};
use coy_phone_core::{Connection, LinkState, PhoneError, Update, Updates};

pub enum Command {
    List,
    Send { path: PathBuf, session: Option<String>, note: Option<String>, transfer: Option<String> },
    Receive { folder: PathBuf, count: usize },
    Refuse(String),
    Pause(String),
    Resume(String),
    Cancel(String),
}

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
type Carries = Box<dyn Fn(&FileTransfer) -> bool + Send + Sync>;

/// For a command that was told no folder. What an earlier one received in part stays noted, until a `receive` with its folder tidies up.
struct OnlySends;

impl Shelf for OnlySends {
    fn store(&self, _: &Offer) -> io::Result<Box<dyn Store>> {
        Err(io::Error::new(io::ErrorKind::ResourceBusy, "no folder was given"))
    }

    fn source(&self, reference: &str) -> io::Result<Box<dyn Source>> {
        Ok(Box::new(FileSource::open(reference)?))
    }
}

pub async fn run(command: Command, phone: Connection, updates: Updates, store: PathBuf) -> Result<()> {
    let open = |shelf: Arc<dyn Shelf>, carries: Carries| phone.files(FilesOptions { shelf, notes: store.clone(), carries });
    let link = follow(updates);
    // A program that only says something moves nothing.
    let nothing = || open(Arc::new(OnlySends), Box::new(|_| false));
    let done = async {
        match command {
            Command::List => {
                let files = nothing()?;
                let known = watch(&files, |list| list.known.then(|| list.items.clone())).await?;
                known.iter().for_each(print);
            }
            Command::Send { path, session, note, transfer } => {
                let id = transfer.map_or_else(new_file_id, Ok)?;
                eprintln!("transfer {id}");
                let carried = id.clone();
                let files = open(Arc::new(OnlySends), Box::new(move |transfer| transfer.id == carried))?;
                let path = std::path::absolute(path)?;
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                files.send(NewFile { id: id.clone(), source: path.to_string_lossy().into_owned(), name, note, session })?;
                let sent = watch(&files, |list| list.items.iter().find(|transfer| transfer.id == id && is_over(transfer)).cloned()).await?;
                print(&sent);
                files.close().await;
                if sent.state != FileState::Done {
                    return Err(format!("the file did not arrive: {:?}", sent.why.map_or(format!("{:?}", sent.state), |why| format!("{why:?}"))).into());
                }
            }
            Command::Receive { folder, count } => {
                let files = open(Arc::new(Folder::new(folder)), Box::new(|transfer| transfer.way == FileWay::ToPhone))?;
                let (mut asked, mut landed) = (BTreeSet::new(), BTreeSet::new());
                // What lies here from earlier was told then.
                let known = watch(&files, |list| list.known.then(|| list.items.clone())).await?;
                landed.extend(known.into_iter().filter(|transfer| transfer.place.is_some()).map(|transfer| transfer.id));
                let before = landed.len();
                while landed.len() < before + count {
                    let next = |FileList { items, .. }: &FileList| {
                        let offered = |transfer: &&FileTransfer| transfer.state == FileState::Offered && !asked.contains(&transfer.id);
                        let arrived = |transfer: &&FileTransfer| transfer.place.is_some() && !landed.contains(&transfer.id);
                        items.iter().find(offered).or_else(|| items.iter().find(arrived)).cloned()
                    };
                    let next = watch(&files, next).await?;
                    if next.state == FileState::Offered {
                        files.accept(&next.id);
                        files.list().items.iter().filter(|transfer| transfer.id == next.id).for_each(print);
                        asked.insert(next.id);
                    } else {
                        landed.insert(next.id.clone());
                        print(&next);
                    }
                }
                files.close().await;
            }
            Command::Refuse(id) => print(&ask(&nothing()?, &id, Files::refuse).await?),
            Command::Pause(id) => print(&ask(&nothing()?, &id, Files::pause).await?),
            Command::Resume(id) => print(&ask(&nothing()?, &id, Files::resume).await?),
            Command::Cancel(id) => print(&ask(&nothing()?, &id, Files::cancel).await?),
        }
        Ok(())
    };
    let done = tokio::select! {
        done = done => done,
        why = link => Err(why.into()),
    };
    phone.close().await;
    done
}

/// Says how the connection stands, and ends when it is over for good.
async fn follow(mut updates: Updates) -> String {
    while let Some(update) = updates.next().await {
        match update {
            Update::Link(LinkState::Online(core)) => eprintln!("online: Coy {} on {}", core.version, core.system),
            Update::Link(LinkState::Reconnecting { attempt, .. }) => eprintln!("the connection was lost, connecting again ({attempt})"),
            Update::Link(LinkState::Closed(why)) => {
                eprintln!("closed: {why:?}");
                return format!("the connection is closed: {why:?}");
            }
            _ => {}
        }
    }
    "the connection is closed".into()
}

/// What becomes of a transfer once the host has heard of it.
async fn ask(files: &Files, id: &str, asks: fn(&Files, &str)) -> Result<FileTransfer> {
    let its = |list: &FileList| list.items.iter().find(|transfer| transfer.id == id).cloned();
    watch(files, |list| list.known.then(|| its(list))).await?.ok_or("there is no such transfer")?;
    asks(files, id);
    let told = watch(files, |list| its(list).filter(|transfer| transfer.is_told)).await?;
    Ok(told)
}

fn is_over(transfer: &FileTransfer) -> bool {
    matches!(transfer.state, FileState::Done | FileState::Refused | FileState::Cancelled | FileState::Failed)
}

fn print(transfer: &FileTransfer) {
    let state = format!("{:?}", transfer.state).to_lowercase();
    println!("{state}\t{}\t{}", transfer.id, transfer.place.as_deref().unwrap_or(&transfer.name));
}

/// What `wanted` finds in the list once it does. Says meanwhile how far the files are.
async fn watch<T>(files: &Files, wanted: impl Fn(&FileList) -> Option<T>) -> std::result::Result<T, PhoneError> {
    let mut changes = files.watch();
    let mut said = Vec::new();
    loop {
        changes.mark_unchanged();
        // As it is now: the watched one may be a moment behind what was just asked for.
        let list = files.list();
        let goes_on = |state| matches!(state, FileState::Unheard | FileState::Waiting | FileState::Moving | FileState::Paused);
        for transfer in list.items.iter().filter(|transfer| goes_on(transfer.state)) {
            let line = format!("{:?} {} {}/{}", transfer.state, transfer.id, transfer.held, transfer.size).to_lowercase();
            if !said.contains(&line) {
                eprintln!("{line}");
                said.push(line);
            }
        }
        if let Some(found) = wanted(&list) {
            return Ok(found);
        }
        changes.changed().await.map_err(|_| PhoneError::Closed)?;
    }
}
