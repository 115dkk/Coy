use std::io;

use mixdog_parcel::testing::Disk;
use mixdog_parcel::testing::store_kit;

/// The store of the other tests has to be a store itself, or they prove nothing.
#[test]
fn the_store_in_memory_is_a_store() {
    let disk = Disk::new();
    let landed = disk.clone();
    store_kit(
        |offer| Ok(disk.store(offer)),
        |file| landed.landed().into_iter().find(|(name, _)| *name == file.name).map(|(_, bytes)| bytes).ok_or(io::ErrorKind::NotFound.into()),
    );
}
