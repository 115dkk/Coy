//! The core ends and begins again, in order and without a word.

use std::time::Duration;

use mixdog_app_protocol_params::v2::files::FileFailure;
use mixdog_app_protocol_params::v2::files::FileState::*;
use mixdog_fsio::Unlaned;
use mixdog_parcel::Control;
use mixdog_parcel::OfferId;
use mixdog_parcel_book::Act;
use mixdog_parcel_book::BookError;

use crate::bench::Core;
use crate::bench::OTHER;
use crate::bench::PHONE;
use crate::bench::Phone;
use crate::bench::noise;
use crate::bench::until;

const DOCUMENT: &str = "data/files/transfers.json";

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_finds_every_transfer_as_it_was() {
    for in_order in [true, false] {
        let mut core = Core::new().await;
        let path = core.write("a", b"hello");
        let phone = Phone::new(PHONE, noise(41, 6_000_000));
        let act = async |core: &Core, id: OfferId, act: Act| core.book.act(None, &id.to_string(), act).await.unwrap();
        let mut ids = Vec::new();
        for _ in 0..6 {
            ids.push(core.send(PHONE, &path).await.unwrap().id);
        }
        let [_, waiting, paused, refused, cancelled, done] = ids[..] else { unreachable!() };
        for (id, does) in [
            (waiting, vec![Act::Accept]),
            (paused, vec![Act::Accept, Act::Pause]),
            (refused, vec![Act::Refuse]),
            (cancelled, vec![Act::Cancel]),
            (done, vec![Act::Accept]),
        ] {
            for does in does {
                act(&core, id, does).await;
            }
        }
        let sent = core.book.list(None).into_iter().find(|transfer| transfer.id == done).unwrap();
        phone.receives(&core, &sent).await.unwrap();
        core.comes_to(done, Done).await;
        // One fails, and one is on its way when the core ends.
        let failed = Phone::new(PHONE, noise(42, 1_000));
        core.session("s2", Ok(Some(core.make_folder("gone"))));
        core.offer(&failed, "f.bin", Some("s2")).await.unwrap();
        mixdog_fsio::remove_dir(&Unlaned, core.path("gone")).unwrap();
        assert!(failed.sends(&core).await.is_err());
        core.offer(&phone, "big.bin", Some("s1")).await.unwrap();
        let line = phone.dial(&core, 4096);
        let cut = line.cut.clone();
        let running = phone.sending(line, Control::new());
        until("some bytes", || core.book.list(None)[0].held > 1_000_000).await;
        if !in_order {
            // What the disk has now is all the next core finds.
            let (document, saved) = (core.read(DOCUMENT), core.path("saved"));
            mixdog_fsio::write(&Unlaned, &saved, &document).unwrap();
            cut.cancel();
            until("the end of it", || core.state(phone.offer) == Waiting).await;
            mixdog_fsio::rename(&Unlaned, &saved, core.path(DOCUMENT)).unwrap();
        }
        let before = core.book.list(None);
        core.restart(in_order).await;
        assert!(running.await.unwrap().is_err());
        let after = core.book.list(None);
        assert_eq!(after.iter().map(|transfer| transfer.id).collect::<Vec<_>>(), before.iter().map(|transfer| transfer.id).collect::<Vec<_>>());
        let states: Vec<_> = ids.iter().map(|id| core.state(*id)).collect();
        assert_eq!(states, [Offered, Waiting, Paused, Refused, Cancelled, Done]);
        assert_eq!(core.now(failed.offer), (Failed, Some(FileFailure::Unwritable)));
        assert_eq!(core.state(phone.offer), Waiting);
        // The bytes are there, whatever the book says of them, and the next connection goes on behind them.
        let partial = core.names("project").into_iter().find(|name| name.ends_with(".part")).unwrap();
        let there = core.read(&format!("project/{partial}")).len();
        assert!(there >= 1_000_000, "{there}");
        phone.sends(&core).await.unwrap();
        assert!(core.read("project/big.bin") == phone.file.bytes());
    }
}

/// The file has its name, and the core ends before the phone hears of it.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_landed_is_known_after_a_crash() {
    let mut core = Core::new().await;
    let phone = Phone::new(PHONE, noise(43, 1_000));
    core.offer(&phone, "a.bin", Some("s1")).await.unwrap();
    let (line, dialled) = (phone.dial(&core, 1 << 20), std::time::Instant::now());
    let cut = line.cut.clone();
    let told = core.told.clone();
    let cuts = tokio::spawn(async move {
        // The last word is written behind the note.
        until("the note", || told.news.lock().unwrap().iter().any(|transfer| transfer.state == Done)).await;
        cut.cancel();
    });
    let _ = phone.sending(line, Control::new()).await;
    cuts.await.unwrap();
    assert!(dialled.elapsed() < Duration::from_secs(20));
    core.restart(false).await;
    assert_eq!(core.state(phone.offer), Done);
    phone.sends(&core).await.unwrap();
    assert_eq!(core.names("project"), ["a.bin"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_that_was_removed_meanwhile_is_written_off_at_the_start() {
    let mut core = Core::new().await;
    let path = core.write("a", b"hello");
    let (gone, stays) = (core.send(PHONE, &path).await.unwrap().id, core.send(OTHER, &path).await.unwrap().id);
    core.restart(false).await;
    core.book.only_phones(&[OTHER.to_owned()]).await;
    assert_eq!((core.now(gone), core.state(stays)), ((Failed, Some(FileFailure::PhoneRemoved)), Offered));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_book_that_does_not_read_is_put_aside() {
    for (text, lines) in [("{", 0), (r#"{"version":9,"transfers":[],"folders":[]}"#, 0), (r#"{"version":1,"transfers":[{"id":"x"}],"folders":[]}"#, 0)] {
        let mut core = Core::new().await;
        core.send(PHONE, &core.write("a", b"a")).await.unwrap();
        core.write(DOCUMENT, text.as_bytes());
        core.restart(false).await;
        assert_eq!(core.book.list(None).len(), lines, "{text}");
        assert!(core.send(PHONE, core.path("a").to_str().unwrap()).await.is_ok());
        core.restart(false).await;
        assert_eq!(core.book.list(None).len(), 1);
        let aside = core.names("data/files").into_iter().filter(|name| !matches!(&**name, "transfers.json" | "folders.jsonl")).count();
        assert_eq!(aside, usize::from(!text.contains("\"version\":1")), "{:?}", core.names("data/files"));
    }
}

/// A newer core ran here, and an older one is back. What the newer one had received in part nobody goes on with.
#[tokio::test(flavor = "multi_thread")]
async fn a_newer_book_still_says_where_partial_files_are() {
    let mut core = Core::new().await;
    let folder = core.make_folder("elsewhere");
    core.write(&format!("elsewhere/.coy-{}.part", "0a".repeat(16)), b"x");
    core.make_folder("data/files");
    core.write(DOCUMENT, serde_json::json!({ "version": 9, "transfers": [{}], "folders": [folder], "more": 1 }).to_string().as_bytes());
    core.restart(false).await;
    core.clock.fetch_add(2 * crate::bench::DAY, std::sync::atomic::Ordering::SeqCst);
    core.book.sweep().await;
    assert_eq!(core.names("elsewhere"), Vec::<String>::new());
}

/// Whatever is wrong with the book, the partial files of the phones are found and thrown away, and it can be written again.
#[tokio::test(flavor = "multi_thread")]
async fn no_book_at_all_costs_the_folders_of_partial_files() {
    let bytes: &[&[u8]] = &[b"", b"{", b"\xff\xfe\0", br#"{"version":1,"transfers":7,"folders":{}}"#, b"[]"];
    // A name that would be two lines, where the system has such.
    let name = if cfg!(windows) { "elsewhere" } else { "else\nwhere" };
    for wrong in bytes.iter().map(|bytes| Some(*bytes)).chain([None]) {
        let mut core = Core::new().await;
        let elsewhere = core.make_folder(name);
        core.session("s2", Ok(Some(elsewhere)));
        let phone = Phone::new(PHONE, noise(45, 10));
        core.offer(&phone, "a", Some("s2")).await.unwrap();
        core.write(&format!("{name}/.coy-{}.part", "0a".repeat(16)), b"x");
        mixdog_fsio::remove_file(&Unlaned, core.path(DOCUMENT)).unwrap();
        match wrong {
            Some(bytes) => drop(core.write(DOCUMENT, bytes)),
            // Nothing that can be read as a file.
            None => drop(core.make_folder(DOCUMENT)),
        }
        core.restart(false).await;
        core.clock.fetch_add(2 * crate::bench::DAY, std::sync::atomic::Ordering::SeqCst);
        core.book.sweep().await;
        assert_eq!(core.names(name), Vec::<String>::new(), "{wrong:?}");
        core.offer(&phone, "a", Some("s1")).await.unwrap();
        core.restart(false).await;
        assert_eq!(core.state(phone.offer), Waiting, "{wrong:?}");
    }
}

/// Nobody is told that something is agreed which the next core would not know. What changes later is written once the disk takes it.
#[tokio::test(flavor = "multi_thread")]
async fn a_disk_that_does_not_take_the_book() {
    let mut core = Core::new().await;
    let path = core.write("a", b"hello");
    let sent = core.send(PHONE, &path).await.unwrap().id;
    let (folder, aside) = (core.path("data/files"), core.path("data/aside"));
    mixdog_fsio::rename(&Unlaned, &folder, &aside).unwrap();
    core.write("data/files", b"");
    let phone = Phone::new(PHONE, noise(44, 10));
    assert_eq!(core.send(PHONE, &path).await, Err(BookError::Storage));
    assert_eq!(core.offer(&phone, "b", Some("s1")).await, Err(BookError::Storage));
    assert_eq!((core.book.list(None).len(), core.told.news.lock().unwrap().len()), (1, 1));
    assert_eq!(core.book.act(None, &sent.to_string(), Act::Cancel).await.unwrap().state, Cancelled);
    mixdog_fsio::remove_file(&Unlaned, &folder).unwrap();
    mixdog_fsio::rename(&Unlaned, &aside, &folder).unwrap();
    until("the book on the disk", || String::from_utf8(core.read(DOCUMENT)).unwrap().contains("cancelled")).await;
    core.restart(false).await;
    assert_eq!(core.state(sent), Cancelled);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_core_that_stops_takes_nothing_new() {
    let core = Core::new().await;
    let path = core.write("a", b"hello");
    core.book.stop(Duration::from_secs(1)).await;
    assert_eq!(core.send(PHONE, &path).await, Err(BookError::Stopping));
    assert_eq!(core.offer(&Phone::new(PHONE, vec![1]), "a", None).await, Err(BookError::Stopping));
}
