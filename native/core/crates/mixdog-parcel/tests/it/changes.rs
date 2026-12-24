//! A source that is written to: bytes of two versions are never mixed, and both sides hear of it.

use mixdog_parcel::Ended;
use mixdog_parcel::Role;
use mixdog_parcel::Side;
use mixdog_parcel::Why;
use mixdog_parcel::testing::MemoryFile;

use crate::support::Cut;
use crate::support::Tried;
use crate::support::World;
use crate::support::noise;

/// Both sides ended with `Changed`, `by` this side of the two, and nothing is left of the old version.
fn is_told(world: &World, tried: &Tried, sender_saw_it: bool) {
    let (sender, receiver) = if sender_saw_it { (Side::Here, Side::There) } else { (Side::There, Side::Here) };
    for (ended, by) in [(tried.sent.as_ref().unwrap().as_ref().err(), sender), (tried.landed.as_ref().unwrap().as_ref().err(), receiver)] {
        let Some(ended @ Ended::Stopped { why: Why::Changed, by: ended_by, .. }) = ended else { panic!("{tried:?}") };
        assert_eq!(*ended_by, by);
        assert!(!ended.worth_another_try());
    }
    assert!(world.disk.landed().is_empty());
    assert!(world.disk.held(world.offer.id).is_empty(), "bytes of a version that is gone are of no use");
}

/// A world in which a first connection broke with something held.
async fn stopped_half_way() -> World {
    let world = World::new(&noise(5, 200), Role::Receiver);
    let tried = world.dial(Some(Cut { away: false, after: 260 }), false).await;
    assert!(matches!(tried.landed, Some(Err(Ended::Broken(_)))), "{tried:?}");
    let held = world.disk.held(world.offer.id).len();
    assert!((60..180).contains(&held), "{held}");
    world
}

#[tokio::test]
async fn a_source_that_changed_before_the_first_byte_is_told() {
    let changes: [fn(&MemoryFile); 3] = [|file| file.write(|bytes| bytes.push(0)), |file| file.write(|_| {}), |file| file.write(|bytes| bytes[0] ^= 1)];
    for change in changes {
        for dialler in [Role::Receiver, Role::Sender] {
            let world = World::new(&noise(5, 200), dialler);
            change(&world.file);
            let tried = world.dial(None, false).await;
            is_told(&world, &tried, false);
            assert!(world.disk.begun().is_empty());
        }
    }
}

#[tokio::test]
async fn a_source_that_changed_between_two_connections_is_told() {
    let changes: [fn(&MemoryFile); 4] = [
        // In size, in time alone, and in what the receiver has already.
        |file| file.write(|bytes| bytes.push(0)),
        |file| file.write(|bytes| bytes.truncate(150)),
        |file| file.write(|_| {}),
        |file| file.write(|bytes| bytes[3] ^= 1),
    ];
    for change in changes {
        let world = stopped_half_way().await;
        change(&world.file);
        let tried = world.dial(None, false).await;
        is_told(&world, &tried, false);
        assert_eq!(world.disk.begun(), [0], "no byte of the new version was written behind the old one's");
    }
}

/// The facts say nothing here, so only the last piece both sides compare can.
#[tokio::test]
async fn other_bytes_under_the_same_facts_are_told_by_the_last_piece() {
    let world = stopped_half_way().await;
    let held = world.disk.held(world.offer.id).len();
    world.file.write_unseen(|bytes| bytes[held - 1] ^= 1);
    let tried = world.dial(None, false).await;
    is_told(&world, &tried, true);
}

/// An offer that is made anew under its old id vouches for the new version, not for the bytes of the old one that are held. Here
/// the last piece is the same in both.
#[tokio::test]
async fn an_offer_made_anew_does_not_go_on_with_the_old_bytes() {
    let mut world = stopped_half_way().await;
    world.file.write(|bytes| bytes[3] ^= 1);
    world.offer = world.file.offer(world.offer.id, &world.offer.name);
    let tried = world.dial(None, false).await;
    is_told(&world, &tried, false);
    // Now nothing is held any more, and the new version comes from its first byte.
    world.dial(None, false).await.landed.unwrap().unwrap();
    assert_eq!(world.disk.landed()[0].1, world.file.bytes());
}

/// Just before each of its bytes is read, so that what was read before is of the old version and the rest of the new one.
#[tokio::test]
async fn a_source_that_changes_while_it_is_read_is_told() {
    let changes: [fn(&mut Vec<u8>); 3] = [|bytes| bytes.push(0), |bytes| bytes.truncate(1), |bytes| bytes.reverse()];
    for change in changes {
        for at in 0..200 {
            let world = World::new(&noise(5, 200), if at % 2 == 0 { Role::Sender } else { Role::Receiver });
            world.file.write_at_read(at, change);
            let tried = world.dial(None, false).await;
            is_told(&world, &tried, true);
        }
    }
}

/// Not only at the end, which may be hours away.
#[tokio::test]
async fn a_change_is_told_soon() {
    let world = World::new(&noise(5, 100_000), Role::Sender);
    world.file.write_at_read(1000, |bytes| bytes.reverse());
    is_told(&world, &world.dial(None, false).await, true);
    // The facts are read every 32 bytes in these tests, and three blocks of 16 may be read ahead.
    assert!(world.file.read_to() < 1000 + 32 + 48 + 16, "{}", world.file.read_to());
}
