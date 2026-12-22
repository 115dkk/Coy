//! A tool card's words in the interface language. The cards' model writes them in English, as the terminal shows them: "Edited 2
//! files, Ran 1 command". Each counted part is worded as Mixdog's app did (transcript-tool-core.ts): by the work it names, alike
//! while it runs and after its end, which the outcome beside it tells. What is not known here stays as the model wrote it.

use std::borrow::Cow;

use coy_i18n::{Arg, Locale, Strings};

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

const COUNTED: [Counted; 27] = [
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
    acted("Checking", "Checked", "task", "Check {{count}} tasks", "Check task"),
    acted("Waiting for", "Waited for", "task", "Wait for {{count}} tasks", "Wait for task"),
    acted("Cancelling", "Cancelled", "task", "Cancel {{count}} tasks", "Cancel task"),
];

/// The other kinds have a name, and its count behind it when there is more than one.
const NAMED: [(&str, &str, &str, &str); 24] = [
    ("Listing", "Listed", "task", "List tasks"),
    ("Checking", "Checked", "memory item", "Memory lookup"),
    ("Writing", "Wrote", "memory item", "Memory saving"),
    ("Deleting", "Deleted", "memory item", "Memory deletion"),
    ("Listing", "Listed", "memory item", "Memory listing"),
    ("Completing", "Completed", "agent", "Agent responses"),
    ("Checking", "Checked", "agent", "Agent status"),
    ("Listing", "Listed", "terminal tab", "Terminal tabs"),
    ("Reading", "Read", "terminal output", "Terminal output"),
    ("Running", "Ran", "terminal command", "Terminal commands"),
    ("Reading", "Read", "image", "Image viewing"),
    ("Reading", "Read", "code map", "Code structure"),
    ("Reading", "Read", "document action", "Document reading"),
    ("Asking", "Asked", "user", "Questions"),
    ("Updating", "Updated", "plan", "Plan updates"),
    ("Viewing", "Viewed", "plan", "Plan view"),
    ("Checking", "Checked", "working directory", "Project check"),
    ("Selecting", "Selected", "project", "Project selection"),
    ("Listing", "Listed", "project", "Project listing"),
    ("Creating", "Created", "session", "Session creation"),
    ("Checking", "Checked", "session", "Session status"),
    ("Sending to", "Sent to", "session", "Session message"),
    ("Using", "Used", "MCP tool", "MCP tool use"),
    ("Showing", "Showed", "artifact", "Visualize"),
];

/// `noun`, in its singular or its plural.
fn is_noun(word: &str, noun: &str) -> bool {
    let plural = |ending: &str, instead: &str| noun.strip_suffix(ending).and_then(|stem| word.strip_prefix(stem)) == Some(instead);
    word == noun || plural("", "s") || plural("", "es") || plural("y", "ies")
}

/// One counted part of a header: `Edited 2 files`, `Failed while editing 2 files`.
fn part<'a>(strings: &Strings, text: &'a str) -> Cow<'a, str> {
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
        let name = strings.t(NAMED.iter().find(|(active, done, name, _)| is(active, done, name))?.3);
        Some(if count > 1 { strings.t_with("{{label}} ×{{count}}", &[("label", Arg::Str(&name)), ("count", Arg::Int(count))]) } else { name.into_owned() })
    };
    known().map_or(Cow::Borrowed(text), Cow::Owned)
}

/// A card's header.
pub fn header(strings: &Strings, label: &str) -> String {
    if strings.locale() == Locale::En {
        return label.to_owned();
    }
    let separator = if matches!(strings.locale(), Locale::Ja | Locale::ZhCn | Locale::ZhTw) { "、" } else { ", " };
    let parts: Vec<_> = label.split(", ").map(|text| part(strings, text)).collect();
    // A list of names is not a list of counted parts.
    if parts.iter().all(|part| matches!(part, Cow::Borrowed(_))) { label.to_owned() } else { parts.join(separator) }
}

/// What a result was counted in, by the model's noun, and the catalog's phrase for it.
const RESULTS: [(&str, &str); 7] = [
    ("line", "{{count}} lines"),
    ("match", "{{count}} matches"),
    ("entry", "{{count}} entries"),
    ("file", "{{count}} files"),
    ("result", "{{count}} results"),
    ("item", "{{count}} items"),
    ("symbol", "{{count}} symbols"),
];

/// `Exit 2`, `12 lines`; `None` for anything else.
fn measure(strings: &Strings, text: &str) -> Option<String> {
    if let Some(code) = text.strip_prefix("Exit ").filter(|code| code.parse::<i64>().is_ok()) {
        return Some(strings.t_with("Exit {{code}}", &[("code", Arg::Str(code))]));
    }
    let (count, noun) = text.split_once(' ')?;
    let count = count.parse().ok()?;
    let (_, phrase) = RESULTS.iter().find(|(name, _)| is_noun(noun, name))?;
    Some(strings.t_with(phrase, &[("count", Arg::Int(count))]))
}

/// A card's outcome: the state or the measure that the model begins it with. What follows a state is what the tool said, and
/// stays as it is.
pub fn outcome(strings: &Strings, text: &str) -> String {
    if strings.locale() == Locale::En {
        return text.to_owned();
    }
    let (first, rest) = text.split_once(" \u{b7} ").map_or((text, None), |(first, rest)| (first, Some(rest)));
    if let Some(first) = measure(strings, first) {
        let rest = rest.into_iter().flat_map(|rest| rest.split(" \u{b7} ")).map(|part| measure(strings, part).unwrap_or_else(|| part.to_owned()));
        return std::iter::once(first).chain(rest).collect::<Vec<_>>().join(" \u{b7} ");
    }
    if !matches!(first, "Finished" | "Failed" | "Interrupted" | "Cancelled" | "Denied" | "Running" | "Exited") {
        return text.to_owned();
    }
    let state = strings.t(first);
    rest.map_or_else(|| state.clone().into_owned(), |rest| format!("{state} \u{b7} {rest}"))
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};

    use super::{COUNTED, NAMED, RESULTS, header, outcome};

    #[test]
    fn every_phrase_is_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        let phrases = COUNTED.iter().flat_map(|work| [work.many, work.one]).chain(NAMED.iter().map(|named| named.3)).chain(RESULTS.iter().map(|r| r.1));
        for phrase in phrases {
            assert_ne!(ko.t(phrase), phrase);
        }
    }

    #[test]
    fn a_header_names_the_work_in_the_interface_language() {
        let ko = Strings::new(Locale::Ko);
        assert_eq!(header(&ko, "Edited 1 file"), "파일 1개 편집");
        assert_eq!(header(&ko, "Editing 12 files"), "파일 12개 편집");
        assert_eq!(header(&ko, "Failed while editing 1 file"), "파일 1개 편집");
        assert_eq!(header(&ko, "Read 6 files, Listed 2 directories, Ran 1 Git command"), "파일 6개 읽기, 폴더 목록 2회 조회, Git 커맨드 1회 실행");
        assert_eq!(header(&ko, "Asked 1 user"), "질문");
        assert_eq!(header(&ko, "Used 3 MCP tools"), "MCP 도구 사용 3회");
        assert_eq!(header(&ko, "Called 1 agent"), "에이전트 호출");
        let ja = Strings::new(Locale::Ja);
        assert!(header(&ja, "Read 1 file, Ran 2 commands").contains('、'));
    }

    #[test]
    fn what_is_not_known_stays_as_it_is() {
        let ko = Strings::new(Locale::Ko);
        for text in ["Loaded read, edit", "Spawn Worker (t1)", "Opened 2 tabs", "Read task", "", "3"] {
            assert_eq!(header(&ko, text), text);
        }
        assert_eq!(header(&ko, "Edited 1 file, Opened 2 tabs"), "파일 1개 편집, Opened 2 tabs");
        assert_eq!(header(&Strings::new(Locale::En), "Edited 1 file"), "Edited 1 file");
    }

    #[test]
    fn an_outcome_keeps_what_the_tool_said() {
        let ko = Strings::new(Locale::Ko);
        assert_eq!(outcome(&ko, "Interrupted"), "중단됨");
        assert_eq!(
            ["2 lines", "1 match", "3 matches", "1 entry", "Exit 3"].map(|text| outcome(&ko, text)),
            ["2줄", "1건 일치", "3건 일치", "항목 1개", "종료 3"]
        );
        assert_eq!(outcome(&ko, "Exit 0 \u{b7} 12 lines \u{b7} 3s"), "종료 0 \u{b7} 12줄 \u{b7} 3s");
        assert_eq!(outcome(&ko, "Failed \u{b7} Done \u{b7} no"), "실패 \u{b7} Done \u{b7} no");
        for text in ["Done", "Exit now", "12 monkeys"] {
            assert_eq!(outcome(&ko, text), text, "a program's own words");
        }
    }
}
