//! A disk that is full, or that fails.

use mixdog_parcel::Ended;
use mixdog_parcel::Role;
use mixdog_parcel::Side;
use mixdog_parcel::Why;
use mixdog_parcel::testing::Disk;

use crate::support::World;
use crate::support::noise;

fn world_on(disk: Disk) -> World {
    World { disk, ..World::new(&noise(2, 200), Role::Sender) }
}

fn why<T: std::fmt::Debug>(ended: Option<Result<T, Ended>>, side: Side) -> Why {
    let ended = ended.unwrap().unwrap_err();
    let Ended::Stopped { why, by, detail } = &ended else { panic!("{ended}") };
    assert_eq!(*by, side);
    assert!(detail.is_some());
    assert!(!ended.worth_another_try());
    *why
}

/// Of 209 bytes 10 stay free, and of 210 as well.
#[tokio::test]
async fn a_file_that_does_not_fit_is_refused_before_the_first_byte() {
    let world = world_on(Disk::of(209, true));
    let tried = world.dial(None, false).await;
    assert_eq!((why(tried.sent, Side::There), why(tried.landed, Side::Here)), (Why::NoSpace, Why::NoSpace));
    assert!(world.disk.begun().is_empty());
    assert_eq!(world.file.read_to(), 0);

    let world = world_on(Disk::of(210, true));
    world.dial(None, false).await.landed.unwrap().unwrap();
}

/// Another program may take the room meanwhile, and not every system says how much there is.
#[tokio::test]
async fn a_disk_that_fills_up_ends_it_and_what_is_held_stays() {
    let world = world_on(Disk::of(100, false));
    let tried = world.dial(None, false).await;
    assert_eq!((why(tried.sent, Side::There), why(tried.landed, Side::Here)), (Why::NoSpace, Why::NoSpace));
    let held = world.disk.held(world.offer.id);
    assert_eq!(held, world.file.bytes()[..96], "the blocks that fitted, and no gap");

    // The person makes room, and only the missing bytes come.
    let roomy = World { disk: Disk::of(210, true), ..world_on(Disk::new()) };
    let mut store = roomy.disk.store(&roomy.offer);
    store.begin(&roomy.offer.facts(), 0).unwrap();
    store.write(0, &held).unwrap();
    store.checkpoint(96).unwrap();
    drop(store);
    roomy.dial(None, false).await.landed.unwrap().unwrap();
    assert_eq!(roomy.disk.begun(), [0, 96], "the room of what is held is not asked for again");
    assert_eq!(roomy.disk.landed()[0].1, roomy.file.bytes());
}

/// The disk would take the bytes, but not without its reserve.
#[tokio::test]
async fn what_others_write_meanwhile_does_not_cost_the_reserve() {
    let world = world_on(Disk::of(1000, true));
    world.disk.others_will_hold(1000 - 50 - 100, 32);
    let tried = world.dial(None, false).await;
    assert_eq!((why(tried.sent, Side::There), why(tried.landed, Side::Here)), (Why::NoSpace, Why::NoSpace));
    assert_eq!(world.disk.held(world.offer.id), world.file.bytes()[..96]);
    // And it goes on once there is room.
    world.disk.others_hold(0);
    world.dial(None, false).await.landed.unwrap().unwrap();
    assert_eq!((world.disk.begun(), &world.disk.landed()[0].1), (vec![0, 96], &world.file.bytes()));
}

#[tokio::test]
async fn a_write_that_fails_ends_it_and_what_is_held_stays() {
    for at in [0, 16, 96] {
        let world = world_on(Disk::new());
        world.disk.fail_at(at);
        let tried = world.dial(None, false).await;
        assert_eq!((why(tried.sent, Side::There), why(tried.landed, Side::Here)), (Why::Unwritable, Why::Unwritable));
        assert_eq!(world.disk.held(world.offer.id), world.file.bytes()[..at as usize]);
    }
}

#[tokio::test]
async fn a_source_that_cannot_be_read_ends_it_and_what_is_held_stays() {
    let world = world_on(Disk::new());
    let file = world.file.clone();
    let (tried, ()) = tokio::join!(world.dial(None, false), async {
        while file.read_to() < 60 {
            tokio::task::yield_now().await;
        }
        file.break_it();
    });
    assert_eq!((why(tried.sent, Side::Here), why(tried.landed, Side::There)), (Why::Unreadable, Why::Unreadable));
    let held = world.disk.held(world.offer.id);
    assert!(!held.is_empty() && world.file.bytes().starts_with(&held));
}
