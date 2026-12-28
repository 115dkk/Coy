//! A phone update must still find the computers and the transfers of each earlier phone (ADR 0032).

#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use coy_phone_core::Connection;
use coy_phone_core::files::{Drawer, DrawerShelf, FileState, Files, FilesOptions, Landed, NewFile, Offer, Shelf, Source, Store};
use coy_phone_core::reach::{Address, Association, Hosts, KeyDigest, SoftwareKey};
use mixdog_app_protocol::v2::reach::{ReachWay, ReachWayKind};
use mixdog_parcel::OfferId;
use mixdog_parcel::testing::MemoryFile;
use serde_json::{Value, json};

const RECORDS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/kept");
const COMMAND: &str = "COY_KEPT_AFTER=<last-release> cargo test -p coy-phone-core --test kept";

fn id(byte: u8) -> String {
    OfferId::from_bytes([byte; 16]).to_string()
}

fn hosts(home: &Path) -> Hosts {
    let (book, problems) = Hosts::open(home.join("computers")).unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    book
}

fn pair(book: &Hosts) {
    for (byte, name) in [(1, "Kitchen"), (2, "Studio")] {
        // Only the host key's digest is kept. Both are fixed test values, not anybody's keys.
        let mut host = Association {
            id: id(byte).try_into().unwrap(),
            host: KeyDigest::from_bytes([byte; 32]),
            host_name: Some(format!("Computer {byte}")),
            name: None,
            addresses: Vec::new(),
            ways: Vec::new(),
            paired_at: 100,
            last_online: None,
        };
        // The first computer, whose journal we open, has no route. No network is needed.
        if byte == 2 {
            host.addresses.push(Address { endpoint: "192.0.2.1:4000".parse().unwrap(), last_worked: Some(200) });
            host.ways.push(ReachWay { address: "192.0.2.1:4000".into(), kind: ReachWayKind::Home });
            host.last_online = Some(200);
        }
        book.add(host).unwrap();
        book.rename(&id(byte), name).unwrap();
    }
}

struct Shares;

impl Shelf for Shares {
    fn store(&self, _: &Offer) -> io::Result<Box<dyn Store>> {
        unreachable!()
    }

    fn source(&self, reference: &str) -> io::Result<Box<dyn Source>> {
        match reference {
            "content://test/gone" => Err(io::ErrorKind::NotFound.into()),
            name => Ok(MemoryFile::new(name.as_bytes()).source()),
        }
    }
}

fn open(home: &Path, book: Hosts) -> (Connection, Files) {
    // This throwaway phone key never goes into the book.
    let key = Arc::new(SoftwareKey::generate().unwrap());
    let (connection, _updates) = Connection::to_host(&id(1), book, key, "Test phone".into(), "0.14.0".into()).unwrap();
    let options = FilesOptions { notes: home.join("files/notes"), shelf: Arc::new(Shares), carries: Box::new(|_| false) };
    let files = connection.files(options).unwrap();
    (connection, files)
}

async fn send(files: &Files) {
    for (byte, name) in [(3, "trees.txt"), (4, "names.csv"), (5, "gone")] {
        files
            .send_at(
                NewFile {
                    id: id(byte),
                    name: name.into(),
                    source: format!("content://test/{name}"),
                    note: Some("Garden".into()),
                    session: (byte == 3).then(|| "plants".into()),
                },
                1_800_000_000_000 + u64::from(byte),
            )
            .unwrap();
    }
    files.pause(&id(4));
    tokio::time::timeout(
        Duration::from_secs(10),
        files.watch().wait_for(|list| list.items.len() == 3 && list.items.iter().all(|item| item.size > 0 || item.state == FileState::Failed)),
    )
    .await
    .unwrap()
    .unwrap();
    files.is_written().await;
}

// Stand in for Android's document provider. The journal knows only a name, not the test machine's path.
struct Downloads(PathBuf);

impl Drawer for Downloads {
    fn create(&self, id: &str) -> io::Result<String> {
        File::create_new(self.0.join(id))?;
        Ok(id.into())
    }
    fn open(&self, place: &str) -> io::Result<File> {
        File::options().read(true).write(true).open(self.0.join(place))
    }
    fn keep(&self, _: Vec<String>) {}
    fn land(&self, _: &str, _: &str) -> io::Result<Option<Landed>> {
        unreachable!()
    }
    fn discard(&self, _: &str) -> io::Result<()> {
        unreachable!()
    }
    fn source(&self, _: &str) -> io::Result<File> {
        unreachable!()
    }
}

fn receiving(home: &Path) -> Box<dyn Store> {
    let downloads = home.join("downloads");
    fs::create_dir_all(&downloads).unwrap();
    let shelf = DrawerShelf::open(home.join("files/places"), Arc::new(Downloads(downloads))).unwrap();
    shelf.store(&offer()).unwrap()
}

fn offer() -> Offer {
    MemoryFile::new(b"abcdef").offer(OfferId::from_bytes([6; 16]), "letter.txt")
}

async fn use_phone(home: &Path) {
    let book = hosts(home);
    pair(&book);
    let (connection, files) = open(home, book);
    send(&files).await;
    files.close().await;
    connection.close().await;
    let mut partial = receiving(home);
    partial.begin(&offer().facts(), 0).unwrap();
    partial.write(0, b"abc").unwrap();
    partial.checkpoint(3).unwrap();
}

async fn says(home: &Path) -> Value {
    let book = hosts(home);
    let computers: Vec<_> = book
        .list()
        .unwrap()
        .into_iter()
        .map(|host| {
            json!({
                "id": host.id.as_str(), "digest": host.host.to_string(), "name": host.name, "original": host.host_name,
                "paired": host.paired_at, "online": host.last_online, "ways": host.ways, "addresses": host.addresses,
            })
        })
        .collect();
    if !computers.iter().any(|host| host["id"] == id(1)) {
        return json!({"computers": computers});
    }
    let (connection, files) = open(home, book);
    let items: Vec<_> = files
        .list()
        .items
        .into_iter()
        .map(|file| {
            json!({
                "id": file.id, "way": file.way, "name": file.name, "size": file.size, "from": file.from, "note": file.note,
                "session": file.session, "state": format!("{:?}", file.state), "why": file.why, "told": file.is_told,
                "held": file.held, "place": file.place, "at": file.at, "changed": file.changed_at,
            })
        })
        .collect();
    files.close().await;
    connection.close().await;
    let mut partial = receiving(home);
    let held = partial.held().unwrap();
    let bytes = partial.tail(held.bytes, held.bytes.try_into().unwrap()).ok();
    json!({"computers": computers, "transfers": items, "receiving": {"held": held.bytes, "facts": held.facts, "bytes": bytes}})
}

fn walk(root: &Path, visit: &mut impl FnMut(&Path)) {
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            walk(&path, visit);
        } else if !path.ends_with("hosts.lock") && !path.ends_with("says.json") {
            visit(&path);
        }
    }
}

fn copy(from: &Path, to: &Path) {
    walk(from, &mut |path| {
        let target = to.join(path.strip_prefix(from).unwrap());
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::copy(path, target).unwrap();
    });
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn shape(home: &Path) -> BTreeMap<PathBuf, Value> {
    fn types(value: &mut Value) {
        match value {
            Value::Object(map) => map.values_mut().for_each(types),
            Value::Array(list) => list.iter_mut().for_each(types),
            Value::String(_) => *value = json!("string"),
            Value::Number(_) => *value = json!("number"),
            Value::Bool(_) => *value = json!("boolean"),
            Value::Null => (),
        }
    }
    let mut files = BTreeMap::new();
    walk(home, &mut |path| {
        let mut value = if path.extension().is_some_and(|ext| ext == "json") { read(path) } else { Value::Null };
        types(&mut value);
        files.insert(path.strip_prefix(home).unwrap().to_owned(), value);
    });
    files
}

fn difference(was: &Value, now: Option<&Value>, path: &str, exact: bool) -> Option<String> {
    match (was, now) {
        (Value::Object(a), Some(Value::Object(b))) => {
            for key in a.keys().chain(b.keys().filter(|key| exact && !a.contains_key(*key))) {
                let here = format!("{path}.{key}");
                let Some(before) = a.get(key) else { return Some(format!("{here} is new")) };
                if let Some(found) = difference(before, b.get(key), &here, exact) {
                    return Some(found);
                }
            }
            None
        }
        (Value::Array(a), Some(Value::Array(b))) if !exact || a.len() == b.len() => a.iter().enumerate().find_map(|(i, v)| {
            if !exact && let Some(id) = v["id"].as_str() {
                return difference(v, b.iter().find(|item| item["id"] == id), &format!("{path}[{id}]"), false);
            }
            difference(v, b.get(i), &format!("{path}[{i}]"), exact)
        }),
        (Value::Null, None) if !exact => None,
        (_, Some(value)) if *value == *was => None,
        _ => Some(format!("{path}: was {was}, now {}", now.map_or_else(|| "missing".into(), Value::to_string))),
    }
}

fn version(text: &str) -> [u64; 3] {
    text.split('.').map(|part| part.parse().unwrap()).collect::<Vec<_>>().try_into().unwrap()
}

fn records() -> Vec<PathBuf> {
    let mut homes: Vec<_> = fs::read_dir(RECORDS).unwrap().map(|entry| entry.unwrap().path()).filter(|path| path.is_dir()).collect();
    homes.sort_by_key(|path| version(path.file_name().unwrap().to_str().unwrap().strip_prefix("after-").unwrap()));
    assert!(!homes.is_empty(), "Run {COMMAND}");
    homes
}

#[tokio::test]
async fn every_earlier_phone_finds_its_computers_and_files() {
    if std::env::var_os("COY_KEPT_AFTER").is_some() {
        return;
    }
    for record in records() {
        let home = tempfile::tempdir().unwrap();
        copy(&record, home.path());
        let was = read(&record.join("says.json"));
        let now = says(home.path()).await;
        if let Some(loss) = difference(&was, Some(&now), record.file_name().unwrap().to_str().unwrap(), false) {
            panic!("{loss}");
        }
    }
}

#[tokio::test]
async fn what_the_phone_writes_has_a_record() {
    let home = tempfile::tempdir().unwrap();
    use_phone(home.path()).await;
    if let Ok(after) = std::env::var("COY_KEPT_AFTER") {
        version(&after);
        let record = Path::new(RECORDS).join(format!("after-{after}"));
        let reopened = tempfile::tempdir().unwrap();
        copy(home.path(), reopened.path());
        let state = says(reopened.path()).await;
        assert_eq!(state["computers"].as_array().unwrap().len(), 2);
        assert_eq!(state["transfers"].as_array().unwrap().len(), 3);
        assert_eq!(state["receiving"]["held"], 3);
        assert_eq!(state["receiving"]["bytes"], json!(b"abc"));
        if record.exists() {
            fs::remove_dir_all(&record).unwrap();
        }
        copy(home.path(), &record);
        fs::write(record.join("says.json"), format!("{state:#}\n")).unwrap();
        return;
    }
    let before = shape(records().last().unwrap());
    let now = shape(home.path());
    for (path, was) in &before {
        if let Some(change) = difference(was, now.get(path), &path.display().to_string(), true) {
            panic!("The phone library writes something new ({change}); run {COMMAND}");
        }
    }
    for path in now.keys() {
        assert!(before.contains_key(path), "The phone library writes a new file ({}); run {COMMAND}", path.display());
    }
}
