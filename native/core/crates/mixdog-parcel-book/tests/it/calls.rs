//! What clients and phones ask of the book, and what it says to them.

use mixdog_app_protocol_params::v2::files::FileFailure;
use mixdog_app_protocol_params::v2::files::FileFrom;
use mixdog_app_protocol_params::v2::files::FileState;
use mixdog_app_protocol_params::v2::files::FileState::*;
use mixdog_parcel::Why;
use mixdog_parcel_book::Act;
use mixdog_parcel_book::BookError;
use mixdog_parcel_book::MOST_OPEN;
use mixdog_parcel_book::Offered;

use crate::bench::Core;
use crate::bench::OTHER;
use crate::bench::PHONE;
use crate::bench::Phone;
use crate::bench::noise;

#[tokio::test(flavor = "multi_thread")]
async fn a_phones_file_lands_with_the_session_or_in_the_downloads() {
    let core = Core::new().await;
    core.session("bare", Ok(None));
    let content = noise(1, 300_000);
    for (session, folder) in [(Some("s1"), "project"), (None, "Downloads/Coy"), (Some("bare"), "Downloads/Coy")] {
        let mut phone = Phone::new(PHONE, content.clone());
        phone.offer = mixdog_parcel::OfferId::from_bytes([folder.len() as u8 + session.map_or(0, |session| session.len() as u8); 16]);
        core.told.news.lock().unwrap().clear();
        let agreed = core.offer(&phone, "../../휴가 영상.mp4", session).await.unwrap();
        assert_eq!((agreed.state, agreed.name.as_str(), agreed.held), (Waiting, "휴가 영상.mp4", 0));
        phone.sends(&core).await.unwrap();
        assert_eq!(core.states(), [Waiting, Moving, Done]);
        let last = core.told.news.lock().unwrap().last().unwrap().clone();
        let name = if session == Some("bare") { "휴가 영상 (2).mp4" } else { "휴가 영상.mp4" };
        assert_eq!((last.held, last.place.as_deref()), (300_000, core.path(folder).join(name).to_str()));
        assert!(core.read(&format!("{folder}/{name}")) == content);
        // The place is for this computer alone, and the stamp for the phone alone.
        let (computer, seen) = (last.for_computer(), last.for_phone());
        assert!(computer.place.is_some() && computer.stamp.is_none() && seen.place.is_none() && seen.stamp.is_some());
        assert_eq!((computer.name.as_str(), seen.name.as_str()), (name, name), "both hear what it is called there");
        let said = serde_json::to_string(&seen).unwrap();
        assert!(!said.contains(core.folder.path().to_str().unwrap()), "{said}");
    }
    assert_eq!(
        (core.names("project"), core.names("Downloads/Coy")),
        (vec!["휴가 영상.mp4".to_owned()], vec!["휴가 영상 (2).mp4".into(), "휴가 영상.mp4".into()])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_offer_again_is_the_same_offer() {
    let core = Core::new().await;
    let phone = Phone::new(PHONE, noise(2, 5_000));
    let first = core.offer(&phone, "a.bin", Some("s1")).await.unwrap();
    assert_eq!(core.offer(&phone, "a.bin", Some("s1")).await.unwrap(), first);
    let (one, two) = tokio::join!(core.offer(&phone, "a.bin", None), core.offer(&phone, "a.bin", None));
    assert_eq!((one.unwrap(), two.unwrap()), (first.clone(), first));
    phone.sends(&core).await.unwrap();
    assert_eq!(core.offer(&phone, "a.bin", Some("s1")).await.unwrap().state, Done);
    assert_eq!(core.book.list(None).len(), 1);
    // The id of another version, and the id of something the phone was offered.
    phone.file.write(|bytes| bytes.push(1));
    assert_eq!(core.offer(&phone, "a.bin", Some("s1")).await, Err(BookError::IdTaken));
    let sent = core.send(PHONE, &core.write("b.txt", b"b")).await.unwrap();
    let taken = Offered { id: sent.id.to_string(), ..phone.offered("c", None) };
    assert_eq!(core.book.offer(PHONE, taken).await, Err(BookError::IdTaken));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_offer_that_cannot_be_taken_is_refused_and_leaves_nothing() {
    let core = Core::new().await;
    core.session("old", Err(BookError::SessionArchived));
    core.session("file", Ok(Some(core.write("no-folder", b""))));
    core.session("gone", Ok(Some(core.path("nowhere").to_str().unwrap().to_owned())));
    let phone = Phone::new(PHONE, noise(3, 100));
    let good = || phone.offered("a.bin", Some("s1"));
    let refused = async |offered: Offered| core.book.offer(PHONE, offered).await.unwrap_err();
    assert_eq!(refused(phone.offered("a", Some("nobody"))).await, BookError::NoSession);
    assert_eq!(refused(phone.offered("a", Some("old"))).await, BookError::SessionArchived);
    assert!(matches!(refused(phone.offered("a", Some("file"))).await, BookError::Unwritable(_)));
    assert!(matches!(refused(phone.offered("a", Some("gone"))).await, BookError::Unwritable(_)));
    assert_eq!(refused(Offered { size: 1 << 62, ..good() }).await, BookError::NoSpace);
    for wrong in [1 << 63, u64::MAX] {
        assert!(matches!(refused(Offered { size: wrong, ..good() }).await, BookError::Invalid("size", _)));
    }
    for id in ["", "../../../../../../etc/passwd0000", "ABABABABABABABABABABABABABABABAB", "가나다라마바사아자차가나다라마바사아자차"] {
        assert!(matches!(refused(Offered { id: id.to_owned(), ..good() }).await, BookError::Invalid("id", _)), "{id}");
    }
    assert!(matches!(refused(Offered { stamp: "s".repeat(129), ..good() }).await, BookError::Invalid("stamp", _)));
    *core.told.downloads.lock().unwrap() = None;
    assert_eq!(refused(phone.offered("a", None)).await, BookError::NoDownloads);
    core.told.phones.lock().unwrap().clear();
    assert_eq!(refused(good()).await, BookError::NoSuchPhone);
    assert!(core.book.list(None).is_empty() && core.told.news.lock().unwrap().is_empty());
    assert_eq!(core.names("project"), Vec::<String>::new());
    // What a reason says to a phone names no path.
    for session in ["file", "gone"] {
        let said = refused(phone.offered("a", Some(session))).await.to_string();
        assert!(!said.contains("nowhere") && !said.contains('/'), "{said}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_name_from_a_phone_leads_nowhere() {
    let core = Core::new().await;
    for (at, (name, lands)) in
        [("../../outside", "outside"), (r"C:\Windows\nul", "_nul"), ("/", "file"), (".coy-x", ".coy-x"), ("a\u{202e}gpj.exe\n", "agpj.exe")]
            .into_iter()
            .enumerate()
    {
        let phone = Phone { offer: mixdog_parcel::OfferId::from_bytes([at as u8; 16]), ..Phone::new(PHONE, noise(4, 10)) };
        core.offer(&phone, name, Some("s1")).await.unwrap();
        phone.sends(&core).await.unwrap();
        assert!(core.names("project").contains(&lands.to_owned()), "{name:?}: {:?}", core.names("project"));
    }
    assert_eq!(core.names(""), ["data", "project"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_has_a_hundred_open_at_most() {
    let core = Core::new().await;
    let path = core.write("a.txt", b"a");
    let mut all = Vec::new();
    for _ in 0..MOST_OPEN {
        all.push(core.send(PHONE, &path).await.unwrap());
    }
    let phone = Phone::new(PHONE, noise(5, 10));
    assert_eq!(core.send(PHONE, &path).await, Err(BookError::TooMany));
    assert_eq!(core.offer(&phone, "a", None).await, Err(BookError::TooMany));
    assert!(core.send(OTHER, &path).await.is_ok(), "another phone has its own hundred");
    core.book.act(Some(PHONE), &all[7].id.to_string(), Act::Refuse).await.unwrap();
    assert!(core.offer(&phone, "a", None).await.is_ok());
}

#[cfg(unix)]
#[allow(clippy::disallowed_methods, clippy::disallowed_types, reason = "a test makes a link and a pipe")]
#[tokio::test(flavor = "multi_thread")]
async fn only_a_file_can_be_sent() {
    let core = Core::new().await;
    let file = core.write("report.pdf", b"pdf");
    let link = |name: &str, to: &str| {
        std::os::unix::fs::symlink(to, core.path(name)).unwrap();
        core.path(name).to_str().unwrap().to_owned()
    };
    assert!(std::process::Command::new("mkfifo").arg(core.path("pipe")).status().unwrap().success());
    let refused = async |path: &str| core.send(PHONE, path).await.unwrap_err();
    assert_eq!(refused(&core.make_folder("folder")).await, BookError::NotAFile);
    assert_eq!(refused(&link("to-folder", &core.make_folder("folder"))).await, BookError::NotAFile);
    assert_eq!(refused(core.path("pipe").to_str().unwrap()).await, BookError::NotAFile);
    assert_eq!(refused("/dev/zero").await, BookError::NotAFile);
    assert_eq!(refused(core.path("nothing").to_str().unwrap()).await, BookError::NoFile);
    assert_eq!(refused(&link("to-nothing", "/nowhere/at/all")).await, BookError::NoFile);
    assert!(matches!(refused("report.pdf").await, BookError::Invalid("path", _)));
    assert_eq!(core.send("a stranger", &file).await, Err(BookError::NoSuchPhone));
    assert!(core.book.list(None).is_empty());
    let sent = core.send(PHONE, &link("latest.pdf", &file)).await.unwrap();
    assert_eq!((sent.name.as_str(), sent.size, sent.state), ("latest.pdf", 3, Offered));
}

/// An answer that comes twice, or once it is over, changes nothing and is told how things stand.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_counts_once() {
    let core = Core::new().await;
    let path = core.write("a.txt", b"hello");
    let act = async |id: &str, act: Act| core.book.act(Some(PHONE), id, act).await.unwrap().state;
    let sent = core.send(PHONE, &path).await.unwrap();
    let id = sent.id.to_string();
    assert_eq!(act(&id, Act::Accept).await, Waiting);
    let news = core.told.news.lock().unwrap().len();
    assert_eq!((act(&id, Act::Accept).await, act(&id, Act::Refuse).await), (Waiting, Waiting));
    assert_eq!(core.told.news.lock().unwrap().len(), news, "nothing to tell");
    let phone = Phone::new(PHONE, Vec::new());
    assert_eq!(phone.receives(&core, &sent).await.unwrap().name, "a.txt");
    core.comes_to(sent.id, Done).await;
    for late in [Act::Accept, Act::Refuse, Act::Pause, Act::Resume, Act::Cancel] {
        assert_eq!(act(&id, late).await, Done, "{late:?}");
    }

    let refused = core.send(PHONE, &path).await.unwrap().id.to_string();
    assert_eq!((act(&refused, Act::Refuse).await, act(&refused, Act::Accept).await, act(&refused, Act::Cancel).await), (Refused, Refused, Refused));
    let withdrawn = core.send(PHONE, &path).await.unwrap().id.to_string();
    assert_eq!(core.book.act(None, &withdrawn, Act::Cancel).await.unwrap().state, Cancelled);
    assert_eq!(act(&withdrawn, Act::Accept).await, Cancelled);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_transfer_of_another_phone_is_none() {
    let core = Core::new().await;
    let (phone, other) = (Phone::new(PHONE, noise(6, 50_000)), Phone::new(OTHER, noise(7, 40_000)));
    let sent = core.send(PHONE, &core.write("a.txt", b"hello")).await.unwrap();
    core.book.act(Some(PHONE), &sent.id.to_string(), Act::Accept).await.unwrap();
    core.offer(&phone, "mine.bin", Some("s1")).await.unwrap();
    assert!(core.book.list(Some(OTHER)).is_empty() && core.book.list(Some(PHONE)).len() == 2);
    let nothing = mixdog_parcel::OfferId::from_bytes([9; 16]).to_string();
    for id in [sent.id.to_string(), phone.offer.to_string(), nothing, "x".into()] {
        for act in [Act::Accept, Act::Refuse, Act::Pause, Act::Resume, Act::Cancel] {
            assert_eq!(core.book.act(Some(OTHER), &id, act).await, Err(BookError::Unknown));
        }
    }
    let as_other = Phone { id: OTHER.into(), offer: phone.offer, file: phone.file.clone(), disk: Default::default() };
    assert_eq!(as_other.sends(&core).await.unwrap_err().why(), Some(Why::UnknownOffer));
    assert_eq!(as_other.receives(&core, &sent).await.unwrap_err().why(), Some(Why::UnknownOffer));

    // Even the same id is another transfer, and neither meets the other in the folder.
    let same_id = Phone { offer: phone.offer, ..other };
    assert_eq!(core.offer(&same_id, "theirs.bin", Some("s1")).await.unwrap().state, Waiting);
    let (one, two) = tokio::join!(phone.sends(&core), same_id.sends(&core));
    one.unwrap();
    two.unwrap();
    assert!(core.read("project/mine.bin") == phone.file.bytes() && core.read("project/theirs.bin") == same_id.file.bytes());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_phone_takes_its_transfers_with_it() {
    let core = Core::new().await;
    let phone = Phone::new(PHONE, noise(8, 3_000_000));
    let done = core.send(PHONE, &core.write("a.txt", b"hello")).await.unwrap();
    core.book.act(Some(PHONE), &done.id.to_string(), Act::Refuse).await.unwrap();
    let offered = core.send(PHONE, core.path("a.txt").to_str().unwrap()).await.unwrap();
    let others = core.send(OTHER, core.path("a.txt").to_str().unwrap()).await.unwrap();
    core.offer(&phone, "big.bin", Some("s1")).await.unwrap();
    // It holds part of the file when the phone goes.
    let line = phone.dial(&core, 4096);
    let cut = line.cut.clone();
    let sending = phone.sending(line, mixdog_parcel::Control::new());
    crate::bench::until("a partial file", || core.names("project").len() == 1 && core.book.list(Some(PHONE))[0].held > 0).await;
    cut.cancel();
    core.book.phone_removed(PHONE).await;
    let gone = (Failed, Some(FileFailure::PhoneRemoved));
    assert_eq!((core.now(phone.offer), core.now(offered.id)), (gone, gone));
    assert_eq!((core.state(done.id), core.state(others.id)), (Refused, FileState::Offered));
    assert!(sending.await.unwrap().is_err());
    crate::bench::until("an empty folder", || core.names("project").is_empty()).await;
    assert_eq!(core.book.act(None, &phone.offer.to_string(), Act::Resume).await.unwrap().state, Failed);
}

/// The gateway lets go of a phone and tells the book of it, whatever the book is doing for that phone just then.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_that_is_removed_while_it_offers_leaves_nothing() {
    for (question, is_offer) in [(1, true), (2, true), (1, false), (2, false), (3, false)] {
        let mut core = Core::new().await;
        let path = core.write("a.txt", b"hello");
        let phone = Phone::new(PHONE, noise(9, 10));
        let (told, book) = (core.told.clone(), core.book.clone());
        let removed = Box::new(move || {
            told.phones.lock().unwrap().clear();
            let removal =
                std::thread::spawn(move || tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(book.phone_removed(PHONE)));
            removal.join().unwrap();
        });
        *core.told.at_question.lock().unwrap() = Some((question, removed));
        let answer = if is_offer { core.offer(&phone, "b.bin", Some("s1")).await } else { core.send(PHONE, &path).await };
        assert_eq!(answer, Err(BookError::NoSuchPhone), "{question} {is_offer}");
        assert!(core.book.list(None).is_empty() && core.told.news.lock().unwrap().is_empty(), "{question} {is_offer}");
        core.restart(false).await;
        assert!(core.book.list(None).is_empty(), "{question} {is_offer}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_note_and_the_sender_go_with_the_file() {
    let core = Core::new().await;
    let from = FileFrom::Agent { session: "s1".into() };
    let sent = core.book.send(PHONE, &core.write("app.apk", b"apk"), Some("the build".into()), from.clone()).await.unwrap();
    let seen = sent.for_phone();
    assert_eq!((seen.note.as_deref(), seen.from, seen.state), (Some("the build"), from, FileState::Offered));
    assert_eq!(core.book.send(PHONE, &core.write("b", b"b"), Some(" \n".into()), FileFrom::Person).await.unwrap().note, None);
    // A phone's words are cut and cleaned as its names are.
    let phone = Phone::new(PHONE, vec![1]);
    let note = Some(format!("a\u{202e}b\u{200b}{}", "가".repeat(600)));
    let offered = core.book.offer(PHONE, Offered { note, ..phone.offered("c", None) }).await.unwrap();
    assert_eq!(offered.note, Some(format!("ab{}", "가".repeat(498))));
}
