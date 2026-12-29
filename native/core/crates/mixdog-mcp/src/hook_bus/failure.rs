//! What follows when a hook cannot do its work (ADR 0039): whether the call goes on (`onFailure`), and the words in which the
//! person is told, once for each hook and conversation.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Mutex;

use mixdog_js::js_trim;
use serde_json::Value;

use super::PromptError;
use super::output::EXIT2_BLOCK_EVENTS;
use super::output::HandlerRun;
use super::output::handler_timeout;
use super::platforms;
use super::rules;
use crate::hooks::Dialect;
use crate::hooks::HookGroup;
use crate::hooks::HookHandler;
use crate::hooks::KNOWN_HANDLER_TYPES;

/// Events on which a refusal sends the model back to work: it cannot repair a hook, so a failed one never refuses there.
const NEVER_REFUSED: [&str; 4] = ["Stop", "SubagentStop", "TaskCompleted", "TeammateIdle"];
/// What is remembered of who was told what. Beyond it everything is told once more.
const MAX_TOLD: usize = 4096;
/// The part of a program's own words that is repeated.
const MAX_DETAIL_CHARS: usize = 300;

/// What a handler's failure does, the strictest last.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) enum OnFailure {
    /// The call goes on.
    Continue,
    /// The person's own hooks without a word on it: a tool call is refused, everything else goes on.
    Unsaid,
    /// `"block"`: refused wherever exit code 2 refuses, and an answer that cannot be read is a failure too.
    Block,
}

impl OnFailure {
    pub(super) fn of(handler: &HookHandler, group: &HookGroup) -> Self {
        match handler.raw.get("onFailure") {
            Some(Value::String(said)) if said == "continue" => Self::Continue,
            // A word that means nothing refuses: a guard with a typing mistake must not stand open.
            Some(said) if !said.is_null() => Self::Block,
            _ if group.dialect != Dialect::Coy => Self::Continue,
            _ => Self::Unsaid,
        }
    }

    pub(super) fn refuses(self, event: &str, failure: &Failure) -> bool {
        match self {
            Self::Continue => false,
            Self::Unsaid => event == "PreToolUse" && !failure.answered,
            Self::Block => EXIT2_BLOCK_EVENTS.contains(&event) && !NEVER_REFUSED.contains(&event),
        }
    }
}

/// Why a program did not start.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NotStarted {
    OtherSystem,
    NotExecutable,
    NotFound,
    BashUnavailable,
    /// Nobody here can ask a handler of its type.
    NotSupported,
    /// The handler does not have this field, which says what to ask.
    Incomplete(&'static str),
}

/// A hook that did not do its work.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Failure {
    /// The hook as the person knows it: its program, address or tool.
    pub program: String,
    /// `otherSystem`, `notExecutable`, `notFound`, `notSupported`, `incomplete`, `noModel`, `promptEvent`, `timedOut`, `ended`, `unreadable` or `failed`.
    pub why: &'static str,
    /// What is wrong, after the program's name.
    pub words: String,
    /// The numbers and names in `words`, for a client that says it in another language: `system`, `type`, `field`, `seconds`, `number`.
    pub names: Vec<(&'static str, String)>,
    /// What the hook itself said of it.
    pub said: Option<String>,
    /// It ran to its end, and what it said cannot be used.
    pub answered: bool,
}

impl Failure {
    pub fn text(&self) -> String {
        format!("the hook {} {}", self.program, self.words)
    }
}

/// A failure as the person is told of it.
#[derive(Clone, PartialEq, Debug)]
pub struct Told {
    pub session: String,
    pub event: String,
    /// The folder of the plugin the hook came with.
    pub plugin: Option<std::path::PathBuf>,
    pub failure: Failure,
    pub refused: bool,
}

/// Who has been told of which hook, in which conversation.
#[derive(Default)]
pub(super) struct TellOnce(Mutex<HashSet<(String, String)>>);

impl TellOnce {
    fn told(&self) -> std::sync::MutexGuard<'_, HashSet<(String, String)>> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether `session` has not been told of `handler` yet; it counts as told from now on.
    pub(super) fn first(&self, session: &str, handler: &HookHandler) -> bool {
        let mut told = self.told();
        if told.len() >= MAX_TOLD {
            told.clear();
        }
        told.insert((session.to_owned(), rules::dedupe_key(handler)))
    }

    /// The telling did not reach anybody.
    pub(super) fn forget(&self, session: &str, handler: &HookHandler) {
        self.told().remove(&(session.to_owned(), rules::dedupe_key(handler)));
    }
}

fn clip(text: &str) -> String {
    let text = js_trim(text);
    match text.char_indices().nth(MAX_DETAIL_CHARS) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

fn type_of(handler: &HookHandler) -> String {
    clip(&handler.raw.get("type").map(mixdog_js::value_to_string).unwrap_or_default())
}

fn program_of(handler: &HookHandler) -> String {
    let text = |key: &str| handler.raw.get(key).and_then(Value::as_str).unwrap_or_default();
    // An unknown type may be a known one with a typing mistake.
    let kind = match js_trim(text("type")) {
        kind if KNOWN_HANDLER_TYPES.contains(&kind) => kind,
        _ => "command",
    };
    let named = match kind {
        "command" if handler.raw.get("args").is_some_and(Value::is_array) => {
            let command = text("command");
            command.rsplit(['/', '\\']).next().filter(|name| !name.is_empty()).unwrap_or(command).to_owned()
        }
        "command" => {
            let without = |line: String, name: &&str| ['/', '\\'].iter().fold(line, |line, slash| line.replace(&format!("${{{name}}}{slash}"), ""));
            clip(&["CLAUDE_PLUGIN_ROOT", "COY_PLUGIN_ROOT", "PLUGIN_ROOT"].iter().fold(text("command").to_owned(), without))
        }
        "http" => clip(text("url").split('?').next().unwrap_or_default()),
        "mcp_tool" => format!("{} {}", text("server"), text("tool")).trim().to_owned(),
        _ => String::new(),
    };
    if named.is_empty() { type_of(handler) } else { named }
}

/// A shell's own exit codes for a program that it could not start.
fn shell_said(run: &HandlerRun, handler: &HookHandler) -> Option<NotStarted> {
    if handler.raw.get("args").is_some_and(Value::is_array) || rules::shell_count_for(handler) != "bash" {
        return None;
    }
    let said = run.stderr.to_lowercase();
    match run.exit_code {
        127 => Some(NotStarted::NotFound),
        126 if said.contains("exec format error") || said.contains("cannot execute binary") => Some(NotStarted::OtherSystem),
        126 => Some(NotStarted::NotExecutable),
        _ => None,
    }
}

fn system() -> String {
    let os = match platforms::OS {
        "windows" => "Windows",
        "macos" => "macOS",
        _ => "Linux",
    };
    format!("{os}, {}", platforms::ARCH)
}

/// Why `run` is no usable answer, or `None` when it is one.
pub(super) fn of(run: &HandlerRun, handler: &HookHandler, event: &str, on_failure: OnFailure) -> Option<Failure> {
    let failure = |why: &'static str, words: String| Failure { program: program_of(handler), why, words, names: Vec::new(), said: None, answered: false };
    let named = |name: &'static str, value: String, failure: Failure| Some(Failure { names: vec![(name, value)], ..failure });
    // With what the hook itself said of it, where it said something.
    let saying = |said: &str, failure: Failure| match clip(said) {
        said if said.is_empty() => Some(failure),
        said => Some(Failure { words: format!("{}: {said}", failure.words), said: Some(said), ..failure }),
    };
    // No usable verdict is the same as no answer. In particular a person's own guard still refuses a tool call.
    match run.prompt_error {
        Some(PromptError::NoModel) => return Some(failure("noModel", "could not ask a model because none was ready".into())),
        Some(PromptError::Event) => return Some(failure("promptEvent", format!("cannot ask a model on {event}"))),
        Some(PromptError::Unreadable) => return named("type", "prompt".into(), failure("unreadable", "got no valid verdict from the model".into())),
        Some(PromptError::Failed(words)) => return saying(words, failure("failed", "failed".into())),
        Some(PromptError::Timeout) | None => (),
    }
    if run.timed_out {
        let seconds = handler_timeout(&handler.raw, event).as_secs_f64().to_string();
        return named("seconds", seconds.clone(), failure("timedOut", format!("took longer than {seconds} s")));
    }
    let ended = !matches!(run.exit_code, 0 | 2);
    if let Some(why) = run.not_started.or_else(|| shell_said(run, handler).filter(|_| ended)) {
        return match why {
            NotStarted::OtherSystem => named("system", system(), failure("otherSystem", format!("is not a program for this system ({})", system()))),
            NotStarted::NotExecutable => Some(failure("notExecutable", "may not be executed".to_owned())),
            NotStarted::BashUnavailable => saying(&run.stderr, failure("failed", "could not start".to_owned())),
            NotStarted::NotFound => Some(failure("notFound", "was not found".to_owned())),
            NotStarted::NotSupported => {
                let kind = type_of(handler);
                let words = if KNOWN_HANDLER_TYPES.contains(&kind.as_str()) {
                    format!("cannot be asked, for Coy does not run hooks of the type {kind} yet")
                } else {
                    format!("is of the type {kind}, which Coy does not know")
                };
                named("type", kind, failure("notSupported", words))
            }
            NotStarted::Incomplete(field) => named("field", field.to_owned(), failure("incomplete", format!("names no {field}"))),
        };
    }
    if run.spawn_error.is_some() || run.exit_code < 0 {
        return saying(run.spawn_error.as_deref().unwrap_or(&run.stderr), failure("failed", "failed".to_owned()));
    }
    if ended {
        let number = run.exit_code.to_string();
        return named("number", number.clone(), saying(&run.stderr, failure("ended", format!("ended with {number}")))?);
    }
    if run.exit_code != 0 || run.is_async {
        return None;
    }
    let said = js_trim(&run.stdout);
    if run.tool_error {
        return saying(said, Failure { answered: true, ..failure("failed", "failed".to_owned()) });
    }
    let object = serde_json::from_str::<Value>(said).is_ok_and(|answer| answer.is_object());
    let block = on_failure == OnFailure::Block;
    // One that is to refuse when it fails may have been ended in the middle of its answer.
    let meant_as_json = said.starts_with('{') && (said.ends_with('}') || run.cut || block);
    // A program may print words. A tool that is to refuse when it fails has to answer in JSON, or with nothing.
    let words_do_not_count = block && handler.raw["type"] == "mcp_tool" && !said.is_empty();
    // Also when what is left can be read: nobody knows what stood behind it.
    ((block && run.cut) || (!object && (meant_as_json || words_do_not_count)))
        .then(|| Failure { answered: true, ..failure("unreadable", "gave an answer that is not JSON".to_owned()) })
}

/// Whether the fields that a program printed decide although it ended with another number than 0 and 2: Claude Code reads them
/// then, unless the hook's failure is to refuse.
pub(super) fn answered_in_json(run: &HandlerRun) -> bool {
    run.exit_code > 0 && run.exit_code != 2 && serde_json::from_str::<Value>(js_trim(&run.stdout)).is_ok_and(|answer| answer.is_object())
}

/// Whether a program's file is for another system, by its first bytes. Without this look a shell would be given the file as a
/// script, and what it says of it can look like a verdict.
#[allow(clippy::disallowed_methods, clippy::disallowed_types, reason = "runs on the dedicated hooks I/O pool")]
pub(super) fn for_another_system(program: &Path) -> bool {
    use std::io::Read;

    // Windows starts the `guard.exe` that lies beside a `guard` for another system.
    if cfg!(windows) {
        let mut beside = program.as_os_str().to_owned();
        beside.push(".exe");
        if Path::new(&beside).is_file() {
            return false;
        }
    }
    // Nothing but a file is opened: a pipe would wait for a writer, and the hook's time limit has not begun.
    if !std::fs::metadata(program).is_ok_and(|meta| meta.is_file()) {
        return false;
    }
    let mut head = Vec::new();
    let read = std::fs::File::open(program).and_then(|file| file.take(4).read_to_end(&mut head));
    // A Linux can be told to start the programs of Windows (Wine, Mono, WSL): then they are its own.
    let its_own = || platforms::OS == "linux" && head.starts_with(b"MZ") && starts_those_of_windows(Path::new("/proc/sys/fs/binfmt_misc"));
    read.is_ok() && foreign(&head, platforms::OS) && !its_own()
}

fn foreign(head: &[u8], os: &str) -> bool {
    let (elf, windows) = (head.starts_with(b"\x7fELF"), head.starts_with(b"MZ"));
    let mac = [[0xcf, 0xfa, 0xed, 0xfe], [0xca, 0xfe, 0xba, 0xbe]].iter().any(|magic| head.starts_with(magic));
    match os {
        "windows" => elf || mac,
        "macos" => elf || windows,
        _ => windows || mac,
    }
}

#[allow(clippy::disallowed_methods, reason = "runs on the dedicated hooks I/O pool")]
fn starts_those_of_windows(known: &Path) -> bool {
    // Most systems know others there, such as Python's, and they are none of these.
    let by_their_first_bytes = |told: String| told.starts_with("enabled") && told.lines().any(|line| line.starts_with("magic 4d5a"));
    let Ok(entries) = std::fs::read_dir(known) else { return false };
    entries.flatten().any(|entry| std::fs::read_to_string(entry.path()).is_ok_and(by_their_first_bytes))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn handler(raw: Value) -> HookHandler {
        HookHandler { raw, source: Default::default(), plugin_root: None, plugin_id: None, plugin_data: None, dialect: Dialect::Coy, untrusted: false }
    }

    fn ended(exit_code: i32, stdout: &str, stderr: &str) -> HandlerRun {
        HandlerRun { exit_code, stdout: stdout.into(), stderr: stderr.into(), ..HandlerRun::default() }
    }

    #[test]
    fn a_failure_names_the_program_and_what_is_wrong_with_it() {
        let guard = handler(json!({ "type": "command", "command": "${CLAUDE_PLUGIN_ROOT}/bin/guard.exe", "args": [], "timeout": 1.5 }));
        let said = |run: &HandlerRun, handler: &HookHandler| of(run, handler, "PreToolUse", OnFailure::Unsaid).map(|failure| (failure.why, failure.text()));
        let not = |why| HandlerRun { not_started: Some(why), ..HandlerRun::spawn_failed("os words") };
        assert_eq!(said(&not(NotStarted::NotFound), &guard), Some(("notFound", "the hook guard.exe was not found".into())));
        assert_eq!(said(&not(NotStarted::NotExecutable), &guard), Some(("notExecutable", "the hook guard.exe may not be executed".into())));
        let (why, text) = said(&not(NotStarted::OtherSystem), &guard).unwrap();
        assert!(why == "otherSystem" && text.starts_with("the hook guard.exe is not a program for this system ("), "{text}");
        assert_eq!(said(&HandlerRun::failed("", true), &guard), Some(("timedOut", "the hook guard.exe took longer than 1.5 s".into())));
        assert_eq!(said(&ended(1, "", ""), &guard), Some(("ended", "the hook guard.exe ended with 1".into())));
        assert_eq!(said(&ended(3, "", " no rules \n"), &guard), Some(("ended", "the hook guard.exe ended with 3: no rules".into())));
        let failure = of(&ended(3, "", "no rules"), &guard, "PreToolUse", OnFailure::Unsaid).unwrap();
        assert_eq!((failure.names, failure.said.as_deref()), (vec![("number", "3".to_owned())], Some("no rules")));
        let half = ended(0, "{\"a\":", "");
        assert_eq!(said(&half, &guard), None, "words, not an answer in JSON");
        assert_eq!(of(&half, &guard, "PreToolUse", OnFailure::Block).unwrap().why, "unreadable", "it may have been a refusal");
        assert_eq!(said(&HandlerRun { cut: true, ..half }, &guard).unwrap().0, "unreadable");
        let words = HandlerRun { cut: true, ..ended(0, "fine", "") };
        assert!(said(&words, &guard).is_none() && of(&words, &guard, "PreToolUse", OnFailure::Block).is_some(), "what was cut off may have been anything");
        assert_eq!(said(&ended(0, "{a}", ""), &guard).unwrap().0, "unreadable");
        for fine in [ended(0, "", ""), ended(0, "{}", ""), ended(2, "", "no")] {
            assert_eq!(said(&fine, &guard), None);
        }
        // A program by itself may end with these numbers for its own reasons; from a shell they are about the program.
        assert_eq!(said(&ended(127, "", ""), &guard).unwrap().0, "ended");
        let line = handler(json!({ "type": "command", "command": "${CLAUDE_PLUGIN_ROOT}/bin/guard --fast", "shell": "bash" }));
        assert_eq!(said(&ended(127, "", "bash: x"), &line), Some(("notFound", "the hook bin/guard --fast was not found".into())));
        assert_eq!(said(&ended(126, "", "bash: x: Permission denied"), &line).unwrap().0, "notExecutable");
        assert_eq!(said(&ended(126, "", "bash: x: cannot execute binary file: Exec format error"), &line).unwrap().0, "otherSystem");
        let tool = handler(json!({ "type": "mcp_tool", "server": "guard", "tool": "check" }));
        assert_eq!(said(&HandlerRun { tool_error: true, ..ended(0, "no rules", "") }, &tool), Some(("failed", "the hook guard check failed: no rules".into())));
        assert_eq!(said(&ended(0, "fine", ""), &tool), None);
        assert!(of(&ended(0, "fine", ""), &tool, "PreToolUse", OnFailure::Block).is_some_and(|failure| failure.answered));
    }

    #[test]
    fn who_said_nothing_refuses_only_tool_calls_and_block_refuses_what_can_be_refused() {
        let failure = of(&ended(1, "", ""), &handler(json!({ "type": "command", "command": "g" })), "Stop", OnFailure::Block).unwrap();
        let unread = Failure { answered: true, ..failure.clone() };
        for (policy, event, failure, refuses) in [
            (OnFailure::Continue, "PreToolUse", &failure, false),
            (OnFailure::Unsaid, "PreToolUse", &failure, true),
            (OnFailure::Unsaid, "PreToolUse", &unread, false),
            (OnFailure::Unsaid, "UserPromptSubmit", &failure, false),
            (OnFailure::Block, "PreToolUse", &unread, true),
            (OnFailure::Block, "UserPromptSubmit", &failure, true),
            (OnFailure::Block, "PostToolUse", &failure, false),
            (OnFailure::Block, "Stop", &failure, false),
            (OnFailure::Block, "SubagentStop", &failure, false),
        ] {
            assert_eq!(policy.refuses(event, failure), refuses, "{policy:?} {event}");
        }
    }

    #[test]
    fn a_file_for_another_system_is_known_by_its_first_bytes() {
        let (elf, exe, mac, script) = (b"\x7fELF\x02".as_slice(), b"MZ\x90\0".as_slice(), [0xcf, 0xfa, 0xed, 0xfe].as_slice(), b"#!/bin/sh".as_slice());
        for (os, foreigners) in [("linux", [false, true, true]), ("windows", [true, false, true]), ("macos", [true, true, false])] {
            assert_eq!([elf, exe, mac].map(|head| foreign(head, os)), foreigners, "{os}");
            assert!(!foreign(script, os) && !foreign(b"", os), "{os}");
        }
    }

    /// Python's entry is on most systems. It says nothing of the programs of Windows or of a Mac.
    #[test]
    fn a_linux_starts_programs_of_windows_when_it_has_been_told_how() {
        let known = tempfile::tempdir().unwrap();
        let know = |name: &str, told: &str| std::fs::write(known.path().join(name), told).unwrap();
        know("status", "enabled");
        know("python3.12", "enabled\ninterpreter /usr/bin/python3.12\nflags: \noffset 0\nmagic cb0d0d0a\n");
        know("wine", "disabled\ninterpreter /usr/bin/wine\nflags: \noffset 0\nmagic 4d5a\n");
        assert!(!starts_those_of_windows(known.path()));
        know("WSLInterop", "enabled\ninterpreter /init\nflags: PF\noffset 0\nmagic 4d5a\n");
        assert!(starts_those_of_windows(known.path()));
        assert!(!starts_those_of_windows(&known.path().join("nothing")));
    }

    #[test]
    fn each_conversation_is_told_once_of_each_hook() {
        let (told, a, b) = (TellOnce::default(), handler(json!({ "type": "command", "command": "a" })), handler(json!({ "type": "command", "command": "b" })));
        assert!(told.first("s1", &a) && told.first("s1", &b) && told.first("s2", &a));
        assert!(!told.first("s1", &a));
        told.forget("s1", &a);
        assert!(told.first("s1", &a));
    }
}
