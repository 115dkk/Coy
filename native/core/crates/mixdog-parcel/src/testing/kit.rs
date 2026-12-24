//! What a store has to hold, as checks that run against any store.

use std::io;

use crate::ends::Held;
use crate::ends::Landed;
use crate::ends::Store;
use crate::offer::From;
use crate::offer::Offer;
use crate::offer::OfferId;
use crate::offer::Stamp;

/// Runs every check, and panics at the first that does not hold.
///
/// `make` opens the store of an offer, all of them at one empty place, and again and again for the same offer: as after a crash,
/// since the store before was only dropped. `read` gives the bytes of a file that landed.
pub fn store_kit(mut make: impl FnMut(&Offer) -> io::Result<Box<dyn Store>>, mut read: impl FnMut(&Landed) -> io::Result<Vec<u8>>) {
    let mut kit = Kit { make: &mut make, read: &mut read, offers: 0 };
    kit.a_checkpoint_is_what_is_found_again();
    kit.a_new_beginning_forgets_what_was_held();
    kit.a_whole_file_gets_its_name_and_leaves_nothing();
    kit.an_empty_file_is_a_file();
    kit.no_file_takes_the_place_of_another();
    kit.a_name_is_cleaned();
    kit.what_is_thrown_away_is_gone();
    kit.two_offers_do_not_touch_each_other();
}

struct Kit<'a> {
    make: &'a mut dyn FnMut(&Offer) -> io::Result<Box<dyn Store>>,
    read: &'a mut dyn FnMut(&Landed) -> io::Result<Vec<u8>>,
    offers: u8,
}

/// Bytes that differ from place to place, and from `seed` to `seed`.
fn bytes(seed: u8, length: usize) -> Vec<u8> {
    (0..length).map(|at| (at as u8).wrapping_mul(31) ^ (at >> 8) as u8 ^ seed).collect()
}

const NOTHING: Held = Held { bytes: 0, facts: None };

impl Kit<'_> {
    fn offer(&mut self, name: &str, size: usize) -> Offer {
        self.offers += 1;
        let stamp = Stamp::new(format!("version {}", self.offers)).expect("a short stamp");
        Offer { id: OfferId::from_bytes([self.offers; 16]), name: name.to_owned(), size: size as u64, stamp, from: From::Person, note: None }
    }

    fn open(&mut self, offer: &Offer) -> Box<dyn Store> {
        (self.make)(offer).expect("the store opens")
    }

    fn held(&mut self, offer: &Offer) -> Held {
        let held = self.open(offer).held().expect("what is held");
        // The facts of nothing say nothing.
        if held.bytes == 0 { NOTHING } else { held }
    }

    fn land(&mut self, offer: &Offer, content: &[u8]) -> Landed {
        let mut store = self.open(offer);
        store.begin(&offer.facts(), 0).expect("begin");
        store.write(0, content).expect("write");
        store.finish().expect("finish")
    }

    fn a_checkpoint_is_what_is_found_again(&mut self) {
        let content = bytes(1, 5000);
        let offer = self.offer("a.bin", content.len());
        assert_eq!(self.held(&offer), NOTHING, "a new offer holds nothing");
        let mut store = self.open(&offer);
        store.volume().expect("the volume, or that it is not known");
        store.begin(&offer.facts(), 0).expect("begin");
        store.write(0, &content[..1000]).expect("write");
        store.write(1000, &content[1000..1500]).expect("write");
        store.checkpoint(1500).expect("checkpoint");
        store.write(1500, &content[1500..2500]).expect("write");
        drop(store);

        // Again and again: looking changes nothing.
        for _ in 0..2 {
            let mut store = self.open(&offer);
            assert_eq!(store.held().expect("held"), Held { bytes: 1500, facts: Some(offer.facts()) }, "exactly the last checkpoint is held");
            for length in [1, 700, 1500] {
                assert_eq!(store.tail(1500, length).expect("tail"), &content[1500 - length..1500], "the last {length} bytes");
            }
        }
        let mut store = self.open(&offer);
        store.begin(&offer.facts(), 1500).expect("go on");
        drop(store);
        assert_eq!(self.held(&offer).bytes, 1500, "going on loses nothing");
        let mut store = self.open(&offer);
        store.begin(&offer.facts(), 1500).expect("go on");
        store.write(1500, &content[1500..]).expect("write");
        store.checkpoint(5000).expect("checkpoint");
        drop(store);
        let mut store = self.open(&offer);
        assert_eq!(store.held().expect("held").bytes, 5000);
        store.begin(&offer.facts(), 5000).expect("go on at the end");
        let landed = store.finish().expect("finish");
        drop(store);
        assert!((self.read)(&landed).expect("the file") == content, "the file is the source, whatever the breaks");
    }

    /// The number of the old bytes must not vouch for new ones, not even when more of them were written and nothing was saved.
    fn a_new_beginning_forgets_what_was_held(&mut self) {
        let offer = self.offer("again.bin", 3000);
        let mut store = self.open(&offer);
        store.begin(&offer.facts(), 0).expect("begin");
        store.write(0, &bytes(1, 1000)).expect("write");
        store.checkpoint(1000).expect("checkpoint");
        drop(store);
        let content = bytes(2, 3000);
        let mut store = self.open(&offer);
        store.begin(&offer.facts(), 0).expect("begin again");
        store.write(0, &content[..2000]).expect("write");
        drop(store);
        assert_eq!(self.held(&offer), NOTHING, "what was held went away at the new beginning");
        // The next one is shorter than what was written, and has nothing of it behind its end.
        let offer = Offer { size: 500, ..offer };
        let landed = self.land(&offer, &content[..500]);
        assert!((self.read)(&landed).expect("the file") == content[..500]);
    }

    fn a_whole_file_gets_its_name_and_leaves_nothing(&mut self) {
        let content = bytes(3, 100);
        let offer = self.offer("whole.bin", content.len());
        let landed = self.land(&offer, &content);
        assert_eq!(landed.name, "whole.bin");
        assert!((self.read)(&landed).expect("the file") == content);
        assert_eq!(self.held(&offer), NOTHING, "a file that landed is not held any more");
    }

    fn an_empty_file_is_a_file(&mut self) {
        let offer = self.offer("empty.txt", 0);
        let mut store = self.open(&offer);
        store.begin(&offer.facts(), 0).expect("begin");
        let landed = store.finish().expect("finish");
        assert_eq!((landed.name.as_str(), (self.read)(&landed).expect("the file")), ("empty.txt", Vec::new()));
    }

    fn no_file_takes_the_place_of_another(&mut self) {
        let landed = [4, 5, 6].map(|seed| {
            let offer = self.offer("same.tar.gz", 50);
            self.land(&offer, &bytes(seed, 50))
        });
        assert_eq!(landed.each_ref().map(|landed| landed.name.as_str()), ["same.tar.gz", "same (2).tar.gz", "same (3).tar.gz"]);
        for (seed, landed) in [4, 5, 6].into_iter().zip(&landed) {
            assert!((self.read)(landed).expect("the file") == bytes(seed, 50), "{} is still the file that landed there", landed.name);
        }
    }

    fn a_name_is_cleaned(&mut self) {
        let offer = self.offer("../../outside/nul.txt", 1);
        assert_eq!(self.land(&offer, &[7]).name, "_nul.txt");
    }

    fn what_is_thrown_away_is_gone(&mut self) {
        let offer = self.offer("away.bin", 1000);
        self.open(&offer).discard().expect("nothing to throw away is no error");
        let mut store = self.open(&offer);
        store.begin(&offer.facts(), 0).expect("begin");
        store.write(0, &bytes(8, 500)).expect("write");
        store.checkpoint(500).expect("checkpoint");
        store.discard().expect("discard");
        store.discard().expect("discard again");
        drop(store);
        assert_eq!(self.held(&offer), NOTHING);
        // And without a transfer: a person cancels what stands still.
        let mut store = self.open(&offer);
        store.begin(&offer.facts(), 0).expect("begin");
        store.write(0, &bytes(8, 500)).expect("write");
        store.checkpoint(500).expect("checkpoint");
        drop(store);
        self.open(&offer).discard().expect("discard");
        assert_eq!(self.held(&offer), NOTHING);
        assert_eq!(self.land(&offer, &bytes(9, 1000)).name, "away.bin", "nothing that was thrown away had taken the name");
    }

    fn two_offers_do_not_touch_each_other(&mut self) {
        let offers = [self.offer("two.bin", 600), self.offer("two.bin", 600)];
        let contents = [bytes(10, 600), bytes(11, 600)];
        let mut stores = [0, 1].map(|at| self.open(&offers[at]));
        for (at, store) in stores.iter_mut().enumerate() {
            store.begin(&offers[at].facts(), 0).expect("begin");
            store.write(0, &contents[at][..300]).expect("write");
            store.checkpoint(300).expect("checkpoint");
        }
        for (at, store) in stores.iter_mut().enumerate() {
            store.write(300, &contents[at][300..]).expect("write");
        }
        let landed = stores.each_mut().map(|store| store.finish().expect("finish"));
        drop(stores);
        for (landed, content) in landed.iter().zip(&contents) {
            assert!((self.read)(landed).expect("the file") == *content);
        }
        assert_ne!(landed[0].name, landed[1].name);
    }
}
