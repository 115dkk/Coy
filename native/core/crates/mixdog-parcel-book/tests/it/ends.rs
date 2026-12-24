//! How long the book remembers, and what it throws away.

use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::SystemTime;

use mixdog_app_protocol_params::v2::files::FileState::*;
use mixdog_parcel::Control;
use mixdog_parcel_book::Act;

use crate::bench::Core;
use crate::bench::DAY;
use crate::bench::OTHER;
use crate::bench::PHONE;
use crate::bench::Phone;
use crate::bench::noise;
use crate::bench::until;

#[tokio::test(flavor = "multi_thread")]
async fn what_ended_stays_thirty_days_and_what_did_not_stays() {
    let mut core = Core::new().await;
    let path = core.write("a", b"a");
    let (old, open) = (core.send(PHONE, &path).await.unwrap(), core.send(PHONE, &path).await.unwrap());
    core.book.act(None, &old.id.to_string(), Act::Cancel).await.unwrap();
    core.clock.fetch_add(29 * DAY, Ordering::SeqCst);
    let newer = core.send(OTHER, &path).await.unwrap();
    core.book.act(None, &newer.id.to_string(), Act::Cancel).await.unwrap();
    let there = |core: &Core| core.book.list(None).iter().map(|transfer| transfer.id).collect::<Vec<_>>();
    assert_eq!(there(&core), [newer.id, open.id, old.id], "the newest first");
    core.clock.fetch_add(DAY + 1, Ordering::SeqCst);
    core.restart(true).await;
    assert_eq!(there(&core), [newer.id, open.id]);
}

#[tokio::test(flavor = "multi_thread")]
async fn of_those_that_ended_the_newest_two_hundred_stay() {
    let core = Core::new().await;
    let path = core.write("a", b"a");
    let open = core.send(PHONE, &path).await.unwrap();
    let mut ended = Vec::new();
    for _ in 0..203 {
        let one = core.send(PHONE, &path).await.unwrap();
        core.clock.fetch_add(1, Ordering::SeqCst);
        core.book.act(None, &one.id.to_string(), Act::Cancel).await.unwrap();
        ended.push(one.id);
    }
    let there: Vec<_> = core.book.list(None).iter().map(|transfer| transfer.id).collect();
    assert_eq!(there.len(), 201);
    assert!(there.contains(&open.id) && ended[3..].iter().all(|id| there.contains(id)) && !ended[..3].iter().any(|id| there.contains(id)));
}

/// What one phone does cannot make the core forget another's: with a failed transfer its partial file would go too.
#[tokio::test(flavor = "multi_thread")]
async fn each_phone_has_its_own_two_hundred() {
    let core = Core::new().await;
    let path = core.write("a", b"a");
    let kept = core.send(PHONE, &path).await.unwrap();
    core.book.act(None, &kept.id.to_string(), Act::Cancel).await.unwrap();
    for _ in 0..201 {
        core.clock.fetch_add(1, Ordering::SeqCst);
        let one = core.send(OTHER, &path).await.unwrap();
        core.book.act(Some(OTHER), &one.id.to_string(), Act::Refuse).await.unwrap();
    }
    assert_eq!((core.book.list(Some(PHONE)).len(), core.book.list(Some(OTHER)).len()), (1, 200));
}

/// A name that the sweep would take for a partial file of its own.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_landed_is_never_swept_away() {
    let core = Core::new().await;
    let names = [format!(".coy-{}.part", "0a".repeat(16)), format!(".COY-{}", "f".repeat(32)), format!(".coy-{}.json.txt", "1".repeat(32))];
    for (at, name) in names.iter().enumerate() {
        let phone = Phone { offer: mixdog_parcel::OfferId::from_bytes([at as u8; 16]), ..Phone::new(PHONE, noise(32, 10)) };
        core.offer(&phone, name, Some("s1")).await.unwrap();
        phone.sends(&core).await.unwrap();
    }
    core.clock.fetch_add(2 * DAY, Ordering::SeqCst);
    core.book.sweep().await;
    let there = core.names("project");
    assert_eq!(there.len(), 3, "{there:?}");
}

/// The partial files of two transfers: the book knows the one, and lost the other.
#[allow(clippy::disallowed_methods, clippy::disallowed_types, reason = "a test makes files older than they are")]
#[tokio::test(flavor = "multi_thread")]
async fn a_partial_file_nobody_knows_goes_after_a_day() {
    let mut core = Core::new().await;
    let known = Phone::new(PHONE, noise(31, 3_000_000));
    core.offer(&known, "a.bin", Some("s1")).await.unwrap();
    let line = known.dial(&core, 4096);
    let cut = line.cut.clone();
    let running = known.sending(line, Control::new());
    until("some bytes", || core.book.list(None)[0].held > 100_000).await;
    cut.cancel();
    assert!(running.await.unwrap().is_err());
    core.comes_to(known.offer, Waiting).await;
    assert_eq!(core.names("project").len(), 2);

    let lost = "0123456789abcdef0123456789abcdef";
    let files = [format!("project/.coy-{lost}.part"), format!("project/.coy-{lost}.json"), "project/.coy-theme".into(), "project/notes.txt".into()];
    for name in &files {
        core.write(name, b"x");
    }
    let age = |name: &str, days: u64| {
        let file = std::fs::File::options().write(true).open(core.path(name)).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_millis(days * DAY)).unwrap();
    };
    for name in core.names("project") {
        age(&format!("project/{name}"), 2);
    }
    // One of the two was touched an hour ago.
    age(&files[1], 0);
    core.book.sweep().await;
    assert_eq!(core.names("project").len(), 6);
    age(&files[1], 2);
    core.book.sweep().await;
    let left = core.names("project");
    assert_eq!(left.len(), 4, "{left:?}");
    assert!(!left.iter().any(|name| name.contains(lost)) && left.contains(&".coy-theme".to_owned()) && left.contains(&"notes.txt".to_owned()));
    // It is known until it ends, over a restart too, and then it is gone at once.
    core.restart(true).await;
    core.book.sweep().await;
    assert_eq!(core.names("project").len(), 4);
    core.book.act(None, &known.offer.to_string(), Act::Cancel).await.unwrap();
    until("its files gone", || core.names("project").len() == 2).await;
}
