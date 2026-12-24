//! What a connection of a phone gets, and what becomes of a transfer while connections come and go.

use std::time::Duration;

use mixdog_app_protocol_params::v2::files::FileFailure;
use mixdog_app_protocol_params::v2::files::FileState::*;
use mixdog_parcel::Control;
use mixdog_parcel::Role;
use mixdog_parcel::Source as _;
use mixdog_parcel::Why;
use mixdog_parcel::already_landed;
use mixdog_parcel::open;
use mixdog_parcel::refuse;
use mixdog_parcel_book::Act;
use mixdog_parcel_book::Transfer;
use mixdog_parcel_folder::FileSource;
use mixdog_rt::time;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;

use crate::bench::Core;
use crate::bench::PHONE;
use crate::bench::Phone;
use crate::bench::noise;
use crate::bench::until;

fn held(core: &Core, id: mixdog_parcel::OfferId) -> u64 {
    core.book.list(None).into_iter().find(|transfer| transfer.id == id).unwrap().held
}

/// A file that was offered to the phone and that it wants.
async fn agreed(core: &Core, name: &str, content: &[u8]) -> Transfer {
    let sent = core.send(PHONE, &core.write(name, content)).await.unwrap();
    core.book.act(Some(PHONE), &sent.id.to_string(), Act::Accept).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_for_nothing_hears_so() {
    let core = Core::new().await;
    let phone = Phone::new(PHONE, noise(11, 1_000));
    let any = core.send(PHONE, &core.write("x", b"x")).await.unwrap();
    let refused = async |id: mixdog_parcel::OfferId, role: Role| {
        let ended = match role {
            Role::Sender => Phone { offer: id, ..Phone::new(PHONE, noise(11, 1_000)) }.sends(&core).await.unwrap_err(),
            Role::Receiver => phone.receives(&core, &Transfer { id, ..any.clone() }).await.unwrap_err(),
        };
        ended.why()
    };
    let unknown = Some(Why::UnknownOffer);
    assert_eq!(refused(mixdog_parcel::OfferId::from_bytes([1; 16]), Role::Sender).await, unknown);
    // Offered and not answered, refused, cancelled, and the wrong way round.
    let path = core.write("a.txt", b"hello");
    let sent = core.send(PHONE, &path).await.unwrap();
    assert_eq!(refused(sent.id, Role::Receiver).await, unknown);
    core.book.act(Some(PHONE), &sent.id.to_string(), Act::Accept).await.unwrap();
    assert_eq!(refused(sent.id, Role::Sender).await, unknown);
    core.book.act(Some(PHONE), &sent.id.to_string(), Act::Cancel).await.unwrap();
    assert_eq!(refused(sent.id, Role::Receiver).await, unknown);
    let done = agreed(&core, "b.txt", b"hello").await;
    phone.receives(&core, &done).await.unwrap();
    assert_eq!(refused(done.id, Role::Receiver).await, unknown, "the phone has it");
    assert_eq!(phone.disk.landed().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_that_does_not_say_what_it_is_for_ends() {
    let core = Core::new().await;
    let phone = Phone::new(PHONE, Vec::new());
    let mut silent = phone.dial(&core, 4096);
    let mut heard = Vec::new();
    time::timeout(Duration::from_secs(5), silent.near.read_to_end(&mut heard)).await.expect("it is closed").unwrap();
    assert!(heard.is_empty());
    for garbage in [&b"GET / HTTP/1.1\r\n\r\n"[..], &[1, 0, 0, 0, 2, b'{', b'}'], &[4, 0, 0, 0, 0]] {
        let mut line = phone.dial(&core, 4096);
        line.near.write_all(garbage).await.unwrap();
        line.near.shutdown().await.unwrap();
        heard.clear();
        time::timeout(Duration::from_secs(5), line.near.read_to_end(&mut heard)).await.expect("it is closed").unwrap();
        assert!(String::from_utf8_lossy(&heard).contains("protocol"), "{heard:?}");
    }
}

/// The phone's end of the first line hangs, as after a change of network: nobody closes it, and the core cannot know.
#[tokio::test(flavor = "multi_thread")]
async fn a_newer_connection_takes_the_place_of_an_older() {
    let core = Core::new().await;
    let phone = Phone::new(PHONE, noise(12, 2_000_000));
    core.offer(&phone, "a.bin", Some("s1")).await.unwrap();
    let slow = Control::new();
    let first = phone.dial(&core, 1024);
    let first_cut = first.cut.clone();
    let hangs = phone.sending(first, slow.clone());
    until("some bytes", || held(&core, phone.offer) > 100_000).await;
    slow.pause();
    core.told.news.lock().unwrap().clear();
    let second = phone.sends(&core).await;
    assert!(second.is_ok(), "{second:?}");
    assert!(first_cut.is_cancelled() && hangs.await.unwrap().is_err());
    assert_eq!(core.states(), [Moving, Done], "nobody heard that it waited");
    assert!(core.read("project/a.bin") == phone.file.bytes());

    // The other way.
    let sent = agreed(&core, "b.bin", &noise(13, 2_000_000)).await;
    let slow = Control::new();
    let hangs = phone.receiving(phone.dial(&core, 1024), &sent, slow.clone());
    until("some bytes", || held(&core, sent.id) > 100_000).await;
    slow.pause();
    let taker = Phone::new(PHONE, Vec::new());
    assert!(taker.receives(&core, &sent).await.is_ok());
    assert!(hangs.await.unwrap().is_err());
    assert_eq!((core.state(sent.id), taker.disk.landed()[0].1.len()), (Done, 2_000_000));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_break_costs_only_the_bytes_that_were_under_way() {
    let core = Core::new().await;
    let phone = Phone::new(PHONE, noise(14, 16_000_000));
    core.offer(&phone, "up.bin", Some("s1")).await.unwrap();
    let sent = agreed(&core, "down.bin", &noise(15, 48_000_000)).await;
    // What the core has sent runs ahead of what the phone has, by a window that the phone writes down when the line breaks.
    let on_the_phone = || (phone.disk.held(sent.id).len() + phone.disk.unsaved(sent.id)) as u64;
    let mut before = (0, 0);
    for _ in 0..4 {
        let (up, down) = (phone.dial(&core, 4096), phone.dial(&core, 4096));
        let cuts = (up.cut.clone(), down.cut.clone());
        let (up, down) = (phone.sending(up, Control::new()), phone.receiving(down, &sent, Control::new()));
        until("more of both", || held(&core, phone.offer) > before.0 + 300_000 && on_the_phone() > before.1 + 300_000).await;
        cuts.0.cancel();
        cuts.1.cancel();
        assert!(up.await.unwrap().unwrap_err().worth_another_try() && down.await.unwrap().unwrap_err().worth_another_try());
        until("the wait for the phone", || core.state(phone.offer) == Waiting && core.state(sent.id) == Waiting).await;
        before = (held(&core, phone.offer), on_the_phone());
    }
    phone.sends(&core).await.unwrap();
    phone.receives(&core, &sent).await.unwrap();
    assert!(core.read("project/up.bin") == phone.file.bytes() && phone.disk.landed()[0].1 == noise(15, 48_000_000));
    // Every new connection went on where the last one had come to.
    let begun = phone.disk.begun();
    assert!(begun.len() == 5 && begun.is_sorted() && begun[4] >= 900_000, "{begun:?}");
    assert_eq!(core.names("project"), ["up.bin"]);
}

/// The file has landed and the phone has not heard of it: both ways round, the second connection only brings the word.
#[tokio::test(flavor = "multi_thread")]
async fn a_lost_last_word_does_not_bring_the_file_twice() {
    let core = Core::new().await;
    let phone = Phone::new(PHONE, noise(16, 10_000));
    core.offer(&phone, "a.bin", Some("s1")).await.unwrap();
    phone.sends(&core).await.unwrap();
    assert!(phone.sends(&core).await.is_ok(), "the phone asks again");
    assert_eq!(core.names("project"), ["a.bin"]);

    let sent = agreed(&core, "b.bin", b"hello").await;
    let mut line = phone.dial(&core, 4096);
    open(&mut line.near, sent.id, Role::Receiver).await.unwrap();
    already_landed(line.near).await.unwrap();
    core.comes_to(sent.id, Done).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pause_of_either_side_holds_a_transfer_until_it_is_resumed() {
    for by in [None, Some(PHONE)] {
        let core = Core::new().await;
        let phone = Phone::new(PHONE, noise(17, 6_000_000));
        core.offer(&phone, "up.bin", Some("s1")).await.unwrap();
        let sent = agreed(&core, "down.bin", &noise(18, 20_000_000)).await;
        let ids = [phone.offer, sent.id];
        let act = async |act: Act| {
            for id in ids {
                core.book.act(by, &id.to_string(), act).await.unwrap();
            }
        };
        let (up, down) = (phone.dial(&core, 4096), phone.dial(&core, 4096));
        let cuts = [up.cut.clone(), down.cut.clone()];
        let (up, down) = (phone.sending(up, Control::new()), phone.receiving(down, &sent, Control::new()));
        until("some of both", || ids.iter().all(|id| held(&core, *id) > 100_000)).await;
        // A short one keeps the connections.
        act(Act::Pause).await;
        assert!(ids.iter().all(|id| core.state(*id) == Paused));
        act(Act::Resume).await;
        assert!(ids.iter().all(|id| core.state(*id) == Moving) && !cuts.iter().any(|cut| cut.is_cancelled()));
        // A longer one lets them go, with what has come, and nobody hears of a wait.
        act(Act::Pause).await;
        core.told.news.lock().unwrap().clear();
        until("the end of the connections", || cuts.iter().all(|cut| cut.is_cancelled())).await;
        assert!(up.await.unwrap().is_err() && down.await.unwrap().is_err());
        time::sleep(Duration::from_millis(50)).await;
        assert!(ids.iter().all(|id| core.state(*id) == Paused) && !core.states().contains(&Waiting));
        act(Act::Resume).await;
        assert!(ids.iter().all(|id| core.state(*id) == Waiting));
        phone.sends(&core).await.unwrap();
        phone.receives(&core, &sent).await.unwrap();
        for id in ids {
            core.comes_to(id, Done).await;
        }
        assert!(phone.disk.begun()[1] > 100_000);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_of_either_side_ends_it_for_both_and_leaves_nothing() {
    for by in [None, Some(PHONE)] {
        let core = Core::new().await;
        let phone = Phone::new(PHONE, noise(19, 3_000_000));
        core.offer(&phone, "up.bin", Some("s1")).await.unwrap();
        let sent = agreed(&core, "down.bin", &noise(20, 20_000_000)).await;
        let (up, down) = (phone.dial(&core, 4096), phone.dial(&core, 4096));
        let (up, down) = (phone.sending(up, Control::new()), phone.receiving(down, &sent, Control::new()));
        until("some of both", || held(&core, phone.offer) > 100_000 && held(&core, sent.id) > 100_000).await;
        for id in [phone.offer, sent.id] {
            assert_eq!(core.book.act(by, &id.to_string(), Act::Cancel).await.unwrap().state, Cancelled);
        }
        assert_eq!((up.await.unwrap().unwrap_err().why(), down.await.unwrap().unwrap_err().why()), (Some(Why::Cancelled), Some(Why::Cancelled)));
        until("an empty folder", || core.names("project").is_empty()).await;
        assert!(phone.disk.held(sent.id).is_empty() && phone.disk.landed().is_empty());
        assert_eq!((core.state(phone.offer), core.state(sent.id)), (Cancelled, Cancelled));
    }
}

/// Cancelled over the bytes' own connection, and while there is none.
#[tokio::test(flavor = "multi_thread")]
async fn a_transfer_is_cancelled_wherever_it_stands() {
    let core = Core::new().await;
    let phone = Phone::new(PHONE, noise(21, 3_000_000));
    core.offer(&phone, "a.bin", Some("s1")).await.unwrap();
    let control = Control::new();
    let running = phone.sending(phone.dial(&core, 4096), control.clone());
    until("some bytes", || held(&core, phone.offer) > 100_000).await;
    control.cancel();
    assert!(running.await.unwrap().is_err());
    core.comes_to(phone.offer, Cancelled).await;

    let phone = Phone::new(PHONE, noise(22, 2_000_000));
    core.offer(&phone, "b.bin", Some("s1")).await.unwrap();
    let line = phone.dial(&core, 4096);
    let cut = line.cut.clone();
    let running = phone.sending(line, Control::new());
    until("some bytes", || held(&core, phone.offer) > 100_000).await;
    cut.cancel();
    assert!(running.await.unwrap().is_err());
    core.comes_to(phone.offer, Waiting).await;
    assert!(!core.names("project").is_empty(), "what came is kept");
    core.book.act(None, &phone.offer.to_string(), Act::Cancel).await.unwrap();
    until("an empty folder", || core.names("project").is_empty()).await;
}

/// The thread of the last connection still has the partial file in its hand when the person cancels.
#[allow(clippy::disallowed_methods, clippy::disallowed_types, reason = "a test holds the lock of a file")]
#[tokio::test(flavor = "multi_thread")]
async fn a_partial_file_that_is_not_let_go_yet_goes_a_moment_later() {
    let core = Core::new().await;
    let phone = Phone::new(PHONE, noise(27, 2_000_000));
    core.offer(&phone, "a.bin", Some("s1")).await.unwrap();
    let line = phone.dial(&core, 4096);
    let cut = line.cut.clone();
    let running = phone.sending(line, Control::new());
    until("some bytes", || held(&core, phone.offer) > 100_000).await;
    cut.cancel();
    assert!(running.await.unwrap().is_err());
    core.comes_to(phone.offer, Waiting).await;
    let partial = core.names("project").into_iter().find(|name| name.ends_with(".part")).unwrap();
    let in_hand = std::fs::File::options().write(true).open(core.path("project").join(partial)).unwrap();
    in_hand.lock().unwrap();
    core.book.act(None, &phone.offer.to_string(), Act::Cancel).await.unwrap();
    time::sleep(Duration::from_millis(100)).await;
    assert_eq!(core.names("project").len(), 2);
    drop(in_hand);
    until("an empty folder", || core.names("project").is_empty()).await;
}

/// What a person can see to is seen to, and the transfer goes on with what it has.
#[tokio::test(flavor = "multi_thread")]
async fn a_failure_that_was_seen_to_goes_on() {
    let core = Core::new().await;
    let phone = Phone::new(PHONE, noise(23, 500_000));
    core.offer(&phone, "a.bin", Some("s1")).await.unwrap();
    mixdog_fsio::rename(&mixdog_fsio::Unlaned, core.path("project"), core.path("away")).unwrap();
    assert_eq!(phone.sends(&core).await.unwrap_err().why(), Some(Why::Unwritable));
    assert_eq!(core.now(phone.offer), (Failed, Some(FileFailure::Unwritable)));
    assert_eq!(phone.sends(&core).await.unwrap_err().why(), Some(Why::UnknownOffer), "not before somebody says so");
    mixdog_fsio::rename(&mixdog_fsio::Unlaned, core.path("away"), core.path("project")).unwrap();
    assert_eq!(core.book.act(None, &phone.offer.to_string(), Act::Resume).await.unwrap().state, Waiting);
    phone.sends(&core).await.unwrap();
    assert_eq!(core.now(phone.offer), (Done, None));

    let sent = agreed(&core, "b.bin", b"hello").await;
    mixdog_fsio::remove_file(&mixdog_fsio::Unlaned, core.path("b.bin")).unwrap();
    assert_eq!(phone.receives(&core, &sent).await.unwrap_err().why(), Some(Why::Unreadable));
    assert_eq!(core.now(sent.id), (Failed, Some(FileFailure::Unreadable)));
    // Another file under the name is another file.
    core.write("b.bin", b"other");
    core.book.act(Some(PHONE), &sent.id.to_string(), Act::Resume).await.unwrap();
    assert_eq!(phone.receives(&core, &sent).await.unwrap_err().why(), Some(Why::Changed));
    until("the word of the change", || core.now(sent.id) == (Failed, Some(FileFailure::Changed))).await;
    assert_eq!(core.book.act(None, &sent.id.to_string(), Act::Resume).await.unwrap().state, Failed, "it has to be offered again");
    assert!(phone.disk.landed().is_empty());
}

/// A phone that takes whatever source it is named, as no app of ours does. The person offered one version of the file, once.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_cannot_read_what_became_of_a_file_it_was_offered() {
    let core = Core::new().await;
    let sent = agreed(&core, "notes.txt", b"for the phone").await;
    let now = FileSource::open(core.write("notes.txt", b"what was written later")).unwrap().facts().unwrap();
    let greedy = Phone::new(PHONE, Vec::new());
    let ended = greedy.receives(&core, &Transfer { size: now.size, stamp: now.stamp, ..sent.clone() }).await;
    assert_eq!(ended.unwrap_err().why(), Some(Why::Changed), "{:?}", greedy.disk.landed());
    assert_eq!(core.now(sent.id), (Failed, Some(FileFailure::Changed)));
}

/// However a transfer ends that nobody can go on with, its partial file goes with it.
#[tokio::test(flavor = "multi_thread")]
async fn an_end_beside_a_break_leaves_no_partial_file() {
    let core = Core::new().await;
    // The person cancels it in the moment in which its line breaks.
    for round in 0..40 {
        let phone = Phone { offer: mixdog_parcel::OfferId::from_bytes([round; 16]), ..Phone::new(PHONE, noise(25, 400_000)) };
        core.offer(&phone, "a.bin", Some("s1")).await.unwrap();
        let line = phone.dial(&core, 4096);
        let cut = line.cut.clone();
        let running = phone.sending(line, Control::new());
        until("a partial file", || !core.names("project").is_empty()).await;
        cut.cancel();
        core.book.act(None, &phone.offer.to_string(), Act::Cancel).await.unwrap();
        assert!(running.await.unwrap().is_err());
        assert_eq!(core.state(phone.offer), Cancelled);
        until("an empty folder", || core.names("project").is_empty()).await;
    }
    // The phone has forgotten what it offered.
    let phone = Phone::new(PHONE, noise(26, 3_000_000));
    core.offer(&phone, "b.bin", Some("s1")).await.unwrap();
    let line = phone.dial(&core, 4096);
    let cut = line.cut.clone();
    let running = phone.sending(line, Control::new());
    until("some bytes", || held(&core, phone.offer) > 100_000).await;
    cut.cancel();
    assert!(running.await.unwrap().is_err());
    core.comes_to(phone.offer, Waiting).await;
    let mut line = phone.dial(&core, 4096);
    open(&mut line.near, phone.offer, Role::Sender).await.unwrap();
    refuse(line.near, Why::UnknownOffer, None).await;
    until("the end of it", || core.now(phone.offer) == (Failed, Some(FileFailure::UnknownOffer))).await;
    until("an empty folder", || core.names("project").is_empty()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn how_far_it_is_is_told_twice_a_second() {
    let core = Core::new().await;
    let phone = Phone::new(PHONE, noise(24, 6_000_000));
    core.offer(&phone, "a.bin", Some("s1")).await.unwrap();
    let mut line = phone.dial(&core, 4096);
    // A line of two megabytes a second.
    let (near, mut far) = tokio::io::duplex(4096);
    let mut to_core = std::mem::replace(&mut line.near, near);
    let wire = tokio::spawn(async move {
        let mut piece = vec![0; 20_000];
        loop {
            tokio::select! {
                read = far.read(&mut piece) => match read {
                    Ok(read) if read > 0 => {
                        to_core.write_all(&piece[..read]).await.unwrap();
                        time::sleep(Duration::from_micros(read as u64 / 2)).await;
                    }
                    _ => return,
                },
                word = to_core.read_u8() => match word {
                    Ok(byte) => far.write_u8(byte).await.unwrap(),
                    Err(_) => return,
                },
            }
        }
    });
    let begun = std::time::Instant::now();
    phone.sending(line, Control::new()).await.unwrap().unwrap();
    let took = begun.elapsed().as_secs_f64();
    let news = core.told.news.lock().unwrap().iter().filter(|transfer| transfer.state == Moving).count();
    assert!(news >= 3 && news as f64 <= took * 2.0 + 3.0, "{news} in {took} s");
    let steps: Vec<u64> = core.told.news.lock().unwrap().iter().map(|transfer| transfer.held).collect();
    assert!(steps.is_sorted(), "{steps:?}");
    wire.abort();
}
