use std::io;
use std::path::Path;
use std::sync::Barrier;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use mixdog_fsio::Unlaned;
use mixdog_parcel::Held;
use mixdog_parcel::Landed;
use mixdog_parcel::Offer;
use mixdog_parcel::Store;
use mixdog_parcel::testing::store_kit;
use mixdog_parcel_folder::FolderStore;

use crate::support::folder;
use crate::support::names;
use crate::support::noise;
use crate::support::offer;
use crate::support::partial_and_record;
use crate::support::read;
use crate::support::write;

#[test]
fn a_folder_is_a_store() {
    let folder = folder();
    store_kit(
        |offer| FolderStore::open(folder.path(), offer).map(|store| Box::new(store) as Box<dyn Store>),
        |landed| {
            assert_eq!(folder.path().join(&landed.name), Path::new(&landed.place));
            Ok(read(&landed.place))
        },
    );
    // What landed is all that is there: no partial file and no record.
    let names = names(folder.path());
    assert!(names.iter().all(|name| !name.starts_with('.')), "{names:?}");
}

/// A source beside the folder the store is in.
fn source(outside: &Path, content: &[u8]) -> Offer {
    let path = outside.join("source");
    write(&path, content);
    offer(1, &path, "a.bin")
}

/// A store in which `held` of `content` are held, let go again.
fn hold(folder: &Path, offer: &Offer, content: &[u8], held: usize) {
    let mut store = FolderStore::open(folder, offer).unwrap();
    store.begin(&offer.facts(), 0).unwrap();
    store.write(0, &content[..held]).unwrap();
    store.checkpoint(held as u64).unwrap();
}

fn land(folder: &Path, offer: &Offer, content: &[u8]) -> io::Result<Landed> {
    let mut store = FolderStore::open(folder, offer)?;
    store.begin(&offer.facts(), 0)?;
    store.write(0, content)?;
    store.finish()
}

#[test]
fn until_it_is_whole_a_file_is_hidden_beside_its_place() {
    let (folder, outside) = (folder(), folder());
    let content = noise(1, 100);
    let offer = source(outside.path(), &content);
    hold(folder.path(), &offer, &content, 60);
    let (partial, record) = partial_and_record(folder.path(), 1);
    assert_eq!(names(folder.path()), [record.file_name().unwrap().to_str().unwrap(), partial.file_name().unwrap().to_str().unwrap()]);
    let written: serde_json::Value = serde_json::from_slice(&read(&record)).unwrap();
    assert_eq!(written, serde_json::json!({ "v": 1, "held": 60, "facts": { "size": 100, "stamp": offer.stamp.as_str() } }));

    // What a crash in the middle of writing the record leaves goes with the record.
    write(record.with_extension("json.coy-tmp-0123456789abcdef"), b"{");
    FolderStore::open(folder.path(), &offer).unwrap().discard().unwrap();
    assert_eq!(names(folder.path()), [""; 0]);
}

#[test]
fn a_record_that_the_partial_file_does_not_bear_out_counts_as_nothing() {
    let (folder, outside) = (folder(), folder());
    let content = noise(1, 100);
    let offer = source(outside.path(), &content);
    let (partial, record) = partial_and_record(folder.path(), 1);
    let held = || FolderStore::open(folder.path(), &offer).unwrap().held().unwrap();
    let longer = |text: &str| format!("{}{text}", " ".repeat(5000));

    hold(folder.path(), &offer, &content, 60);
    let good = String::from_utf8(read(&record)).unwrap();
    assert_eq!(held().bytes, 60);
    for bad in [String::new(), good[..good.len() - 1].to_owned(), good.replace(r#""v":1"#, r#""v":2"#), good.replace("60", "-1"), longer(&good)] {
        write(&record, bad.as_bytes());
        assert_eq!(held(), Held::default(), "{bad}");
    }
    write(&record, good.as_bytes());
    assert_eq!(held().bytes, 60);
    write(&partial, &content[..59]);
    assert_eq!(held(), Held::default());
    mixdog_fsio::remove_file(&Unlaned, &partial).unwrap();
    assert_eq!(held(), Held::default());

    // And the file comes whole all the same.
    let landed = land(folder.path(), &offer, &content).unwrap();
    assert_eq!(read(&landed.place), content);
    assert_eq!(names(folder.path()), ["a.bin"]);
}

/// A write that fails on a full disk may have written a part. It goes, so that the record has room.
#[test]
fn a_checkpoint_cuts_off_what_does_not_count() {
    let (folder, outside) = (folder(), folder());
    let content = noise(1, 100);
    let offer = source(outside.path(), &content);
    hold(folder.path(), &offer, &content, 60);
    let mut store = FolderStore::open(folder.path(), &offer).unwrap();
    store.begin(&offer.facts(), 60).unwrap();
    store.write(60, &content[60..90]).unwrap();
    store.checkpoint(70).unwrap();
    assert_eq!(store.held().unwrap(), Held { bytes: 70, facts: Some(offer.facts()) });
    // On Windows nobody else reads a file that is locked.
    drop(store);
    assert_eq!(read(partial_and_record(folder.path(), 1).0), content[..70]);
}

/// What an earlier try left behind the bytes that count is free for the next. What this one has written is not.
#[cfg(unix)]
#[test]
fn only_what_goes_away_counts_as_free() {
    const HOLE: u64 = 1 << 40;
    let folder = folder();
    let offer = source(folder.path(), b"abc");
    let free = mixdog_fsio::volume(&Unlaned, folder.path()).unwrap().free;
    let is_free = |store: &mut FolderStore| store.volume().unwrap().unwrap().free > free / 2 + HOLE;
    let mut store = FolderStore::open(folder.path(), &offer).unwrap();
    store.begin(&offer.facts(), 0).unwrap();
    store.write(HOLE, b"x").unwrap();
    assert!(!is_free(&mut store));
    drop(store);
    assert!(is_free(&mut FolderStore::open(folder.path(), &offer).unwrap()));
}

/// So that Windows asks before it opens one. The stream goes with the file to its name.
#[cfg(windows)]
#[test]
fn a_file_that_landed_bears_the_mark_of_the_web() {
    let folder = folder();
    let landed = land(folder.path(), &source(folder.path(), b"abc"), b"abc").unwrap();
    let marked = mixdog_fsio::read_to_string(&Unlaned, format!("{}:Zone.Identifier", landed.place)).unwrap();
    assert_eq!(marked, "[ZoneTransfer]\r\nZoneId=3\r\n");
    assert_eq!(read(&landed.place), b"abc");
}

#[test]
fn a_file_that_is_not_whole_gets_no_name() {
    let (folder, outside) = (folder(), folder());
    let content = noise(1, 100);
    let offer = source(outside.path(), &content);
    for length in [0, 99] {
        assert_eq!(land(folder.path(), &offer, &content[..length]).unwrap_err().kind(), io::ErrorKind::InvalidData);
    }
    let mut store = FolderStore::open(folder.path(), &offer).unwrap();
    assert!(store.finish().is_err() && store.write(0, b"x").is_err() && store.checkpoint(0).is_err(), "nothing goes before `begin`");
    assert!(store.begin(&offer.facts(), 100).is_err(), "there are 99 bytes");
}

/// The transfer before was let go, and its thread may still be in a call.
#[test]
fn an_offer_has_one_store_at_a_time() {
    let (folder, outside) = (folder(), folder());
    let content = noise(1, 100);
    let offer = source(outside.path(), &content);
    let mut first = FolderStore::open(folder.path(), &offer).unwrap();
    // Nothing is there to be locked yet, so the one that begins first has it.
    let mut second = FolderStore::open(folder.path(), &offer).unwrap();
    first.begin(&offer.facts(), 0).unwrap();
    assert_eq!(second.begin(&offer.facts(), 0).unwrap_err().kind(), io::ErrorKind::ResourceBusy);
    assert_eq!(FolderStore::open(folder.path(), &offer).err().unwrap().kind(), io::ErrorKind::ResourceBusy);
    first.write(0, &content).unwrap();
    first.finish().unwrap();
    // The place is free again, and what landed is out of reach.
    second.begin(&offer.facts(), 0).unwrap();
    second.write(0, b"other").unwrap();
    second.discard().unwrap();
    assert_eq!(names(folder.path()), ["a.bin"]);
    assert_eq!(read(folder.path().join("a.bin")), content);
}

/// Says that it is over also when an assertion fails, so that the other thread ends.
struct Over<'a>(&'a AtomicBool);

impl Drop for Over<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// A store that opens the partial file just before it gets its name has the file that landed in its hand, and must see that.
#[test]
fn a_file_that_landed_is_out_of_reach_of_a_store_that_came_too_late() {
    let (folder, outside) = (folder(), folder());
    let offer = source(outside.path(), &[1; 10]);
    let is_over = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !is_over.load(Ordering::Relaxed) {
                if let Ok(mut late) = FolderStore::open(folder.path(), &offer) {
                    let _ = late.begin(&offer.facts(), 0).and_then(|()| late.write(0, &[2; 5])).and_then(|()| late.discard());
                }
            }
        });
        let _over = Over(&is_over);
        for _ in 0..3000 {
            if let Ok(landed) = land(folder.path(), &offer, &[1; 10]) {
                std::thread::yield_now();
                // The late one may have it locked for a moment, which on Windows keeps others from reading.
                let content = std::iter::repeat_with(|| mixdog_fsio::read(&Unlaned, &landed.place)).find_map(Result::ok).unwrap();
                assert_eq!(content, [1; 10]);
                mixdog_fsio::remove_file(&Unlaned, &landed.place).unwrap();
            }
        }
    });
}

#[test]
fn nothing_that_stands_there_is_replaced() {
    let (folder, outside) = (folder(), folder());
    let content = noise(1, 100);
    let offer = source(outside.path(), &content);
    let path = |name: &str| folder.path().join(name);
    write(path("a.bin"), b"mine");
    mixdog_fsio::create_dir(&Unlaned, path("a (2).bin")).unwrap();
    #[cfg(unix)]
    mixdog_fsio::symlink_file(&Unlaned, outside.path().join("nowhere"), path("a (3).bin")).unwrap();
    #[cfg(windows)]
    write(path("a (3).bin"), b"mine too");
    assert_eq!(land(folder.path(), &offer, &content).unwrap().name, "a (4).bin");
    assert_eq!(read(path("a (4).bin")), content);
    assert_eq!(read(path("a.bin")), b"mine");
    assert!(!mixdog_fsio::exists(&Unlaned, outside.path().join("nowhere")).unwrap());
}

#[test]
fn files_that_land_in_the_same_moment_get_a_name_each() {
    const AT_ONCE: u8 = 8;
    let (folder, outside) = (folder(), folder());
    let path = outside.path().join("source");
    write(&path, &[0; 100]);
    for round in 0..20 {
        let start = Barrier::new(usize::from(AT_ONCE));
        let mut landed: Vec<Landed> = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..AT_ONCE)
                .map(|byte| {
                    let (offer, folder, start) = (offer(byte, &path, &format!("{round}.bin")), folder.path(), &start);
                    scope.spawn(move || {
                        let mut store = FolderStore::open(folder, &offer).unwrap();
                        store.begin(&offer.facts(), 0).unwrap();
                        store.write(0, &[byte; 100]).unwrap();
                        start.wait();
                        let landed = store.finish().unwrap();
                        assert_eq!(read(&landed.place), [byte; 100]);
                        landed
                    })
                })
                .collect();
            threads.into_iter().map(|thread| thread.join().unwrap()).collect()
        });
        landed.sort_by(|one, other| one.name.cmp(&other.name));
        landed.dedup();
        assert_eq!(landed.len(), usize::from(AT_ONCE));
        let mut firsts: Vec<_> = landed.iter().map(|landed| read(&landed.place)[0]).collect();
        firsts.sort_unstable();
        assert_eq!(firsts, (0..AT_ONCE).collect::<Vec<_>>(), "every file is still the one that landed there");
    }
    assert_eq!(names(folder.path()).len(), 20 * usize::from(AT_ONCE));
}

/// Whoever can write to the folder could put a link where the partial file or the record will be, to have another file overwritten.
#[cfg(unix)]
#[test]
fn no_link_is_followed() {
    let (folder, outside) = (folder(), folder());
    let content = noise(1, 100);
    let offer = source(outside.path(), &content);
    let victim = outside.path().join("victim");
    let (partial, record) = partial_and_record(folder.path(), 1);

    for target in [&victim, &outside.path().join("missing")] {
        write(&victim, b"precious");
        mixdog_fsio::symlink_file(&Unlaned, target, &partial).unwrap();
        assert_eq!(FolderStore::open(folder.path(), &offer).err().unwrap().kind(), io::ErrorKind::InvalidInput);
        mixdog_fsio::remove_file(&Unlaned, &partial).unwrap();
    }

    // A record that leads elsewhere says nothing, and the next one takes the place of the link.
    hold(folder.path(), &offer, &content, 60);
    mixdog_fsio::rename(&Unlaned, &record, &victim).unwrap();
    let good = read(&victim);
    mixdog_fsio::symlink_file(&Unlaned, &victim, &record).unwrap();
    assert_eq!(FolderStore::open(folder.path(), &offer).unwrap().held().unwrap(), Held::default());
    hold(folder.path(), &offer, &content, 70);
    assert_eq!(read(&victim), good);
    assert!(!mixdog_fsio::is_symlink(&Unlaned, &record));
    assert_eq!(FolderStore::open(folder.path(), &offer).unwrap().held().unwrap().bytes, 70);
    assert_eq!(names(outside.path()), ["source", "victim"]);
}

#[test]
fn a_store_needs_a_folder() {
    let outside = folder();
    let offer = source(outside.path(), b"x");
    assert_eq!(FolderStore::open(outside.path().join("missing"), &offer).err().unwrap().kind(), io::ErrorKind::NotFound);
    assert_eq!(FolderStore::open(outside.path().join("source"), &offer).err().unwrap().kind(), io::ErrorKind::NotADirectory);
    assert_eq!(names(outside.path()), ["source"]);
}
