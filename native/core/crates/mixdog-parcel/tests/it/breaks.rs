//! The line breaks after every byte count, both ways, and the transfer goes on.

use mixdog_parcel::Ended;
use mixdog_parcel::Role;

use crate::support::Cut;
use crate::support::Noise;
use crate::support::World;
use crate::support::noise;

/// Six blocks and a bit.
const SIZE: usize = 100;

/// Dials until the file is there, and checks that it is the source, once.
async fn until_done(world: &World) {
    for _ in 0..3 {
        let tried = world.dial(None, false).await;
        if world.is_done(&tried) {
            return the_file_is_there_once(world);
        }
    }
    panic!("a line that does not break is enough for the whole file");
}

fn the_file_is_there_once(world: &World) {
    assert_eq!(world.disk.landed(), [("a.bin".to_owned(), world.file.bytes())]);
    assert!(world.disk.held(world.offer.id).is_empty());
}

/// What a break looks like from both sides: a reason to dial again, or the end of the transfer.
fn is_a_break<T: std::fmt::Debug>(tried: Option<Result<T, Ended>>) -> bool {
    match tried {
        Some(Err(ended)) => {
            assert!(matches!(ended, Ended::Broken(_)), "{ended}");
            true
        }
        _ => false,
    }
}

/// Every cut of a transfer, with the ends that were met on the way.
async fn after_every_byte(dialler: Role, crash: bool) {
    let content = noise(3, SIZE);
    let whole = World::new(&content, dialler);
    let uncut = whole.dial(None, false).await;
    assert!(whole.is_done(&uncut), "{uncut:?}");
    the_file_is_there_once(&whole);
    let (away, towards) = uncut.passed;
    assert!(away.max(towards) > SIZE && away.min(towards) > 60, "both sides had something to say: {away}, {towards}");

    let (mut breaks, mut went_on, mut lost, mut again) = (0, 0, 0, 0);
    for (is_away, total) in [(true, away), (false, towards)] {
        for after in 0..total {
            let world = World::new(&content, dialler);
            let tried = world.dial(Some(Cut { away: is_away, after }), crash).await;
            let held = world.disk.held(world.offer.id);
            assert!(content.starts_with(&held), "cut {is_away} {after}: what is held is the beginning of the source");
            // The byte that is missing may be one of `Done`, after which the receiver had nothing more to wait for.
            breaks += usize::from(is_a_break(tried.sent) | is_a_break(tried.landed));
            lost += usize::from(tried.lost > 0);
            assert_eq!(world.disk.unsaved(world.offer.id), 0, "cut {is_away} {after}: what was written is held when a transfer ends");
            let had_landed = world.has_landed();
            until_done(&world).await;
            let begun = world.disk.begun();
            match begun.last() {
                Some(last) if !had_landed => {
                    assert_eq!(*last, held.len() as u64, "cut {is_away} {after}: it goes on exactly where it stopped");
                    went_on += usize::from(!held.is_empty());
                }
                _ => again += 1,
            }
        }
    }
    println!("{dialler:?}, crash {crash}: {} cuts, {breaks} seen as breaks, {went_on} went on, {lost} lost bytes, {again} after landing", away + towards);
    assert!(breaks > SIZE, "{breaks}");
    assert!(went_on > SIZE / 2, "a transfer that always starts again would pass everything else: {went_on}");
    assert!(again > 0, "`Done` was cut too");
    if crash {
        assert!(lost > 20, "a crash that never costs anything is no crash: {lost}");
    }
}

#[tokio::test]
async fn a_transfer_goes_on_after_a_break_at_any_byte_when_the_receiver_dials() {
    after_every_byte(Role::Receiver, false).await;
}

#[tokio::test]
async fn a_transfer_goes_on_after_a_break_at_any_byte_when_the_sender_dials() {
    after_every_byte(Role::Sender, false).await;
}

#[tokio::test]
async fn a_transfer_goes_on_after_a_crash_at_any_byte_when_the_receiver_dials() {
    after_every_byte(Role::Receiver, true).await;
}

#[tokio::test]
async fn a_transfer_goes_on_after_a_crash_at_any_byte_when_the_sender_dials() {
    after_every_byte(Role::Sender, true).await;
}

/// Files of all small sizes over lines that break again and again, some of them with a crash.
#[tokio::test]
async fn a_transfer_survives_a_line_that_keeps_breaking() {
    let mut chance = Noise::new(11);
    for round in 0..150 {
        let size = if round < 40 { round } else { chance.below(400) };
        let world = World::new(&noise(round as u64, size), if chance.below(2) == 0 { Role::Sender } else { Role::Receiver });
        let mut held = 0;
        for _ in 0..chance.below(12) {
            let cut = Cut { away: chance.below(2) == 0, after: chance.below(500) };
            let crash = chance.below(3) == 0;
            let tried = world.dial(Some(cut), crash).await;
            if world.is_done(&tried) {
                break;
            }
            let now = world.disk.held(world.offer.id).len();
            assert!(now >= held || world.has_landed(), "round {round}: what was held once stays held");
            held = now;
        }
        if !world.has_landed() || world.dialler == Role::Sender {
            until_done(&world).await;
        }
        the_file_is_there_once(&world);
    }
}
