//! A file on one disk, a folder on another, and connections that break between them.

use std::path::Path;

use mixdog_fsio::Unlaned;
use mixdog_parcel::Control;
use mixdog_parcel::Ended;
use mixdog_parcel::Landed;
use mixdog_parcel::Offer;
use mixdog_parcel::Progress;
use mixdog_parcel::Sent;
use mixdog_parcel::Why;
use mixdog_parcel::receive;
use mixdog_parcel::send;
use mixdog_parcel::testing::Threads;
use mixdog_parcel_folder::FileSource;
use mixdog_parcel_folder::FolderStore;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio::sync::watch;

use crate::support::folder;
use crate::support::names;
use crate::support::noise;
use crate::support::offer;
use crate::support::partial_and_record;
use crate::support::read;
use crate::support::write;

/// One connection, which breaks once `cut` bytes have come from the sender.
async fn connect(path: &Path, folder: &Path, offer: &Offer, cut: usize) -> (Result<Sent, Ended>, Result<Landed, Ended>) {
    let (near, near_wire) = tokio::io::duplex(1 << 16);
    let (far, far_wire) = tokio::io::duplex(1 << 16);
    let threads = Threads::default();
    let source = Box::new(FileSource::open(path).unwrap());
    let store = Box::new(FolderStore::open(folder, offer).unwrap());
    let progress = || watch::Sender::new(Progress::default());
    let wire = async {
        let ((mut from_near, mut to_near), (mut from_far, mut to_far)) = (tokio::io::split(near_wire), tokio::io::split(far_wire));
        let mut there = (&mut from_near).take(cut as u64);
        tokio::select! {
            _ = async {
                let copied = tokio::io::copy(&mut there, &mut to_far).await;
                // The sender has closed: the rest of the answers still goes back.
                if copied.is_ok_and(|copied| copied < cut as u64) {
                    let _ = to_far.shutdown().await;
                    std::future::pending::<()>().await;
                }
            } => {}
            _ = tokio::io::copy(&mut from_far, &mut to_near) => {}
        }
    };
    let ended =
        tokio::join!(send(near, source, &threads, Control::new(), progress()), receive(far, store, offer.facts(), &threads, Control::new(), progress()), wire,);
    // The jobs hold the files, and the partial one is locked.
    while threads.at_work() > 0 {
        tokio::task::yield_now().await;
    }
    (ended.0, ended.1)
}

#[tokio::test]
async fn a_file_goes_from_disk_to_disk_over_lines_that_break() {
    let (folder, outside) = (folder(), folder());
    let content = noise(1, 5_000_000);
    let path = outside.path().join("source");
    write(&path, &content);
    let offer = offer(1, &path, "Урок 1.mp4");
    let (partial, _) = partial_and_record(folder.path(), 1);
    let mut held = 0;
    for cut in [1_700_000, 1_300_000] {
        let (sent, landed) = connect(&path, folder.path(), &offer, cut).await;
        assert!(sent.unwrap_err().worth_another_try() && landed.unwrap_err().worth_another_try());
        let now = read(&partial).len();
        // All that came but for a block that was cut and the words between them.
        assert!((held + cut - 270_000..held + cut).contains(&now), "{held}, {now}");
        held = now;
    }
    let (sent, landed) = connect(&path, folder.path(), &offer, usize::MAX).await;
    assert_eq!(sent, Ok(Sent { size: 5_000_000 }));
    assert_eq!(landed.unwrap().name, "Урок 1.mp4");
    assert!(read(folder.path().join("Урок 1.mp4")) == content);
    assert_eq!(names(folder.path()), ["Урок 1.mp4"]);
}

#[tokio::test]
async fn a_file_that_was_written_to_is_told_and_leaves_nothing() {
    let (folder, outside) = (folder(), folder());
    let path = outside.path().join("source");
    write(&path, &noise(1, 3_000_000));
    let offer = offer(1, &path, "a.bin");
    connect(&path, folder.path(), &offer, 1_000_000).await.1.unwrap_err();
    assert_eq!(names(folder.path()).len(), 2);
    mixdog_fsio::OpenOptions::new().write(true).open(&Unlaned, &path).unwrap().write_all_at(&Unlaned, 3_000_000, b"more").unwrap();
    let (sent, landed) = connect(&path, folder.path(), &offer, usize::MAX).await;
    assert_eq!((sent.unwrap_err().why(), landed.unwrap_err().why()), (Some(Why::Changed), Some(Why::Changed)));
    assert_eq!(names(folder.path()), [""; 0]);
}
