//! A tool card's words in the interface language. The cards' model writes them in English, as the terminal shows them: "Edited 2
//! files, Ran 1 command". Each counted part is worded as Mixdog's app did (transcript-tool-core.ts): by the work it names, alike
//! while it runs and after its end, which the outcome beside it tells. What a file, a command or a program is called, and what a
//! tool said, stays as it is.

use std::borrow::Cow;

use coy_i18n::{Arg, Locale, Strings};
use coy_presentation::steps::Kind;

use crate::strings::{WIRE, elapsed, facts_of, listed};

mod actions;

/// A kind of work that the catalogs have a phrase with a count for: the model's verbs and noun, the phrase, and the phrase for
/// one of it. Korean counts one as well, unless `one` is the same thing said shorter.
struct Counted {
    active: &'static str,
    done: &'static str,
    noun: &'static str,
    many: &'static str,
    one: &'static str,
    korean_counts_one: bool,
}

const fn looked(active: &'static str, done: &'static str, noun: &'static str, many: &'static str, one: &'static str) -> Counted {
    Counted { active, done, noun, many, one, korean_counts_one: true }
}

const fn acted(active: &'static str, done: &'static str, noun: &'static str, many: &'static str, one: &'static str) -> Counted {
    Counted { active, done, noun, many, one, korean_counts_one: false }
}

const COUNTED: [Counted; 24] = [
    looked("Reading", "Read", "file", "Read {{count}} files", "Read file"),
    looked("Searching", "Searched", "pattern", "Search {{count}} patterns", "Search code"),
    looked("Finding", "Found", "glob", "Find files for {{count}} patterns", "Find files"),
    looked("Finding", "Found", "query", "Find {{count}} paths", "Find path"),
    looked("Listing", "Listed", "directory", "List {{count}} directories", "List directory"),
    looked("Mapping", "Mapped", "symbol", "Find {{count}} symbols", "Find symbol"),
    acted("Creating", "Created", "file", "Create {{count}} files", "Create {{count}} files"),
    acted("Editing", "Edited", "file", "Edit {{count}} files", "Edit {{count}} files"),
    acted("Changing", "Changed", "file", "Change {{count}} files", "Change {{count}} files"),
    acted("Deleting", "Deleted", "file", "Delete {{count}} files", "Delete {{count}} files"),
    looked("Researching", "Researched", "query", "Search web {{count}} times", "Search web"),
    looked("Fetching", "Fetched", "URL", "Fetch {{count}} pages", "Fetch page"),
    looked("Fetching", "Fetched", "message", "Fetch {{count}} messages", "Fetch message"),
    looked("Exploring", "Explored", "query", "Explore {{count}} questions", "Explore code"),
    acted("Running", "Ran", "command", "Run {{count}} commands", "Run {{count}} commands"),
    looked("Running", "Ran", "Git command", "Run {{count}} Git commands", "Run Git command"),
    acted("Staging", "Staged", "change", "Stage {{count}} changes", "Stage changes"),
    looked("Browsing", "Browsed", "action", "Browser {{count}} actions", "Browser action"),
    looked("Operating", "Operated", "action", "Computer {{count}} actions", "Computer action"),
    acted("Editing", "Edited", "document action", "Office {{count}} actions", "Office action"),
    acted("Generating", "Generated", "image", "Generate {{count}} media", "Generate media"),
    acted("Generating", "Generated", "video", "Generate {{count}} media", "Generate media"),
    acted("Tidying", "Tidied", "cleanup pass", "Tidy code {{count}} times", "Tidy code"),
    acted("Calling", "Called", "agent", "Call {{count}} agents", "Call agent"),
];

/// The other kinds have a name, and its count behind it when there is more than one.
const NAMED: [(&str, &str, &str, &str); 52] = [
    ("Checking", "Checked", "running task list", "Check running tasks"),
    ("Checking", "Checked", "result", "Check result"),
    ("Stopping", "Stopped", "background task", "Stop background task"),
    ("Finishing", "Finished", "background task", "Background task"),
    ("Checking", "Checked", "memory item", "Memory lookup"),
    ("Writing", "Wrote", "memory item", "Memory saving"),
    ("Deleting", "Deleted", "memory item", "Memory deletion"),
    ("Listing", "Listed", "memory item", "Memory listing"),
    ("Completing", "Completed", "agent", "Agent responses"),
    ("Finishing", "Completed", "agent", "Agent responses"),
    ("Finishing", "Failed", "agent", "Agent failures"),
    ("Finishing", "Cancelled", "agent", "Agent cancellations"),
    ("Cancelling", "Cancelled", "agent", "Agent cancellations"),
    ("Ending", "Ended", "agent", "Ended agents"),
    ("Checking", "Checked", "agent", "Agent status"),
    ("Listing", "Listed", "terminal tab", "Terminal tabs"),
    ("Reading", "Read", "terminal output", "Terminal output"),
    ("Running", "Ran", "terminal command", "Terminal commands"),
    ("Searching", "Searched", "file", "Content search"),
    ("Reading", "Read", "image", "Image viewing"),
    ("Reading", "Read", "resource", "MCP resource reading"),
    ("Reading", "Read", "code map", "Code structure"),
    ("Reading", "Read", "document action", "Document reading"),
    ("Checking", "Checked", "file", "Patch check"),
    ("Asking", "Asked", "user", "Questions"),
    ("Updating", "Updated", "plan", "Step updates"),
    ("Viewing", "Viewed", "plan", "Plan view"),
    ("Checking", "Checked", "working directory", "Project check"),
    ("Selecting", "Selected", "project", "Project selection"),
    ("Listing", "Listed", "project", "Project listing"),
    ("Scanning", "Scanned", "project", "Tidy scan"),
    ("Creating", "Created", "session", "Session creation"),
    ("Checking", "Checked", "session", "Session status"),
    ("Sending to", "Sent to", "session", "Session message"),
    ("Renaming", "Renamed", "session", "Rename session"),
    ("Forking", "Forked", "session", "Fork session"),
    ("Archiving", "Archived", "session", "Archive session"),
    ("Unarchiving", "Unarchived", "session", "Unarchive session"),
    ("Favoriting", "Favorited", "session", "Add to favorites"),
    ("Unfavoriting", "Unfavorited", "session", "Remove from favorites"),
    ("Scheduling", "Scheduled", "compaction", "Compact session"),
    ("Sending", "Sent", "report", "Result delivery"),
    ("Generating", "Generated", "audio clip", "Generate media"),
    ("Cancelling", "Cancelled", "media job", "Media cancellation"),
    ("Checking", "Checked", "media job", "Media status"),
    ("Listing", "Listed", "media catalog", "Media catalog"),
    ("Installing", "Installed", "cleanup engine", "Tidy install"),
    ("Previewing", "Previewed", "cleanup pass", "Tidy preview"),
    ("Checking", "Checked", "cleanup action", "Tidy check"),
    ("Reading", "Read", "cleanup rules", "Tidy rules"),
    ("Reading", "Read", "cleanup results", "Tidy results"),
    ("Showing", "Showed", "artifact", "Visualize"),
];

/// What a tool's calls are called when the kind of work has no words of its own: the call's summary says which it was.
const OF_TOOL: [(&str, &str); 16] = [
    ("call_tool", "Call tool"),
    ("cwd", "Session management"),
    ("github", "GitHub"),
    ("goal", "Goal"),
    ("list_mcp_resource_templates", "MCP template listing"),
    ("list_mcp_resources", "MCP resource listing"),
    ("media", "Media"),
    ("office", "Document work"),
    ("react", "Reaction"),
    ("send_to_phone", "Send to phone"),
    ("session", "Session management"),
    ("setup", "Setup"),
    ("todo", "Step updates"),
    ("ultracode", "Ultracode"),
    ("visualize", "Visualize"),
    ("worktree", "Worktree management"),
];

/// A tool's name as the tables have it: `functions.Read` is `read`, `mcp__a__b-c` is `b_c`.
fn plain(tool: &str) -> String {
    let tool = tool.strip_prefix("functions.").unwrap_or(tool);
    let tool = tool.strip_prefix("mcp__").and_then(|rest| rest.split_once("__")).map_or(tool, |(_, tool)| tool);
    tool.to_lowercase().replace('-', "_")
}

pub fn is_ultracode(tool: &str) -> bool {
    plain(tool) == "ultracode"
}

pub fn sends_to_phone(tool: &str) -> bool {
    plain(tool) == "send_to_phone"
}

/// `noun`, in its singular or its plural.
fn is_noun(word: &str, noun: &str) -> bool {
    let plural = |ending: &str, instead: &str| noun.strip_suffix(ending).and_then(|stem| word.strip_prefix(stem)) == Some(instead);
    word == noun || plural("", "s") || plural("", "es") || plural("y", "ies")
}

/// A name for work, and how often it was done.
fn times(strings: &Strings, label: Cow<'_, str>, count: i64) -> String {
    if count > 1 { strings.t_with("{{label}} ×{{count}}", &[("label", Arg::Str(&label)), ("count", Arg::Int(count))]) } else { label.into_owned() }
}

/// One counted part of a header: `Edited 2 files`, `Failed while editing 2 files`.
fn part<'a>(strings: &Strings, tool: &str, text: &'a str) -> Cow<'a, str> {
    let known = || {
        let digit = text.find(|c: char| c.is_ascii_digit())?;
        let verb = text[..digit].trim_end();
        let verb = verb.strip_prefix("Failed while ").unwrap_or(verb);
        let (count, noun) = text[digit..].split_once(' ')?;
        let count: i64 = count.parse().ok()?;
        let is = |active: &str, done: &str, name: &str| (verb.eq_ignore_ascii_case(active) || verb == done) && is_noun(noun, name);
        if let Some(work) = COUNTED.iter().find(|work| is(work.active, work.done, work.noun)) {
            let one = count == 1 && !(work.korean_counts_one && strings.locale() == Locale::Ko);
            return Some(strings.t_with(if one { work.one } else { work.many }, &[("count", Arg::Int(count))]));
        }
        if let Some((.., name)) = NAMED.iter().find(|(active, done, name, _)| is(active, done, name)) {
            return Some(times(strings, strings.t(name), count));
        }
        // A command whose result was lost has been started, and one that follows an edit verifies it.
        if is_noun(noun, "command") && ["Started", "Verifying", "Verified"].contains(&verb) {
            return Some(strings.t_with("Run {{count}} commands", &[("count", Arg::Int(count))]));
        }
        // `Used 1 Playwright tool`
        if ["Using", "Used"].contains(&verb)
            && let Some(server) = noun.strip_suffix(" tool").or_else(|| noun.strip_suffix(" tools"))
        {
            let name = if server == "MCP" { strings.t("MCP tool use").into_owned() } else { strings.t_with("MCP {{value0}}", &[("value0", Arg::Str(server))]) };
            return Some(times(strings, name.into(), count));
        }
        let (_, name) = OF_TOOL.iter().find(|(name, _)| *name == tool)?;
        Some(times(strings, strings.t(name), if is_noun(noun, "tool") { 1 } else { count }))
    };
    known().map_or(Cow::Borrowed(text), Cow::Owned)
}

/// The header of a card: the work, and whose or of what it is when the words for the work do not say that.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Header {
    pub work: String,
    pub of: Option<String>,
}

impl From<String> for Header {
    fn from(work: String) -> Header {
        Header { work, of: None }
    }
}

/// What the model calls a call that conducts an agent or work beside the turn. Each is a key of the catalogs.
const CONDUCTS: [&str; 12] = [
    "Agent call",
    "Agent reply",
    "Stop agent",
    "List agents",
    "Check agent status",
    "Check agent result",
    "Clean up agents",
    "Merge agent changes",
    "Check running tasks",
    "Check result",
    "Stop background task",
    "Stop command",
];

/// A header that is no count of work.
fn title(strings: &Strings, tool: &str, label: &str) -> Option<Header> {
    let whole = if label == "Described" { "Tool description" } else { CONDUCTS.into_iter().find(|words| *words == label).unwrap_or_default() };
    // The model counts it as a question.
    let whole = if tool == "handoff_user" { "Hand off to user" } else { whole };
    if !whole.is_empty() {
        return Some(strings.t(whole).into_owned().into());
    }
    if let Some(count) = label.strip_suffix(" agent replies").and_then(|count| count.parse().ok()) {
        return Some(strings.t_with("{{count}} agent replies", &[("count", Arg::Int(count))]).into());
    }
    // The tools or skills a call loads are named, not counted.
    if let Some(names) = ["Loading ", "Loaded ", "Failed while loading "].iter().find_map(|verb| label.strip_prefix(verb)) {
        let counted = names.split_once(' ').is_some_and(|(count, _)| count.bytes().all(|b| b.is_ascii_digit()));
        let loaded = if counted { strings.t("Tool loading").into_owned() } else { strings.t_with("Loaded {{name}}", &[("name", Arg::Str(names))]) };
        return Some(loaded.into());
    }
    if let Some(names) = label.strip_prefix("Described ") {
        return Some(Header { work: strings.t("Tool description").into_owned(), of: Some(names.to_owned()) });
    }
    // Work in the background: `Started Shell`, `Shell output`, `Web Search results`. The card shows which it is.
    let begun = ["Started ", "Queued "].iter().any(|verb| label.starts_with(verb)) || [" progress", " status"].iter().any(|end| label.ends_with(end));
    let ended = [" output", " results", " response"].iter().any(|end| label.ends_with(end));
    let counts = label.contains(|c: char| c.is_ascii_digit());
    (!counts && (begun || ended)).then(|| strings.t(if begun { "Background task" } else { "Background task output" }).into_owned().into())
}

/// The header of `tool`'s card.
pub fn header(strings: &Strings, tool: &str, label: &str) -> Header {
    let name = plain(tool);
    // The model knows only that it was a tool.
    let unknown = ["Calling ", "Called ", "Failed while calling "].iter().any(|verb| label.starts_with(verb))
        && label.split(' ').next_back().is_some_and(|noun| is_noun(noun, "tool"));
    if unknown {
        return match OF_TOOL.iter().find(|(known, _)| *known == name) {
            Some((_, words)) => strings.t(words).into_owned().into(),
            None => Header { work: strings.t("Call tool").into_owned(), of: Some(tool.strip_prefix("functions.").unwrap_or(tool).to_owned()) },
        };
    }
    if strings.locale() == Locale::En {
        return label.to_owned().into();
    }
    if let Some(title) = title(strings, &name, label) {
        return title;
    }
    let parts: Vec<_> = label.split(", ").map(|text| part(strings, &name, text)).collect();
    // A list of names is not a list of counted parts.
    if parts.iter().all(|part| matches!(part, Cow::Borrowed(_))) { label.to_owned().into() } else { listed(strings, parts).into() }
}

/// All the work of one kind in a stretch, in the words of its cards: `파일 4개 읽기`.
pub fn kind(strings: &Strings, kind: &Kind) -> String {
    let Kind { deed, calls } = kind;
    let (tool, calls) = (plain(&deed.tool), *calls as i64);
    let named = |name: Cow<'_, str>| times(strings, name, calls);
    match (deed.category.as_str(), OF_TOOL.iter().find(|(known, _)| *known == tool)) {
        // For a pattern, by a name, through a folder: it is all a search.
        ("Search", _) => return strings.t_with("Searched {{count}} times", &[("count", Arg::Int(calls))]),
        // Their cards name what was loaded.
        ("Load" | "Skill", _) => return named(strings.t(if deed.category == "Load" { "Tool loading" } else { "Skill" })),
        ("Other", Some((_, words))) => return named(strings.t(words)),
        ("Other", None) => return named(Cow::Borrowed(deed.tool.strip_prefix("functions.").unwrap_or(&deed.tool))),
        _ => {}
    }
    let label = format!("{} {} {}", deed.done, deed.count, if deed.count == 1 { &deed.noun } else { &deed.nouns });
    if strings.locale() == Locale::En { label } else { part(strings, &tool, &label).into_owned() }
}

fn is_shell(tool: &str) -> bool {
    matches!(tool, "shell" | "bash" | "bash_session" | "shell_command" | "job_wait")
}

/// What an action of `tool` is called.
fn action(strings: &Strings, tool: &str, word: &str) -> Option<String> {
    let word = word.to_lowercase().replace([' ', '-', '.'], "_");
    let own = actions::OF_ONE_TOOL.iter().find(|(of, name, _)| *of == tool && *name == word).map(|(.., key)| key);
    let key = own.or_else(|| actions::ACTIONS.iter().find(|(name, _)| *name == word).map(|(_, key)| key))?;
    Some(strings.t(key).into_owned())
}

/// `a.rs`, `lines 10-29` as `a.rs:10-29`; `None` when the second is no part of a file.
fn window(strings: &Strings, file: &str, lines: &str) -> Option<Vec<String>> {
    if let Some(pages) = lines.strip_prefix("pages ") {
        return Some(vec![file.to_owned(), strings.t_with("Page {{page}}", &[("page", Arg::Str(pages))])]);
    }
    let lines = match (lines.strip_prefix("lines "), lines.strip_prefix("from line "), lines.strip_suffix(" lines")) {
        (Some(range), ..) => range.to_owned(),
        (_, Some(start), _) => format!("{start}+"),
        (.., Some(count)) => format!("1-{count}"),
        _ => return None,
    };
    Some(vec![format!("{file}:{lines}")])
}

/// Whether the summary of `tool` begins with what it did, in words, and not with a file or a command.
pub fn does_several(tool: &str) -> bool {
    matches!(
        plain(tool).as_str(),
        "browser" | "browser_devtools" | "computer" | "visualize" | "office" | "media" | "goal" | "setup" | "todo" | "worktree" | "code_graph"
    )
}

/// What the call was about: the facts of the model's summary of its arguments, without the words that name an argument.
pub fn summary(strings: &Strings, tool: &str, text: &str) -> Vec<String> {
    let tool = plain(tool);
    // A command is one fact, with every dot in it, and so is the name of the work that a task is.
    if text.is_empty() || is_shell(&tool) || tool == "task" {
        return Some(text.to_owned()).filter(|text| !text.is_empty()).into_iter().collect();
    }
    let parts = facts_of(text);
    let own = |part: &str| part.to_owned();
    // The strip over the message field tells the steps. What is left to say is what the agent has noted of one.
    if tool == "todo" {
        return parts
            .into_iter()
            .filter(|part| !part.starts_with("op=") && action(strings, &tool, part).is_none())
            .map(|part| own(part.strip_prefix("note=").unwrap_or(part)))
            .collect();
    }
    if strings.locale() == Locale::En {
        return parts.into_iter().map(own).collect();
    }
    let counted = || (parts.len() == 1).then(|| measure(strings, text)).flatten().map(|count| vec![count]);
    let whole = || counted().unwrap_or_else(|| parts.iter().copied().map(own).collect());
    let words: Vec<String> = match tool.as_str() {
        "read" => match parts[..] {
            [file, lines] => window(strings, file, lines).unwrap_or_else(whole),
            _ => whole(),
        },
        "grep" | "glob" | "find" => match counted() {
            Some(count) => count,
            None => {
                let shown = parts.iter().filter(|part| **part != "path: .");
                shown.map(|part| ["pattern: ", "path: ", "glob "].iter().find_map(|name| part.strip_prefix(name)).unwrap_or(part)).map(own).collect()
            }
        },
        // How many entries it may name is no news.
        "list" | "ls" => counted().unwrap_or_else(|| vec![parts[0].to_owned()]),
        "recall" | "search_memories" => {
            let shown = parts.iter().filter(|part| part.strip_prefix("top ").is_none_or(|count| count.parse::<u32>().is_err()));
            shown.map(|part| measure(strings, part).unwrap_or_else(|| own(part))).collect()
        }
        "list_mcp_resources" | "list_mcp_resource_templates" => {
            vec![text.strip_prefix("server ").map(|name| name.trim_matches('"').to_owned()).unwrap_or_default()]
        }
        "skills_list" => vec![Some(text).filter(|text| *text != "all skills").unwrap_or_default().to_owned()],
        "load_tool" => parts
            .iter()
            .map(|part| ["Loaded: ", "Already active: ", "Missing: ", "Blocked: "].iter().find_map(|state| part.strip_prefix(state)).unwrap_or(part))
            .map(own)
            .collect(),
        // The header says what they did.
        "memory" | "remember" | "save_memory" | "update_memory" | "recall_memory" | "agent" | "bridge" => {
            let (first, rest) = parts.split_first().unwrap_or((&"", &[]));
            let said = *first == "memory" || action(strings, &tool, first).is_some();
            (!said).then_some(first).into_iter().chain(rest).copied().map(own).collect()
        }
        "session" | "cwd" => {
            let (first, rest) = parts.split_first().unwrap_or((&"", &[]));
            let shown = matches!(*first, "list" | "bots" | "read" | "suggest" | "delete" | "cancel").then(|| action(strings, &tool, first)).flatten();
            let known = action(strings, &tool, first).is_some()
                || matches!(*first, "fork" | "favorite" | "archive" | "report" | "compact" | "set-project" | "list-projects" | "set");
            shown.or_else(|| (!known).then(|| own(first))).into_iter().chain(rest.iter().copied().map(own)).collect()
        }
        "tidy" | "terminal" => {
            // The header says what these did, but takes a command in a terminal for a look at it, and `apply` only says that a fix
            // was to be written.
            let words = parts.iter().enumerate().map(|(at, part)| match (at, *part) {
                (0, "run") => action(strings, &tool, part).unwrap_or_default(),
                (0, part) if action(strings, &tool, part).is_some() => String::new(),
                (1.., "apply") => String::new(),
                (_, part) => part.strip_prefix("tab ").map_or_else(|| own(part), |tab| strings.t_with("Tab {{value0}}", &[("value0", Arg::Str(tab))])),
            });
            words.collect()
        }
        _ if does_several(&tool) => deeds(strings, &tool, &parts),
        _ if text == "patch" => Vec::new(),
        _ => whole(),
    };
    words.into_iter().filter(|part| !part.is_empty()).collect()
}

/// The summary of a tool that does several things: which it did, then to what.
fn deeds(strings: &Strings, tool: &str, parts: &[&str]) -> Vec<String> {
    let kind = |word: &str| match word {
        "image" => Some(strings.t("Image").into_owned()),
        "video" => Some(strings.t("Video").into_owned()),
        "audio" => Some(strings.t("Audio").into_owned()),
        _ => None,
    };
    let words = parts.iter().enumerate().map(|(at, part)| {
        // `navigate · example.com (tab 3)`
        let (part, tab) = part.strip_suffix(')').and_then(|part| part.rsplit_once("(tab ")).map_or((*part, None), |(part, tab)| (part.trim_end(), Some(tab)));
        let shown = match at {
            // The header says these already.
            0 if tool == "media" && matches!(part, "generate" | "list" | "status" | "cancel") => String::new(),
            // `cookies clear`: a thing, and what was done to it.
            0 => action(strings, tool, part)
                .unwrap_or_else(|| part.split(' ').map(|word| action(strings, tool, word).unwrap_or_else(|| word.to_owned())).collect::<Vec<_>>().join(" ")),
            1 if tool == "computer" => action(strings, tool, part).unwrap_or_else(|| part.to_owned()),
            1 if tool == "media" => kind(part).unwrap_or_else(|| part.to_owned()),
            _ => part.to_owned(),
        };
        match tab {
            Some(tab) => format!("{shown} ({})", strings.t_with("Tab {{value0}}", &[("value0", Arg::Str(tab))])),
            None => shown,
        }
    });
    words.collect()
}

/// What a result was counted in, by the model's noun, and the catalog's phrase for it.
const RESULTS: [(&str, &str); 24] = [
    ("line", "{{count}} lines"),
    ("match", "{{count}} matches"),
    ("entry", "{{count}} entries"),
    ("file", "{{count}} files"),
    ("result", "{{count}} results"),
    ("item", "{{count}} items"),
    ("symbol", "{{count}} symbols"),
    ("candidate", "{{count}} candidates"),
    ("skill", "{{count}} skills"),
    ("memory", "{{count}} memories"),
    ("message", "{{count}} messages"),
    ("agent", "{{count}} agents"),
    ("task", "{{count}} tasks"),
    ("reference", "{{count}} references"),
    ("definition", "{{count}} definitions"),
    ("caller", "{{count}} callers"),
    ("callee", "{{count}} callees"),
    ("image", "{{count}} images"),
    ("pattern", "{{count}} patterns"),
    ("glob", "{{count}} patterns"),
    ("query", "{{count}} queries"),
    ("url", "{{count}} URLs"),
    ("directory", "{{count}} paths"),
    ("tool", "{{count}} tools"),
];

/// `1h 2m 3s` in the interface language.
fn time(strings: &Strings, text: &str) -> Option<String> {
    let mut seconds = 0;
    for part in text.split(' ') {
        let (count, unit) = part.split_at_checked(part.len().checked_sub(1)?)?;
        seconds += count.parse::<u64>().ok()? * [("s", 1), ("m", 60), ("h", 3_600), ("d", 86_400)].iter().find(|(name, _)| *name == unit)?.1;
    }
    Some(elapsed(strings, seconds * 1_000)).filter(|text| !text.is_empty())
}

fn exit(strings: &Strings, text: &str) -> Option<String> {
    let code = text.strip_prefix("Exit ").filter(|code| code.parse::<i64>().is_ok())?;
    Some(strings.t_with("Exit {{code}}", &[("code", Arg::Str(code))]))
}

/// `Exit 2`, `12 lines`, `+3 lines`: a part of an outcome in the model's own words; `None` for anything else.
fn measure(strings: &Strings, text: &str) -> Option<String> {
    if let Some(shown) = exit(strings, text).or_else(|| time(strings, text)) {
        return Some(shown);
    }
    match text {
        "Image" | "No agents or tasks" | "Answered in chat" => return Some(strings.t(text).into_owned()),
        "(No Output)" | "No output" => return Some(strings.t("No output").into_owned()),
        "No results" | "No Results" => return Some(strings.t("No results").into_owned()),
        "Ok" => return Some(strings.t("Completed").into_owned()),
        "Job running" => return Some(strings.t("Running").into_owned()),
        "Job done" => return Some(strings.t("Completed").into_owned()),
        "Job failed" => return Some(strings.t("Failed").into_owned()),
        "Job cancelled" => return Some(strings.t("Cancelled").into_owned()),
        _ => {}
    }
    if let Some((matches, files)) = text.split_once(" in ") {
        let (matches, files) = (measure(strings, matches)?, measure(strings, files)?);
        return Some(strings.t_with("{{matches}} in {{files}}", &[("matches", Arg::Str(&matches)), ("files", Arg::Str(&files))]));
    }
    // `+3 lines`
    if let Some(sign @ ('+' | '-')) = text.chars().next() {
        let lines = &text[1..];
        return lines.starts_with(|c: char| c.is_ascii_digit()).then(|| measure(strings, lines)).flatten().map(|lines| format!("{sign}{lines}"));
    }
    if let Some(reply) = text.strip_prefix("Answered in chat: ") {
        return Some(format!("{}: {reply}", strings.t("Answered in chat")));
    }
    if let Some(count) = ["background tasks: ", "Background tasks: "].iter().find_map(|name| text.strip_prefix(name)) {
        return Some(strings.t_with("Background tasks: {{count}}", &[("count", Arg::Int(count.parse().ok()?))]));
    }
    // `Shell task completed (exit 0): npm test`
    if let Some((status, rest)) = text.strip_prefix("Shell task ").and_then(|rest| rest.split_once(" (exit ")) {
        let (code, command) = rest.split_once(')')?;
        let status = match status {
            "completed" => "Completed",
            "was cancelled" => "Cancelled",
            _ => "Failed",
        };
        return Some(strings.t_with("Shell task {{status}} (exit {{code}})", &[("status", Arg::Str(&strings.t(status))), ("code", Arg::Str(code))]) + command);
    }
    let (count, noun) = text.split_once(' ')?;
    let count = count.parse().ok()?;
    let (_, phrase) = RESULTS.iter().find(|(name, _)| is_noun(&noun.to_lowercase(), name))?;
    Some(strings.t_with(phrase, &[("count", Arg::Int(count))]))
}

/// `Updated 2 Files`, `Moved a.rs → b.rs`: what a tool did, which the model says in its own words for these tools alone.
fn done(strings: &Strings, tool: &str, text: &str) -> Option<String> {
    let (verb, what) = text.split_once(' ')?;
    let named = |key: &str, name: &str| Some(strings.t_with(key, &[(name, Arg::Str(what))]));
    match (tool, verb) {
        // The header says what was done to the files.
        ("apply_patch", "Updated" | "Created" | "Deleted" | "Checked") => Some(measure(strings, what).unwrap_or_else(|| what.to_owned())),
        ("edit", "Deleted") => named("Delete {{name}}", "name"),
        ("edit", "Moved") => named("Move {{item}}", "item"),
        ("skill" | "skill_view", "Loaded") => named("Loaded {{name}}", "name"),
        ("skill_execute" | "use_skill", "Used") => named("Used {{name}}", "name"),
        _ => None,
    }
}

/// How a call stands, in the words the model begins an outcome with, and the catalog's.
const STATES: [(&str, &str); 14] = [
    ("Finished", "Finished"),
    ("Completed", "Completed"),
    ("Pending", "Pending"),
    ("Failed", "Failed"),
    ("Interrupted", "Interrupted"),
    ("Cancelled", "Cancelled"),
    ("Denied", "Denied"),
    ("Running", "Running"),
    ("Queued", "Queued"),
    ("Exited", "Ended with an error"),
    ("Timeout", "Timed out"),
    ("Timed out", "Timed out"),
    ("Stale", "Stale"),
    ("No answer", "No answer"),
];

/// Why `send_to_phone` had no phone to send to: how the core begins to tell the agent, and what that means for the person.
const NO_PHONE: [(&str, &str); 3] = [
    ("No phone is paired with this computer", "No phone is paired. Connect one in the settings, under Phone."),
    ("Coy cannot read its list of paired phones", "The list of phones cannot be read. See the settings, under Phone."),
    ("Several phones are paired: ", "Several phones are paired. Tell the agent which one."),
];

/// Why work stopped, when the model shortened it, or a whole sentence that the catalogs have.
fn cause(strings: &Strings, text: &str) -> Option<String> {
    if let Some((_, words)) = NO_PHONE.iter().find(|(start, _)| text.starts_with(start)) {
        return Some(strings.t(words).into_owned());
    }
    for (start, phrase) in [("No first response ", "No first response ({{duration}})"), ("No progress ", "No progress ({{duration}})")] {
        if let Some(took) = text.strip_prefix(start) {
            return Some(strings.t_with(phrase, &[("duration", Arg::Str(&time(strings, took).unwrap_or_else(|| took.to_owned())))]));
        }
    }
    // The catalogs have a sentence with its full stop or without it, and the core may say first which call it was.
    let known = |sentence: &str| {
        let bare = sentence.trim_end_matches('.');
        let keys = [bare.to_owned(), format!("{bare}.")].into_iter().filter(|key| key.contains(' '));
        keys.map(|key| (strings.t(&key).into_owned(), key)).find(|(shown, key)| shown != key).map(|(shown, _)| shown)
    };
    known(text).or_else(|| known(text.rsplit_once(": ")?.1))
}

/// Whether the person has said no to a call, by what the core tells the agent then (`not_approved` in policy/pipeline.rs).
fn was_denied(text: &str) -> bool {
    text.strip_prefix("tool \"").and_then(|rest| rest.split_once("\" was not approved: ")).is_some_and(|(_, why)| why.starts_with("denied by user"))
}

/// What became of a step that the person was to do, by how the core begins to tell the agent (`takeover_outcome` in handoff.rs).
const HANDED: [(&str, &str); 6] = [
    ("User pressed Done", "Done"),
    ("User chose a saved login", "Done"),
    ("entered", "Done"),
    ("user_skipped", "Skipped"),
    ("expired", "Expired"),
    ("blocked", "Unavailable"),
];

/// A card's outcome by its facts: the state or the measure that the model begins it with. What a tool said stays as it is.
pub fn outcome(strings: &Strings, tool: &str, text: &str) -> Vec<String> {
    // A command and another program's tool may print what the model would say: only what stands around their output is the model's.
    let printed = is_shell(&plain(tool)) || tool.starts_with("mcp__");
    let name = plain(tool);
    if name == "handoff_user"
        && let Some((_, word)) = HANDED.iter().find(|(start, _)| text.starts_with(start))
    {
        return vec![strings.t(word).into_owned()];
    }
    let parts: Vec<&str> = text.split(WIRE).collect();
    if parts.last().is_some_and(|part| was_denied(part)) {
        return vec![strings.t("Denied").into_owned()];
    }
    let stopped = STATES.iter().any(|(word, _)| *word == parts[0]);
    let worded = |at: usize, part: &str| {
        if let Some((_, key)) = STATES.iter().find(|(word, _)| *word == part) {
            return Some(strings.t(key).into_owned());
        }
        let known = if printed && part != "(No Output)" {
            exit(strings, part).or_else(|| time(strings, part))
        } else {
            done(strings, &name, part).or_else(|| measure(strings, part))
        };
        let listed = || {
            (!printed && part.contains(", "))
                .then(|| part.split(", ").map(|part| measure(strings, part)).collect::<Option<Vec<_>>>())
                .flatten()
                .map(|all| all.join(", "))
        };
        let caused = || (at > 0 && stopped).then(|| cause(strings, part)).flatten();
        known.or_else(listed).or_else(caused)
    };
    let mut shown: Vec<String> = Vec::new();
    let mut printing = false;
    for (at, part) in parts.into_iter().enumerate().filter(|(_, part)| !part.starts_with("task_id: ")) {
        let words = worded(at, part);
        match shown.last_mut() {
            // Two parts that a program printed are one line of its own, as it wrote it.
            Some(line) if printing && words.is_none() => line.extend([WIRE, part]),
            // In English the model's words are already those of the interface.
            _ => shown.push(words.clone().filter(|_| strings.locale() != Locale::En).unwrap_or_else(|| part.to_owned())),
        }
        printing = printed && words.is_none();
    }
    shown
}

#[allow(clippy::disallowed_methods, reason = "a test may wait")]
#[cfg(test)]
mod tests {
    use std::path::Path;

    use coy_i18n::{Locale, Strings};
    use coy_presentation::{Row, ToolCard};
    use mixdog_view_model::results::summary::tool_result_ui_keys;
    use mixdog_view_model::tool_work_units::{CATEGORY_ORDER, category_copy};
    use serde_json::{Value, json};

    use super::*;

    #[test]
    fn every_phrase_is_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        let work = COUNTED.iter().flat_map(|work| [work.many, work.one]).chain(NAMED.iter().map(|named| named.3)).chain(OF_TOOL.iter().map(|tool| tool.1));
        let said = RESULTS.iter().map(|result| result.1).chain(STATES.iter().map(|state| state.1));
        let done = actions::ACTIONS.iter().map(|action| action.1).chain(actions::OF_ONE_TOOL.iter().map(|action| action.2));
        for phrase in work.chain(said).chain(done).filter(|phrase| !["GitHub", "Dreamina"].contains(phrase)) {
            assert_ne!(ko.t(phrase), phrase);
        }
    }

    /// The card of a call, as a session's feed has it.
    fn card(tool: &str, input: &Value, run: Value) -> ToolCard {
        let row = Row::read(&json!({ "type": "toolCall", "id": "c", "name": tool, "input": input, "run": run })).expect("a row");
        let Row::ToolCall { card, .. } = row else { panic!("a tool card") };
        *card
    }

    /// The facts of a line, as they stand apart on the screen.
    fn apart(facts: Vec<String>) -> String {
        facts.join(" | ")
    }

    fn header(strings: &Strings, tool: &str, label: &str) -> String {
        let Header { work, of } = super::header(strings, tool, label);
        apart([Some(work), of].into_iter().flatten().collect())
    }

    /// What a card shows in one line.
    fn words(strings: &Strings, tool: &str, card: &ToolCard) -> [String; 3] {
        let said = Some(card.header_failure_text.as_str()).filter(|text| !text.is_empty()).unwrap_or(&card.detail_line);
        [header(strings, tool, &card.label_text), apart(summary(strings, tool, &card.summary_text)), apart(outcome(strings, tool, said))]
    }

    /// The words that are neither Korean nor a name.
    fn english(text: &str) -> Vec<&str> {
        const NAMES: [&str; 11] = ["MCP", "Git", "GitHub", "HTTP", "URL", "AI", "PR", "Hugging", "Face", "Dreamina", "Playwright"];
        text.split(|c: char| !c.is_ascii_alphabetic()).filter(|word| !word.is_empty() && !NAMES.contains(word)).collect()
    }

    /// The tools that the core's sources define, with the actions of each.
    fn offered() -> Vec<(String, Vec<String>)> {
        let sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../core/crates/mixdog-tools/src");
        let folders = std::fs::read_dir(sources).unwrap().map(|entry| entry.unwrap().path());
        let files = folders.flat_map(|folder| ["defs", "specs"].map(|name| folder.join(name))).filter_map(|folder| std::fs::read_dir(folder).ok()).flatten();
        let read = |file: std::path::PathBuf| {
            let tool: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
            let name = tool["name"].as_str()?.to_owned();
            let several = ["action", "op", "mode"].into_iter().find_map(|field| tool["inputSchema"]["properties"][field]["enum"].as_array().cloned());
            Some((name, several.unwrap_or_default().iter().filter_map(|word| word.as_str().map(str::to_owned)).collect()))
        };
        let defined = files.map(|entry| entry.unwrap().path()).filter(|file| file.extension().is_some_and(|end| end == "json")).filter_map(read);
        // These are defined in code, or come from the servers of others.
        let more =
            ["web_search", "web_fetch", "view_image", "read_mcp_resource", "list_mcp_resources", "list_mcp_resource_templates", "mcp__playwright__누르기"];
        defined.chain(more.map(|name| (name.to_owned(), Vec::new()))).collect()
    }

    /// Every tool that the core offers, with every action, while it runs, after its end and when it fails: a tool or an action
    /// without words here shows up as the model's English, or as its own name.
    #[test]
    fn every_tool_the_core_offers_has_words() {
        let ko = Strings::new(Locale::Ko);
        let tools = offered();
        assert!(tools.len() > 25 && tools.iter().any(|(name, actions)| name == "setup" && actions.len() > 80), "{} tools found", tools.len());
        let mut left = Vec::new();
        for (tool, actions) in &tools {
            let actions: Vec<Option<&String>> = if actions.is_empty() { vec![None] } else { actions.iter().map(Some).collect() };
            for action in actions {
                let named = json!({ "path": "가", "pattern": "나", "query": "다", "url": "라", "command": "마", "title": "바", "names": ["사"], "skill": "사", "server": "아", "tab": 2, "limit": 5 });
                // An edit always names its file.
                let bare = if tool == "edit" { named.clone() } else { json!({}) };
                for mut input in [bare, named] {
                    if let Some(action) = action {
                        (input["action"], input["op"], input["mode"]) = (json!(action), json!(action), json!(action));
                    }
                    let runs = [
                        json!({ "startedAt": 1_000, "completedCount": 0 }),
                        json!({ "startedAt": 1_000, "completedAt": 66_000, "result": "가나다" }),
                        json!({ "startedAt": 1_000, "completedAt": 6_000, "result": "Error: 가나다", "isError": true }),
                        json!({ "completedAt": 6_000, "result": "" }),
                    ];
                    for run in runs {
                        let card = card(tool, &input, run);
                        if card.job.as_ref().is_some_and(|job| job.agent.is_some()) {
                            continue;
                        }
                        let shown = words(&ko, tool, &card);
                        // The same work in the line of a stretch, once and several times.
                        let line = card.deeds.iter().flat_map(|deed| {
                            [1, 2].map(|calls| {
                                let mut deed = deed.clone();
                                deed.count = calls;
                                kind(&ko, &Kind { deed, calls })
                            })
                        });
                        let line: Vec<String> = line.collect();
                        if shown.iter().chain(&line).any(|text| !english(text).is_empty()) {
                            left.push(format!(
                                "{tool} {action:?}: {shown:?} {line:?} from {:?} / {:?} / {:?}",
                                card.label_text, card.summary_text, card.detail_line
                            ));
                        }
                    }
                }
            }
        }
        left.dedup();
        assert!(left.is_empty(), "{} cards still speak English:\n{}", left.len(), left.join("\n"));
    }

    #[test]
    fn a_call_without_a_phone_tells_the_person_what_to_do() {
        let core = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../core/crates/mixdog-tools/src/orch/send_to_phone.rs")).unwrap();
        let ko = Strings::new(Locale::Ko);
        for (start, key) in NO_PHONE {
            assert!(core.contains(&format!("\"{start}")), "the core no longer says {start:?}");
            // The core's whole sentence is longer than the model lets a card's line be.
            let run = json!({ "startedAt": 1_000, "completedAt": 6_000, "result": format!("Error: {start}{}", "x".repeat(200)), "isError": true });
            let card = card("send_to_phone", &json!({ "paths": ["out/app.apk"] }), run);
            let [header, summary, outcome] = words(&ko, "send_to_phone", &card);
            assert_eq!((header.as_str(), summary.as_str()), ("휴대폰으로 보내기", "app.apk"));
            assert_eq!(outcome, format!("실패 | {}", ko.t(key)));
        }
        assert_eq!(crate::strings::tests::untranslated(NO_PHONE.map(|(_, key)| key)), [""; 0]);
    }

    /// The model's own lists: the kinds of work it counts, and what it says of a result.
    #[test]
    fn the_models_lists_have_words() {
        let ko = Strings::new(Locale::Ko);
        for category in CATEGORY_ORDER {
            let copy = category_copy(category);
            let tool = match category {
                "Office" | "Media" | "Setup" => category,
                _ => "",
            };
            for label in [format!("{} 1 {}", copy.active, copy.noun), format!("{} 1 {}", copy.done, copy.noun)] {
                let shown = header(&ko, tool, &label);
                assert_eq!(english(&shown), [""; 0], "{category}: {shown}");
            }
        }
        for key in tool_result_ui_keys() {
            let said = key.replace("{{count}}", "3").replace("{{code}}", "2").replace("{{name}}", "가").replace("{{status}}", "completed");
            let tool = if said.starts_with("Loaded") { "skill" } else { "skill_execute" };
            let shown = apart(outcome(&ko, tool, &said));
            assert_eq!(english(&shown), [""; 0], "{said}: {shown}");
        }
    }

    #[test]
    fn a_header_names_the_work_in_the_interface_language() {
        let ko = Strings::new(Locale::Ko);
        assert_eq!(header(&ko, "edit", "Edited 1 file"), "파일 1개 편집");
        assert_eq!(header(&ko, "edit", "Editing 12 files"), "파일 12개 편집");
        assert_eq!(header(&ko, "edit", "Failed while editing 1 file"), "파일 1개 편집");
        assert_eq!(header(&ko, "", "Read 6 files, Listed 2 directories, Ran 1 Git command"), "파일 6개 읽기, 폴더 목록 2회 조회, Git 명령어 1회 실행");
        assert_eq!(header(&ko, "ask_user", "Asked 1 user"), "질문");
        assert_eq!(header(&ko, "mcp__a__b", "Used 3 MCP tools"), "MCP 도구 사용 3회");
        assert_eq!(header(&ko, "mcp__playwright__click", "Used 1 Playwright tool"), "MCP Playwright");
        assert_eq!(header(&ko, "agent", "Called 1 agent"), "에이전트 호출");
        assert_eq!(header(&ko, "agent", "Stop agent"), "에이전트 중단");
        assert_eq!(header(&ko, "agent", "3 agent replies"), "에이전트 응답 3개");
        assert_eq!(header(&ko, "Skill", "Loaded pdf, docx"), "pdf, docx 불러옴");
        assert_eq!(header(&ko, "shell", "Started Shell"), "백그라운드 작업");
        assert_eq!(header(&ko, "handoff_user", "Asked 1 user"), "사용자에게 넘기기");
        let outcomes = [("User pressed Done; page now at https://a.test/", "완료"), ("user_skipped", "건너뜀"), ("expired", "만료됨"), ("Failed", "실패")];
        for (told, shown) in outcomes {
            assert_eq!(outcome(&ko, "handoff_user", told), [shown]);
        }
        assert_eq!(outcome(&Strings::new(Locale::En), "handoff_user", "user_skipped"), ["Skipped"]);
        let denied = "tool \"browser\" was not approved: denied by user. Do not retry it";
        for told in [denied.to_owned(), format!("Failed{WIRE}{denied}")] {
            assert_eq!(outcome(&ko, "browser", &told), ["거절됨"]);
        }
        assert_eq!(header(&ko, "task", "Check result"), "결과 확인");
        for strings in [&ko, &Strings::new(Locale::En)] {
            assert_eq!(summary(strings, "task", "npm test \u{b7} a"), ["npm test \u{b7} a"], "a command is a command");
        }
        let ja = Strings::new(Locale::Ja);
        assert!(header(&ja, "", "Read 1 file, Ran 2 commands").contains('、'));
    }

    #[test]
    fn a_tool_that_nobody_knows_is_called_by_its_name() {
        let (en, ko) = (Strings::new(Locale::En), Strings::new(Locale::Ko));
        assert_eq!(header(&en, "deploy_site", "Called 1 tool"), "Call tool | deploy_site");
        assert_eq!(header(&ko, "functions.deploy_site", "Calling 2 tools"), "도구 호출 | deploy_site");
        assert_eq!(header(&en, "todo", "Called 3 tools"), "Step updates");
    }

    #[test]
    fn what_is_not_known_stays_as_it_is() {
        let ko = Strings::new(Locale::Ko);
        for text in ["Opened 2 tabs", "", "3"] {
            assert_eq!(header(&ko, "strange", text), text);
        }
        assert_eq!(header(&ko, "edit", "Edited 1 file, Opened 2 tabs"), "파일 1개 편집, Opened 2 tabs");
        assert_eq!(header(&Strings::new(Locale::En), "edit", "Edited 1 file"), "Edited 1 file");
    }

    #[test]
    fn a_summary_says_what_was_done_to_what() {
        let ko = Strings::new(Locale::Ko);
        let said = |tool: &str, text: &str| apart(summary(&ko, tool, text));
        assert_eq!(
            said("todo", "op=advance \u{b7} note=시험 14개가 모두 통과합니다."),
            said("read", "시험 14개가 모두 통과합니다."),
            "the steps have their strip"
        );
        assert!(summary(&Strings::new(Locale::En), "todo", "op=set").is_empty() && summary(&ko, "todo", "set").is_empty());
        assert_eq!(said("read", "a.rs \u{b7} lines 10-29"), "a.rs:10-29");
        assert_eq!(said("read", "a.pdf \u{b7} pages 1-3"), "a.pdf | 1-3페이지");
        assert_eq!(said("grep", "pattern: \"fn main\" \u{b7} path: src \u{b7} glob *.rs"), "\"fn main\" | src | *.rs");
        assert_eq!(said("browser", "navigate \u{b7} https://coy.dev (tab 2)"), "이동 | https://coy.dev (탭 2)");
        assert_eq!(said("browser_devtools", "cookies clear"), "쿠키 지우기");
        assert_eq!(said("computer", "window \u{b7} minimize"), "창 | 최소화");
        assert_eq!((said("terminal", "run \u{b7} tab 2"), said("terminal", "read \u{b7} tab 2")), ("실행 | 탭 2".into(), "탭 2".into()));
        assert_eq!((said("media", "status \u{b7} job-1"), said("media", "generate \u{b7} image")), ("job-1".into(), "이미지".into()));
        assert_eq!(said("setup", "set_agent_route \u{b7} worker"), "에이전트 라우트 설정 | worker");
        assert_eq!(said("memory", "add \u{b7} the person likes tea"), "the person likes tea");
        assert_eq!(said("shell", "list \u{b7} path: a"), "list \u{b7} path: a", "a command is a command");
        // A pattern has whatever is looked for in it, and another program's tool sums up its call as those of Coy do.
        assert_eq!(said("grep", "pattern: \"가 \u{b7} 나\" \u{b7} path: src"), "\"가 \u{b7} 나\" | src");
        assert_eq!(said("mcp__srv__do", "do \u{b7} \"tea\""), "do | \"tea\"");
        assert_eq!(summary(&Strings::new(Locale::En), "read", "a.rs \u{b7} lines 10-29"), ["a.rs", "lines 10-29"]);
        assert_eq!(summary(&Strings::new(Locale::En), "shell", "echo a \u{b7} b"), ["echo a \u{b7} b"]);
    }

    #[test]
    fn an_outcome_keeps_what_the_tool_said() {
        let ko = Strings::new(Locale::Ko);
        let said = |tool: &str, text: &str| apart(outcome(&ko, tool, text));
        assert_eq!(said("shell", "Interrupted"), "중단됨");
        assert_eq!(
            ["2 lines", "1 match", "3 matches", "1 entry", "12 matches in 3 files", "Exit 3"].map(|text| said("grep", text)),
            ["2줄", "1건 일치", "3건 일치", "항목 1개", "파일 3개에서 12건 일치", "종료 3"]
        );
        assert_eq!(said("shell", "Exit 0 \u{b7} 1m 5s"), "종료 0 | 1분 05초");
        assert_eq!(said("read", "7 lines, 1 image"), "7줄, 1장");
        assert_eq!(said("apply_patch", "Updated a.rs \u{b7} +3 lines \u{b7} -1 line"), "a.rs | +3줄 | -1줄");
        assert_eq!(said("edit", "Moved a.rs → b.rs"), "a.rs → b.rs 이동");
        assert_eq!(said("shell", "Failed \u{b7} Done \u{b7} no"), "실패 | Done \u{b7} no", "a program's own line");
        assert_eq!(said("shell", "Running \u{b7} task_id: task-1 \u{b7} 3s"), "실행 중 | 3초");
        assert_eq!(said("web_search", "Timeout \u{b7} No first response 30s"), "시간 초과 | 첫 응답 없음 (30초)");
        assert_eq!(said("web_fetch", "Failed \u{b7} Fetch failed: Could not reach the provider."), "실패 | 프로바이더에 연결할 수 없습니다");
        for text in ["Done", "Exit now", "12 monkeys", "3 files", "Updated the settings"] {
            assert_eq!(said("shell", text), text, "a program's own words");
            assert_eq!(said("mcp__a__b", text), text);
        }
        assert_eq!(said("memory", "Updated the settings"), "Updated the settings");
        let en = |tool: &str, text: &str| apart(outcome(&Strings::new(Locale::En), tool, text));
        assert_eq!(en("shell", "Exit 0 \u{b7} 1m 5s"), "Exit 0 | 1m 5s", "in English as the model words it");
        assert_eq!(en("shell", "Failed \u{b7} Done \u{b7} no"), "Failed | Done \u{b7} no");
    }
}
