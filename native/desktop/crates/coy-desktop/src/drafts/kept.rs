//! What the next desktop must still find, and what an older one finds on going back (ADR 0032).

#![allow(clippy::disallowed_methods, reason = "these tests use private copies of the files, without a window")]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use coy_release::{Home, Version};
use serde_json::{Value, json};
use url::Url;

use super::{DRAFT, Drafts, FOLDER, Owner};
use crate::attachments::{Attachment, Kept, Prompt, pasted};
use crate::automations::row::{Row, await_next};
use crate::conversation_width::ConversationWidth;
use crate::fonts::FontPrefs;
use crate::import_gate::{Appearance, DesktopPrefs, Folders};
use crate::last_window::{LastDocument, LastPane, LastTab, LastWindow, Stood};
use crate::project::Place;
use crate::standby::WhenClosed;
use crate::updates::state::{Choice, Kind, Taken, UpdatePrefs};
use crate::updates::worker::{Computer, Machine};
use crate::workbench::BenchPrefs;
use crate::workbench::page::engines::{Gecko, SiteEngines};

const RECORDS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/kept");
const COMMAND: &str = "COY_KEPT_AFTER=0.14.0 cargo test -p coy-desktop --locked --lib kept (replace 0.14.0 with the last release)";
const PROJECT: &str = "/work/garden";
const SITES: [&str; 2] = ["https://example.org/", "https://www.youtube.com/"];

fn preferences() -> DesktopPrefs {
    let mut site_engines = SiteEngines::default();
    site_engines.choose(&Url::parse(SITES[0]).unwrap(), true);
    site_engines.choose(&Url::parse(SITES[1]).unwrap(), false);
    let mut automations = BTreeMap::new();
    for (now, next) in [("2026-12-24T10:00:00Z", "2026-12-25T00:00:00Z"), ("2026-12-25T03:00:00Z", "2026-12-26T00:00:00Z")] {
        let row = Row::read(&json!({"name": "Issues", "whenCron": "0 9 * * *", "timezone": "Asia/Seoul", "nextFireAt": next})).unwrap();
        automations = await_next(&automations, &[row], |_| false, now.parse().unwrap());
    }
    assert!(automations["Issues"].missed.is_some());
    let stood = Stood { x: 30., y: 80., width: 1040., height: 720., maximized: true };
    DesktopPrefs {
        appearance: Appearance::Light,
        fonts: FontPrefs { interface: Some("Lato".into()), code: Some("Fira Code".into()), size: 115, code_size: 16, ligatures: false },
        mixdog_import_declined: true,
        onboarding_step: 2,
        sleep_while_working: true,
        hide_message_rail: true,
        conversation_width: ConversationWidth::Wide,
        web_in_browser: true,
        no_dictation: true,
        site_engines,
        hide_claude_plugins: true,
        prompts_back: vec!["back-1".into(), "back-2".into()],
        workbench: BenchPrefs {
            side_width: Some(310.),
            pane_share: Some(0.625),
            hidden_files: true,
            soft_wrap: true,
            diff_in_one: true,
            commit_messages: [(PROJECT.into(), "Fix the gate\n\nKeep the latch.".into())].into(),
            merge_ways: [("github.com/example/garden".into(), serde_json::from_value(json!("rebase")).unwrap())].into(),
            task_folders: [(PROJECT.into(), true)].into(),
            other: [("laterPane".into(), json!({"wide": true}))].into_iter().collect(),
        },
        updates: UpdatePrefs {
            choice: Choice::Tell,
            taken: Some(Taken { version: "0.15.0".into(), at: 1_798_000_000_000 }),
            without_rights: Some("0.15.0".into()),
        },
        last_window: Some(LastWindow {
            tabs: vec![LastTab::Session { id: "s1".into(), title: "Garden".into() }, LastTab::new_task(Some(&Place::Folder(PROJECT.into())))],
            active: 1,
            stood: Some(stood),
            panes: vec![
                LastPane {
                    folder: PROJECT.into(),
                    open: true,
                    tabs: vec![
                        LastDocument::File { path: "src/gate.rs".into(), kept: true },
                        LastDocument::Page { address: "http://localhost:3000/gate?open#latch".into() },
                        LastDocument::Pull { number: 17 },
                        LastDocument::SideChat { thread: "s1".into() },
                    ],
                    active: 1,
                },
                LastPane { folder: "/work/shed".into(), open: false, tabs: vec![LastDocument::File { path: "notes.txt".into(), kept: false }], active: 0 },
            ],
        }),
        windows_beside: vec![LastWindow {
            tabs: vec![LastTab::new_task(Some(&Place::NoProject)), LastTab::new_task(None)],
            active: 1,
            stood: Some(stood.moved(32.)),
            panes: vec![],
        }],
        when_closed: Some(WhenClosed::Wait),
        told_at_quit: vec!["phone".into(), "automation".into()],
        automations,
        storage_run_seen: Some("clean-7".into()),
        other: [("laterDesktop".into(), json!({"items": [1, false, null]}))].into_iter().collect(),
    }
}

fn prefs_path(home: &Path) -> PathBuf {
    Folders::resolve(&|key| (key == "COY_HOME").then(|| home.into()), None).unwrap().prefs_path()
}

fn installation(home: &Path) -> Home {
    Home::at(home.join("install")).with_part(home.join("personal"))
}

fn places() -> [(&'static str, Owner); 4] {
    [
        ("session", Owner::Session("s1".into())),
        ("folder", Owner::new_task(Some(&Place::Folder(PROJECT.into())))),
        ("outside", Owner::new_task(Some(&Place::NoProject))),
        ("undecided", Owner::Somewhere),
    ]
}

fn use_desktop(home: &Path) {
    preferences().save(&prefs_path(home)).unwrap();
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(2, 1, image::Rgb([0, 100, 40])).write_to(&mut png, image::ImageFormat::Png).unwrap();
    let mut attachments = vec![
        pasted(png.into_inner(), "leaf.png".into()).unwrap(),
        Attachment::kept_as("notes.txt", Kept::TextFile, "text/plain", "새싹\n".as_bytes().to_vec()).unwrap(),
    ];
    let mut drafts = Drafts::in_home(home);
    for (id, owner) in places() {
        let prompt = Prompt { text: format!("First line\nDraft for {id}"), attachments: std::mem::take(&mut attachments), lost: false };
        drafts.keep(Some(id.into()), owner, prompt).unwrap();
    }
    drafts.flush();

    let install = installation(home);
    let current = Version::new(0, 14, 0);
    let mut held = install.hold(Duration::ZERO).unwrap();
    held.state.switch_to(&Version::new(0, 13, 0), None);
    held.state.switch_to(&current, Some(1_798_000_000));
    held.state.not_again(&Version::new(0, 15, 0));
    held.keep().unwrap();
    drop(held);
    Computer::new(Kind::Installed, Some(install)).arrived(&current).unwrap();
}

fn says(home: &Path) -> Value {
    let mut prefs = DesktopPrefs::load(&prefs_path(home));
    // A renamed field in `other` would look unchanged if we flattened it again.
    let other = std::mem::take(&mut prefs.other);
    let pane = std::mem::take(&mut prefs.workbench.other);
    let engines = SITES.map(|site| prefs.site_engines.engine_for(&Url::parse(site).unwrap(), Gecko::There));
    let mut drafts = Drafts::in_home(home);
    let mut prompts = BTreeMap::new();
    for (place, owner) in places() {
        if let Some(found) = drafts.take(&owner) {
            let prompt = found.prompt();
            let attached: Vec<_> = prompt
                .attachments
                .iter()
                .map(|item| {
                    let (kind, mime, bytes) = item.kept();
                    json!({"name": item.name.as_str(), "kind": kind, "mime": mime, "bytes": STANDARD.encode(bytes)})
                })
                .collect();
            prompts.insert(place, json!({"text": prompt.text, "lost": prompt.lost, "attached": attached}));
        }
    }
    drafts.flush();
    let state = installation(home).state().unwrap();
    json!({
        "desktop.json": prefs, "other": other, "otherPane": pane, "engines": engines, "drafts": prompts,
        "install/state.json": {
            "current": state.current().map(|v| v.to_string()), "previous": state.previous().map(|v| v.to_string()),
            "failed": state.failed().iter().map(Version::to_string).collect::<Vec<_>>(),
            "arrived": state.arrived().map(|a| (a.at, a.by)),
        },
    })
}

fn files(home: &Path) -> Vec<PathBuf> {
    crate::sources(home).into_iter().filter(|path| path != &home.join("says.json") && path.extension().is_none_or(|ext| ext != "lock")).collect()
}

fn copy(from: &Path, to: &Path) {
    for path in files(from) {
        let target = to.join(path.strip_prefix(from).unwrap());
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::copy(path, target).unwrap();
    }
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn records() -> Vec<PathBuf> {
    let mut homes: Vec<_> = fs::read_dir(RECORDS).unwrap().map(|e| e.unwrap().path()).filter(|p| p.is_dir()).collect();
    homes.sort_by_key(|path| Version::parse(path.file_name().unwrap().to_str().unwrap().strip_prefix("after-").unwrap()).unwrap());
    assert!(!homes.is_empty(), "Run {COMMAND}");
    homes
}

fn shape(home: &Path) -> BTreeMap<PathBuf, Value> {
    fn types(value: &mut Value) {
        match value {
            Value::Object(map) => map.values_mut().for_each(types),
            Value::Array(list) => list.iter_mut().for_each(types),
            Value::String(_) => *value = json!("string"),
            Value::Number(_) => *value = json!("number"),
            Value::Bool(_) => *value = json!("boolean"),
            Value::Null => (),
        }
    }
    let mut written = BTreeMap::new();
    let mut attachments = Vec::new();
    for file in files(home) {
        let path = file.strip_prefix(home).unwrap();
        let mut value = if file.extension().is_some_and(|ext| ext == "json") { read(&file) } else { Value::Null };
        if file.ends_with(DRAFT) {
            for (i, item) in value["attached"].as_array().into_iter().flatten().enumerate() {
                let name = item["file"].as_str().unwrap();
                attachments.push((path.with_file_name(name), path.with_file_name(format!("attached-{i}"))));
            }
        }
        types(&mut value);
        written.insert(path.to_owned(), value);
    }
    // Attachment names change on every save. Their order in the prompt does not.
    for (file, place) in attachments {
        if let Some(value) = written.remove(&file) {
            assert!(written.insert(place, value).is_none());
        }
    }
    written
}

fn difference(was: &Value, now: Option<&Value>, path: &str, exact: bool) -> Option<String> {
    match (was, now) {
        (Value::Object(a), Some(Value::Object(b))) => {
            for key in a.keys().chain(b.keys().filter(|key| exact && !a.contains_key(*key))) {
                let here = format!("{path}.{key}");
                let Some(before) = a.get(key) else { return Some(format!("{here} is new")) };
                if let Some(found) = difference(before, b.get(key), &here, exact) {
                    return Some(found);
                }
            }
            None
        }
        (Value::Array(a), Some(Value::Array(b))) if !exact || a.len() == b.len() => {
            a.iter().enumerate().find_map(|(i, v)| difference(v, b.get(i), &format!("{path}[{i}]"), exact))
        }
        (_, Some(value)) if *value == *was => None,
        (_, None) => Some(format!("{path} is missing")),
        _ => Some(format!("{path}: was {was}, now {}", now.unwrap())),
    }
}

#[test]
fn every_earlier_desktop_finds_what_it_kept() {
    if std::env::var_os("COY_KEPT_AFTER").is_some() {
        return;
    }
    for record in records() {
        let name = record.file_name().unwrap().to_str().unwrap();
        let home = tempfile::tempdir().unwrap();
        copy(&record, home.path());
        if let Some(loss) = difference(&read(&record.join("says.json")), Some(&says(home.path())), name, false) {
            panic!("{loss}");
        }
    }
}

#[test]
fn what_the_desktop_writes_has_a_record() {
    let home = tempfile::tempdir().unwrap();
    use_desktop(home.path());
    let now = shape(home.path());
    if let Ok(after) = std::env::var("COY_KEPT_AFTER") {
        check_coverage(home.path());
        let record = Path::new(RECORDS).join(format!("after-{}", Version::parse(&after).unwrap()));
        let reopened = tempfile::tempdir().unwrap();
        copy(home.path(), reopened.path());
        let state = says(reopened.path());
        assert_eq!(DesktopPrefs::load(&prefs_path(reopened.path())), preferences());
        assert_eq!(state["desktop.json"]["lastWindow"]["panes"].as_array().unwrap().len(), 2);
        assert_eq!(state["drafts"].as_object().unwrap().len(), places().len());
        assert_eq!(state["drafts"]["session"]["attached"].as_array().unwrap().len(), 2);
        assert!(state["install/state.json"]["arrived"].is_array());
        if record.exists() {
            fs::remove_dir_all(&record).unwrap();
        }
        copy(home.path(), &record);
        fs::write(record.join("says.json"), format!("{state:#}\n")).unwrap();
        return;
    }
    let before = shape(records().last().unwrap());
    for (path, was) in &before {
        if let Some(change) = difference(was, now.get(path), &path.display().to_string(), true) {
            panic!("The desktop writes something new ({change}); run {COMMAND}");
        }
    }
    for path in now.keys() {
        assert!(before.contains_key(path), "The desktop writes a new file ({}); run {COMMAND}", path.display());
    }
    check_coverage(home.path());
}

// Recording a new file is not enough. Its contents must have an answer in `says`.
fn check_coverage(home: &Path) {
    let mut expected = vec![prefs_path(home), home.join("install/state.json")];
    for (id, _) in places() {
        let folder = home.join(FOLDER).join(id);
        expected.push(folder.join(DRAFT));
        let draft = super::read_one(&folder).unwrap();
        expected.extend(draft.attached.iter().map(|a| folder.join(&a.file)));
    }
    let written = files(home);
    for path in written.iter().chain(&expected) {
        assert!(written.contains(path) && expected.contains(path), "Use {} in the script and run {COMMAND}", path.strip_prefix(home).unwrap().display());
    }
}

#[test]
fn every_file_writer_has_a_place_in_the_script() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for file in crate::sources(&src) {
        let path = file.strip_prefix(&src).unwrap();
        if path == Path::new("drafts/kept.rs") {
            continue;
        }
        let source = fs::read_to_string(&file).unwrap();
        let production = source.split("\nmod tests {").next().unwrap();
        let writes = [
            "fs::write",
            "fs::copy",
            "fs::rename",
            "File::create",
            ".write(true)",
            ".append(true)",
            "home.arrived(",
            "home.left_to_another(",
            "Home::left_to_another",
        ];
        let count: usize = writes.iter().map(|call| production.matches(call).count()).sum();
        let known = match path.to_str().unwrap().replace('\\', "/").as_str() {
            "import_gate.rs" | "drafts.rs" => 2, // Open and replace.
            "updates.rs" => 1,
            "updates/start.rs" => 3,
            "updates/worker.rs" => 2,
            // A smoke report is for CI. A picked copy goes with the page.
            "smoke.rs" => 1,
            "workbench/page/picked.rs" => 4,
            _ => 0,
        };
        assert_eq!(count, known, "Check the writes in {}, use each store in the script and run {COMMAND}", path.display());
    }
}

#[test]
fn going_back_reads_known_fields_and_keeps_the_extensions_it_can() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    use_desktop(home);
    let before = says(home);
    let path = prefs_path(home);
    let draft = home.join(FOLDER).join("session").join(DRAFT);
    let install = home.join("install/state.json");
    for file in [&path, &draft, &install] {
        let mut value = read(file);
        if file == &path {
            for key in ["fonts", "updates", "lastWindow", "siteEngines"] {
                value[key]["later"] = json!(42);
            }
        } else {
            value["later"] = json!(42);
        }
        fs::write(file, value.to_string()).unwrap();
    }
    assert_eq!(says(home), before);
    DesktopPrefs::load(&path).save(&path).unwrap();
    let mut drafts = Drafts::in_home(home);
    let owner = Owner::Session("s1".into());
    let found = drafts.take(&owner).unwrap();
    drafts.keep(Some(found.id.clone()), owner, found.prompt()).unwrap();
    drafts.flush();
    drop(drafts);
    installation(home).left_to_another().unwrap();
    assert_eq!(says(home), before);
    assert_eq!(read(&install)["later"], 42);
    let written = read(&path);
    assert_eq!(written["laterDesktop"], before["other"]["laterDesktop"]);
    assert_eq!(written["workbench"]["laterPane"], before["otherPane"]["laterPane"]);
    for key in ["fonts", "updates", "lastWindow", "siteEngines"] {
        eprintln!("desktop.json.{key}.later after a save: {:?}", written[key].get("later"));
    }
    eprintln!("draft.json.later after a save: {:?}", read(&draft).get("later"));
}
