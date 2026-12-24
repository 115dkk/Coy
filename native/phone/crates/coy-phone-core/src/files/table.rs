//! What this phone knows of its files and what follows from it, without a line, a disk or a clock of its own.
//!
//! Three things make up what a person sees of a file: what the core last said ([`Row`]), what the phone knows better (that one landed
//! here, or that one can neither be sent nor received), and what the person wants and the core has not heard yet ([`Wishes`]).

use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use mixdog_parcel::{Control, Facts, Landed, Offer, OfferId, Progress, Stamp, State, Volume, clean_file_name, clean_note};
use tokio::sync::watch;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::notes::{Content, Edit, Receiving, Sending};
use super::{FileFailure, FileFrom, FileList, FileState, FileTransfer, FileWay, NewFile, Seen, Wish};

/// The connections for files at a time, which is what a core lets in of one phone.
const MOST_LINES: usize = 4;

/// Those of them that large files may have. A photo does not wait for three films.
const MOST_LARGE: usize = 3;
pub(super) const SMALL: u64 = 8 * 1024 * 1024;

/// The files that are looked at or offered at a time, and the wishes that are told.
const MOST_CALLS: usize = 4;

/// A look at a file that takes longer than that is one that may take for ever.
const HANGS_AFTER: Duration = Duration::from_secs(5);

const FIRST_WAIT: Duration = Duration::from_secs(1);
const LONGEST_WAIT: Duration = Duration::from_secs(60);

/// A line that has not moved for so long after the network changed, or after the conversation had to connect again, died with the old
/// network.
const STALE_AFTER: Duration = Duration::from_secs(3);

/// How often the list says how far a file is.
const SHOW_EVERY: Duration = Duration::from_millis(250);

/// A file that the core had and has no more is offered again for a week (milliseconds). Behind that it is likely that it arrived, and was
/// forgotten since.
const OFFER_AGAIN_FOR: u64 = 7 * 24 * 60 * 60 * 1000;

/// The time before the next try, which doubles with each that comes to nothing.
struct Patience {
    until: Option<Instant>,
    wait: Duration,
}

impl Patience {
    fn new() -> Self {
        Self { until: None, wait: FIRST_WAIT }
    }

    fn is_over(&self) -> bool {
        self.until.is_none_or(|until| until <= Instant::now())
    }

    /// A try ended. `came_to_something` begins anew with the shortest time.
    fn begin(&mut self, came_to_something: bool) {
        if came_to_something {
            self.wait = FIRST_WAIT;
        }
        self.until = Some(Instant::now() + self.wait);
        self.wait = (self.wait * 2).min(LONGEST_WAIT);
    }
}

/// A transfer the core has in its book.
struct Row {
    id: OfferId,
    /// As the core last said.
    seen: Seen,
    /// When the last news of it came, and when it was last spoken of at all.
    heard: u64,
    spoken_of: u64,
    live: Option<Live>,
    /// What was held when the last connection ended.
    reached: u64,
    patience: Patience,
    /// This phone cannot go on with it, and the core has not said that it knows. It is told until it does.
    given_up: Option<FileFailure>,
    /// The number of the volume it is received on, once somebody has looked.
    volume: Option<u64>,
    search: Search,
}

/// Whether the notes were read again for where a file comes from.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Search {
    No,
    Runs,
    Over,
}

struct Live {
    control: Control,
    progress: watch::Receiver<Progress>,
    cut: CancellationToken,
    /// The network changed, and what was held then.
    suspect: Option<(Instant, u64)>,
}

/// A file that this phone sends, from the moment in which the person says so.
struct Send {
    noted: Sending,
    patience: Patience,
    looked_at: Option<Instant>,
    /// Since when somebody looks at it, or offers it.
    busy: Option<Instant>,
    /// The core may have heard of it: it was asked and has not answered.
    is_open: bool,
}

impl Send {
    fn new(noted: Sending) -> Self {
        Self { noted, patience: Patience::new(), looked_at: None, busy: None, is_open: false }
    }

    /// Whether it counts for [`MOST_CALLS`]. One on a drive that does not answer must not keep the others from being sent.
    fn takes_a_call(&self) -> bool {
        self.busy.is_some_and(|since| since.elapsed() < HANGS_AFTER)
    }
}

/// What the person wants of one transfer, in the order in which the core has to hear it.
struct Wishes {
    list: Vec<(Wish, u64)>,
    /// The one the core is being asked for.
    asked: Option<u64>,
    patience: Patience,
}

/// The outcome of a call.
pub(super) enum Heard {
    Yes(Box<Seen>),
    /// The core refuses for good.
    No(FileFailure),
    /// It has as many open files as it takes of one phone.
    Full,
    /// It has no such transfer.
    Unknown,
    /// It may take it another time.
    NotNow,
    /// The connection ended, and nobody knows whether the core did it.
    Lost,
}

/// What a connection is made for.
#[derive(Clone)]
pub(super) enum Work {
    Receive(Offer),
    /// The file is here, and the core has not heard of it.
    TellOfLanding,
    Send(Box<Sending>),
    /// This phone cannot go on with it.
    GiveUp(FileFailure),
}

/// A connection that is due.
pub(super) struct Due {
    pub id: OfferId,
    pub way: FileWay,
    pub shown: FileTransfer,
    pub work: Work,
}

pub(super) struct Table {
    rows: Vec<Row>,
    sends: BTreeMap<OfferId, Send>,
    receives: BTreeMap<OfferId, Receiving>,
    wishes: BTreeMap<OfferId, Wishes>,
    /// Cancelled before the core heard of them. They are shown for as long as the app runs.
    withdrawn: Vec<FileTransfer>,
    /// The core has them, in a state this phone does not know.
    odd: Vec<OfferId>,
    /// For the notes, in their order.
    pub edits: Vec<Edit>,
    /// Counts what the core said, to tell news from a list that was read before it.
    pub heard: u64,
    /// Counts the wishes.
    wished: u64,
    /// The core has said once what there is.
    is_known: bool,
    /// It has since the last connection.
    pub is_current: bool,
    /// It knows nothing of files.
    pub is_old: bool,
    is_full: bool,
    /// When a place there was last free, as `heard` counts.
    freed: u64,
    /// A transfer ended, and there may be something to throw away or to forget.
    pub is_untidy: bool,
    pub is_closing: bool,
}

pub(super) fn is_ended(seen: &Seen) -> bool {
    use mixdog_app_protocol::v2::files::FileState::*;
    matches!(seen.state, Done | Cancelled | Refused)
}

fn waits(seen: &Seen) -> bool {
    use mixdog_app_protocol::v2::files::FileState::*;
    matches!(seen.state, Waiting | Moving)
}

/// What the core says of a transfer that nobody can go on with.
fn is_over(seen: &Seen) -> bool {
    use mixdog_app_protocol::v2::files::{FileFailure::*, FileState::*};
    matches!(seen.state, Refused | Cancelled) || (seen.state == Failed && matches!(seen.why, Some(Changed | UnknownOffer | PhoneRemoved)))
}

impl FileFailure {
    /// Whether the person can see to it.
    fn may_go_on(self) -> bool {
        !matches!(self, Self::Changed | Self::UnknownOffer | Self::PhoneRemoved)
    }
}

impl Wish {
    /// What becomes of a transfer that stands at `state`. The core sees it the same way, and a wish that comes twice or too late changes
    /// nothing.
    fn on(self, state: FileState, why: Option<FileFailure>) -> (FileState, Option<FileFailure>) {
        use FileState::*;
        match (self, state) {
            (Self::Accept, Offered) => (Waiting, None),
            (Self::Refuse, Offered) => (Refused, None),
            (Self::Pause, Unheard | Waiting | Moving) => (Paused, None),
            (Self::Resume, Paused) => (Waiting, None),
            (Self::Resume, Failed) if why.is_some_and(FileFailure::may_go_on) => (Waiting, None),
            (Self::Cancel, Unheard | Offered | Waiting | Moving | Paused | Failed) => (Cancelled, None),
            _ => (state, why),
        }
    }
}

impl Table {
    pub fn new(content: Content) -> Self {
        let Content { sends, receives, wishes, .. } = content;
        let mut table = Self {
            rows: Vec::new(),
            sends: sends.into_iter().map(|(id, noted)| (id, Send::new(noted))).collect(),
            receives,
            wishes: BTreeMap::new(),
            withdrawn: Vec::new(),
            odd: Vec::new(),
            edits: Vec::new(),
            heard: 0,
            wished: 0,
            is_known: false,
            is_current: false,
            is_old: false,
            is_full: false,
            freed: 0,
            is_untidy: false,
            is_closing: false,
        };
        for (id, list) in wishes {
            let list = list.into_iter().map(|wish| (wish, table.count_wish())).collect();
            table.wishes.insert(id, Wishes { list, asked: None, patience: Patience::new() });
        }
        table
    }

    fn row(&self, id: &OfferId) -> Option<&Row> {
        self.rows.iter().find(|row| row.id == *id)
    }

    fn row_mut(&mut self, id: &OfferId) -> Option<&mut Row> {
        self.rows.iter_mut().find(|row| row.id == *id)
    }

    fn count_wish(&mut self) -> u64 {
        self.wished += 1;
        self.wished
    }

    fn edit(&mut self, edit: impl Fn(&mut Content) + std::marker::Send + 'static) {
        self.edits.push(Box::new(edit));
    }

    // What the person does.

    /// A file to send. The same id again is the same file.
    pub fn send(&mut self, id: OfferId, file: NewFile, now: u64) {
        if self.sends.contains_key(&id) || self.row(&id).is_some() {
            return;
        }
        let NewFile { source, name, note, session, .. } = file;
        // In the order in which they were shared, also those of one moment.
        let last = self.sends.values().map(|send| send.noted.at).max().unwrap_or_default();
        let (name, note, at) = (clean_file_name(&name), note.as_deref().and_then(clean_note), now.max(last + 1));
        let noted = Sending { source, name, note, session, facts: None, at, is_heard: false, failed: None };
        self.withdrawn.retain(|gone| gone.id != id.to_string());
        self.sends.insert(id, Send::new(noted.clone()));
        self.edit(move |content| drop(content.sends.insert(id, noted.clone())));
    }

    pub fn wish(&mut self, id: OfferId, wish: Wish) {
        if self.row(&id).is_none() {
            if wish == Wish::Resume && self.sends.get(&id).is_some_and(|send| !send.noted.is_heard) {
                return self.send_again(id);
            }
            // Before the core has said what there is, it may know more than this phone.
            if self.is_known && !self.sends.contains_key(&id) {
                return;
            }
        }
        if let Some(row) = self.row_mut(&id).filter(|row| row.given_up.is_none()) {
            row.patience = Patience::new();
        }
        let nth = self.count_wish();
        let wishes = self.wishes.entry(id).or_insert_with(|| Wishes { list: Vec::new(), asked: None, patience: Patience::new() });
        wishes.patience = Patience::new();
        match wish {
            Wish::Cancel | Wish::Refuse => wishes.list.clear(),
            Wish::Pause | Wish::Resume => wishes.list.retain(|(before, _)| !matches!(before, Wish::Pause | Wish::Resume)),
            Wish::Accept => wishes.list.retain(|(before, _)| *before != Wish::Accept),
        }
        wishes.list.push((wish, nth));
        self.note_wishes(id);
        self.withdraw();
    }

    /// Goes on with one that the core has not heard of: one that it refused is looked at and offered again.
    fn send_again(&mut self, id: OfferId) {
        if let Some(send) = self.sends.get_mut(&id) {
            (send.noted.failed, send.looked_at, send.patience) = (None, None, Patience::new());
            self.note_send(id);
        }
        if let Some(wishes) = self.wishes.get_mut(&id) {
            wishes.list.retain(|(wish, _)| *wish != Wish::Pause);
            self.note_wishes(id);
        }
    }

    fn note_send(&mut self, id: OfferId) {
        let noted = self.sends.get(&id).map(|send| send.noted.clone());
        self.edit(move |content| match &noted {
            Some(noted) => drop(content.sends.insert(id, noted.clone())),
            None => drop(content.sends.remove(&id)),
        });
    }

    fn note_wishes(&mut self, id: OfferId) {
        let list: Vec<Wish> = self.wishes.get(&id).map(|wishes| wishes.list.iter().map(|(wish, _)| *wish).collect()).unwrap_or_default();
        if list.is_empty() {
            self.wishes.remove(&id);
        }
        self.edit(move |content| {
            if list.is_empty() {
                content.wishes.remove(&id);
            } else {
                content.wishes.insert(id, list.clone());
            }
        });
    }

    /// Takes back what was cancelled before the core heard of it. One that the core is just being asked to take waits for the answer.
    fn withdraw(&mut self) {
        let is_cancelled = |id: &OfferId| self.wishes.get(id).is_some_and(|wishes| wishes.list.iter().any(|(wish, _)| *wish == Wish::Cancel));
        let gone = self.sends.iter().filter(|(id, send)| self.row(id).is_none() && !send.noted.is_heard && !send.is_open && is_cancelled(id));
        for id in gone.map(|(id, _)| *id).collect::<Vec<_>>() {
            if let Some(send) = self.sends.remove(&id) {
                self.withdrawn.push(shown_send(id, &send.noted, (FileState::Cancelled, None), true));
            }
            // An app before this one may have asked the core. Then the list names it, and the core has to hear the wish.
            let is_all_known = self.is_known;
            if is_all_known {
                self.wishes.remove(&id);
            }
            self.edit(move |content| {
                content.sends.remove(&id);
                if is_all_known {
                    content.wishes.remove(&id);
                }
            });
        }
    }

    // What the core says.

    /// Takes in what the core says of one transfer now.
    pub fn hear(&mut self, mut seen: Seen) {
        let Ok(id) = seen.id.parse() else { return };
        // Whatever the core says: an app shows it, and a shelf names a file by it.
        seen.name = clean_file_name(&seen.name);
        seen.note = seen.note.as_deref().and_then(clean_note);
        self.heard += 1;
        let heard = self.heard;
        let ends = is_ended(&seen) || is_over(&seen);
        self.is_untidy |= ends;
        if ends || seen.state == mixdog_app_protocol::v2::files::FileState::Failed {
            (self.is_full, self.freed) = (false, heard);
        }
        match self.row_mut(&id) {
            Some(row) => {
                if !waits(&seen) {
                    row.given_up = None;
                } else if !waits(&row.seen) {
                    // Somebody wants it to go on. The wait was only for a line that broke.
                    row.patience = Patience::new();
                }
                (row.seen, row.heard, row.spoken_of) = (seen, heard, heard);
            }
            None => {
                let (live, given_up, volume, patience, search) = (None, None, None, Patience::new(), Search::No);
                self.rows.insert(0, Row { id, seen, heard, spoken_of: heard, live, reached: 0, patience, given_up, volume, search });
                // The app that asked the core to take it was ended before it heard the answer. This one took it back.
                if let Some(at) = self.withdrawn.iter().position(|gone| gone.id == id.to_string()) {
                    self.withdrawn.remove(at);
                    self.wish(id, Wish::Cancel);
                }
            }
        }
        if let Some(send) = self.sends.get_mut(&id).filter(|send| !send.noted.is_heard || send.noted.failed.is_some()) {
            (send.noted.is_heard, send.noted.failed) = (true, None);
            self.note_send(id);
        }
    }

    /// Takes in the answer to a call that was made when `since` was the last that was heard. The core tells of a change before it
    /// answers, and an answer that was lost with its connection comes again as it was then: news that came meanwhile are newer, and a
    /// list that comes next is.
    fn answered(&mut self, seen: Seen, since: u64) {
        let Ok(id) = seen.id.parse::<OfferId>() else { return };
        let heard = self.row(&id).map_or(since, |row| row.heard);
        if heard <= since {
            self.hear(seen);
            if let Some(row) = self.row_mut(&id) {
                row.heard = heard;
            }
        }
    }

    /// Takes in the whole list, which was asked for when `since` was the last that was heard. The core has those of `odd` as well, and
    /// nothing is done for them or against them.
    pub fn hear_all(&mut self, list: Vec<Seen>, odd: Vec<OfferId>, since: u64, now: u64) {
        for seen in list.into_iter().rev() {
            let newer = self.rows.iter().any(|row| row.seen.id == seen.id && row.heard > since);
            if !newer {
                self.hear(seen);
            }
        }
        // What the list does not name the core has forgotten, unless it came after the question.
        self.rows.retain(|row| row.spoken_of > since || row.live.is_some());
        (self.is_known, self.is_current, self.is_old, self.is_full) = (true, true, false, false);
        self.odd = odd;
        let mut lost = Vec::new();
        for (id, send) in &mut self.sends {
            // One that it is asked for right now it may have after all.
            send.is_open &= send.busy.is_some();
            if send.noted.is_heard && !self.rows.iter().any(|row| row.id == *id) && !self.odd.contains(id) {
                lost.push(*id);
            }
        }
        for id in lost {
            // The core lost its book, or the file arrived long ago.
            match self.sends.get_mut(&id) {
                Some(send) if now.saturating_sub(send.noted.at) < OFFER_AGAIN_FOR => send.noted.is_heard = false,
                _ => drop(self.sends.remove(&id)),
            }
            self.note_send(id);
        }
        // It has a word for files now. What failed for the want of one goes on by itself: the person has seen to all there was. What they
        // said of it meanwhile holds.
        let refused = self.sends.iter().filter(|(_, send)| send.noted.failed == Some(FileFailure::TooOld)).map(|(id, _)| *id).collect::<Vec<_>>();
        for id in refused {
            if let Some(send) = self.sends.get_mut(&id) {
                (send.noted.failed, send.looked_at, send.patience) = (None, None, Patience::new());
            }
            self.note_send(id);
        }
        let nobodys =
            self.wishes.keys().filter(|id| self.row(id).is_none() && !self.sends.contains_key(id) && !self.odd.contains(id)).copied().collect::<Vec<_>>();
        for id in nobodys {
            self.wishes.remove(&id);
            self.note_wishes(id);
        }
        self.withdraw();
    }

    /// The core has no word for files. What was to be sent says so, until a newer core says what there is.
    pub fn is_too_old(&mut self) {
        (self.is_known, self.is_old) = (true, true);
        let waiting = self.sends.iter().filter(|(_, send)| send.noted.failed.is_none()).map(|(id, _)| *id).collect::<Vec<_>>();
        for id in waiting {
            self.give_up_sending(id, FileFailure::TooOld);
        }
    }

    // What there is to do.

    /// The files nobody has looked at. The caller does, and says so with [`looked`](Self::looked).
    pub fn next_looks(&mut self) -> Vec<(OfferId, String)> {
        let busy = self.sends.values().filter(|send| send.takes_a_call()).count();
        let mut waiting: Vec<_> =
            self.sends.iter_mut().filter(|(_, send)| send.noted.facts.is_none() && send.noted.failed.is_none() && send.busy.is_none()).collect();
        waiting.sort_by_key(|(_, send)| send.noted.at);
        let looks = waiting.into_iter().take(MOST_CALLS.saturating_sub(busy));
        looks
            .map(|(id, send)| {
                send.busy = Some(Instant::now());
                (*id, send.noted.source.clone())
            })
            .collect()
    }

    pub fn looked(&mut self, id: OfferId, facts: Option<Facts>) {
        let Some(send) = self.sends.get_mut(&id) else { return };
        (send.busy, send.is_open) = (None, false);
        match facts {
            Some(facts) => {
                (send.noted.facts, send.looked_at) = (Some(facts), Some(Instant::now()));
                self.note_send(id);
            }
            None => self.give_up_sending(id, FileFailure::Unreadable),
        }
    }

    pub fn renewed(&mut self, id: OfferId, facts: Facts) {
        if let Some(send) = self.sends.get_mut(&id).filter(|send| send.noted.facts.as_ref() != Some(&facts)) {
            (send.noted.facts, send.looked_at) = (Some(facts), Some(Instant::now()));
            self.note_send(id);
        }
    }

    fn give_up_sending(&mut self, id: OfferId, why: FileFailure) {
        if let Some(send) = self.sends.get_mut(&id) {
            send.noted.failed = Some(why);
            self.note_send(id);
        }
    }

    /// The files to offer now, the oldest first. A core that is full is asked again when one of the others has ended.
    pub fn next_offers(&mut self) -> Vec<(OfferId, Sending, bool)> {
        if !self.is_current || self.is_full {
            return Vec::new();
        }
        let busy = self.sends.values().filter(|send| send.takes_a_call()).count();
        let odd = &self.odd;
        let is_due = |(id, send): &(&OfferId, &mut Send)| {
            let Send { noted, patience, busy, is_open, .. } = &**send;
            // Whatever has a row is heard.
            !noted.is_heard && !odd.contains(id) && noted.facts.is_some() && noted.failed.is_none() && busy.is_none() && !is_open && patience.is_over()
        };
        let mut due: Vec<_> = self.sends.iter_mut().filter(is_due).collect();
        due.sort_by_key(|(_, send)| send.noted.at);
        let offers = due.into_iter().take(MOST_CALLS.saturating_sub(busy));
        offers
            .map(|(id, send)| {
                (send.busy, send.is_open) = (Some(Instant::now()), true);
                let is_fresh = send.looked_at.is_some_and(|at| at.elapsed() < Duration::from_secs(10));
                (*id, send.noted.clone(), is_fresh)
            })
            .collect()
    }

    /// The core answered an offer that was made when `since` was the last that was heard. `true` when the list has to be read again.
    pub fn offered(&mut self, id: OfferId, heard: Heard, since: u64) -> bool {
        let Some(send) = self.sends.get_mut(&id) else { return false };
        send.busy = None;
        send.is_open = matches!(heard, Heard::Lost);
        match heard {
            Heard::Yes(seen) => self.answered(*seen, since),
            Heard::No(why) => self.give_up_sending(id, why),
            // Unless one has ended since the question.
            Heard::Full => self.is_full = self.freed <= since,
            Heard::NotNow | Heard::Unknown => send.patience.begin(false),
            Heard::Lost => return true,
        }
        self.withdraw();
        false
    }

    /// The wishes to tell the core now.
    pub fn next_wishes(&mut self) -> Vec<(OfferId, Wish, u64)> {
        if !self.is_current {
            return Vec::new();
        }
        let asked = self.wishes.values().filter(|wishes| wishes.asked.is_some()).count();
        let (rows, is_full) = (&self.rows, self.is_full);
        let due = self.wishes.iter_mut().filter_map(|(id, wishes)| {
            let (wish, nth) = *wishes.list.first()?;
            let row = rows.iter().find(|row| row.id == *id)?;
            // The core has to have heard that this phone gave up, and the line that says so has to be gone. Otherwise the word comes
            // behind the wish and undoes it.
            let has_failed = row.seen.state == mixdog_app_protocol::v2::files::FileState::Failed;
            let gives_up = row.given_up.is_some() || (row.live.is_some() && has_failed);
            // One that is paused has its place in a core that is full, and one that has failed needs one. Were both to wait for a place,
            // nothing would ever go on once all are paused.
            let is_early = wish == Wish::Resume && ((is_full && has_failed) || gives_up);
            (wishes.asked.is_none() && wishes.patience.is_over() && !is_early).then(|| {
                wishes.asked = Some(nth);
                (*id, wish, nth)
            })
        });
        due.take(MOST_CALLS.saturating_sub(asked)).collect()
    }

    /// The core answered a wish. `true` when the list has to be read again.
    pub fn told(&mut self, id: OfferId, nth: u64, heard: Heard, since: u64) -> bool {
        if let Some(wishes) = self.wishes.get_mut(&id) {
            wishes.asked = None;
            // One that the core does not know goes with its file, or takes it back, once the list has said so.
            let is_settled = matches!(heard, Heard::Yes(_) | Heard::No(_));
            if is_settled {
                wishes.list.retain(|(_, other)| *other != nth);
                self.note_wishes(id);
            } else {
                wishes.patience.begin(false);
            }
        }
        match heard {
            Heard::Yes(seen) => self.answered(*seen, since),
            // Unless one has ended since the question.
            Heard::Full => self.is_full = self.freed <= since,
            Heard::Lost | Heard::Unknown => return true,
            Heard::No(_) | Heard::NotNow => {}
        }
        false
    }

    /// The connections that are due, if `carries` has nothing against them.
    pub fn due(&mut self) -> Vec<Due> {
        let mut due = Vec::new();
        // The oldest first: they were asked for first.
        for at in (0..self.rows.len()).rev() {
            let row = &self.rows[at];
            if row.live.is_some() || !waits(&row.seen) || !row.patience.is_over() {
                continue;
            }
            let (id, shown) = (row.id, self.show_row(row));
            let is_landed = self.receives.get(&id).is_some_and(|receiving| receiving.landed.is_some());
            let work = match (row.given_up, shown.way) {
                _ if is_landed => Work::TellOfLanding,
                (Some(why), _) => Work::GiveUp(why),
                _ if !matches!(shown.state, FileState::Waiting | FileState::Moving) => continue,
                (None, FileWay::ToComputer) => match self.sends.get(&id) {
                    Some(send) => Work::Send(Box::new(send.noted.clone())),
                    None if row.search == Search::Runs => continue,
                    None => Work::GiveUp(FileFailure::UnknownOffer),
                },
                (None, FileWay::ToPhone) => match row.seen.stamp.clone().and_then(Stamp::new) {
                    Some(stamp) => {
                        let (name, size, from) = (shown.name.clone(), shown.size, mixdog_parcel::From::Person);
                        Work::Receive(Offer { id, name, size, stamp, from, note: None })
                    }
                    None => Work::GiveUp(FileFailure::Protocol),
                },
            };
            due.push(Due { id, way: shown.way, shown, work });
        }
        due
    }

    /// Whether the notes have to be read again before a file is given up that this phone does not know: another program may have sent it.
    pub fn searches(&mut self, id: &OfferId) -> bool {
        self.row_mut(id).filter(|row| row.search == Search::No).map(|row| row.search = Search::Runs).is_some()
    }

    pub fn found(&mut self, id: OfferId, noted: Option<Sending>) {
        if let Some(row) = self.row_mut(&id) {
            row.search = Search::Over;
        }
        if let Some(noted) = noted {
            self.sends.entry(id).or_insert_with(|| Send::new(Sending { is_heard: true, ..noted }));
        }
    }

    /// The place of a connection, if there is one: what the caller holds of it.
    pub fn sit(&mut self, id: &OfferId, is_small: bool) -> Option<(Control, watch::Sender<Progress>, CancellationToken)> {
        let live = self.rows.iter().filter(|row| row.live.is_some());
        let (all, large) = live.fold((0, 0), |(all, large), row| (all + 1, large + usize::from(row.seen.size > SMALL)));
        if all >= MOST_LINES || (!is_small && large >= MOST_LARGE) {
            return None;
        }
        let row = self.row_mut(id)?;
        let (control, (out, progress), cut) = (Control::new(), watch::channel(Progress::default()), CancellationToken::new());
        row.live = Some(Live { control: control.clone(), progress, cut: cut.clone(), suspect: None });
        Some((control, out, cut))
    }

    /// The transfers with a line, to ask whether they may go on.
    pub fn at_work(&self) -> Vec<(OfferId, FileTransfer)> {
        self.rows.iter().filter(|row| row.live.is_some()).map(|row| (row.id, self.show_row(row))).collect()
    }

    /// The files that come to this phone just now.
    pub fn received_now(&self) -> usize {
        self.rows.iter().filter(|row| row.live.is_some() && row.seen.way == FileWay::ToPhone).count()
    }

    /// Lets go of a line. What it held stays, and the core waits for another one.
    pub fn cut(&self, id: &OfferId) {
        if let Some(live) = self.row(id).and_then(|row| row.live.as_ref()) {
            live.cut.cancel();
        }
    }

    /// Lets the lines do what is wanted of their transfers.
    pub fn steer(&self) {
        for (row, live) in self.rows.iter().filter_map(|row| Some((row, row.live.as_ref()?))) {
            match self.state_of(row).0 {
                FileState::Paused => live.control.pause(),
                FileState::Cancelled => live.control.cancel(),
                _ => live.control.go_on(),
            }
        }
    }

    /// Whether a file has room on `volume`, of which it needs `missing` bytes, beside what the others that were accepted still need. One
    /// that has none is given up, and nothing is kept free for it.
    pub fn has_room(&mut self, id: &OfferId, volume: Volume, missing: u64) -> bool {
        let is_other = |row: &&Row| row.id != *id && row.seen.way == FileWay::ToPhone;
        let is_there = |row: &&Row| row.volume.is_none_or(|number| number == volume.number);
        let others = self.rows.iter().filter(is_other).filter(is_there).map(|row| self.show_row(row));
        let open = others.filter(|other| matches!(other.state, FileState::Waiting | FileState::Moving | FileState::Paused));
        let promised = open.map(|other| other.size.saturating_sub(other.held)).fold(0, u64::saturating_add);
        let has_room = volume.room(promised) >= missing;
        if let Some(row) = self.row_mut(id) {
            row.volume = Some(volume.number);
            if !has_room {
                row.given_up = Some(FileFailure::NoSpace);
            }
        }
        has_room
    }

    /// A line ended. `why` when this phone ended it for good.
    pub fn ended(&mut self, id: OfferId, landed: Option<Landed>, why: Option<FileFailure>) {
        let Some(row) = self.row_mut(&id) else { return };
        // Against what the last line came to. The core counts what is on its way too, and says it all the time.
        let held = row.live.take().map_or(0, |live| live.progress.borrow().held);
        let moved = held > row.reached;
        if held > 0 {
            row.reached = held;
        }
        // The core says what comes next. Until it has, or while it still waits for a connection, the wait keeps this from being a loop.
        row.patience.begin(moved);
        if waits(&row.seen) {
            row.given_up = why.or(row.given_up);
        }
        // While the line stood, nobody else threw its partial file away.
        let is_over = is_over(&row.seen);
        self.is_untidy |= is_over;
        if let Some((receiving, landed)) = self.receives.get_mut(&id).zip(landed) {
            receiving.landed = Some(landed);
        }
    }

    pub fn receives(&mut self, offer: &Offer) {
        self.receives.entry(offer.id).or_insert_with(|| Receiving { offer: offer.clone(), landed: None });
    }

    pub fn thrown_away(&mut self, id: &OfferId) {
        self.receives.remove(id);
    }

    /// The network is another one. What waited goes on now, and a line from before has to show that it moves.
    pub fn is_elsewhere(&mut self) {
        for row in &mut self.rows {
            row.patience = Patience::new();
            if let Some(live) = &mut row.live {
                live.suspect = Some((Instant::now(), live.progress.borrow().held));
            }
        }
        self.sends.values_mut().for_each(|send| send.patience = Patience::new());
        self.wishes.values_mut().for_each(|wishes| wishes.patience = Patience::new());
    }

    pub fn cut_the_stale(&mut self) {
        for live in self.rows.iter_mut().filter_map(|row| row.live.as_mut()) {
            let Some((since, held)) = live.suspect else { continue };
            let progress = *live.progress.borrow();
            if progress.held != held || progress.state == State::Paused {
                live.suspect = None;
            } else if since.elapsed() >= STALE_AFTER {
                live.cut.cancel();
            }
        }
    }

    pub fn close(&mut self) {
        self.is_closing = true;
        for live in self.rows.iter().filter_map(|row| row.live.as_ref()) {
            live.cut.cancel();
        }
    }

    pub fn is_at_work(&self) -> bool {
        self.rows.iter().any(|row| row.live.is_some())
    }

    /// When to look again although nothing happens.
    pub fn next_look(&self) -> Option<Instant> {
        let rows = self.rows.iter().filter(|row| row.live.is_none() && waits(&row.seen)).filter_map(|row| row.patience.until);
        let sends = self.sends.values().filter(|send| !send.noted.is_heard && send.noted.failed.is_none()).filter_map(|send| match send.busy {
            Some(since) => Some(since + HANGS_AFTER),
            None => send.patience.until,
        });
        let wishes = self.wishes.values().filter(|wishes| wishes.asked.is_none()).filter_map(|wishes| wishes.patience.until);
        let shows = self.is_at_work().then(|| Instant::now() + SHOW_EVERY);
        // One that is over already was looked at, and waits for something else.
        rows.chain(sends).chain(wishes).filter(|until| *until > Instant::now()).chain(shows).min()
    }

    // What is thrown away and forgotten.

    /// The partial files that nobody goes on with, and what there is no reason to remember: the core forgets files that arrived too some
    /// day, and one it does not know would be sent a second time. After the whole list (`is_whole`) that holds for what the core does not
    /// know either.
    pub fn leftovers(&self, is_whole: bool) -> (Vec<Offer>, Vec<OfferId>) {
        // Row by row: there may be a thousand of each.
        let ended = self.rows.iter().filter(|row| (is_ended(&row.seen) || is_over(&row.seen)) && self.sends.contains_key(&row.id));
        let mut forgotten: Vec<OfferId> = ended.map(|row| row.id).collect();
        // A line that still stands throws its own away.
        let is_gone = |id: &OfferId| self.row(id).map_or(is_whole && !self.odd.contains(id), |row| row.live.is_none() && is_over(&row.seen));
        let gone = self.receives.iter().filter(|(id, receiving)| receiving.landed.is_none() && is_gone(id));
        let over = gone.map(|(_, receiving)| receiving.offer.clone()).collect();
        // Where a file landed is of interest for as long as the core shows it.
        let is_history = |id: &OfferId, receiving: &Receiving| is_whole && receiving.landed.is_some() && self.row(id).is_none() && !self.odd.contains(id);
        forgotten.extend(self.receives.iter().filter(|(id, receiving)| is_history(id, receiving)).map(|(id, _)| *id));
        (over, forgotten)
    }

    pub fn forget(&mut self, gone: Vec<OfferId>) {
        if gone.is_empty() {
            return;
        }
        self.sends.retain(|id, _| !gone.contains(id));
        self.receives.retain(|id, _| !gone.contains(id));
        self.edit(move |content| {
            content.sends.retain(|id, _| !gone.contains(id));
            content.receives.retain(|id, _| !gone.contains(id));
        });
    }

    // What the person sees.

    /// How a transfer stands, once the core has heard everything.
    fn state_of(&self, row: &Row) -> (FileState, Option<FileFailure>) {
        if self.receives.get(&row.id).is_some_and(|receiving| receiving.landed.is_some()) {
            // It is here, whether or not the core has heard of it.
            return (FileState::Done, None);
        }
        let known = match row.given_up {
            Some(why) => (FileState::Failed, Some(why)),
            None => (row.seen.state.into(), row.seen.why.map(Into::into)),
        };
        self.as_wished(&row.id, known)
    }

    fn as_wished(&self, id: &OfferId, state: (FileState, Option<FileFailure>)) -> (FileState, Option<FileFailure>) {
        let wishes = self.wishes.get(id).into_iter().flat_map(|wishes| &wishes.list);
        wishes.fold(state, |(state, why), (wish, _)| wish.on(state, why))
    }

    fn show_row(&self, row: &Row) -> FileTransfer {
        let seen = &row.seen;
        let progress = row.live.as_ref().map(|live| *live.progress.borrow());
        let landed = self.receives.get(&row.id).and_then(|receiving| receiving.landed.as_ref());
        let held = match progress {
            _ if landed.is_some() => seen.size,
            Some(progress) if progress.state != State::Starting => progress.held,
            // The core counts what was on its way as well.
            _ if seen.way == FileWay::ToPhone && row.reached > 0 => row.reached,
            _ => seen.held,
        };
        let (state, why) = self.state_of(row);
        FileTransfer {
            id: seen.id.clone(),
            way: seen.way,
            name: seen.name.clone(),
            size: seen.size,
            from: seen.from.clone(),
            note: seen.note.clone(),
            session: seen.thread_id.as_ref().map(ToString::to_string),
            state,
            why,
            is_told: !self.wishes.contains_key(&row.id),
            held,
            place: landed.map(|landed| landed.place.clone()),
            at: seen.at,
            changed_at: seen.changed_at,
        }
    }

    pub fn show(&self) -> FileList {
        let rows = self.rows.iter().map(|row| self.show_row(row));
        let known: HashSet<OfferId> = self.rows.iter().map(|row| row.id).collect();
        let sends = self.sends.iter().filter(|(id, _)| !known.contains(id)).map(|(id, send)| {
            let state = match send.noted.failed {
                Some(why) => (FileState::Failed, Some(why)),
                // From before the app was started. The core has not said yet how far it is.
                None if send.noted.is_heard => (FileState::Waiting, None),
                None => (FileState::Unheard, None),
            };
            let is_told = state.0 != FileState::Unheard && !self.wishes.contains_key(id);
            shown_send(*id, &send.noted, self.as_wished(id, state), is_told)
        });
        let mut items: Vec<_> = rows.chain(sends).chain(self.withdrawn.iter().cloned()).collect();
        items.sort_by_key(|transfer| std::cmp::Reverse(transfer.at));
        FileList { items, known: self.is_known }
    }
}

/// A file of which the core has not heard.
fn shown_send(id: OfferId, noted: &Sending, (state, why): (FileState, Option<FileFailure>), is_told: bool) -> FileTransfer {
    FileTransfer {
        id: id.to_string(),
        way: FileWay::ToComputer,
        name: noted.name.clone(),
        size: noted.facts.as_ref().map_or(0, |facts| facts.size),
        from: FileFrom::Person,
        note: noted.note.clone(),
        session: noted.session.clone(),
        state,
        why,
        is_told,
        held: 0,
        place: None,
        at: noted.at,
        changed_at: noted.at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(byte: u8) -> OfferId {
        OfferId::from_bytes([byte; 16])
    }

    fn seen(byte: u8, way: &str, size: u64, state: &str) -> Seen {
        let transfer = serde_json::json!({
            "id": id(byte), "phone": "p", "way": way, "name": "a", "size": size, "from": { "kind": "person" }, "state": state, "held": 0,
            "stamp": "s", "at": byte, "changedAt": 1,
        });
        serde_json::from_value(transfer).unwrap()
    }

    fn stands(table: &Table, byte: u8) -> (FileState, Option<FileFailure>) {
        let list = table.show();
        let transfer = list.items.iter().find(|transfer| transfer.id == id(byte).to_string()).unwrap();
        (transfer.state, transfer.why)
    }

    /// Two films that fit one by one and not together: one of them comes.
    #[test]
    fn what_was_accepted_before_has_its_room() {
        let mut table = Table::new(Content::default());
        for (byte, way) in [(1, "toPhone"), (2, "toPhone"), (3, "toComputer")] {
            table.hear(seen(byte, way, 600, "waiting"));
        }
        let volume = |number| Volume { number, free: 1050, size: 1000 };
        assert!(!table.has_room(&id(1), volume(7), 600));
        assert_eq!(stands(&table, 1), (FileState::Failed, Some(FileFailure::NoSpace)));
        assert!(table.has_room(&id(2), volume(7), 600), "nothing is kept free for one that was given up");
        // The person has made no room, and the other card has enough.
        table.hear(seen(1, "toPhone", 600, "failed"));
        table.hear(seen(1, "toPhone", 600, "waiting"));
        assert!(table.has_room(&id(1), volume(8), 600));
    }

    /// The person tries again before the newer core has said what there is, and has held or taken back the others.
    #[test]
    fn what_an_old_core_did_not_take_goes_to_the_next_one() {
        let mut table = Table::new(Content::default());
        for byte in 1..=4 {
            let file = NewFile { id: id(byte).to_string(), source: "a".into(), name: "a".into(), note: None, session: None };
            table.send(id(byte), file, 1);
        }
        table.wish(id(2), Wish::Pause);
        table.is_too_old();
        table.wish(id(1), Wish::Resume);
        table.wish(id(3), Wish::Cancel);
        // As the keeper does it for as long as it knows of no newer one.
        table.is_too_old();
        assert_eq!(stands(&table, 1), (FileState::Failed, Some(FileFailure::TooOld)));
        table.give_up_sending(id(4), FileFailure::Unreadable);
        table.hear_all(Vec::new(), Vec::new(), 0, 1);
        assert_eq!([1, 2, 3, 4].map(|byte| stands(&table, byte).0), [FileState::Unheard, FileState::Paused, FileState::Cancelled, FileState::Failed]);
        let looks: Vec<_> = table.next_looks().into_iter().map(|(id, _)| id).collect();
        assert_eq!(looks, [id(1), id(2)]);
    }

    #[test]
    fn wishes_are_told_in_their_order_and_the_last_word_counts() {
        let mut table = Table::new(Content::default());
        table.wish(id(1), Wish::Accept);
        table.wish(id(9), Wish::Accept);
        table.hear_all(vec![seen(1, "toPhone", 1, "offered")], Vec::new(), 0, 1);
        table.wish(id(1), Wish::Pause);
        assert_eq!(stands(&table, 1).0, FileState::Paused);
        let (first, wish, nth) = table.next_wishes()[0];
        assert_eq!((first, wish, table.next_wishes().len()), (id(1), Wish::Accept, 0), "one at a time, and none for what nobody knows");
        // The person changes their mind while the core is asked.
        table.wish(id(1), Wish::Resume);
        table.wish(id(1), Wish::Cancel);
        assert!(!table.told(id(1), nth, Heard::Yes(Box::new(seen(1, "toPhone", 1, "waiting"))), table.heard));
        assert_eq!(stands(&table, 1).0, FileState::Cancelled);
        let told = table.next_wishes();
        assert_eq!((told.len(), told[0].1), (1, Wish::Cancel));
        // The file was faster.
        table.told(id(1), told[0].2, Heard::Yes(Box::new(seen(1, "toPhone", 1, "done"))), table.heard);
        assert_eq!((stands(&table, 1).0, table.next_wishes().len()), (FileState::Done, 0));
        assert!(table.show().items[0].is_told);
    }

    /// The app is started again while the computer sleeps. The core knows the file, so it has to hear that it was cancelled.
    #[test]
    fn what_the_core_knew_before_the_app_was_ended_is_not_taken_back_behind_its_back() {
        let noted = Sending {
            source: "a".into(),
            name: "a".into(),
            note: None,
            session: None,
            facts: Some(Facts { size: 5, stamp: Stamp::new("s").unwrap() }),
            at: 1,
            is_heard: true,
            failed: None,
        };
        let mut content = Content::default();
        content.sends = BTreeMap::from([(id(1), noted.clone()), (id(2), Sending { is_heard: false, at: 2, ..noted })]);
        let mut table = Table::new(content);
        assert_eq!([1, 2].map(|byte| stands(&table, byte).0), [FileState::Waiting, FileState::Unheard]);
        table.wish(id(1), Wish::Cancel);
        table.wish(id(2), Wish::Cancel);
        assert_eq!(
            table.show().items.iter().map(|transfer| (transfer.state, transfer.is_told)).collect::<Vec<_>>(),
            [(FileState::Cancelled, true), (FileState::Cancelled, false)]
        );
        table.hear_all(vec![seen(1, "toComputer", 5, "waiting")], Vec::new(), 0, 1);
        assert_eq!(table.next_wishes().iter().map(|(id, wish, _)| (*id, *wish)).collect::<Vec<_>>(), [(id(1), Wish::Cancel)]);
        assert!(table.next_offers().is_empty());
    }

    /// A Coy of next year has it in a state of its own.
    #[test]
    fn what_this_phone_has_no_word_for_is_left_alone() {
        let mut table = Table::new(Content::default());
        let offer = Offer { id: id(1), name: "a".into(), size: 1, stamp: Stamp::new("s").unwrap(), from: mixdog_parcel::From::Person, note: None };
        table.receives(&offer);
        table.hear_all(Vec::new(), vec![id(1)], 0, 1);
        assert_eq!(table.leftovers(true), (Vec::new(), Vec::new()));
        table.hear_all(Vec::new(), Vec::new(), 0, 1);
        assert_eq!(table.leftovers(true), (vec![offer], Vec::new()));
    }

    fn sending(at: u64, is_heard: bool) -> Sending {
        let facts = Some(Facts { size: 5, stamp: Stamp::new("s").unwrap() });
        Sending { source: "a".into(), name: "a".into(), note: None, session: None, facts, at, is_heard, failed: None }
    }

    fn noted(sends: &[(u8, Sending)]) -> Table {
        let mut content = Content::default();
        content.sends = sends.iter().map(|(byte, noted)| (id(*byte), noted.clone())).collect();
        Table::new(content)
    }

    /// The app was ended while it asked the core, and the person cancels before the two meet again.
    #[test]
    fn a_file_that_was_taken_back_is_cancelled_when_the_core_has_it_after_all() {
        let mut content = Content::default();
        content.sends = BTreeMap::from([(id(1), sending(1, false))]);
        let mut table = Table::new(content.clone());
        table.wish(id(1), Wish::Cancel);
        assert_eq!(stands(&table, 1).0, FileState::Cancelled);
        table.edits.iter().for_each(|edit| edit(&mut content));
        // The same app, and one that starts once more before the core is there.
        for mut table in [table, Table::new(content)] {
            table.hear_all(vec![seen(1, "toComputer", 5, "waiting")], Vec::new(), 0, 1);
            assert_eq!((table.show().items.len(), stands(&table, 1).0, table.due().len()), (1, FileState::Cancelled, 0));
            assert_eq!(table.next_wishes().iter().map(|(id, wish, _)| (*id, *wish)).collect::<Vec<_>>(), [(id(1), Wish::Cancel)]);
        }
        // Mostly the core has never heard of it.
        let mut table = noted(&[(1, sending(1, false))]);
        table.wish(id(1), Wish::Cancel);
        table.hear_all(Vec::new(), Vec::new(), 0, 1);
        assert!(table.wishes.is_empty() && stands(&table, 1).0 == FileState::Cancelled);
    }

    /// The core forgot it in the moment in which it was asked to cancel it.
    #[test]
    fn a_cancel_outlives_a_core_that_does_not_know_the_file() {
        let mut table = noted(&[(1, sending(1, true))]);
        table.hear_all(vec![seen(1, "toComputer", 5, "waiting")], Vec::new(), 0, 1);
        table.wish(id(1), Wish::Cancel);
        let (_, _, nth) = table.next_wishes()[0];
        assert!(table.told(id(1), nth, Heard::Unknown, table.heard), "the list says more");
        table.hear_all(Vec::new(), Vec::new(), table.heard, 1);
        assert_eq!((stands(&table, 1).0, table.next_offers().len()), (FileState::Cancelled, 0));
    }

    /// The word that the core is full comes behind the word that a place is free.
    #[test]
    fn a_place_that_is_free_since_the_question_is_asked_for() {
        let mut table = noted(&[(1, sending(1, false))]);
        table.hear_all(vec![seen(2, "toComputer", 5, "moving")], Vec::new(), 0, 1);
        assert_eq!(table.next_offers().len(), 1);
        let since = table.heard;
        table.hear(seen(2, "toComputer", 5, "done"));
        table.offered(id(1), Heard::Full, since);
        assert_eq!(table.next_offers().len(), 1);
        table.offered(id(1), Heard::Full, table.heard);
        assert_eq!(table.next_offers().len(), 0, "until another one ends");
    }

    /// Everything that a full core has is paused, so no place gets free by itself. The person goes on with it.
    #[test]
    fn what_is_paused_goes_on_although_the_core_is_full() {
        let mut table = noted(&[(1, sending(1, true)), (2, sending(2, true)), (3, sending(3, false))]);
        table.hear_all(vec![seen(1, "toComputer", 5, "paused"), seen(2, "toComputer", 5, "failed")], Vec::new(), 0, 1);
        assert_eq!(table.next_offers().len(), 1);
        table.offered(id(3), Heard::Full, table.heard);
        table.wish(id(1), Wish::Resume);
        table.wish(id(2), Wish::Resume);
        let asked: Vec<_> = table.next_wishes().into_iter().map(|(id, wish, _)| (id, wish)).collect();
        assert_eq!(asked, [(id(1), Wish::Resume)], "the one that failed waits for a place");
        table.hear(seen(1, "toComputer", 5, "done"));
        assert_eq!(table.next_wishes().len(), 1);
    }

    /// Another program of this phone sent it, and its note is being read.
    #[test]
    fn a_file_is_not_given_up_while_its_note_is_looked_for() {
        let mut table = noted(&[]);
        for byte in [1, 2] {
            table.hear(seen(byte, "toComputer", 5, "waiting"));
            assert!(table.searches(&id(byte)));
        }
        assert!(table.due().is_empty());
        table.found(id(1), None);
        table.found(id(2), Some(sending(1, true)));
        let due = table.due();
        assert!(matches!(&*due, [Due { work: Work::GiveUp(FileFailure::UnknownOffer), .. }, Due { work: Work::Send(_), .. }]));
    }
}
