//! The conversations of an app that can come over, and the choice among them. The core gives them a page at a time and holds the whole list for
//! half an hour (its view), so that all of them can be chosen before all of them are read. What is here already it leaves out: one of those is only
//! seen when it was chosen as a file, or has come since the list was read.

use std::collections::HashSet;
use std::ops::RangeInclusive;

use serde::Deserialize;
use serde_json::{Value, json};

/// The rows that the core gives at a time.
pub const PAGE: usize = 50;
/// The next page is asked for when so many rows are left below those on the screen: a fling does not reach the end first.
const AHEAD: usize = 30;

/// An app whose conversations the core can read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Claude,
    Codex,
    Cowork,
}

impl Source {
    /// Those that this system has, in the order of their tabs. Cowork keeps its conversations on Windows alone where the core looks for them.
    pub const HERE: &'static [Source] = if cfg!(windows) { &[Source::Claude, Source::Codex, Source::Cowork] } else { &[Source::Claude, Source::Codex] };

    pub fn id(self) -> &'static str {
        match self {
            Source::Claude => "claude",
            Source::Codex => "codex",
            Source::Cowork => "cowork",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Source::Claude => "Claude Code",
            Source::Codex => "Codex",
            Source::Cowork => "Cowork",
        }
    }

    pub fn nothing(self) -> &'static str {
        match self {
            Source::Claude => "No Claude Code conversations to import",
            Source::Codex => "No Codex conversations to import",
            Source::Cowork => "No Cowork conversations to import",
        }
    }

    /// The app whose way of writing a file may have, when it is not this one's. Cowork writes as Claude Code does.
    pub fn other(self) -> Source {
        if self == Source::Codex { Source::Claude } else { Source::Codex }
    }
}

/// A conversation, as the core lists it.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Row {
    pub id: String,
    pub title: Option<String>,
    pub cwd: Option<String>,
    pub modified_at: f64,
    /// Not known of one that was only read at its beginning.
    pub message_count: Option<u64>,
    /// The session that it is here.
    pub imported_session_id: Option<String>,
    pub warnings: Vec<String>,
}

impl Row {
    /// The core's word for why it cannot be read. `malformed` alone is also said of one that has a bad line among good ones.
    pub fn unread(&self) -> Option<&str> {
        let fails = |code: &&String| match code.as_str() {
            "unreadable" | "unsupported" | "tooLarge" => true,
            "malformed" => self.message_count.is_none() && self.title.is_none(),
            _ => false,
        };
        self.warnings.iter().find(fails).map(String::as_str)
    }

    pub fn can_come(&self) -> bool {
        self.imported_session_id.is_none() && self.unread().is_none()
    }

    /// The folder that it worked in is not there any more.
    pub fn lost_its_folder(&self) -> bool {
        self.cwd.is_some() && self.warnings.iter().any(|code| code == "cwdMissing")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Project {
    pub cwd: String,
}

/// What the core answers: the rows from one place of its list on, and what there is to say of the whole list.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Page {
    pub searched_root: String,
    pub view_id: String,
    /// Every conversation was looked at. Until then there may be more.
    pub complete: bool,
    pub selectable_count: usize,
    pub projects: Vec<Project>,
    pub rows: Vec<Row>,
    pub next_cursor: Option<String>,
}

/// How much of the list is chosen, for the tick over it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Share {
    None,
    Some,
    All,
}

pub struct Listing {
    pub source: Source,
    /// What is looked for, and in which project: `None` is all of them.
    pub query: String,
    pub project: Option<String>,
    /// The folders that the conversations worked in, whatever is looked for.
    pub projects: Vec<String>,
    /// Without its rows.
    page: Option<Page>,
    /// The one that was chosen as a file stands first.
    rows: Vec<Row>,
    file: Option<String>,
    /// Everything is chosen but what `but` names, or nothing but that.
    all: bool,
    but: HashSet<String>,
    /// The row that the keys are at.
    pub at: usize,
}

impl Listing {
    pub fn new(source: Source) -> Self {
        Listing {
            source,
            query: String::new(),
            project: None,
            projects: Vec::new(),
            page: None,
            rows: Vec::new(),
            file: None,
            all: false,
            but: HashSet::new(),
            at: 0,
        }
    }

    /// What the core is asked for this list, from its beginning on.
    pub fn question(&self) -> Value {
        let mut question = json!({ "source": self.source.id(), "limit": PAGE });
        if !self.query.is_empty() {
            question["query"] = json!(self.query);
        }
        if let Some(project) = &self.project {
            question["project"] = json!(project);
        }
        question
    }

    /// Looks for something else. The choice was made among other rows, and goes; a file that was chosen stays so.
    pub fn look_for(&mut self, query: String, project: Option<String>) -> bool {
        if self.query == query && self.project == project {
            return false;
        }
        (self.query, self.project, self.at) = (query, project, 0);
        let file = self.file.clone().filter(|file| !self.all && self.but.contains(file));
        (self.all, self.but) = (false, file.into_iter().collect());
        true
    }

    pub fn is_filtered(&self) -> bool {
        !self.query.is_empty() || self.project.is_some()
    }

    pub fn page(&self) -> Option<&Page> {
        self.page.as_ref()
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Whether it has more than the file: that alone is no list to choose all of.
    pub fn has_listed(&self) -> bool {
        self.rows.iter().any(|row| self.file.as_ref() != Some(&row.id)) || self.page.as_ref().is_some_and(|page| page.selectable_count > 0)
    }

    /// How many rows to read when the list is read anew.
    pub fn held(&self) -> usize {
        self.rows.len().max(PAGE)
    }

    /// The list from its beginning. What was chosen stays so: the core knows a conversation by the same name in every list.
    pub fn renew(&mut self, mut page: Page) {
        let file = self.file.as_ref().and_then(|file| self.rows.iter().find(|row| row.id == *file)).cloned();
        self.rows = file.into_iter().collect();
        self.append(std::mem::take(&mut page.rows));
        if self.query.is_empty() {
            self.projects = page.projects.iter().map(|project| project.cwd.clone()).collect();
        }
        self.page = Some(page);
        self.at = self.at.min(self.rows.len().saturating_sub(1));
    }

    /// The next rows of the list with this name.
    pub fn add(&mut self, mut page: Page) {
        if self.page.as_ref().is_some_and(|held| held.view_id == page.view_id) {
            self.append(std::mem::take(&mut page.rows));
            self.page = Some(page);
        }
    }

    fn append(&mut self, rows: Vec<Row>) {
        let held: HashSet<&str> = self.rows.iter().map(|row| row.id.as_str()).collect();
        let new: Vec<Row> = rows.into_iter().filter(|row| !held.contains(row.id.as_str())).collect();
        self.rows.extend(new);
    }

    /// Where the next page begins, when the rows up to `end` are on the screen; nothing while there are enough.
    pub fn wants(&self, end: usize) -> Option<&str> {
        self.page.as_ref()?.next_cursor.as_deref().filter(|_| end + AHEAD >= self.rows.len())
    }

    /// The conversation of a file that the person has chosen. It stands first, and is all that is chosen.
    pub fn put_first(&mut self, row: Row) {
        let before = self.file.replace(row.id.clone());
        self.rows.retain(|held| held.id != row.id && Some(&held.id) != before.as_ref());
        (self.all, self.at) = (false, 0);
        self.but = row.can_come().then(|| row.id.clone()).into_iter().collect();
        self.rows.insert(0, row);
    }

    /// These are here now, each as the session beside its name.
    pub fn have_come<'a>(&mut self, came: impl Iterator<Item = (&'a str, &'a str)>) {
        for (id, session) in came {
            if let Some(row) = self.rows.iter_mut().find(|row| row.id == id) {
                row.imported_session_id = Some(session.to_owned());
            }
        }
        (self.all, self.but) = (false, HashSet::new());
    }

    // ── the choice ──

    /// Whether a row can be chosen now. All that the core has in its list is asked for by the list, which does not have a file of another place.
    pub fn is_open(&self, row: &Row) -> bool {
        row.can_come() && !(self.all && self.file.as_ref() == Some(&row.id))
    }

    pub fn is_chosen(&self, row: &Row) -> bool {
        self.is_open(row) && self.all != self.but.contains(&row.id)
    }

    /// How many of the list could be chosen: those that the core could not read are known once they were seen.
    fn most(&self) -> usize {
        let unread = self.rows.iter().filter(|row| row.unread().is_some()).count();
        self.page.as_ref().map_or(0, |page| page.selectable_count).saturating_sub(unread)
    }

    pub fn count(&self) -> usize {
        if self.all { self.most().saturating_sub(self.but.len()) } else { self.but.len() }
    }

    pub fn share(&self) -> Share {
        // The file is not one of those that the tick stands for.
        let beside = usize::from(!self.all && self.file.as_ref().is_some_and(|file| self.but.contains(file)));
        match self.count() {
            0 => Share::None,
            count if count > beside && count - beside >= self.most() => Share::All,
            _ => Share::Some,
        }
    }

    /// All can be chosen once it is known how many they are.
    pub fn can_choose_all(&self) -> bool {
        self.page.as_ref().is_some_and(|page| page.complete) && self.most() > 0
    }

    pub fn choose_all(&mut self, on: bool) {
        (self.all, self.but) = (on && self.can_choose_all(), HashSet::new());
    }

    pub fn toggle(&mut self, at: usize) {
        if let Some(row) = self.rows.get(at).filter(|row| self.is_open(row))
            && !self.but.remove(&row.id)
        {
            self.but.insert(row.id.clone());
        }
    }

    pub fn choose(&mut self, rows: RangeInclusive<usize>) {
        let to = (*rows.end() + 1).min(self.rows.len());
        let open = self.rows.get(*rows.start()..to).unwrap_or_default().iter().filter(|row| self.is_open(row));
        let ids: Vec<String> = open.map(|row| row.id.clone()).collect();
        if self.all {
            self.but.retain(|id| !ids.contains(id));
        } else {
            self.but.extend(ids);
        }
    }

    /// The only one that is chosen, if it is among the rows: the person goes on with it.
    pub fn single(&self) -> Option<&Row> {
        self.rows.iter().find(|row| self.is_chosen(row)).filter(|_| self.count() == 1)
    }

    /// What the core is told to bring over, in the order of the list.
    pub fn selection(&self) -> Option<Value> {
        let page = self.page.as_ref();
        if self.count() == 0 {
            return None;
        }
        if self.all {
            let unread = self.rows.iter().filter(|row| row.unread().is_some() && self.file.as_ref() != Some(&row.id));
            let out: Vec<&str> = self.but.iter().map(String::as_str).chain(unread.map(|row| row.id.as_str())).collect();
            return Some(json!({ "viewId": page?.view_id, "excludeIds": out }));
        }
        let listed: Vec<&str> = self.rows.iter().map(|row| row.id.as_str()).filter(|id| self.but.contains(*id)).collect();
        // One that is further down than the list was read again.
        let others = self.but.iter().map(String::as_str).filter(|id| !listed.contains(id));
        Some(json!({ "ids": listed.iter().copied().chain(others).collect::<Vec<_>>() }))
    }

    /// Where a key goes among the rows; `page` is how many are seen.
    pub fn step(&self, key: &str, page: usize) -> Option<usize> {
        let last = self.rows.len().checked_sub(1)?;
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

/// The names of some folders. Two of the same name have the folder before them as well.
pub fn names(folders: &[String]) -> Vec<String> {
    let name = |folder: &str| crate::project::name(folder);
    let twice = |folder: &String| folders.iter().filter(|other| name(other) == name(folder)).count() > 1;
    let longer = |folder: &String| {
        let parent = std::path::Path::new(folder).parent().and_then(|parent| parent.file_name());
        parent.map_or_else(|| folder.clone(), |parent| format!("{}/{}", parent.to_string_lossy(), name(folder)))
    };
    folders.iter().map(|folder| if twice(folder) { longer(folder) } else { name(folder) }).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{Listing, Page, Row, Share, Source, names};
    use crate::strings::tests::untranslated;

    fn row(id: &str) -> Value {
        json!({ "id": id, "source": "claude", "title": id, "starred": false, "cwd": "/w", "modifiedAt": 1798761555828.999, "messageCount": 2,
            "importedSessionId": null, "warnings": [] })
    }

    fn page(view: &str, rows: Vec<Value>, count: usize, next: Option<&str>) -> Page {
        let page = json!({ "searchedRoot": "/h/.claude/projects", "viewId": view, "complete": true, "matchedCount": count, "selectableCount": count,
            "projects": [{ "cwd": "/w", "count": count }], "rows": rows, "nextCursor": next });
        serde_json::from_value(page).unwrap()
    }

    fn listing(rows: &[&str], count: usize, next: Option<&str>) -> Listing {
        let mut listing = Listing::new(Source::Claude);
        listing.renew(page("v", rows.iter().map(|id| row(id)).collect(), count, next));
        listing
    }

    #[test]
    fn all_are_chosen_with_those_that_are_not_read_yet() {
        let mut listing = listing(&["a", "b"], 120, Some("next"));
        assert_eq!((listing.share(), listing.selection()), (Share::None, None));
        listing.choose_all(true);
        listing.toggle(1);
        assert_eq!((listing.count(), listing.share()), (119, Share::Some));
        assert_eq!(listing.selection(), Some(json!({ "viewId": "v", "excludeIds": ["b"] })));
        listing.add(page("v", vec![row("c")], 120, None));
        assert!(listing.is_chosen(&listing.rows()[2]) && !listing.is_chosen(&listing.rows()[1]));
        listing.add(page("older", vec![row("d")], 120, None));
        assert_eq!(listing.rows().len(), 3, "a page of another list is late");
    }

    #[test]
    fn a_list_that_is_still_read_cannot_be_chosen_as_a_whole() {
        let mut listing = Listing::new(Source::Codex);
        assert!(!listing.can_choose_all());
        listing.renew(Page { complete: false, ..page("v", vec![row("a")], 1, None) });
        listing.choose_all(true);
        assert_eq!(listing.count(), 0);
    }

    #[test]
    fn one_that_cannot_be_read_stays_out_of_the_choice() {
        let mut broken = row("x");
        (broken["title"], broken["messageCount"], broken["warnings"]) = (json!(null), json!(null), json!(["malformed"]));
        let mut spoiled = row("y");
        spoiled["warnings"] = json!(["malformed"]);
        let mut listing = Listing::new(Source::Claude);
        listing.renew(page("v", vec![row("a"), broken, spoiled], 3, None));
        assert_eq!(listing.rows().iter().map(Row::unread).collect::<Vec<_>>(), [None, Some("malformed"), None], "a bad line among good ones is no matter");
        listing.toggle(1);
        assert_eq!(listing.count(), 0);
        listing.choose_all(true);
        assert_eq!((listing.count(), listing.share()), (2, Share::All));
        assert_eq!(listing.selection(), Some(json!({ "viewId": "v", "excludeIds": ["x"] })));
    }

    #[test]
    fn the_choice_lasts_while_the_list_is_read_again_and_goes_when_something_else_is_looked_for() {
        let mut listing = listing(&["a", "b", "c"], 3, None);
        listing.choose(1..=2);
        listing.renew(page("w", vec![row("new"), row("a"), row("b")], 4, Some("next")));
        assert_eq!(listing.selection(), Some(json!({ "ids": ["b", "c"] })), "also one that is further down now");
        assert!(listing.look_for("build".into(), None) && !listing.look_for("build".into(), None));
        assert_eq!((listing.count(), listing.question()), (0, json!({ "source": "claude", "limit": 50, "query": "build" })));
    }

    #[test]
    fn a_file_stands_first_and_is_what_is_gone_on_with() {
        let mut listing = listing(&["a", "b"], 2, None);
        listing.choose_all(true);
        listing.put_first(serde_json::from_value(row("b")).unwrap());
        let ids = |listing: &Listing| listing.rows().iter().map(|row| row.id.clone()).collect::<Vec<_>>();
        assert_eq!((ids(&listing), listing.single().map(|row| row.id.as_str())), (vec!["b".to_owned(), "a".to_owned()], Some("b")));
        listing.look_for("x".into(), None);
        listing.renew(page("w", vec![row("z")], 1, None));
        assert_eq!((ids(&listing), listing.count()), (vec!["b".to_owned(), "z".to_owned()], 1), "whatever is looked for");
        listing.choose_all(true);
        assert!(!listing.is_open(&listing.rows()[0]) && listing.count() == 1, "the list that the core is told does not have it");
        listing.look_for("y".into(), None);
        listing.renew(page("x", Vec::new(), 0, None));
        assert!(!listing.has_listed() && listing.rows().len() == 1);
    }

    #[test]
    fn one_that_is_here_is_opened_and_not_chosen() {
        let mut here = row("a");
        here["importedSessionId"] = json!("s1");
        let mut listing = listing(&["b"], 1, None);
        listing.put_first(serde_json::from_value(here).unwrap());
        assert_eq!((listing.count(), listing.single(), listing.has_listed()), (0, None, true));
        listing.toggle(1);
        listing.have_come([("b", "s2"), ("elsewhere", "s3")].into_iter());
        assert_eq!(listing.rows()[1].imported_session_id.as_deref(), Some("s2"));
        listing.toggle(1);
        assert_eq!(listing.count(), 0);
    }

    #[test]
    fn the_next_page_is_wanted_before_the_end_is_seen() {
        let ids: Vec<String> = (0..50).map(|at| at.to_string()).collect();
        let listing = listing(&ids.iter().map(String::as_str).collect::<Vec<_>>(), 80, Some("next"));
        assert_eq!([listing.wants(8), listing.wants(20)], [None, Some("next")]);
    }

    #[test]
    fn folders_of_one_name_are_told_apart() {
        let folders = ["/h/a/web", "/h/b/web", "/h/docs", "/"].map(str::to_owned);
        assert_eq!(names(&folders), ["a/web", "b/web", "docs", "/"]);
    }

    #[test]
    fn the_empty_lists_are_in_the_catalogs() {
        assert_eq!(untranslated([Source::Claude, Source::Codex, Source::Cowork].map(Source::nothing)), [""; 0]);
    }
}
