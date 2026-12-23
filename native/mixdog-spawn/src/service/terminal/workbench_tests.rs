//! What the terminals of the workbench hear from `terminal/ensure` and the sections, with a real shell.

use std::path::Path;
use std::time::Duration;

use mixdog_core_api::mock::MockLimits;
use mixdog_core_api::mock::MockScopedFeeds;
use mixdog_core_api::mock::MockStatePublisher;

use super::*;
use crate::manager::ProcessConfig;

const DEADLINE: Duration = Duration::from_secs(60);
/// A shell whose integration tells of commands: the bash of macOS is too old for it.
const SHELL: &str = if cfg!(target_os = "macos") { "zsh" } else { "bash" };

struct Desk {
    service: Arc<TerminalService>,
    publisher: Arc<MockStatePublisher>,
    dir: PathBuf,
}

impl Drop for Desk {
    fn drop(&mut self) {
        self.service.tabs.dispose_all();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn desk(name: &str) -> Desk {
    let dir = std::env::temp_dir().join(format!("coy-terminal-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let manager = LocalProcessManager::new(mixdog_rt::testing::tokens().spawn_io, ProcessConfig::default());
    let feeds = ProcessFeeds::new(manager.clone(), Arc::new(MockScopedFeeds::new(MockLimits::default())));
    let publisher = Arc::new(MockStatePublisher::default());
    let config = TerminalServiceConfig { shell_integration_dir: Some(dir.join("integration")) };
    Desk { service: TerminalService::new(manager, feeds, publisher.clone(), config), publisher, dir }
}

impl Desk {
    async fn ensure(&self, id: &str, cwd: &Path, profile: &str) -> Result<Value, CoreError> {
        let request = CoreRequest {
            method: Method("terminal/ensure"),
            params: json!({ "opId": "op", "tabId": id, "options": { "cwd": cwd, "profile": profile } }),
            op: None,
            ctx: mixdog_core_api::call::CallContext::internal("test"),
        };
        match self.service.call(request).await? {
            Reply::Value(value) => Ok(value),
            Reply::Subscribe(_) => panic!("an ensure answers a value"),
        }
    }

    /// The sections as they went out, in their order.
    fn told(&self) -> Vec<(SectionName, Value)> {
        let value = |change| match change {
            SectionChange::Set(bytes) => serde_json::from_slice(&bytes).unwrap(),
            _ => Value::Null,
        };
        self.publisher.published().into_iter().map(|(section, _, change)| (section, value(change))).collect()
    }

    async fn until(&self, what: &str, mut seen: impl FnMut(&Desk) -> bool) {
        let waiting = async {
            while !seen(self) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(DEADLINE, waiting).await.unwrap_or_else(|_| panic!("never happened: {what}: {:?}", self.told()));
    }

    fn activity(&self, id: &str) -> Vec<String> {
        let told = self.told().into_iter().filter(|(section, _)| *section == SectionName::TerminalActivity);
        told.filter_map(|(_, value)| value[id].as_str().map(str::to_owned)).collect()
    }

    fn text(&self, id: &str) -> String {
        self.service.tabs.snapshot(id, None).map_or_else(String::new, |snapshot| snapshot.text)
    }
}

fn code(answer: Result<Value, CoreError>) -> String {
    match answer {
        Err(CoreError::DomainError { domain, code: Some(code), message: Some(_), .. }) if &*domain == "terminal" => code.to_string(),
        other => panic!("no refusal with a reason: {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_that_is_gone_and_a_shell_that_is_not_there_are_told_apart() {
    let desk = desk("refusals");
    let gone = desk.dir.join("gone");
    std::fs::write(desk.dir.join("file"), "").unwrap();
    assert_eq!(code(desk.ensure("term_a", &gone, "").await), "CWD_NOT_FOUND");
    assert_eq!(code(desk.ensure("term_a", &desk.dir.join("file"), "").await), "CWD_NOT_FOUND");
    assert_eq!(code(desk.ensure("term_a", &desk.dir, "no-such-shell").await), "UNKNOWN_PROFILE");
    assert_eq!(desk.ensure("term_a", &desk.dir, " ").await.unwrap()["spawned"], true, "no choice is the system's own shell");
    let found = desk.ensure("term_a", &gone, "no-such-shell").await.unwrap();
    assert_eq!(found["spawned"], false, "one that runs is found, whatever has gone since");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_command_that_ended_tells_its_exit_code() {
    let desk = desk("codes");
    let id = "term_codes";
    desk.ensure(id, &desk.dir, SHELL).await.unwrap();
    let run = |line: &'static str| {
        let _ = desk.service.tabs.write(id, line);
    };
    desk.until("a prompt", |desk| desk.activity(id).last().is_some_and(|state| state == "idle")).await;
    for (count, line, code) in [(1, "(exit 3)\r", 3), (2, "true\r", 0)] {
        run(line);
        desk.until("the command ended", |desk| desk.activity(id).iter().filter(|state| *state == "finished").count() == count).await;
        let told = desk.told();
        let row = |value: &Value| value.as_array().unwrap().iter().find(|row| row["id"] == id).unwrap()["lastExitCode"].clone();
        let finished = told.iter().rposition(|(section, value)| *section == SectionName::TerminalActivity && value[id] == "finished").unwrap();
        let before = told[..finished].iter().rfind(|(section, _)| *section == SectionName::TerminalTabs).unwrap();
        assert_eq!(row(&before.1), code, "{line:?}: known by the time that the mark appears");
    }
    let rows = desk.told().into_iter().filter(|(section, _)| *section == SectionName::TerminalTabs).map(|(_, value)| value).collect::<Vec<_>>();
    assert!(rows[0][0].get("lastExitCode").is_none(), "nothing has run yet: {:?}", rows[0]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shell_can_write_hangul_without_a_locale_of_the_core() {
    let chosen = |name: &str| std::env::var(name).is_ok_and(|value| !matches!(value.as_str(), "" | "C" | "POSIX"));
    if ["LANG", "LC_ALL", "LC_CTYPE"].into_iter().any(chosen) {
        eprintln!("this machine has a locale, which the shell takes as it is");
        return;
    }
    let desk = desk("locale");
    desk.ensure("term_locale", &desk.dir, SHELL).await.unwrap();
    // The length of one syllable is 1 with the character set, and 3 without.
    let _ = desk.service.tabs.write("term_locale", "word=한; echo \"<${#word}|$LC_CTYPE|$LC_ALL|$LANG>\"\r");
    let expected = if cfg!(target_os = "macos") { "<1|en_US.UTF-8||" } else { "<1|C.UTF-8||" };
    desk.until(expected, |desk| desk.text("term_locale").contains(expected)).await;
}
