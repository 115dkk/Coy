//! What a switch shows while the core makes its change. A list is read again after each change, and the answers come in any order: a read
//! counts unless a later one was answered before it, and a switch stays as the person put it until a read that began after the change is
//! there. Without this it would jump back for a moment.

use std::collections::BTreeMap;

/// A change on its way.
#[derive(Debug, PartialEq)]
struct Change<W> {
    /// How the person has put it.
    wish: W,
    /// The first read that shows it, once the core has made it.
    shown_by: Option<usize>,
}

/// The reads and the changes on their way, each under a key of the caller's.
#[derive(Debug)]
pub struct Turns<W> {
    reads: usize,
    /// The last read that counted.
    shown: usize,
    changing: BTreeMap<String, Change<W>>,
}

impl<W> Default for Turns<W> {
    fn default() -> Self {
        Turns { reads: 0, shown: 0, changing: BTreeMap::new() }
    }
}

impl<W> Turns<W> {
    /// The number of a read that begins.
    pub fn read(&mut self) -> usize {
        self.reads += 1;
        self.reads
    }

    /// The number of the read that is shown; another number is another list.
    pub fn shown(&self) -> usize {
        self.shown
    }

    pub fn begin(&mut self, key: &str, wish: W) {
        self.changing.insert(key.to_owned(), Change { wish, shown_by: None });
    }

    /// The core has made the change, or refused it. The next read shows which.
    pub fn made(&mut self, key: &str) {
        if let Some(change) = self.changing.get_mut(key) {
            change.shown_by = Some(self.reads + 1);
        }
    }

    /// The core has refused the change: what it holds is shown again at once.
    pub fn refused(&mut self, key: &str) {
        self.changing.remove(key);
    }

    /// `read` is answered; `false` when the answer to a later one is there already.
    pub fn answered(&mut self, read: usize) -> bool {
        if read <= self.shown {
            return false;
        }
        self.shown = read;
        self.changing.retain(|_, change| change.shown_by.is_none_or(|shown_by| shown_by > read));
        true
    }

    /// Whether `key` waits for a change.
    pub fn is_changing(&self, key: &str) -> bool {
        self.changing.contains_key(key)
    }

    /// How the person has put `key`, while that is on its way.
    pub fn wish(&self, key: &str) -> Option<&W> {
        self.changing.get(key).map(|change| &change.wish)
    }

    /// Drops the changes, and what the reads so far still answer.
    pub fn forget(&mut self) {
        self.changing.clear();
        self.shown = self.reads;
    }
}

#[cfg(test)]
mod tests {
    use super::Turns;

    fn waits(turns: &Turns<bool>) -> Vec<&str> {
        turns.changing.keys().map(String::as_str).collect()
    }

    #[test]
    fn a_switch_waits_for_the_read_that_shows_it_in_whatever_order_the_answers_come() {
        // Change a is made and its read is asked for, then the same for b, while a read from before both is still on its way.
        let begun = || {
            let mut turns = Turns::default();
            let early = turns.read();
            turns.begin("a", false);
            turns.begin("b", true);
            turns.made("a");
            let after_a = turns.read();
            turns.made("b");
            let after_b = turns.read();
            (turns, early, after_a, after_b)
        };

        let (mut turns, early, after_a, after_b) = begun();
        assert!(turns.answered(early), "it is still newer than what is shown");
        assert_eq!(waits(&turns), ["a", "b"], "but it began before the changes, and cannot show them");
        assert!(turns.answered(after_a));
        assert_eq!((waits(&turns), turns.wish("b")), (vec!["b"], Some(&true)));
        assert!(turns.answered(after_b) && waits(&turns).is_empty());

        let (mut turns, early, after_a, after_b) = begun();
        assert!(turns.answered(after_b) && waits(&turns).is_empty(), "the later read shows both");
        assert!(!turns.answered(after_a) && !turns.answered(early), "the earlier ones are no news any more");
    }

    #[test]
    fn a_change_that_is_not_made_yet_outlasts_the_reads_of_another() {
        let mut turns = Turns::default();
        turns.begin("a", false);
        turns.begin("b", true);
        turns.made("a");
        let after_a = turns.read();
        assert!(turns.answered(after_a));
        assert_eq!(waits(&turns), ["b"]);
        turns.forget();
        assert!(waits(&turns).is_empty() && !turns.answered(after_a), "another core: nothing of the old one is waited for");
    }

    #[test]
    fn a_refused_change_is_not_waited_for() {
        let mut turns = Turns::default();
        turns.begin("a", false);
        turns.begin("b", false);
        turns.refused("a");
        assert!(!turns.is_changing("a") && turns.is_changing("b"));
    }
}
