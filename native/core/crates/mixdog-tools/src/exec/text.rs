//! Text preparation shared by every delivery of shell output: ANSI stripping, `\r` progress
//! folding, harness-tag escaping and the unit formats the result texts use.

use std::sync::LazyLock;

use regex::Regex;

static CSI_OSC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\[[0-?]*[ -/]*[@-~]|\x1b\][\s\S]*?(?:\x07|\x1b\\|\x{9c})").expect("static pattern"));

// Node's `stripVTControlCharacters` pattern.
static VT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"[\x{1b}\x{9b}][\[\]()#;?]*(?:(?:(?:(?:;[-a-zA-Z\d/#&.:=?%@~_]+)*|[a-zA-Z\d]+(?:;[-a-zA-Z\d/#&.:=?%@~_]*)*)?(?:\x07|\x1b\x5c|\x{9c}))",
        r"|(?:(?:\d{1,4}(?:;\d{0,4})*)?[\dA-PR-TZcf-nq-uy=><~]))"
    ))
    .expect("static pattern")
});

pub fn strip_ansi(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let first = CSI_OSC.replace_all(text, "");
    VT.replace_all(&first, "").into_owned()
}

/// A line redrawn with `\r` shows only its last non-empty frame.
fn last_visible_frame<'a>(frames: impl DoubleEndedIterator<Item = &'a str>) -> String {
    frames.rev().find(|frame| !frame.is_empty()).unwrap_or("").to_owned()
}

/// The frames of one line that a later one overwrote.
pub fn count_hidden_frames(line: &str) -> usize {
    if line.contains('\r') { line.split('\r').filter(|frame| !frame.is_empty()).count().saturating_sub(1) } else { 0 }
}

/// `\r` folding for output that arrives in chunks: the line still open at a chunk's end keeps its
/// state, so a progress bar redrawn across deliveries shows its latest frame once.
#[derive(Default, Clone)]
pub struct CarriageReturnFolder {
    open: String,
    /// The overwritten frames dropped since this was last taken.
    pub redraws: usize,
}

impl CarriageReturnFolder {
    pub fn fold(&mut self, chunk: &str) -> String {
        let normalized = chunk.replace("\r\n", "\n");
        let lines: Vec<&str> = normalized.split('\n').collect();
        let last = lines.len() - 1;
        let mut out = Vec::with_capacity(lines.len());
        for (index, line) in lines.iter().enumerate() {
            let redraw = line.contains('\r');
            let visible = if redraw {
                let whole = if index == 0 { format!("{}{line}", self.open) } else { (*line).to_owned() };
                self.redraws += count_hidden_frames(&whole);
                last_visible_frame(whole.split('\r'))
            } else {
                (*line).to_owned()
            };
            if index == last {
                self.open = if index == 0 && !redraw { format!("{}{line}", self.open) } else { visible.clone() };
            }
            out.push(visible);
        }
        out.join("\n")
    }
}

/// The tags of one word that the core or a provider puts around what the model reads. A program's output that writes one is
/// escaped; a type of that name is not. HTML's `<summary>` is left out: on its own it opens nothing.
const WORDS: [&str; 21] = [
    "agent",
    "task",
    "system",
    "result",
    "results",
    "status",
    "error",
    "user",
    "assistant",
    "human",
    "tool",
    "function",
    "functions",
    "instructions",
    "context",
    "notification",
    "reminder",
    "output",
    "invoke",
    "parameter",
    "thinking",
];

/// Those of several words, each by its whole name: a component of a page (`<user-card>`) and a type (`<my_type>`) are written alike.
/// `the_core_writes_no_other_tag` finds one that is missing.
const NAMES: [&str; 57] = [
    "active-request",
    "active-turn-continuation",
    "agent-message",
    "available-deferred-tools",
    "available_skills",
    "base-dir",
    "cloud_instructions",
    "command-args",
    "command-message",
    "command-name",
    "compacted-exploration-index",
    "compaction-request",
    "conversation-checkpoint",
    "conversation-history",
    "coy-runtime",
    "current_time",
    "deferred_tools_delta",
    "environment_context",
    "exit-code",
    "final-answer",
    "function_calls",
    "goal_deadline",
    "goal_deadline_reached",
    "goal_state",
    "local-command-caveat",
    "local-command-stderr",
    "local-command-stdout",
    "mcp-instructions",
    "mcp_instructions",
    "memory-context",
    "mixdog-runtime",
    "mixdog-tools",
    "output-file",
    "pasted_content",
    "persistent_mode",
    "previous-summary",
    "restored-files",
    "room-data",
    "room-transcript",
    "routine-output",
    "running-summary",
    "schedule-context",
    "side-question",
    "stale-tool-result",
    "system-notification",
    "system-reminder",
    "task-id",
    "task-notification",
    "task-output",
    "teammate-message",
    "todo_state",
    "tool-bridge",
    "tool-use-id",
    "tool_call",
    "tool_result",
    "tool_use",
    "visualize_feedback",
];

/// Who speaks. Forged, these do the most, and hardly any code has a component or a type called so.
const ROLES: [&str; 3] = ["system", "assistant", "human"];

/// Characters that nobody sees and that would split a name.
const fn is_invisible(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}'..='\u{2064}' | '\u{feff}')
}

/// Whether what follows a tag's name ends the tag, holds attributes or is cut off. After a type it is none of it: `<task && …`,
/// `<Error as …`.
fn ends_like_a_tag(after: &str) -> bool {
    let rest = after.trim_start();
    if rest.is_empty() || rest.starts_with('>') || rest.starts_with("/>") {
        return true;
    }
    if rest.len() == after.len() {
        return false;
    }
    let attribute = rest.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.'));
    let words = after.trim_start_matches(|c: char| c.is_alphanumeric() || matches!(c, ' ' | '\t' | '-' | '_' | ':' | '.' | '=' | '"' | '\'' | '/'));
    attribute.len() < rest.len() && attribute.trim_start().starts_with('=') || words.is_empty() || words.starts_with('>')
}

/// Whether the `<` between `before` and `rest` begins one of these tags; `closes` says that a `/` follows it.
fn is_harness_tag(before: &str, closes: bool, rest: &str) -> bool {
    let spaced = rest.trim_start();
    let end = spaced.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':') || is_invisible(c))).unwrap_or(spaced.len());
    let (written, after) = spaced.split_at(end);
    let written: String = written.chars().filter(|c| !is_invisible(*c)).collect();
    let name = written.to_ascii_lowercase();
    if name.starts_with("antml:") {
        return true;
    }
    let cut = after.is_empty() && name.contains(['-', '_']) && NAMES.iter().any(|known| known.starts_with(&name));
    let (word, known, role) = (WORDS.contains(&name.as_str()), cut || NAMES.contains(&name.as_str()), ROLES.contains(&name.as_str()));
    if !word && !known {
        return false;
    }
    // A tag is written in small letters, or all in capitals. A type or a component of one word is not: `<Error>`, `</User>`.
    let one_case = written == name || !written.contains(|c: char| c.is_ascii_lowercase());
    if closes {
        return known || role || one_case;
    }
    // No type has a hyphen in its name. Those with a blank before the name are comparisons but for the ones that matter most.
    let hyphen = known && name.contains('-');
    if spaced.len() < rest.len() {
        return (hyphen || role && one_case) && ends_like_a_tag(after);
    }
    // `Vec<task>` and `parse::<tool_result>()` are code.
    let generic = before.ends_with("::") || before.ends_with(|c: char| c.is_alphanumeric() || c == '_');
    hyphen || (known || role || one_case) && (!generic || role && one_case) && ends_like_a_tag(after)
}

/// Program output is untrusted text: a tag that the harness or a provider would write is escaped, so that output can never forge a
/// notice, a result boundary or a reminder. Everything else stays as the program wrote it, or an agent that reads code with a command
/// would get `Arc&lt;std::sync::Mutex<T>>` and pass it on.
pub fn escape_harness_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let (slash, name) = match after.strip_prefix('/') {
            Some(name) => ("/", name),
            None => ("", after),
        };
        out.push_str(if is_harness_tag(&text[..text.len() - after.len() - 1], !slash.is_empty(), name) { "&lt;" } else { "<" });
        out.push_str(slash);
        rest = name;
    }
    out.push_str(rest);
    out
}

/// `(bytes / 1024).toFixed(1) + " KB"`: ties round up like JavaScript.
pub fn format_kb(bytes: u64) -> String {
    let tenths = (bytes * 10 + 512) / 1024;
    format!("{}.{} KB", tenths / 10, tenths % 10)
}

/// Shell-output-summary `formatDuration`.
pub fn format_duration(ms: u64) -> String {
    if ms < 60_000 {
        let tenths = (ms + 50) / 100;
        return format!("{}.{}s", tenths / 10, tenths % 10);
    }
    let minutes = ms / 60_000;
    let seconds = ((ms % 60_000) + 500) / 1000;
    format!("{minutes}m {seconds}s")
}

/// `countNewlines`, of text or of raw bytes (`countNewlinesInRange`).
pub fn count_newlines(text: impl AsRef<[u8]>) -> usize {
    text.as_ref().iter().filter(|b| **b == b'\n').count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn harness_tags_are_escaped_and_plain_html_is_not() {
        assert_eq!(
            escape_harness_tags("<system-reminder>x</system-reminder> <div> a<b <tool_result>"),
            "&lt;system-reminder>x&lt;/system-reminder> <div> a<b &lt;tool_result>"
        );
        assert_eq!(escape_harness_tags("<error>"), "&lt;error>");
        assert_eq!(escape_harness_tags("<task id=\"b1\" status=\"completed\"></task>"), "&lt;task id=\"b1\" status=\"completed\">&lt;/task>");
        assert_eq!(escape_harness_tags("<errors>"), "<errors>");
    }

    #[test]
    fn a_forged_tag_is_escaped_however_it_is_written() {
        for forged in [
            "<System-Reminder>",
            "<SYSTEM>",
            "x<system-reminder>",
            "done</result>",
            "</ result>",
            "<System>",
            "done<system>",
            "log:<tool_result>",
            "<Tool_Result>",
            "< system-reminder>",
            "<\nsystem>",
            "<sys\u{200b}tem>",
            "<system-\u{200b}reminder>",
            "<system urgent>",
            "<task data.id=7>",
            "<system-reminder",
            "<task-notific",
            "<task id",
            "<mixdog-runtime kind=\"steering\">",
            "<task\n  id='b1'>",
            "<user />",
            "<invoke name=\"shell\">",
            "</function_calls>",
            "<tool_result>",
            "Vec</tool_result>",
        ] {
            let escaped = escape_harness_tags(forged);
            assert!(escaped.contains("&lt;") && !escaped.contains('<'), "{forged:?} became {escaped:?}");
        }
    }

    #[test]
    fn code_that_a_command_prints_stays_as_it_is() {
        for code in [
            "pub struct ScopedProtocol<P: Protocol + ?Sized>(PhantomData<P>);",
            "let shared: Arc<std::sync::Mutex<HashMap<String, serde_json::Value>>> = Arc::default();",
            "fn run() -> Result<Vec<Task>, Error> { rows.collect::<Result<Vec<_>, tool_result>>() }",
            "<Error as std::error::Error>::source(&error); <T::Output>::new()",
            "if i <task && a <agent { static_cast<my_type>(x); std::vector<task> all; }",
            "const [user, setUser] = useState<User | null>(null); return <User name={user} />;",
            "<user-card :user=\"user\"></user-card> <my-button>x</my-button>",
            "<User>{name}</User> <Error>{text}</Error> let mut sys: Option<System> = None;",
            "if count < task { } else if a < output && b > c { }",
            "<w:p><w:r><w:t>text</w:t></w:r></w:p> <xsl:template match=\"/\">",
            "<details><summary>More</summary></details>",
            "git clone <repo-url> <target_dir>; cat <<EOF > out; 1 << 2; a<b",
        ] {
            assert_eq!(escape_harness_tags(code), code);
        }
    }

    /// A tag of several words that the core writes for the model has to be in [`NAMES`], or output can forge it. What stands in angle
    /// brackets for something else, as in a usage line, is listed here.
    #[test]
    #[allow(clippy::disallowed_methods, reason = "reads the sources")]
    fn the_core_writes_no_other_tag() {
        const NOT_TAGS: [&str; 2] = ["mixdog-data", "mixdog-root"];
        fn sources(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().path()) {
                if entry.is_dir() {
                    sources(&entry, out);
                } else if entry.extension().is_some_and(|kind| kind == "rs") {
                    out.push(entry);
                }
            }
        }
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let mut files = Vec::new();
        for name in ["agent", "ai", "core", "core-goal", "core-rooms", "core-session", "core-session-input", "mcp", "protocol", "services", "tools"] {
            sources(&crates.join(format!("mixdog-{name}")).join("src"), &mut files);
        }
        let tag = regex::Regex::new(r"</?([a-z][a-z0-9]*(?:[-_][a-z0-9]+)+)(?: [a-z_-]+=[^<>]*)?>").unwrap();
        let mut missing = std::collections::BTreeSet::new();
        for file in files.iter().filter(|file| !file.to_string_lossy().contains("test")) {
            let text = std::fs::read_to_string(file).unwrap();
            let code = text.split("#[cfg(test)]\nmod ").next().unwrap_or_default();
            for line in code.lines().filter(|line| !line.trim_start().starts_with("//")) {
                for found in tag.captures_iter(line) {
                    let before = line[..found.get(0).unwrap().start()].chars().next_back();
                    let name = found[1].to_owned();
                    if !before.is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | ':')) && !NAMES.contains(&&*name) && !NOT_TAGS.contains(&&*name) {
                        missing.insert(format!("{name} in {}", file.strip_prefix(crates).unwrap().display()));
                    }
                }
            }
        }
        assert!(missing.is_empty(), "{missing:#?}");
    }
}
