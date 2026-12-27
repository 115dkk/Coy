//! A list that is open, and what is chosen in it. It can have thousands of rows, of which the core gives a page at a time, largest first. The choice
//! is all of them but a few, or a few alone, so that it holds for the rows that are still to come.

use std::collections::HashSet;
use std::ops::RangeInclusive;

use mixdog_app_protocol::v2::storage::{StorageItem, StorageItems, StorageItemsQuery, StorageKind};

/// One run takes no more ids.
pub const MOST: usize = 5_000;
/// The rows of a page that is read while somebody scrolls, and the most that the core gives at a time.
pub const PAGE: usize = 100;
pub const WHOLE: usize = 500;
/// The next page is asked for when so many rows are left below those on the screen: a fling does not reach the end first.
const AHEAD: usize = 60;

/// What a list has: everything that can go without a loss, or one kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of {
    Safe,
    Kind(StorageKind),
}

impl Of {
    pub fn kind(self) -> Option<StorageKind> {
        match self {
            Of::Safe => None,
            Of::Kind(kind) => Some(kind),
        }
    }

    pub fn query(self, cursor: Option<String>, limit: usize) -> StorageItemsQuery {
        let limit = u32::try_from(limit.clamp(1, WHOLE)).ok();
        StorageItemsQuery { kind: self.kind(), safe: (self == Of::Safe).then_some(true), cursor, limit }
    }
}

/// How much of a list is chosen, for the tick over it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Share {
    None,
    Some,
    All,
}

/// What goes when the button is pressed.
#[derive(Debug, Default, PartialEq)]
pub struct Picked {
    /// Largest first, as many as one run takes.
    pub items: Vec<StorageItem>,
    pub bytes: u64,
    /// How many are chosen beside them.
    pub beyond: usize,
}

pub struct Listing {
    pub of: Of,
    items: Vec<StorageItem>,
    /// Where the next page begins; `None` once all are read.
    next: Option<String>,
    /// The first page is there.
    pub ready: bool,
    /// Sizes were being taken while it was read: rows may be missing.
    pub measuring: bool,
    /// How many there are, read or not, and what they take.
    pub total: (u32, u64),
    /// Everything is chosen but what `but` names, by the subjects: a thing that somebody has left out stays out however it is listed. Else
    /// nothing is but what `but` names, by the ids: a thing that is another one now was not chosen.
    all: bool,
    but: HashSet<String>,
    /// Somebody has changed the choice.
    touched: bool,
    /// The row that the keys are at.
    pub at: usize,
}

pub fn can_go(item: &StorageItem) -> bool {
    item.in_use.is_none()
}

impl Listing {
    /// Of what can go without a loss everything is chosen at first, of a kind nothing.
    pub fn new(of: Of) -> Self {
        Listing {
            of,
            items: Vec::new(),
            next: None,
            ready: false,
            measuring: false,
            total: (0, 0),
            all: of == Of::Safe,
            but: HashSet::new(),
            touched: false,
            at: 0,
        }
    }

    pub fn items(&self) -> &[StorageItem] {
        &self.items
    }

    pub fn is_whole(&self) -> bool {
        self.ready && self.next.is_none()
    }

    /// The choice is known to its last row. Before that nobody can say how much goes.
    pub fn is_settled(&self) -> bool {
        self.ready && (!self.all || self.next.is_none())
    }

    /// Where the next page begins and how many rows to ask for, when the rows up to `seen` are on the screen; nothing while there are enough.
    pub fn wants(&self, seen: usize) -> Option<(Option<String>, usize)> {
        let page = if self.all { WHOLE } else { PAGE };
        match &self.next {
            _ if !self.ready => Some((None, page)),
            Some(next) if self.all || seen + AHEAD >= self.items.len() => Some((Some(next.clone()), page)),
            _ => None,
        }
    }

    /// How many rows to read when the list is read anew.
    pub fn held(&self) -> usize {
        if self.all { usize::MAX } else { self.items.len().max(PAGE) }
    }

    /// The next page is there.
    pub fn add(&mut self, page: StorageItems) {
        // What has become smaller since the last page is in both.
        let held: HashSet<&str> = self.items.iter().map(|item| item.subject.as_str()).collect();
        let new: Vec<StorageItem> = page.items.into_iter().filter(|item| !held.contains(item.subject.as_str())).collect();
        self.items.extend(new);
        (self.next, self.ready, self.measuring, self.total) = (page.next_cursor, true, page.measuring, (page.total, page.total_bytes));
    }

    /// The list was read anew. What came to it since, is not as it was or could not go before is not chosen: nobody has seen it so. A choice that
    /// nobody has touched begins anew with it.
    pub fn renew(&mut self, read: StorageItems) {
        if self.all && self.touched && self.is_whole() {
            let held: HashSet<&str> = self.items.iter().filter(|item| can_go(item)).map(|item| item.id.as_str()).collect();
            let others = read.items.iter().filter(|item| !held.contains(item.id.as_str())).map(|item| item.subject.clone());
            self.but.extend(others);
        }
        (self.items, self.next, self.ready) = (Vec::new(), None, false);
        self.add(read);
        self.at = self.at.min(self.items.len().saturating_sub(1));
    }

    fn key<'a>(&self, item: &'a StorageItem) -> &'a String {
        if self.all { &item.subject } else { &item.id }
    }

    pub fn is_chosen(&self, item: &StorageItem) -> bool {
        can_go(item) && self.all != self.but.contains(self.key(item))
    }

    /// Chooses the rows of `rows`, or leaves them out. What cannot go now stays as it is.
    pub fn choose(&mut self, rows: RangeInclusive<usize>, on: bool) {
        self.touched = true;
        for at in rows {
            let Some(item) = self.items.get(at).filter(|item| can_go(item)) else { continue };
            let key = self.key(item).clone();
            if self.all == on {
                self.but.remove(&key)
            } else {
                self.but.insert(key)
            };
        }
    }

    pub fn toggle(&mut self, at: usize) {
        if let Some(on) = self.items.get(at).map(|item| self.is_chosen(item)) {
            self.choose(at..=at, !on);
        }
    }

    /// Chooses everything, also what is still to be read, or nothing.
    pub fn choose_all(&mut self, on: bool) {
        (self.all, self.touched) = (on, true);
        self.but.clear();
    }

    pub fn share(&self) -> Share {
        let can_go = || self.items.iter().filter(|item| can_go(item));
        match (can_go().any(|item| self.is_chosen(item)), can_go().all(|item| self.is_chosen(item))) {
            (false, _) => Share::None,
            (true, true) if self.all || self.next.is_none() => Share::All,
            _ => Share::Some,
        }
    }

    pub fn picked(&self) -> Picked {
        let mut picked = Picked::default();
        for item in self.items.iter().filter(|item| self.is_chosen(item)) {
            if picked.items.len() < MOST {
                picked.bytes += item.bytes;
                picked.items.push(item.clone());
            } else {
                picked.beyond += 1;
            }
        }
        picked
    }

    /// How many are chosen and what they take, without a copy of them.
    pub fn sum(&self) -> (usize, u64, usize) {
        let chosen = self.items.iter().filter(|item| self.is_chosen(item));
        chosen.fold((0, 0, 0), |(count, bytes, beyond), item| if count < MOST { (count + 1, bytes + item.bytes, beyond) } else { (count, bytes, beyond + 1) })
    }

    /// The row that a key goes to; a page has `page` rows.
    pub fn step(&self, key: &str, page: usize) -> Option<usize> {
        let last = self.items.len().checked_sub(1)?;
        Some(match key {
            "up" => self.at.saturating_sub(1),
            "down" => (self.at + 1).min(last),
            "pageup" => self.at.saturating_sub(page),
            "pagedown" => (self.at + page).min(last),
            "home" => 0,
            "end" => last,
            _ => return None,
        })
    }
}

#[cfg(test)]
pub mod tests {
    use mixdog_app_protocol::v2::storage::{StorageItem, StorageItemDetail, StorageItems, StorageKind, StorageRefusal};

    use super::{Listing, MOST, Of, PAGE, Share, WHOLE};

    /// A thing by its letter, as it is at the time that the digit behind it says: `a1` and `a2` are the same thing.
    pub fn item(id: &str, bytes: u64) -> StorageItem {
        StorageItem {
            id: id.into(),
            subject: id.trim_end_matches(char::is_numeric).into(),
            kind: StorageKind::Temporary,
            name: id.into(),
            detail: StorageItemDetail::default(),
            bytes,
            measuring: false,
            safe: false,
            in_use: None,
        }
    }

    fn page(ids: &[&str], next: Option<&str>) -> StorageItems {
        StorageItems { items: ids.iter().map(|id| item(id, 10)).collect(), next_cursor: next.map(str::to_owned), ..StorageItems::default() }
    }

    fn chosen(listing: &Listing) -> Vec<String> {
        listing.picked().items.into_iter().map(|item| item.id).collect()
    }

    #[test]
    fn everything_safe_is_chosen_at_first_and_of_a_kind_nothing() {
        let (mut safe, mut kind) = (Listing::new(Of::Safe), Listing::new(Of::Kind(StorageKind::Media)));
        assert_eq!((safe.wants(0), kind.wants(0)), (Some((None, WHOLE)), Some((None, PAGE))));
        safe.add(page(&["a", "b"], Some("then")));
        kind.add(page(&["a", "b"], None));
        assert_eq!((chosen(&safe), chosen(&kind)), (vec!["a".to_owned(), "b".to_owned()], vec![]));
        assert_eq!((safe.share(), kind.share()), (Share::All, Share::None));
        // How much goes is known once all of it is read, which goes on by itself.
        assert_eq!((safe.is_settled(), safe.wants(0)), (false, Some((Some("then".into()), WHOLE))));
        safe.add(page(&["b", "c"], None));
        assert_eq!((safe.is_settled(), safe.wants(0), chosen(&safe).len()), (true, None, 3), "one that is on both pages is one");
    }

    #[test]
    fn a_kind_is_read_on_as_one_scrolls_and_whole_once_all_is_chosen() {
        let mut list = Listing::new(Of::Kind(StorageKind::Conversations));
        let ids: Vec<String> = (0..PAGE).map(|at| format!("x{at}y")).collect();
        list.add(page(&ids.iter().map(String::as_str).collect::<Vec<_>>(), Some("2")));
        assert_eq!(list.wants(20), None);
        assert_eq!(list.wants(45), Some((Some("2".into()), PAGE)));
        assert!(list.is_settled(), "a few that are chosen by hand can go before the rest is read");
        list.choose_all(true);
        assert_eq!((list.wants(0), list.is_settled(), list.held()), (Some((Some("2".into()), WHOLE)), false, usize::MAX));
        list.toggle(3);
        list.add(page(&["later"], None));
        assert_eq!((chosen(&list).len(), list.share()), (PAGE, Share::Some), "what comes after is chosen too");
        list.choose_all(false);
        assert_eq!((list.share(), list.held()), (Share::None, PAGE + 1));
    }

    #[test]
    fn what_cannot_go_is_never_chosen() {
        let mut list = Listing::new(Of::Safe);
        let mut read = page(&["a", "b", "c"], None);
        read.items[1].in_use = Some(StorageRefusal::Running);
        list.add(read);
        assert_eq!((chosen(&list), list.share()), (vec!["a".to_owned(), "c".to_owned()], Share::All));
        list.toggle(1);
        list.choose(0..=9, false);
        assert_eq!(chosen(&list), [] as [&str; 0]);
        list.choose(0..=2, true);
        assert_eq!((chosen(&list).len(), list.sum()), (2, (2, 20, 0)));
    }

    #[test]
    fn a_choice_by_hand_holds_only_for_things_as_they_were() {
        let mut list = Listing::new(Of::Kind(StorageKind::Worktrees));
        list.add(page(&["a1", "b1", "c1"], None));
        list.choose(0..=1, true);
        list.renew(page(&["b1", "a2", "d1"], None));
        assert_eq!(chosen(&list), ["b1"], "the other one is not what was chosen any more");
        // All were chosen but one. What is new or another one now waits to be chosen, and what was left out stays out.
        list.choose_all(true);
        list.toggle(2);
        list.items[1].in_use = Some(StorageRefusal::Running);
        list.renew(page(&["b1", "a2", "d2", "e1"], None));
        assert_eq!(chosen(&list), ["b1"]);
        list.toggle(3);
        assert_eq!(chosen(&list), ["b1", "e1"]);
    }

    #[test]
    fn an_untouched_choice_of_everything_begins_anew_with_the_list() {
        let mut list = Listing::new(Of::Safe);
        list.add(page(&["a1"], None));
        list.at = 7;
        list.renew(page(&["a2", "b1"], None));
        assert_eq!((chosen(&list), list.at), (vec!["a2".to_owned(), "b1".to_owned()], 1));
    }

    #[test]
    fn one_run_takes_the_largest_and_says_how_many_are_left() {
        let mut list = Listing::new(Of::Safe);
        let items = (0..MOST + 3).map(|at| item(&format!("x{at}y"), 1)).collect();
        list.add(StorageItems { items, ..StorageItems::default() });
        let picked = list.picked();
        assert_eq!((picked.items.len(), picked.bytes, picked.beyond), (MOST, MOST as u64, 3));
        assert_eq!((list.sum(), list.share()), ((MOST, MOST as u64, 3), Share::All));
    }

    #[test]
    fn the_keys_go_from_row_to_row_and_stop_at_the_ends() {
        let mut list = Listing::new(Of::Safe);
        assert_eq!(list.step("down", 5), None);
        list.add(page(&["a", "b", "c", "d"], None));
        list.at = 1;
        assert_eq!(
            ["up", "down", "home", "end", "pageup", "pagedown", "x"].map(|key| list.step(key, 2)),
            [0, 2, 0, 3, 0, 3, 9].map(|at| (at < 9).then_some(at))
        );
    }
}
