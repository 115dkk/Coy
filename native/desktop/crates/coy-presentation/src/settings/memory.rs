//! The standing memories (docs/memory-cycles.md): what every new conversation knows from the beginning, for all projects and for each one.
//! Here is what the desktop's page and the phone's have in common, and the phone's page itself.
use super::*;
use mixdog_app_protocol::v2::memory::{MemoryEntries, MemoryEntry, MemoryGroup, MemoryState};
use tokio::time::{Duration, Instant, sleep};

/// So many letters of a memory stand in the list. The whole text is on its page.
const SHOWN: usize = 120;

/// The database starts in a moment, unless it has to be downloaded first.
const START: Duration = Duration::from_secs(10);

/// Why the core has not done it, where the person can do something about it.
pub fn refusal(code: &str) -> Option<&'static str> {
    Some(match code {
        "memoryChanged" => words::THIS_MEMORY_HAS_CHANGED,
        "memoryExists" => words::THIS_MEMORY_IS_SAVED_ALREADY,
        "memoryTooLong" => words::A_MEMORY_CAN_HAVE,
        "memoryOff" | "memoryStarting" => words::MEMORY_IS_UNAVAILABLE,
        _ => return None,
    })
}

/// What memory does before it can be read.
pub fn begins(step: Option<&str>) -> &'static str {
    match step {
        Some("MEMORY_RUNTIME_INSTALLING") => words::DOWNLOADING_THE_MEMORY_DATABASE,
        _ => words::STARTING_MEMORY,
    }
}

/// The group's name for the person: the project's, or what it is known by where the project is not on this computer.
pub fn name(group: &MemoryGroup) -> Say {
    match (&group.project, &group.name) {
        (None, _) => say(words::ALL_PROJECTS),
        (Some(_), Some(name)) => own(name),
        (Some(project), None) => own(project),
    }
}

/// An entry, with the group and the revision that its number belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub project: Option<String>,
    pub revision: String,
    pub entry: MemoryEntry,
}

impl Kept {
    fn all(held: &MemoryEntries) -> impl Iterator<Item = Kept> + '_ {
        held.groups.iter().flat_map(|group| group.entries.iter().map(|entry| Kept::of(group, entry)))
    }

    pub fn of(group: &MemoryGroup, entry: &MemoryEntry) -> Kept {
        Kept { project: group.project.clone(), revision: group.revision.clone(), entry: entry.clone() }
    }

    /// The same entry as it is numbered now. `None` if it is gone or says something else.
    pub fn now(&self, held: &MemoryEntries) -> Option<Kept> {
        let same = |kept: &Kept| (&kept.project, &kept.entry.text, &kept.entry.topic) == (&self.project, &self.entry.text, &self.entry.topic);
        Kept::all(held).find(same)
    }

    /// Its number is another one as soon as something before it goes. What it says and where it holds is what it is known by.
    fn page(&self) -> String {
        format!("memory/{}", version(&json!([self.project, self.entry.topic, self.entry.text])))
    }
}

/// What the core is asked for to make `of` say `text` in `project`. `None` if there is nothing to do.
pub fn change_of(of: Option<&Kept>, text: &str, project: Option<String>) -> Option<Value> {
    if text.is_empty() {
        return None;
    }
    let Some(of) = of else { return Some(json!({ "type": "add", "project": project, "text": text })) };
    let mut change = json!({ "type": "edit", "project": of.project, "revision": of.revision, "id": of.entry.id });
    let (other_text, other_place) = (text != of.entry.text, project != of.project);
    if other_text {
        change["text"] = text.into();
    }
    if other_place {
        change["to"] = json!({ "project": project });
    }
    (other_text || other_place).then_some(change)
}

pub fn deletion(of: &Kept) -> Value {
    json!({ "type": "delete", "project": of.project, "revision": of.revision, "id": of.entry.id })
}

async fn ask(c: Client<'_>, method: &str, params: Value) -> Result<MemoryEntries> {
    serde_json::from_value(call(c, method, params).await?).map_err(|_| invalid())
}

/// The first look at the memories starts their database. The page comes with them, and not with the word that it is starting.
async fn held(c: Client<'_>) -> Result<MemoryEntries> {
    let until = Instant::now() + START;
    loop {
        let held = ask(c, "memory/readEntries", json!({})).await?;
        let soon = held.state == MemoryState::Starting && begins(held.step.as_deref()) == words::STARTING_MEMORY;
        if !soon || Instant::now() >= until {
            return Ok(held);
        }
        sleep(Duration::from_millis(300)).await;
    }
}

/// An empty id is that of all projects: no project has it.
fn places(held: &MemoryEntries, chosen: &Option<String>) -> Setting {
    let id = |project: &Option<String>| project.clone().unwrap_or_default();
    one("project", words::MEMORY_SCOPE, id(chosen), held.groups.iter().map(|group| option(id(&group.project), name(group))))
}

fn place(held: &MemoryEntries, id: &str) -> Result<Option<String>> {
    let project = Some(id.to_owned()).filter(|id| !id.is_empty());
    held.groups.iter().any(|group| group.project == project).then_some(project).ok_or_else(invalid)
}

fn short(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= SHOWN { line } else { format!("{}…", line.chars().take(SHOWN).collect::<String>().trim_end()) }
}

fn list(held: &MemoryEntries) -> SettingsPage {
    let mut switches = vec![switch("enabled", words::MEMORY_ENABLED, held.enabled)];
    if held.enabled {
        switches.push(switch("recap", words::SUMMARIZE_RECENT_SESSIONS, !held.history_paused));
    }
    let mut groups = vec![group("", switches)];
    match held.state {
        MemoryState::Off => {}
        MemoryState::Starting => groups.push(group("", vec![]).help(begins(held.step.as_deref()))),
        MemoryState::Failed => groups.push(group("", vec![]).help(words::MEMORY_COULD_NOT_START)),
        MemoryState::Ready => {
            groups.push(group("", vec![further("memory/new", words::ADD_MEMORY, None)]));
            let kept = |group: &MemoryGroup| -> Vec<Setting> {
                let row = |entry: &MemoryEntry| further(&Kept::of(group, entry).page(), own(short(&entry.text)), None).under(entry.topic.clone().map(own));
                group.entries.iter().map(row).collect()
            };
            let filled = held.groups.iter().filter(|group| !group.entries.is_empty());
            groups.extend(filled.map(|group| SettingsGroup { title: Some(name(group)), items: kept(group), under: None }));
            if groups.len() == 2 {
                groups.push(group("", vec![]).help(words::NO_SAVED_MEMORIES));
            }
        }
    }
    sheet("memory", words::MEMORY, groups)
}

fn new(held: &MemoryEntries) -> SettingsPage {
    let items = vec![written("text", words::MEMORY_TEXT, "", true), places(held, &None), press("add", words::ADD_MEMORY)];
    SettingsPage { draft: true, ..single("memory/new", words::ADD_MEMORY, items) }
}

fn entry(held: &MemoryEntries, kept: &Kept) -> SettingsPage {
    let items = vec![
        written("text", words::MEMORY_TEXT, &kept.entry.text, true),
        places(held, &kept.project),
        press("delete", words::DELETE).asks(words::MEMORY_DELETION, own(short(&kept.entry.text)), words::DELETE),
    ];
    single(&kept.page(), words::MEMORY, items)
}

/// Without the database there is nothing to write into, and the list says why.
fn ready(held: &MemoryEntries) -> Result<()> {
    if held.state == MemoryState::Ready { Ok(()) } else { Err(Refused::Said(say(words::MEMORY_IS_UNAVAILABLE))) }
}

fn page_of(held: &MemoryEntries, subject: &str) -> Result<SettingsPage> {
    match subject {
        "" => Ok(list(held)),
        "new" => ready(held).map(|()| new(held)),
        _ => ready(held).and_then(|()| Ok(entry(held, &find(held, subject)?))),
    }
}

fn find(held: &MemoryEntries, subject: &str) -> Result<Kept> {
    Kept::all(held).find(|kept| part(&kept.page()).1 == subject).ok_or(Refused::Gone)
}

pub(super) async fn read(c: Client<'_>, subject: &str) -> Result<SettingsPage> {
    page_of(&held(c).await?, subject)
}

pub(super) async fn write(c: Client<'_>, subject: &str, setting: &str, change: SettingChange) -> Result<SettingsPage> {
    let method = match (subject, setting) {
        ("", "enabled") => "config/setMemoryToolsEnabled",
        ("", "recap") => "config/setRecapEnabled",
        _ => return write_one(c, subject, setting, change).await,
    };
    let SettingChange::On(on) = change else { return Err(invalid()) };
    call(c, method, json!({ "enabled": on })).await?;
    read(c, "").await
}

async fn write_one(c: Client<'_>, subject: &str, setting: &str, change: SettingChange) -> Result<SettingsPage> {
    let before = held(c).await?;
    ready(&before)?;
    let of = if subject == "new" { None } else { Some(find(&before, subject)?) };
    let (text, project) = match (&of, setting, &change) {
        (None, "add", SettingChange::Filled(fields)) => (field(fields, "text").to_owned(), place(&before, field(fields, "project"))?),
        (Some(of), "text", SettingChange::Text(text)) => (text.trim().to_owned(), of.project.clone()),
        (Some(of), "project", SettingChange::Chosen(id)) => (of.entry.text.clone(), place(&before, id)?),
        (Some(of), "delete", SettingChange::Pressed) => {
            return Ok(list(&ask(c, "memory/changeEntry", json!({ "change": deletion(of) })).await?));
        }
        _ => return Err(invalid()),
    };
    if text.is_empty() {
        return Err(Refused::Said(say(words::ENTER_THE_MEMORY)));
    }
    let Some(change) = change_of(of.as_ref(), &text, project.clone()) else { return page_of(&before, subject) };
    let now = ask(c, "memory/changeEntry", json!({ "change": change })).await?;
    let Some(of) = of else { return Ok(list(&now)) };
    // The page goes on with the memory as it is now. The core may have written it a little differently, and then the list shows it.
    let entry = MemoryEntry { text, ..of.entry };
    let kept = Kept { project, revision: String::new(), entry }.now(&now);
    Ok(kept.map_or_else(|| list(&now), |kept| self::entry(&now, &kept)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(entries: Value) -> MemoryEntries {
        serde_json::from_value(json!({ "enabled": true, "state": "ready", "failure": null, "historyPaused": false, "groups": [
            { "project": null, "revision": "r2", "entries": entries }] }))
        .unwrap()
    }

    fn kept(id: u32, text: &str) -> Kept {
        Kept { project: None, revision: "r1".into(), entry: MemoryEntry { id, text: text.into(), topic: None } }
    }

    #[test]
    fn only_what_is_different_is_changed() {
        let of = kept(2, "Uses Rust");
        assert_eq!(change_of(None, "Uses Rust", Some("coy".into())), Some(json!({ "type": "add", "project": "coy", "text": "Uses Rust" })));
        assert_eq!(change_of(Some(&of), "Uses Rust", None), None);
        assert_eq!(change_of(Some(&of), "", None), None);
        let (text, place) = (json!({ "type": "edit", "project": null, "revision": "r1", "id": 2, "text": "Uses Go" }), json!({ "project": "coy" }));
        assert_eq!(change_of(Some(&of), "Uses Go", None), Some(text));
        let moved = json!({ "type": "edit", "project": null, "revision": "r1", "id": 2, "to": place });
        assert_eq!(change_of(Some(&of), "Uses Rust", Some("coy".into())), Some(moved));
    }

    /// Others change something before it. It has another number then, and is still known by what it says, also as a page of the phone.
    #[test]
    fn a_memory_keeps_its_page_when_its_number_changes() {
        let now = held(json!([{ "id": 1, "text": "Uses Rust" }, { "id": 2, "text": "Speaks Korean" }]));
        let of = kept(2, "Uses Rust");
        let found = of.now(&now).unwrap();
        assert_eq!((found.entry.id, found.revision.as_str()), (1, "r2"));
        assert_eq!(found.page(), of.page());
        assert_eq!(find(&now, part(&of.page()).1).unwrap(), found);
        assert_eq!(kept(1, "Uses Go").now(&now), None);
    }

    #[test]
    fn a_long_memory_is_cut_in_the_list_alone() {
        let long = "가나다 ".repeat(100);
        assert_eq!(short("Uses\n  Rust"), "Uses Rust");
        assert_eq!(short(&long).chars().count(), SHOWN);
        assert!(short(&long).ends_with('…'));
    }
}
