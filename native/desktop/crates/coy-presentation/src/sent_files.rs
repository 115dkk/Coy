//! The files that an agent sent to a phone (ADR 0027), as the card of the call shows them. The call answers at once and knows only which
//! files it offered. How each gets on, the core tells of its transfers (`files/list`, `files/changed`); whether the phone can fetch them,
//! it tells of its phones (`reach/read`, `reach/updated`). Here they are joined, and what a card says of a file is decided without a screen.

use std::collections::HashMap;
use std::sync::Arc;

pub use mixdog_app_protocol::v2::files::{FileFailure, FileState, FileTransfer};
use mixdog_app_protocol::v2::reach::{ReachListening, ReachState};
use mixdog_app_server_client::Json;
use mixdog_protocol::item::ToolRun;
use mixdog_protocol::{MaybeBlob, SEND_TO_PHONE_META, ToolMetaFile};
use mixdog_view_model::tool_primitives::normalize_tool_name;

/// The tool's name.
const TOOL: &str = "send_to_phone";

/// How many files of a phone are on their way at a time: all of them, and those of them that are larger than `SMALL`. The phone keeps to it
/// (`MOST_LINES` and `MOST_LARGE` in its core).
const LINES: usize = 4;
const LARGE: usize = 3;
const SMALL: u64 = 8 * 1024 * 1024;

/// A phone that is there takes a file at once, unless it asks the person or waits for another network. After this (milliseconds) it does.
const AT_ONCE: i64 = 3_000;

#[derive(Debug, Clone, PartialEq)]
pub struct SentCard {
    /// The phone, as `reach/read` names it.
    pub phone: String,
    /// What it was called when the files were sent.
    called: Option<String>,
    pub files: Vec<SentFile>,
    now: PhoneNow,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SentFile {
    pub name: String,
    /// As the answer of the call has it, which is rounded.
    told_size: Option<u64>,
    fate: Fate,
}

#[derive(Debug, Clone, PartialEq)]
enum Fate {
    /// It was not offered, for the reason with this code.
    Kept(String),
    Offered {
        transfer: String,
        known: Known,
        /// As many files as go at a time are on their way before it.
        queued: bool,
    },
}

/// What the core has said of a transfer.
#[derive(Debug, Clone, Default, PartialEq)]
enum Known {
    /// Nothing yet.
    #[default]
    Unsaid,
    /// That it has no such transfer, or not any more.
    Forgotten,
    Here(Arc<FileTransfer>),
}

/// What of the phones matters to a file that is for one of them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct PhoneNow {
    /// `None` for one that is not paired any more.
    name: Option<String>,
    /// Since when it is connected (epoch ms).
    connected: Option<i64>,
    door: Door,
}

/// Whether phones reach this computer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Door {
    #[default]
    Open,
    /// The person has switched it off.
    Off,
    /// It is on and does not work: the page of the phones says why.
    Broken,
}

/// How a file stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing<'a> {
    /// It was not offered: the code of `files/send`, or of the tool.
    NotSent(&'a str),
    /// The core has not said yet.
    Unsaid,
    /// The core has forgotten the transfer, so nobody can say how it ended.
    Forgotten,
    Waits(WaitsFor),
    Moving,
    Paused,
    /// It is on the phone, whole.
    There,
    /// Somebody did not want it on the phone.
    Declined,
    Cancelled,
    Failed(FileFailure),
}

/// What a file waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitsFor {
    /// Phones cannot connect now.
    Door(Door),
    /// The phone is off, or somewhere else.
    Phone,
    /// The phone has just heard of it.
    Moment,
    /// The person has to agree on the phone. It asks on mobile data, or always: that is a setting there, and the core does not hear which it is.
    Answer,
    /// It was agreed to, and now the phone has only mobile data, for which it asks anew.
    Network,
    /// Other files go before it.
    Turn,
}

/// What a person can do to a file on its way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileAct {
    Pause,
    Resume,
    Cancel,
}

impl FileAct {
    pub fn method(self) -> &'static str {
        match self {
            FileAct::Pause => "files/pause",
            FileAct::Resume => "files/resume",
            FileAct::Cancel => "files/cancel",
        }
    }
}

impl SentCard {
    /// The files of a call; `None` for any other call, and for one that found no phone to send them to.
    pub(crate) fn read(run: &ToolRun) -> Option<Self> {
        let meta = run.tool_meta.as_ref().filter(|meta| meta.code == SEND_TO_PHONE_META && !meta.files.is_empty())?;
        let answer = match &run.result {
            Some(MaybeBlob::Inline(answer)) => answer.as_str(),
            _ => "",
        };
        // `Offered 2 files to "Pixel". The phone …`, then a line for each file: `- app.apk (2.8 MB): offered`.
        let (first, rest) = answer.split_once('\n').unwrap_or((answer, ""));
        let called = first.split_once(" to \"").and_then(|(_, rest)| Some(rest.rsplit_once("\".")?.0.to_owned()));
        let sizes: Vec<_> = rest.lines().map(told_size).collect();
        let sizes = Some(sizes).filter(|sizes| sizes.len() == meta.files.len()).unwrap_or_else(|| vec![None; meta.files.len()]);
        let files = meta.files.iter().zip(sizes).map(|(ToolMetaFile { name, transfer, why }, told_size)| SentFile {
            name: name.clone(),
            told_size,
            fate: match transfer {
                Some(transfer) => Fate::Offered { transfer: transfer.clone(), known: Known::Unsaid, queued: false },
                None => Fate::Kept(why.clone().unwrap_or_default()),
            },
        });
        Some(Self { phone: meta.phone.clone().unwrap_or_default(), called, files: files.collect(), now: PhoneNow::default() })
    }

    /// The phone's name now, else the one that it had then.
    pub fn name(&self) -> Option<&str> {
        self.now.name.as_deref().or(self.called.as_deref())
    }

    /// Takes over what is known now, and answers whether the card shows something new by that.
    pub(crate) fn follow(&mut self, deliveries: &Deliveries) -> bool {
        let before = self.clone();
        self.now = deliveries.phones.get(&self.phone);
        for file in &mut self.files {
            if let Fate::Offered { transfer, known, queued } = &mut file.fate {
                *known = deliveries.transfers.get(transfer);
                *queued = matches!(known, Known::Here(held) if held.state == FileState::Waiting && deliveries.transfers.are_before(held));
            }
        }
        *self != before
    }

    /// The card as it is with these transfers and phones, outside the model (a preview, a test).
    pub fn told(mut self, transfers: Vec<FileTransfer>, reach: ReachState) -> Self {
        let mut deliveries = Deliveries::default();
        let asked = deliveries.transfers.ask();
        deliveries.transfers.answer(asked, transfers);
        deliveries.phones.tell(reach);
        self.follow(&deliveries);
        self
    }

    /// How a file stands at `now_ms`.
    pub fn standing<'a>(&self, file: &'a SentFile, now_ms: i64) -> Standing<'a> {
        let (held, queued) = match &file.fate {
            Fate::Kept(why) => return Standing::NotSent(why),
            Fate::Offered { known: Known::Unsaid, .. } => return Standing::Unsaid,
            Fate::Offered { known: Known::Forgotten, .. } => return Standing::Forgotten,
            Fate::Offered { known: Known::Here(held), queued, .. } => (held, *queued),
        };
        match held.state {
            FileState::Offered | FileState::Waiting => Standing::Waits(self.waits_for(held, queued, now_ms)),
            FileState::Moving => Standing::Moving,
            FileState::Paused => Standing::Paused,
            FileState::Done => Standing::There,
            FileState::Refused => Standing::Declined,
            FileState::Cancelled => Standing::Cancelled,
            FileState::Failed => Standing::Failed(held.why.unwrap_or(FileFailure::Protocol)),
        }
    }

    fn waits_for(&self, held: &FileTransfer, queued: bool, now_ms: i64) -> WaitsFor {
        if self.now.door != Door::Open {
            return WaitsFor::Door(self.now.door);
        }
        let Some(connected) = self.now.connected else { return WaitsFor::Phone };
        if queued {
            return WaitsFor::Turn;
        }
        let since = i64::try_from(held.changed_at).unwrap_or_default().max(connected);
        match held.state {
            _ if now_ms.saturating_sub(since) < AT_ONCE => WaitsFor::Moment,
            FileState::Offered => WaitsFor::Answer,
            _ => WaitsFor::Network,
        }
    }

    /// Why none of its files goes on: phones cannot connect.
    pub fn shut(&self) -> Option<Door> {
        let waits = |file: &SentFile| file.here().is_some_and(|held| matches!(held.state, FileState::Offered | FileState::Waiting));
        Some(self.now.door).filter(|door| *door != Door::Open && self.files.iter().any(waits))
    }
}

impl SentFile {
    fn here(&self) -> Option<&Arc<FileTransfer>> {
        match &self.fate {
            Fate::Offered { known: Known::Here(held), .. } => Some(held),
            _ => None,
        }
    }

    pub fn transfer(&self) -> Option<&str> {
        match &self.fate {
            Fate::Offered { transfer, .. } => Some(transfer),
            Fate::Kept(_) => None,
        }
    }

    pub fn size(&self) -> Option<u64> {
        self.here().map(|held| held.size).or(self.told_size)
    }

    /// The bytes that are on the phone.
    pub fn held(&self) -> u64 {
        self.here().map_or(0, |held| held.held.min(held.size))
    }

    /// The share of it that is on the phone. Of a file without a byte that is all of it.
    pub fn share(&self) -> f32 {
        self.here().map_or(0., |held| if held.size == 0 { 1. } else { (self.held() as f64 / held.size as f64) as f32 })
    }

    /// What the core does with it when it is asked to (`Book::apply`, `Transfer::may_go_on`).
    pub fn may(&self, act: FileAct) -> bool {
        use FileFailure::*;
        let Some(held) = self.here() else { return false };
        match act {
            FileAct::Pause => matches!(held.state, FileState::Waiting | FileState::Moving),
            FileAct::Resume => {
                held.state == FileState::Paused || held.state == FileState::Failed && matches!(held.why, Some(NoSpace | Unreadable | Unwritable | Protocol))
            }
            FileAct::Cancel => matches!(held.state, FileState::Offered | FileState::Waiting | FileState::Moving | FileState::Paused),
        }
    }
}

/// For a call that has sent nothing, because it is on its way or was refused: the names of the files that it asks for.
pub(crate) fn names_in_call(tool: &str, input: &Json) -> Option<String> {
    if normalize_tool_name(tool) != TOOL {
        return None;
    }
    let paths = input["paths"].as_array()?.iter().filter_map(Json::as_str);
    let names: Vec<_> = paths.map(|path| path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(path)).collect();
    Some(names.join(", "))
}

/// The size in a line of the answer.
fn told_size(line: &str) -> Option<u64> {
    let (count, unit) = line.strip_suffix("): offered")?.rsplit_once(" (")?.1.split_once(' ')?;
    let unit = [("bytes", 1.), ("kB", 1e3), ("MB", 1e6), ("GB", 1e9), ("TB", 1e12)].into_iter().find(|(name, _)| *name == unit)?.1;
    Some((count.parse::<f64>().ok()? * unit).round() as u64)
}

/// What the core has said of all transfers and phones, for the cards of every conversation.
#[derive(Default)]
pub(crate) struct Deliveries {
    pub transfers: Transfers,
    pub phones: Phones,
}

struct Held {
    transfer: Arc<FileTransfer>,
    /// The last question that had been asked when this was said.
    known: u64,
}

/// The transfers between this computer and its phones, by their ids.
#[derive(Default)]
pub(crate) struct Transfers {
    held: HashMap<String, Held>,
    questions: u64,
    /// The last question that was answered; 0 before the first.
    answered: u64,
}

impl Transfers {
    fn get(&self, id: &str) -> Known {
        match self.held.get(id) {
            Some(held) => Known::Here(held.transfer.clone()),
            None if self.answered > 0 => Known::Forgotten,
            None => Known::Unsaid,
        }
    }

    /// Whether as many others of its phone are on their way as go at a time.
    fn are_before(&self, transfer: &FileTransfer) -> bool {
        let moving = self.held.values().map(|held| &held.transfer).filter(|other| other.phone == transfer.phone && other.state == FileState::Moving);
        let (all, large) = moving.fold((0, 0), |(all, large), other| (all + 1, large + usize::from(other.size > SMALL)));
        all >= LINES || transfer.size > SMALL && large >= LARGE
    }

    /// `files/changed`. The news come in their order, and one of them can take back what was the end: a transfer that failed goes on.
    pub fn tell(&mut self, transfer: FileTransfer) -> bool {
        self.take(transfer, self.questions)
    }

    /// Numbers a question for all the transfers.
    pub fn ask(&mut self) -> u64 {
        self.questions += 1;
        self.questions
    }

    /// What was answered to the question `asked`. It is older than the news since, and what it does not name is gone.
    pub fn answer(&mut self, asked: u64, transfers: Vec<FileTransfer>) -> bool {
        if asked < self.answered {
            return false;
        }
        let first = std::mem::replace(&mut self.answered, asked) == 0;
        let there: Vec<String> = transfers.iter().map(|transfer| transfer.id.clone()).collect();
        let before = self.held.len();
        self.held.retain(|id, held| held.known >= asked || there.contains(id));
        let mut news = first || self.held.len() != before;
        for transfer in transfers {
            if self.held.get(&transfer.id).is_none_or(|held| held.known < asked) {
                news |= self.take(transfer, asked);
            }
        }
        news
    }

    fn take(&mut self, transfer: FileTransfer, known: u64) -> bool {
        match self.held.get_mut(&transfer.id) {
            Some(held) => {
                held.known = known;
                let news = *held.transfer != transfer;
                if news {
                    held.transfer = Arc::new(transfer);
                }
                news
            }
            None => {
                self.held.insert(transfer.id.clone(), Held { transfer: Arc::new(transfer), known });
                true
            }
        }
    }
}

/// The phones that may come in, by their ids.
#[derive(Default)]
pub(crate) struct Phones {
    door: Door,
    phones: HashMap<String, PhoneNow>,
    /// Counts the news.
    news: u64,
}

impl Phones {
    fn get(&self, id: &str) -> PhoneNow {
        self.phones.get(id).cloned().unwrap_or(PhoneNow { door: self.door, ..PhoneNow::default() })
    }

    /// `reach/updated`.
    pub fn tell(&mut self, state: ReachState) -> bool {
        self.news += 1;
        let door = match state.listener.state {
            _ if !state.enabled => Door::Off,
            ReachListening::Failed => Door::Broken,
            // Between the switch and the port there is a moment.
            ReachListening::Off | ReachListening::Listening => Door::Open,
        };
        let phones = state.phones.into_iter().map(|phone| {
            // For one that is there, this is when it came.
            let connected = phone.connected.then(|| phone.last_seen_at.and_then(|at| i64::try_from(at).ok()).unwrap_or_default());
            (phone.id, PhoneNow { name: Some(phone.name).filter(|name| !name.trim().is_empty()), connected, door })
        });
        let phones = phones.collect();
        let is_news = self.door != door || self.phones != phones;
        (self.door, self.phones) = (door, phones);
        is_news
    }

    /// The number of the news so far, for a question that is asked now.
    pub fn ask(&self) -> u64 {
        self.news
    }

    /// An answer does not say how new it is. It counts when nothing was told since its question.
    pub fn answer(&mut self, asked: u64, state: ReachState) -> bool {
        self.news == asked && self.tell(state)
    }
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;
    use serde_json::json;

    use super::*;

    const NOW: i64 = 1_000_000;

    fn transfer(id: &str, state: &str, held: u64) -> FileTransfer {
        sized(id, state, held, 100)
    }

    fn sized(id: &str, state: &str, held: u64, size: u64) -> FileTransfer {
        let from = json!({ "kind": "agent", "session": "s" });
        let transfer = json!({
            "id": id, "phone": "ph1", "way": "toPhone", "name": id, "size": size, "from": from, "state": state, "held": held, "at": 1, "changedAt": 1,
        });
        FileTransfer::deserialize(transfer).unwrap()
    }

    fn failed(id: &str, why: &str) -> FileTransfer {
        FileTransfer { why: Some(FileFailure::deserialize(json!(why)).unwrap()), ..transfer(id, "failed", 0) }
    }

    fn reach(enabled: bool, listener: &str, connected: bool) -> ReachState {
        let phone = json!({ "id": "ph1", "name": "Pixel", "model": "", "pairedAt": 1, "lastSeenAt": 5, "connected": connected });
        let listener = json!({ "state": listener, "addresses": [] });
        ReachState::deserialize(json!({ "enabled": enabled, "port": 1, "listener": listener, "phones": [phone] })).unwrap()
    }

    fn run(files: Json, answer: &str) -> ToolRun {
        let meta = json!({ "code": "send-to-phone", "missing": [], "phone": "ph1", "files": files });
        ToolRun::deserialize(json!({ "toolMeta": meta, "result": answer })).unwrap()
    }

    /// A card with a file for each id.
    fn card(ids: &[&str]) -> SentCard {
        let files: Vec<_> = ids.iter().map(|id| json!({ "name": id, "transfer": id })).collect();
        SentCard::read(&run(json!(files), "")).unwrap()
    }

    /// What a card says of its first file.
    fn said(transfers: Vec<FileTransfer>, reach: ReachState, now: i64) -> Standing<'static> {
        let card: &'static SentCard = Box::leak(Box::new(card(&["a"]).told(transfers, reach)));
        card.standing(&card.files[0], now)
    }

    #[test]
    fn a_call_says_which_files_it_sent_and_why_not_the_others() {
        let files = json!([{ "name": "app.apk", "transfer": "a" }, { "name": "gone.txt", "why": "noSuchFile" }, { "name": "b (1)", "transfer": "b" }]);
        let answer = "Offered 2 of 3 files to \"My \"old\" phone\". The phone fetches them by itself; on mobile data it asks the user first. Do not wait for \
                      that. Do not send them again.\n- out/app.apk (2.8 MB): offered\n- gone.txt: not sent: there is no such file\n- b (1) (512 bytes): offered";
        let card = SentCard::read(&run(files.clone(), answer)).unwrap();
        assert_eq!((card.phone.as_str(), card.name()), ("ph1", Some("My \"old\" phone")));
        assert_eq!(card.files.iter().map(SentFile::size).collect::<Vec<_>>(), [Some(2_800_000), None, Some(512)]);
        assert_eq!(card.files.iter().map(SentFile::transfer).collect::<Vec<_>>(), [Some("a"), None, Some("b")]);
        assert_eq!([0, 1].map(|at| card.standing(&card.files[at], NOW)), [Standing::Unsaid, Standing::NotSent("noSuchFile")]);
        // Without the answer's own words there are still the files.
        let bare = SentCard::read(&run(files, "")).unwrap();
        assert_eq!((bare.name(), bare.files.len(), bare.files[0].size()), (None, 3, None));
        let none =
            SentCard::read(&run(json!([{ "name": "x", "why": "folder" }]), "Error: the file was not offered to \"Pixel\".\n- x: not sent: it is a folder"));
        assert_eq!(none.unwrap().name(), Some("Pixel"));
        assert!(SentCard::read(&ToolRun::deserialize(json!({ "toolMeta": { "code": "other", "files": [] } })).unwrap()).is_none());
        assert!(SentCard::read(&ToolRun::default()).is_none());
        assert!(SentCard::read(&run(json!([]), "")).is_none(), "the answer says more than a card without files");
    }

    #[test]
    fn a_call_on_its_way_names_its_files() {
        let names = |tool: &str, input: Json| names_in_call(tool, &input);
        assert_eq!(names("send_to_phone", json!({ "paths": ["out/app.apk", "C:\\w\\b.txt", "logs/"] })).as_deref(), Some("app.apk, b.txt, logs"));
        assert_eq!(names("send_to_phone", json!({})), None);
        assert_eq!(names("read", json!({ "paths": ["a"] })), None);
    }

    #[test]
    fn a_file_says_what_it_waits_for() {
        use Standing::Waits;
        let there = || reach(true, "listening", true);
        let offered = |reach| said(vec![transfer("a", "offered", 0)], reach, NOW);
        assert_eq!(offered(reach(false, "off", false)), Waits(WaitsFor::Door(Door::Off)));
        assert_eq!(offered(reach(true, "failed", false)), Waits(WaitsFor::Door(Door::Broken)));
        assert_eq!(offered(reach(true, "listening", false)), Waits(WaitsFor::Phone));
        assert_eq!(offered(there()), Waits(WaitsFor::Answer));
        assert_eq!(said(vec![transfer("a", "waiting", 40)], there(), NOW), Waits(WaitsFor::Network));
        assert_eq!(said(vec![transfer("a", "waiting", 40)], reach(true, "listening", false), NOW), Waits(WaitsFor::Phone));
        // It was offered at 1, and the phone came at 5.
        assert_eq!(
            [4 + AT_ONCE, 5 + AT_ONCE].map(|now| said(vec![transfer("a", "offered", 0)], there(), now)),
            [WaitsFor::Moment, WaitsFor::Answer].map(Waits)
        );
    }

    #[test]
    fn a_large_file_waits_behind_three_and_a_small_one_behind_four() {
        const FILM: u64 = SMALL + 1;
        let beside = |own: u64, others: &[u64]| {
            let others = others.iter().enumerate().map(|(at, size)| sized(&format!("other{at}"), "moving", 1, *size));
            said(others.chain([sized("a", "waiting", 0, own)]).collect(), reach(true, "listening", true), NOW) == Standing::Waits(WaitsFor::Turn)
        };
        assert!(beside(FILM, &[FILM; 3]) && !beside(FILM, &[FILM; 2]) && !beside(FILM, &[FILM, FILM, 1]));
        assert!(beside(1, &[FILM, FILM, FILM, 1]) && !beside(1, &[FILM; 3]));
        // Those of another phone are in nobody's way.
        let other = |at: usize| FileTransfer { phone: "ph2".into(), ..sized(&format!("other{at}"), "moving", 1, FILM) };
        let all = (0..4).map(other).chain([sized("a", "waiting", 0, FILM)]).collect();
        assert_eq!(said(all, reach(true, "listening", true), NOW), Standing::Waits(WaitsFor::Network));
    }

    #[test]
    fn a_file_says_how_it_ended() {
        let end = |transfer| said(vec![transfer], reach(false, "off", false), NOW);
        assert_eq!(end(transfer("a", "done", 100)), Standing::There);
        assert_eq!(end(transfer("a", "refused", 0)), Standing::Declined);
        assert_eq!(end(transfer("a", "cancelled", 0)), Standing::Cancelled);
        assert_eq!(end(transfer("a", "paused", 40)), Standing::Paused);
        assert_eq!(end(transfer("a", "moving", 40)), Standing::Moving);
        assert_eq!(end(failed("a", "noSpace")), Standing::Failed(FileFailure::NoSpace));
        assert_eq!(end(transfer("other", "done", 100)), Standing::Forgotten);
    }

    #[test]
    fn a_shut_door_is_told_only_while_a_file_waits_behind_it() {
        let shut = |state: &str, reach| card(&["a", "gone"]).told(vec![transfer("a", state, 0)], reach).shut();
        assert_eq!(shut("offered", reach(false, "off", false)), Some(Door::Off));
        assert_eq!(shut("waiting", reach(true, "failed", false)), Some(Door::Broken));
        assert_eq!(shut("done", reach(false, "off", false)), None);
        assert_eq!(shut("offered", reach(true, "listening", false)), None);
    }

    #[test]
    fn a_file_offers_what_the_core_would_do_with_it() {
        use FileAct::*;
        let offers = |transfer: FileTransfer| {
            let card = card(&["a"]).told(vec![transfer], reach(true, "listening", true));
            [Pause, Resume, Cancel].into_iter().filter(|act| card.files[0].may(*act)).collect::<Vec<_>>()
        };
        assert_eq!(offers(transfer("a", "offered", 0)), [Cancel]);
        assert_eq!(offers(transfer("a", "waiting", 0)), [Pause, Cancel]);
        assert_eq!(offers(transfer("a", "moving", 1)), [Pause, Cancel]);
        assert_eq!(offers(transfer("a", "paused", 1)), [Resume, Cancel]);
        for state in ["done", "refused", "cancelled"] {
            assert_eq!(offers(transfer("a", state, 0)), []);
        }
        for why in ["noSpace", "unreadable", "unwritable", "protocol"] {
            assert_eq!(offers(failed("a", why)), [Resume], "{why}");
        }
        for why in ["changed", "unknownOffer", "phoneRemoved"] {
            assert_eq!(offers(failed("a", why)), [], "{why}");
        }
    }

    #[test]
    fn an_answer_that_comes_late_undoes_nothing() {
        let held = |transfers: &Transfers| match transfers.get("a") {
            Known::Here(held) => held.held,
            other => panic!("{other:?}"),
        };
        // Asked A, asked B, answered A, answered B; and the other way round.
        for a_first in [true, false] {
            let mut transfers = Transfers::default();
            let (a, b) = (transfers.ask(), transfers.ask());
            let (older, newer) = (vec![transfer("a", "moving", 10)], vec![transfer("a", "moving", 20)]);
            if a_first {
                assert!(transfers.answer(a, older) && transfers.answer(b, newer));
            } else {
                assert!(transfers.answer(b, newer) && !transfers.answer(a, older));
            }
            assert_eq!(held(&transfers), 20);
        }
        // What was told since the question is newer than its answer, and stays although the answer does not name it.
        let mut transfers = Transfers::default();
        let asked = transfers.ask();
        assert!(transfers.tell(transfer("a", "moving", 30)));
        assert!(transfers.answer(asked, vec![]));
        assert_eq!(held(&transfers), 30);
        assert!(!transfers.tell(transfer("a", "moving", 30)), "that is no news");
    }

    #[test]
    fn what_a_later_answer_does_not_name_is_forgotten() {
        let mut transfers = Transfers::default();
        assert_eq!(transfers.get("a"), Known::Unsaid);
        let asked = transfers.ask();
        assert!(transfers.answer(asked, vec![transfer("a", "done", 100)]));
        let again = transfers.ask();
        assert!(!transfers.answer(again, vec![transfer("a", "done", 100)]));
        let last = transfers.ask();
        assert!(transfers.answer(last, vec![]));
        assert_eq!(transfers.get("a"), Known::Forgotten);
        let mut none = Transfers::default();
        let asked = none.ask();
        assert!(none.answer(asked, vec![]), "that there is none is news to a card that waits for it");
    }

    #[test]
    fn the_phones_go_by_the_last_that_was_told() {
        let mut phones = Phones::default();
        let asked = phones.ask();
        assert!(phones.tell(reach(true, "listening", true)));
        assert!(!phones.answer(asked, reach(true, "listening", false)), "it is older than the news");
        assert_eq!(phones.get("ph1"), PhoneNow { name: Some("Pixel".into()), connected: Some(5), door: Door::Open });
        let asked = phones.ask();
        assert!(phones.answer(asked, reach(false, "off", false)));
        assert_eq!(phones.get("another"), PhoneNow { door: Door::Off, ..PhoneNow::default() });
    }

    #[test]
    fn a_share_of_nothing_is_all_of_it() {
        let share = |held: u64, size: u64| {
            let card = card(&["a"]).told(vec![sized("a", "moving", held, size)], reach(true, "listening", true));
            (card.files[0].held(), card.files[0].share())
        };
        assert_eq!([share(0, 0), share(25, 100), share(200, 100)], [(0, 1.), (25, 0.25), (100, 1.)]);
    }
}
