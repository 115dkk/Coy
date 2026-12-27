use std::sync::Arc;

use mixdog_core_api::domain::mock::MockOwnership;
use mixdog_daemon_lifecycle::{startup, verdict::current_identity};
use mixdog_rt::{CancellationToken, LaneToken, testing::tokens};
use mixdog_store::{
    blobs::BlobStore,
    encode::Encoded,
    fold::NoIndex,
    log::{LogWriter, OsIo, WriterDeps},
    schema::sql,
    state::CoreState,
};
use rusqlite::Connection;
use serde_json::json;
use sha2::{Digest, Sha256};
use walkdir::WalkDir;

use super::*;

fn write(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) {
    fs::create_dir_all(path.as_ref().parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

/// Every entry of `root` with its modification time, type, length and content hash, one line each, so a failing comparison
/// names the entries that changed. The metadata is the file's own (`symlink_metadata`): on Windows walkdir's
/// `DirEntry::metadata` is what the directory listing reported, the copy NTFS keeps in the parent's index, which it brings up
/// to date lazily (after the last handle of a file just written closes, a scanner's included), so two listings of an
/// untouched tree could differ.
fn listing(root: &Path) -> Vec<String> {
    let mut lines = Vec::new();
    for item in WalkDir::new(root).sort_by_file_name() {
        let entry = item.unwrap();
        let meta = fs::symlink_metadata(entry.path()).unwrap();
        let mut line = format!("{:?} {:?} {:?} {}", entry.path(), meta.modified().unwrap(), meta.file_type(), meta.len());
        if meta.is_file() {
            line.push_str(&format!(" sha256:{:x}", Sha256::digest(fs::read(entry.path()).unwrap())));
        }
        if meta.is_symlink() {
            line.push_str(&format!(" -> {:?}", fs::read_link(entry.path()).unwrap()));
        }
        lines.push(line);
    }
    lines
}

fn databases(data: &Path) {
    for dir in ["state", "usage"] {
        fs::create_dir_all(data.join(dir)).unwrap();
    }
    let t = tokens();
    let (state, _) = CoreState::open(t.sqlite_writer_thread, t.interactive_io, &data.join(database::STATE)).unwrap();
    state.close();
    mixdog_ledger::schema::prepare(&mut Connection::open(data.join(database::LEDGER)).unwrap()).unwrap();
}

struct Fixture {
    _temp: tempfile::TempDir,
    source: PathBuf,
    data: PathBuf,
    roots: Roots,
}
impl Fixture {
    fn new(lane: &InLane<DurabilityIo>) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().canonicalize().unwrap().join("source");
        let data = source.join("data");
        let home = temp.path().join("target");
        let roots = Roots { data: home.join("data"), home, discovery: temp.path().join("daemon.json") };
        databases(&data);
        write(data.join(ownership::LOCK_FILE), b"untouched");
        write(data.join("migration/complete.json"), b"{}");
        write(data.join("pgdata/PG_VERSION"), b"16\n");
        write(data.join("pgdata/postmaster.pid"), b"2147483647\n");
        let db = Connection::open(data.join(database::STATE)).unwrap();
        for name in ["schedule:daily", "webhook:endpoint:push"] {
            db.execute("INSERT INTO meta VALUES (?,?)", [name, r#"{"enabled":true,"name":"example"}"#]).unwrap();
        }
        for id in ["one", "two"] {
            let session = json!({"k":"session","v":2,"id":id,"log_id":"0123456789abcdef01234567","header":{"inline":{"title":"example"}}});
            let deps = WriterDeps { io: Arc::new(OsIo), blobs: BlobStore::new(&data), ownership: Arc::new(MockOwnership::default()), index: Arc::new(NoIndex) };
            let encoded = Encoded::new(serde_json::from_value(session).unwrap(), Vec::new()).unwrap();
            LogWriter::create(lane, &data.join("sessions").join(id), encoded, deps).unwrap();
        }
        write(data.join("sessions/newer/log.000000"), b"unknown format");
        write(data.join("rules/a.md"), b"original");
        write(data.join(CONFIG),json!({
            "future":42,"desktop":{"unclassifiedWorkspaceRoot":data.join("userdata/workspace/unclassified"),"unfamiliar":true},
            "agent":{"autoEffortBase":true,"modules":{"autoEffort":true},"heartbeat":true,"heartbeatBots":{"scout":{"heartbeat":true}},"enabledAgents":["scout"],
                "presets":[{"provider":"example-oauth","model":"unit","account":"slot","effortAuto":true}],
                "agents":{"worker":{"provider":"example-oauth","account":"slot"}},"maintenance":{"cleanup":{"provider":"example-oauth","account":"slot"}}},
            "channels":{"webhook":{"enabled":true,"endpoints":{"incoming":{}}},"events":{"rules":[{}]},"chat":{"enabled":true}}
        }).to_string());
        write(data.join("bots/scout/agent.json"), br#"{"route":{"provider":"example-oauth","account":"bot-slot"}}"#);
        write(data.join("plugins/registry.json"), json!({"plugins":[{"root":source.join("data/plugins/demo")},{"root":"outside"}]}).to_string());
        Self { _temp: temp, source, data, roots }
    }
    fn started(&self) {
        let data = &self.roots.data;
        databases(data);
        fs::create_dir_all(data.join("index")).unwrap();
        let index = Connection::open(data.join(database::INDEX)).unwrap();
        index.execute_batch(sql::INDEX_DDL).unwrap();
        for name in ["installation-id", "installation_id", "daemon-owner.json", ".coy-user-data.json", "migration/complete.json"] {
            write(data.join(name), b"coy");
        }
    }
    // Every call, including every refusal and each interrupted attempt, brackets the
    // entire command with a tree digest. Test setup may deliberately alter the fixture.
    fn run(&self, lane: &InLane<DurabilityIo>, mode: Mode) -> Result<Report> {
        self.at(lane, mode, &self.roots, Some(self.source.clone()))
    }
    fn at(&self, lane: &InLane<DurabilityIo>, mode: Mode, roots: &Roots, from: Option<PathBuf>) -> Result<Report> {
        let before = listing(&self.source);
        let result = execute(lane, roots, from, mode, &mut |_| {}, &mut |_| KeyResult::Reenter);
        let after = listing(&self.source);
        if after != before {
            let gone: Vec<&String> = before.iter().filter(|line| !after.contains(line)).collect();
            let came: Vec<&String> = after.iter().filter(|line| !before.contains(line)).collect();
            panic!("source bytes or modification times changed (result: {result:?})\nonly before: {gone:#?}\nonly after: {came:#?}");
        }
        result
    }
    fn refusal(&self, lane: &InLane<DurabilityIo>, mode: Mode, code: &str) {
        let err = self.run(lane, mode).unwrap_err();
        assert_eq!(err.downcast_ref::<Refusal>().map(|e| e.code), Some(code), "{err:#}");
    }
}
async fn fixture(f: impl FnOnce(&InLane<DurabilityIo>, &Fixture) + Send + 'static) {
    tokens()
        .durability_io
        .submit(&CancellationToken::new(), move |lane| {
            let rig = Fixture::new(lane);
            f(lane, &rig);
        })
        .unwrap()
        .await
        .unwrap();
}

#[tokio::test]
async fn imports_a_pristine_folder_and_pauses_only_staged_automation() {
    fixture(|lane, r| {
        let copied = [
            "harness.json",
            "projects/a.md",
            "prompt-layers/a.md",
            "output-styles/a.md",
            "blobs/sha256/a",
            "agents/user/AGENT.md",
            "workflows/job/workflow.md",
            "hooks.json",
            "hooks/hooks.json",
            "goals/id.json",
            "human-gate/grants.json",
            "prompts/p.md",
            "events/job",
            "skills/a/SKILL.md",
            "userdata/ssh-hosts.json",
            "userdata/port-forwards.json",
            "desktop/ssh-hosts.json",
            "desktop/port-forwards.json",
            "userdata/workspace/unclassified/file",
            "tool-results/out",
            "secrets/agent.a.apiKey.dpapi",
            "secrets/agent.b.apiKey.secret",
            "pgdata/base/1",
        ];
        let ignored = [
            "sessions-rewrite-unused/a",
            "index/store.sqlite",
            "runtime/a",
            "daemon.log",
            "daemon-crash/a",
            "migration/abc",
            "quarantine/a",
            "user-data-backups/a",
            "worktrees/a",
            "worktrees.json",
            "remote/device.json",
            "remote-hosts.json",
            "provider-accounts/id/token",
            "mcp/oauth",
            "acp/home/a",
            "example-oauth.json",
            "secrets/other",
            "secrets/mcp-oauth.example.secret",
            "secrets/mcp-oauth.example.dpapi",
            "worktrees-v1/registry.json",
            "userdata/remote-hosts.json",
            "prompt-attachments/sha256/a",
            "rules/temp.tmp",
            "update-check-cache.json",
            "userdata/editor-backups/a",
            "projects/a.jsonl",
        ];
        for name in copied.iter().chain(ignored.iter()) {
            write(r.data.join(name), b"example bytes\0");
        }
        write(r.source.join("projects.json"), b"[]");
        write(r.source.join("projects/a/log.jsonl"), b"omit");
        write(r.data.join("mixdog-secrets-changed.json"), br##"{"agent.demo.apiKey":"stamp","#deleted":"stamp"}"##);
        for name in ["schedules/job.json", "webhooks/job.json"] {
            write(r.data.join(name), b"{}");
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink("a.md", r.data.join("rules/link")).unwrap();
        let out = &r.roots.data;
        write(r.data.join("first-start.json"), b"source note");
        let check = r.run(lane, Mode::Check).unwrap();
        assert!(!check.unlisted_entries.contains(&Path::new("data").join("first-start.json").display().to_string()));
        assert!(ownership::is_new_installation(out));
        assert!(!out.join(WORK).exists());
        let report = r.run(lane, Mode::Import).unwrap();
        assert!(ownership::is_new_installation(out));
        assert_eq!(fs::read(r.data.join("first-start.json")).unwrap(), b"source note");
        for name in copied.iter().chain(["sessions/one/log.000000", "sessions/two/log.000000"].iter()) {
            assert_eq!(fs::read(out.join(name)).unwrap(), fs::read(r.data.join(name)).unwrap(), "{name}");
        }
        for name in ignored.iter().chain(["pgdata/postmaster.pid", "sessions/newer"].iter()) {
            assert!(!out.join(name).exists(), "{name}");
        }
        assert!(report.omitted_sessions.contains_key("newer"));
        assert_eq!(report.omitted_sessions.len(), 1);
        assert!(report.memory.starts_with("carried"));
        assert_eq!(report.account_references.len(), 4);
        assert_eq!(report.keychain_accounts, BTreeSet::from(["agent.demo.apiKey".into()]));
        assert!(report.unknown_config_keys.contains("future") && report.unknown_config_keys.contains("desktop.unfamiliar"));
        assert!(r.roots.home.join("projects.json").exists());
        // A folder Coy never started gets a completion record, so the core's migration does not take the stores for Node's.
        let complete: mixdog_store::schema::migration::Complete =
            serde_json::from_slice(&fs::read(out.join(mixdog_store::schema::migration::COMPLETE_PATH)).unwrap()).unwrap();
        assert_eq!(complete.format, mixdog_store::schema::migration::COMPLETE_FORMAT);
        assert_eq!(complete.kinds.data.quarantined_expected + complete.kinds.data.quarantined_unexpected, 0);
        assert!(!r.roots.home.join("projects").exists());
        #[cfg(unix)]
        assert_eq!(fs::read_link(out.join("rules/link")).unwrap(), Path::new("a.md"));
        let doc = read_json(&out.join(CONFIG)).unwrap();
        assert_eq!(doc["future"], 42);
        // Compared as paths: the rewrite writes the platform's separators, and `/` in a joined literal stays `/` on Windows.
        assert_eq!(Path::new(doc["desktop"]["unclassifiedWorkspaceRoot"].as_str().unwrap()), out.join("userdata/workspace/unclassified"));
        assert_eq!(doc["agent"]["heartbeat"], false);
        assert!(doc["agent"]["autoEffortBase"].is_null() && doc["agent"]["presets"][0]["effortAuto"].is_null());
        assert!(mixdog_core_config::config::agent_routes::agent_disabled(doc["agent"].as_object().unwrap(), "scout"));
        for path in [
            "/agent/heartbeatBots/scout/heartbeat",
            "/channels/webhook/enabled",
            "/channels/webhook/endpoints/incoming/enabled",
            "/channels/events/rules/0/enabled",
            "/channels/chat/enabled",
        ] {
            assert_eq!(doc.pointer(path), Some(&Value::Bool(false)));
        }
        let registry = read_json(&out.join("plugins/registry.json")).unwrap();
        assert_eq!(Path::new(registry["plugins"][0]["root"].as_str().unwrap()), out.join("plugins/demo"));
        assert_eq!(registry["plugins"][1]["root"], "outside");
        for name in ["schedules/job.json", "webhooks/job.json"] {
            assert_eq!(read_json(&out.join(name)).unwrap()["enabled"], false);
        }
        for (name, version) in [(database::STATE, 2), (database::LEDGER, 5)] {
            let db = Connection::open(out.join(name)).unwrap();
            assert_eq!(db.pragma_query_value(None, "user_version", |r| r.get::<_, i32>(0)).unwrap(), version);
            if name == database::STATE {
                assert_eq!(db.query_row("SELECT count(*) FROM meta WHERE json_extract(value,'$.enabled')=0", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
            }
        }
        assert!(out.join(WORK).join("done.json").exists());
        startup::require_finished_import(out).unwrap();
        r.refusal(lane, Mode::Import, "already_imported");
    })
    .await;
}

#[tokio::test]
async fn replaces_only_first_start_stores_and_skips_incompatible_memory() {
    fixture(|lane, r| {
        r.started();
        write(r.data.join("pgdata/PG_VERSION"), b"99");
        let report = r.run(lane, Mode::Import).unwrap();
        assert!(report.memory.starts_with("omitted"));
        let out = &r.roots.data;
        assert!(!out.join("index").exists() && !out.join("pgdata").exists());
        for name in ["installation-id", "installation_id", "daemon-owner.json", ".coy-user-data.json", "migration/complete.json"] {
            assert_eq!(fs::read(out.join(name)).unwrap(), b"coy");
        }
    })
    .await;
}

/// The keys Coy's own config writer stores in the agent section are not reported as settings this Coy does not know.
#[tokio::test]
async fn the_agent_keys_coy_writes_are_known() {
    fixture(|lane, r| {
        let mut doc = read_json(&r.data.join(CONFIG)).unwrap();
        for key in ["default", "profile", "onboarding", "builtins", "workflow", "orchestrationMode", "update", "recap", "pluginMcp"] {
            doc["agent"][key] = json!({});
        }
        write(r.data.join(CONFIG), doc.to_string());
        let report = r.run(lane, Mode::Import).unwrap();
        assert!(report.unknown_config_keys.iter().all(|key| !key.starts_with("agent.")), "{:?}", report.unknown_config_keys);
    })
    .await;
}

/// A Coy folder holding a migration of its own that never finished is refused: the import would publish a completion record
/// over it.
#[tokio::test]
async fn an_unfinished_coy_migration_is_refused() {
    fixture(|lane, r| {
        write(r.roots.data.join("migration/journal.000000"), b"coy");
        r.refusal(lane, Mode::Check, "coy_migration_unfinished");
    })
    .await;
}

#[tokio::test]
async fn refuses_busy_or_unfinished_sources_and_nonempty_destinations() {
    fixture(|lane, r| {
        let check = |code| r.refusal(lane, Mode::Check, code);
        let id = current_identity().unwrap();
        write(&r.roots.discovery, json!({"pid":id.pid,"core":{"processStartTime":id.start_ms.to_string()}}).to_string());
        check("daemon_running");
        write(&r.roots.discovery, b"{}");
        check("discovery");
        fs::remove_file(&r.roots.discovery).unwrap();
        let lock = ownership::acquire(&r.data).unwrap();
        check("source_locked");
        drop(lock);
        let lock = ownership::acquire(&r.roots.data).unwrap();
        check("coy_locked");
        drop(lock);
        for (name, code) in [("pgdata/postmaster.pid", "postmaster_running"), ("sessions-rewrite/tmp", "rewrite_pending")] {
            write(r.data.join(name), id.pid.to_string());
            check(code);
            fs::remove_file(r.data.join(name)).unwrap();
        }
        for (name, code) in [(ownership::LOCK_FILE, "source_locked"), ("migration/complete.json", "migration_incomplete")] {
            fs::remove_file(r.data.join(name)).unwrap();
            check(code);
            write(r.data.join(name), b"{}");
        }
        for name in [CONFIG, "sessions/id/log.000000", "rules/user.md", "first-start.json"] {
            write(r.roots.data.join(name), b"used");
            check("coy_not_empty");
            let path = r.roots.data.join(name);
            if matches!(name, CONFIG | "first-start.json") {
                fs::remove_file(path).unwrap();
            } else {
                fs::remove_dir_all(r.roots.data.join(plan::category(Path::new(name)))).unwrap();
            }
        }
        r.started();
        Connection::open(r.roots.data.join(database::STATE)).unwrap().execute("INSERT INTO meta VALUES ('custom','1')", []).unwrap();
        check("coy_not_empty");
    })
    .await;
}

#[tokio::test]
async fn unknown_database_identity_and_version_refuse_check_and_import() {
    fixture(|lane, r| {
        for (name, code) in [(database::STATE, "state_version"), (database::LEDGER, "ledger_version")] {
            for field in ["application_id", "user_version"] {
                let open = || Connection::open(r.data.join(name)).unwrap();
                let old = open().pragma_query_value(None, field, |r| r.get::<_, i32>(0)).unwrap();
                open().pragma_update(None, field, 9999).unwrap();
                for mode in [Mode::Check, Mode::Import] {
                    r.refusal(lane, mode, code);
                }
                open().pragma_update(None, field, old).unwrap();
            }
        }
    })
    .await;
}

#[tokio::test]
async fn resume_each_synced_record_and_refuse_abandon_after_the_first_move() {
    fixture(|lane, r| {
        r.started();
        let work = r.roots.data.join(WORK);
        let mut moved = false;
        for _ in 0..120 {
            journal::STOP.with(|c| c.set(1));
            let result = if work.join("plan.json").exists() { r.at(lane, Mode::Import, &r.roots, None) } else { r.run(lane, Mode::Import) };
            if let Ok(report) = result {
                assert!(moved);
                assert!(report.omitted_sessions.contains_key("newer"));
                assert!(work.join("done.json").exists());
                return;
            }
            let err = result.unwrap_err();
            assert_eq!(err.downcast_ref::<Refusal>().map(|e| e.code), Some("interrupted"), "{err:#}");
            assert!(startup::require_finished_import(&r.roots.data).is_err());
            if !moved && fs::read_to_string(work.join("journal.jsonl")).unwrap().contains("\"moved\"") {
                moved = true;
                r.refusal(lane, Mode::Abandon, "publish_started");
            }
        }
        panic!("resume stopped making progress");
    })
    .await;
}

/// Coy's home and data folder can be on different volumes (`COY_HOME`, `COY_DATA_DIR`), and a rename cannot cross volumes: the
/// publish renames a copy of `projects.json` made in the home, never the staged file under the data folder. Where Linux has
/// `/dev/shm`, it is a volume of its own, which puts the home on another device than the temporary data folder.
#[tokio::test]
async fn projects_json_reaches_a_home_on_another_volume() {
    fixture(|lane, r| {
        write(r.source.join("projects.json"), b"[]");
        let shm = Path::new("/dev/shm");
        let elsewhere = if shm.is_dir() { tempfile::tempdir_in(shm).unwrap() } else { tempfile::tempdir().unwrap() };
        let roots = Roots { home: elsewhere.path().join("home"), data: r.roots.data.clone(), discovery: r.roots.discovery.clone() };
        r.at(lane, Mode::Import, &roots, Some(r.source.clone())).unwrap();
        assert_eq!(fs::read(roots.home.join("projects.json")).unwrap(), b"[]");
        assert!(!roots.home.join(".projects.json.importing").exists());
        assert!(!roots.data.join(WORK).join("stage/projects.json").exists());
        startup::require_finished_import(&roots.data).unwrap();
    })
    .await;
}

/// An import stopped after it journaled its moves and before the first one can still be abandoned, and abandoning removes the
/// copy of `projects.json` it made in Coy's home.
#[tokio::test]
async fn abandon_after_the_moves_are_prepared_removes_the_home_copy() {
    fixture(|lane, r| {
        write(r.source.join("projects.json"), b"[]");
        let work = r.roots.data.join(WORK);
        let staged = r.roots.home.join(".projects.json.importing");
        for _ in 0..120 {
            journal::STOP.with(|c| c.set(1));
            let result = if work.join("plan.json").exists() { r.at(lane, Mode::Import, &r.roots, None) } else { r.run(lane, Mode::Import) };
            let err = result.expect_err("every attempt stops at its first record");
            assert_eq!(err.downcast_ref::<Refusal>().map(|e| e.code), Some("interrupted"), "{err:#}");
            let journal = fs::read_to_string(work.join("journal.jsonl")).unwrap();
            if journal.contains("\"prepared\"") {
                assert!(!journal.contains("\"moving\""));
                assert_eq!(fs::read(&staged).unwrap(), b"[]");
                r.run(lane, Mode::Abandon).unwrap();
                assert!(!staged.exists() && !work.exists());
                startup::require_finished_import(&r.roots.data).unwrap();
                return;
            }
        }
        panic!("the import never journaled its moves");
    })
    .await;
}

#[tokio::test]
async fn abandon_before_publish_and_detect_a_changed_source() {
    fixture(|lane, r| {
        r.refusal(lane, Mode::Abandon, "no_import");
        journal::STOP.with(|c| c.set(2));
        r.refusal(lane, Mode::Import, "interrupted");
        write(r.data.join("rules/a.md"), b"changed after planning");
        r.refusal(lane, Mode::Import, "source_changed");
        r.run(lane, Mode::Abandon).unwrap();
        assert!(!r.roots.data.join(WORK).exists());
        startup::require_finished_import(&r.roots.data).unwrap();
    })
    .await;
}

#[tokio::test]
async fn wal_is_backed_up_without_touching_even_the_source_shm() {
    fixture(|lane, r| {
        let source = Connection::open(r.data.join(database::STATE)).unwrap();
        source.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; INSERT INTO meta VALUES ('latest','wal')").unwrap();
        r.run(lane, Mode::Import).unwrap();
        let target = Connection::open(r.roots.data.join(database::STATE)).unwrap();
        assert_eq!(target.query_row("SELECT value FROM meta WHERE key='latest'", [], |row| row.get::<_, String>(0)).unwrap(), "wal");
    })
    .await;
}

#[cfg(unix)]
#[tokio::test]
async fn existing_read_only_lock_is_sufficient() {
    use std::os::unix::fs::PermissionsExt;
    fixture(|lane, r| {
        fs::set_permissions(r.data.join(ownership::LOCK_FILE), fs::Permissions::from_mode(0o400)).unwrap();
        // Root bypasses write permissions; the same test is also run unprivileged.
        r.run(lane, Mode::Import).unwrap();
    })
    .await;
}

#[tokio::test]
async fn overlap_missing_source_and_changed_resume_roots_are_refused() {
    fixture(|lane, r| {
        let code = |roots: &Roots, source: PathBuf| r.at(lane, Mode::Check, roots, Some(source)).unwrap_err().downcast::<Refusal>().unwrap().code;
        let mut roots = r.roots.clone();
        roots.data = r.data.join("nested");
        assert_eq!(code(&roots, r.source.clone()), "overlap");
        assert_eq!(code(&r.roots, r.source.join("missing")), "source_missing");
        journal::STOP.with(|c| c.set(1));
        r.refusal(lane, Mode::Import, "interrupted");
        assert_eq!(code(&r.roots, r.data.clone()), "different_roots");
    })
    .await;
}

#[tokio::test]
async fn nonempty_ledger_and_used_index_are_not_discarded() {
    fixture(|lane, r| {
        r.started();
        let db = Connection::open(r.roots.data.join(database::LEDGER)).unwrap();
        db.execute("INSERT INTO metadata VALUES ('liveSince','1')", []).unwrap();
        r.refusal(lane, Mode::Check, "coy_not_empty");
        db.execute("DELETE FROM metadata WHERE key='liveSince'", []).unwrap();
        let index = Connection::open(r.roots.data.join(database::INDEX)).unwrap();
        index.execute_batch("ALTER TABLE sessions RENAME TO former_sessions; CREATE TABLE sessions(id TEXT); INSERT INTO sessions VALUES ('live')").unwrap();
        r.refusal(lane, Mode::Import, "coy_not_empty");
    })
    .await;
}

#[cfg(unix)]
#[tokio::test]
async fn staged_link_cannot_redirect_an_edit_into_mixdog() {
    fixture(|lane, r| {
        let stage = r.roots.data.join(WORK).join("stage/data");
        journal::STOP.with(|c| c.set(1));
        r.refusal(lane, Mode::Import, "interrupted");
        std::os::unix::fs::symlink(r.data.join("state"), stage.join("state")).unwrap();
        r.refusal(lane, Mode::Import, "unsafe_path");
        r.run(lane, Mode::Abandon).unwrap();
    })
    .await;
}

#[tokio::test]
async fn a_torn_receipt_after_rename_can_only_resume() {
    fixture(|lane, r| {
        let path = r.roots.data.join(WORK).join("journal.jsonl");
        for _ in 0..100 {
            journal::STOP.with(|c| c.set(1));
            r.refusal(lane, Mode::Import, "interrupted");
            let mut log = fs::read_to_string(&path).unwrap();
            if log.lines().last().unwrap().contains("\"moved\"") {
                log.truncate(log.len() - 4);
                write(&path, log);
                r.refusal(lane, Mode::Abandon, "publish_started");
                r.run(lane, Mode::Import).unwrap();
                assert!(r.roots.data.join("sessions/one/log.000000").is_file());
                return;
            }
        }
        panic!("no move recorded");
    })
    .await;
}

#[tokio::test]
async fn amended_stores_and_unlisted_top_level_entries() {
    fixture(|lane, r| {
        let copied = [
            ".mcp.json",
            "project-connectors.json",
            "session-hidden.json",
            "tui-prompt-history/history.json",
            "core-memory.json",
            "routine-results.json",
            "work-provenance.json",
            "heartbeat.json",
            "heartbeat/scout",
        ];
        let excluded = [
            "connector-accounts-by-conversation.json",
            "connector-accounts-in-use.json",
            "quota-resume.json",
            "gateway-session-routes.json",
            "desktop/server-windows.json",
            "server-windows.json",
            "window-state.json",
            "userdata/pane-layout.json",
            "desktop/desktop-pet.json",
            "window-state-ssh-0123456789abcdef.json",
            "pane-layout-ssh-abcdef0123456789.json",
        ];
        write(r.data.join("pgdata/PG_VERSION"), "99");
        for name in copied.iter().chain(&excluded) {
            write(r.data.join(name), "{}");
        }
        write(r.source.join("future"), "");
        write(r.data.join("unknown/nested"), "");
        fs::create_dir(r.data.join("empty")).unwrap();
        let expected =
            BTreeSet::from(["future".into(), Path::new("data").join("unknown").display().to_string(), Path::new("data").join("empty").display().to_string()]);
        assert_eq!(r.run(lane, Mode::Check).unwrap().unlisted_entries, expected);
        let report = r.run(lane, Mode::Import).unwrap();
        assert_eq!(report.unlisted_entries, expected);
        assert_eq!(report.excluded["desktop-state"], 7);
        assert_eq!(report.excluded["in-flight"], 2);
        assert_eq!(report.excluded["sign-ins"], 2);
        for name in copied {
            assert_eq!(fs::read(r.roots.data.join(name)).unwrap(), b"{}");
        }
        for name in excluded.iter().chain(["unknown", "empty"].iter()) {
            assert!(!r.roots.data.join(name).exists());
        }
        assert!(!r.roots.home.join("future").exists());
    })
    .await;
}

#[tokio::test]
async fn paths_in_configuration_keys_and_values_but_not_history() {
    fixture(|lane, r| {
        let old = r.data.join("tools").join("server");
        let home = r.source.join("bin");
        let outside = r.source.with_file_name("source-extra");
        let doc = json!({"servers":[{"args":[old, home, outside, "relative", r.data.join("../..")]}]});
        write(r.data.join(".mcp.json"), doc.to_string());
        write(r.data.join("project-connectors.json"), json!({"projects":{(old.display().to_string()):{"off":["x"]}}}).to_string());
        let history = ["routine-results.json", "work-provenance.json", "tui-prompt-history/p.json"];
        for file in history {
            write(r.data.join(file), doc.to_string());
        }
        let preview = r.run(lane, Mode::Check).unwrap();
        let report = r.run(lane, Mode::Import).unwrap();
        assert_eq!(preview.path_rewrites, report.path_rewrites);
        assert_eq!(report.path_rewrites.len(), 5);
        for file in [".mcp.json", "project-connectors.json"] {
            assert!(report.path_rewrites.contains(&PathRewrite {
                file: file.into(),
                old_path: old.display().to_string(),
                new_path: r.roots.data.join("tools").join("server").display().to_string()
            }));
        }
        let args = read_json(&r.roots.data.join(".mcp.json")).unwrap();
        assert_eq!(
            args["servers"][0]["args"],
            json!([r.roots.data.join("tools").join("server"), r.roots.home.join("bin"), outside, "relative", r.data.join("../..")])
        );
        let projects = read_json(&r.roots.data.join("project-connectors.json")).unwrap();
        assert_eq!(projects["projects"][r.roots.data.join("tools").join("server").display().to_string()]["off"], json!(["x"]));
        for file in history {
            assert_eq!(fs::read_to_string(r.roots.data.join(file)).unwrap(), doc.to_string());
        }
    })
    .await;
}

#[tokio::test]
async fn only_api_key_files_are_carried() {
    fixture(|lane, r| {
        let allowed = ["agent.demo.apiKey.dpapi", "agent.demo.apiKey.secret", "agent.custom.apiKey.second%20key.secret", "agent.custom.apiKey.second.dpapi"];
        let skipped = [
            "agent.demo.token.dpapi",
            "agent.example-oauth.apiKey.secret",
            "mcp-oauth.id.secret",
            "unknown.secret",
            "login.dpapi",
            "agent.demo.apiKeyToo.secret",
            "other/agent.demo.apiKey.dpapi",
        ];
        for name in allowed.iter().chain(&skipped) {
            write(r.data.join("secrets").join(name), [0, 0xff, 1]);
        }
        write(r.data.join("mixdog-secrets-changed.json"), r#"{"agent.demo.apiKey":"stamp","login":"stamp","mcp-oauth.id":"stamp"}"#);
        let report = r.run(lane, Mode::Import).unwrap();
        assert_eq!(report.keychain_accounts, BTreeSet::from(["agent.demo.apiKey".into()]));
        #[cfg(any(windows, target_os = "linux"))]
        assert_eq!(report.keychain_results["agent.demo.apiKey"], KeyResult::FileCopied);
        let dest = r.roots.data.join("secrets");
        for name in allowed {
            assert_eq!(fs::read(dest.join(name)).unwrap(), [0, 0xff, 1]);
        }
        for name in skipped {
            assert!(!dest.join(name).exists());
        }
    })
    .await;
}

#[test]
fn keychain_receipts_resume_after_publish_without_overwriting_or_disclosing_keys() {
    use mixdog_secrets::{MemoryStore, SecretError, SecretStore};
    #[derive(Default)]
    struct Pair {
        source: MemoryStore,
        target: MemoryStore,
        writes: std::cell::Cell<usize>,
    }
    impl keys::Keychain for Pair {
        async fn read(&self, service: &'static str, account: &str) -> Result<Option<String>, SecretError> {
            match service {
                SOURCE_SERVICE => self.source.get(account).await,
                mixdog_secrets::SERVICE if account == "agent.locked.apiKey" => Err(SecretError::new("private failure")),
                mixdog_secrets::SERVICE => self.target.get(account).await,
                _ => panic!("unexpected service"),
            }
        }
        async fn insert(&self, account: &str, value: &str) -> Result<(), SecretError> {
            self.writes.set(self.writes.get() + 1);
            self.target.set(account, value).await
        }
    }
    let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
    let handle = runtime.handle().clone();
    let job = tokens()
        .durability_io
        .submit(&CancellationToken::new(), move |lane| {
            let r = Fixture::new(lane);
            let pair = Pair::default();
            let copied = "agent.demo.apiKey";
            let conflict = "agent.demo.apiKey.extra";
            let equal = "agent.equal.apiKey";
            let locked = "agent.locked.apiKey";
            let mut doc = read_json(&r.data.join(CONFIG)).unwrap();
            doc["agent"]["demo"] = json!({"extraApiKeys":[{"id":"extra"}]});
            write(r.data.join(CONFIG), doc.to_string());
            write(r.data.join("mixdog-secrets-changed.json"), json!({(equal):"stamp",(locked):"stamp"}).to_string());
            for account in [copied, conflict, equal, locked] {
                handle.block_on(pair.source.set(account, "private source")).unwrap();
            }
            handle.block_on(pair.target.set(equal, "private source")).unwrap();
            handle.block_on(pair.target.set(conflict, "private target")).unwrap();
            let original = listing(&r.source);
            let work = r.roots.data.join(WORK);
            let log = work.join("journal.jsonl");
            let run = || {
                execute(lane, &r.roots, Some(r.source.clone()), Mode::Import, &mut |_| {}, &mut |account| {
                    assert!(r.roots.data.join(CONFIG).is_file());
                    assert!(ownership::acquire(&r.roots.data).is_err());
                    assert!(!work.join("done.json").exists());
                    handle.block_on(keys::copy(&pair, account))
                })
            };
            for _ in 0..100 {
                journal::STOP.with(|c| c.set(1));
                assert_eq!(run().unwrap_err().downcast::<Refusal>().unwrap().code, "interrupted");
                if pair.writes.get() == 1 {
                    break;
                }
            }
            assert_eq!(pair.writes.get(), 1);
            // Lose the receipt for a successful write. The retry must compare, not replace.
            let text = fs::read_to_string(&log).unwrap();
            assert!(text.lines().last().unwrap().contains("copied"));
            write(&log, &text[..text.len() - 3]);
            let report = run().unwrap();
            assert_eq!(
                report.keychain_results,
                BTreeMap::from([
                    (copied.into(), KeyResult::Equal),
                    (conflict.into(), KeyResult::Conflict),
                    (equal.into(), KeyResult::Equal),
                    (locked.into(), KeyResult::Reenter)
                ])
            );
            assert_eq!(pair.writes.get(), 1);
            assert_eq!(handle.block_on(pair.target.get(copied)).unwrap().as_deref(), Some("private source"));
            assert_eq!(handle.block_on(pair.target.get(conflict)).unwrap().as_deref(), Some("private target"));
            assert_eq!(listing(&r.source), original);
            for file in [log, work.join("done.json")] {
                assert!(!fs::read_to_string(file).unwrap().contains("private"));
            }
        })
        .unwrap();
    runtime.block_on(job).unwrap();
}

fn task(lane: &InLane<DurabilityIo>, r: &Fixture, id: &str, cwd: &Path) -> Vec<u8> {
    let dir = r.data.join("sessions").join(id);
    let session = json!({"k":"session","v":2,"id":id,"log_id":"0123456789abcdef01234567","header":{"inline":{
        "title":"original", "cwd":cwd, "desktopSession":{"classification":"task","projectPath":null},
        "workspace":{"cwd":cwd,"projectPath":cwd,"revision":7}
    }}});
    let deps = WriterDeps { io: Arc::new(OsIo), blobs: BlobStore::new(&r.data), ownership: Arc::new(MockOwnership::default()), index: Arc::new(NoIndex) };
    LogWriter::create(lane, &dir, Encoded::new(serde_json::from_value(session).unwrap(), Vec::new()).unwrap(), deps).unwrap();
    fs::read(dir.join("log.000000")).unwrap()
}

fn moved_once(lane: &InLane<DurabilityIo>, data: &Path, id: &str, original: &[u8], target: &Path) {
    use mixdog_store::{log, schema::record::Record};
    let dir = data.join("sessions").join(id);
    let bytes = fs::read(dir.join("log.000000")).unwrap();
    assert!(bytes.starts_with(original));
    let opened = log::open_log(lane, &dir, &BlobStore::new(data), &NoIndex).unwrap();
    assert_eq!(opened.fold.header.get("cwd"), Some(&json!(target)));
    let workspace = opened.fold.header.get("workspace").unwrap();
    assert_eq!(workspace["cwd"], json!(target));
    assert_eq!(workspace["projectPath"], json!(target));
    assert_eq!(workspace["revision"], 8);
    let records = log::read_forward(lane, &dir, log::first_frame(lane, &dir).unwrap(), 65536).unwrap();
    assert_eq!(records.frames.iter().filter(|(rec, _, _)| matches!(rec, Record::Meta(_))).count(), 1);
}

#[tokio::test]
async fn only_the_unclassified_workspace_moves_with_one_header_record() {
    fixture(|lane, r| {
        let old = plan::unclassified(&r.data);
        write(old.join("note"), "content");
        let original = task(lane, r, "task", &old);
        let other = task(lane, r, "other", &old.with_file_name("unclassified-other"));
        r.run(lane, Mode::Import).unwrap();
        moved_once(lane, &r.roots.data, "task", &original, &plan::unclassified(&r.roots.data));
        assert_eq!(fs::read(r.roots.data.join("sessions/other/log.000000")).unwrap(), other);
    })
    .await;
}

#[tokio::test]
async fn resumed_session_move_verifies_the_append_even_after_a_torn_receipt() {
    fixture(|lane, r| {
        let old = plan::unclassified(&r.data).join("sub");
        write(old.join("note"), "content");
        let original = task(lane, r, "task", &old);
        let target = plan::unclassified(&r.roots.data).join("sub");
        let work = r.roots.data.join(WORK);
        let log = work.join("journal.jsonl");
        for _ in 0..100 {
            journal::STOP.with(|c| c.set(1));
            r.refusal(lane, Mode::Import, "interrupted");
            let text = fs::read_to_string(&log).unwrap();
            if text.lines().last().unwrap().contains("rehomed") {
                moved_once(lane, &work.join("stage/data"), "task", &original, &target);
                write(&log, &text[..text.len() - 3]);
                journal::STOP.with(|c| c.set(1));
                r.refusal(lane, Mode::Import, "interrupted");
                let file = work.join("stage/data/sessions/task/log.000000");
                let good = fs::read(&file).unwrap();
                write(&file, &original);
                assert!(r.run(lane, Mode::Import).unwrap_err().to_string().contains("Staged session changed"));
                write(&file, good);
                r.run(lane, Mode::Import).unwrap();
                moved_once(lane, &r.roots.data, "task", &original, &target);
                return;
            }
        }
        panic!("no session move");
    })
    .await;
}
