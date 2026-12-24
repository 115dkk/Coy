//! The disk of this computer, which phones never fill.

use std::time::Duration;

use mixdog_app_protocol_params::v2::files::FileFailure;
use mixdog_app_protocol_params::v2::files::FileState::*;
use mixdog_parcel::Control;
use mixdog_parcel::OfferId;
use mixdog_parcel::Why;
use mixdog_parcel_book::Act;
use mixdog_parcel_book::BookError;
use mixdog_rt::time;

use crate::bench::Core;
use crate::bench::OTHER;
use crate::bench::PHONE;
use crate::bench::Phone;
use crate::bench::noise;
use crate::bench::until;

const MB: u64 = 1_000_000;

fn phone(id: &str, nth: u8, size: u64) -> Phone {
    Phone { offer: OfferId::from_bytes([nth; 16]), ..Phone::new(id, noise(u64::from(nth), usize::try_from(size).unwrap())) }
}

/// Of a disk of 100 MB 5 stay free, and what others were promised is not promised twice.
#[tokio::test(flavor = "multi_thread")]
async fn an_offer_finds_the_room_that_others_leave() {
    let core = Core::new().await;
    let elsewhere = core.make_folder("elsewhere");
    core.session("s2", Ok(Some(elsewhere)));
    *core.told.disk.lock().unwrap() = Some((15 * MB, 100 * MB));
    let one = phone(PHONE, 1, 10 * MB + 1);
    assert_eq!(core.offer(&one, "a", Some("s1")).await, Err(BookError::NoSpace), "the reserve");
    let (first, second, third) = (phone(PHONE, 2, 6 * MB), phone(OTHER, 3, 4 * MB + 1), phone(OTHER, 4, 4 * MB));
    core.offer(&first, "a", Some("s1")).await.unwrap();
    assert_eq!(core.offer(&second, "b", Some("s2")).await, Err(BookError::NoSpace), "another folder of the same disk");
    core.offer(&third, "b", Some("s2")).await.unwrap();
    // What ended needs nothing any more.
    core.book.act(None, &first.offer.to_string(), Act::Cancel).await.unwrap();
    core.offer(&second, "b", Some("s2")).await.unwrap();
    // Two at a time: one of them gets it.
    core.book.act(None, &second.offer.to_string(), Act::Cancel).await.unwrap();
    let (one, other) = (phone(PHONE, 5, 6 * MB), phone(OTHER, 6, 6 * MB));
    let (one, other) = tokio::join!(core.offer(&one, "c", None), core.offer(&other, "d", None));
    assert_eq!([&one, &other].iter().filter(|offered| offered.is_ok()).count(), 1, "{one:?} {other:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_finds_the_room_that_is_left_by_then() {
    let mut core = Core::new().await;
    *core.told.disk.lock().unwrap() = Some((25 * MB, 100 * MB));
    let (one, other) = (phone(PHONE, 1, 10 * MB), phone(OTHER, 2, 10 * MB));
    core.offer(&one, "a.bin", Some("s1")).await.unwrap();
    core.offer(&other, "b.bin", Some("s1")).await.unwrap();
    // Somebody else needs the disk, and the next core knows as much of the promises as this one.
    *core.told.disk.lock().unwrap() = Some((24 * MB, 100 * MB));
    core.restart(true).await;
    assert_eq!(one.sends(&core).await.unwrap_err().why(), Some(Why::NoSpace));
    assert_eq!(core.now(one.offer), (Failed, Some(FileFailure::NoSpace)));
    // That one is out of it, so there is room for the other.
    other.sends(&core).await.unwrap();
    *core.told.disk.lock().unwrap() = Some((15 * MB, 100 * MB));
    core.book.act(Some(PHONE), &one.offer.to_string(), Act::Resume).await.unwrap();
    one.sends(&core).await.unwrap();
    assert!(core.read("project/a.bin") == one.file.bytes());
}

/// A download beside it, or a build.
#[tokio::test(flavor = "multi_thread")]
async fn a_disk_that_others_fill_stops_a_file_before_its_reserve() {
    let core = Core::new().await;
    *core.told.disk.lock().unwrap() = Some((100 * MB, 100 * MB));
    let phone = phone(PHONE, 1, 60 * MB);
    core.offer(&phone, "a.bin", Some("s1")).await.unwrap();
    let running = phone.sending(phone.dial(&core, 4096), Control::new());
    until("some bytes", || core.book.list(None)[0].held > MB).await;
    *core.told.disk.lock().unwrap() = Some((5 * MB, 100 * MB));
    let ended = time::timeout(Duration::from_secs(10), running).await.unwrap().unwrap().unwrap_err();
    assert_eq!(ended.why(), Some(Why::NoSpace));
    core.comes_to(phone.offer, Failed).await;
    assert_eq!(core.now(phone.offer), (Failed, Some(FileFailure::NoSpace)));
    let held = core.book.list(None)[0].held;
    assert!(held > 0 && held < 60 * MB, "{held}");
    // The person makes room, and only the rest comes.
    *core.told.disk.lock().unwrap() = Some((100 * MB, 100 * MB));
    core.book.act(None, &phone.offer.to_string(), Act::Resume).await.unwrap();
    phone.sends(&core).await.unwrap();
    assert!(core.read("project/a.bin") == phone.file.bytes());
}
