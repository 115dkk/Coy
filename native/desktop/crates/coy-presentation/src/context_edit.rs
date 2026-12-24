//! The head's edit of its own context before a turn (`ThreadItem::ContextEdit`): how it stands, what it took out, and the sentence
//! that says so. What the person sees of the conversation is the same before and after it.

use mixdog_protocol::{ContextEditEntry, ContextEditKind, ContextEditState};

use crate::Failure;
use crate::reading::short_tokens;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextEdit {
    pub state: ContextEditState,
    /// The size of the conversation before and after it in tokens, as the core estimates them: without instructions and tools.
    pub before: u64,
    pub after: u64,
    /// What was taken out, the largest first.
    pub parts: Vec<TakenOut>,
    /// Why it came to nothing, for one that failed.
    pub failure: Option<Box<Failure>>,
}

/// One part that the head took out of its context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakenOut {
    pub kind: ContextEditKind,
    /// The tool that the part is of; empty for an answer.
    pub tool: String,
    /// What the call was about, or how the answer began. Cut where it is long.
    pub about: String,
    pub tokens: u64,
    /// What the head wrote in its place.
    pub note: Option<String>,
}

impl TakenOut {
    /// The core names a part for the head: `read "a.txt"`, `input of write "a.rs"`, `your answer "What I did"`. The words around
    /// the name are the kind of it, which a client says for itself.
    fn read(entry: ContextEditEntry) -> Self {
        let title = entry.title.trim();
        let (tool, about) = match title.split_once(" \"") {
            Some((tool, quoted)) => (tool, unquoted(quoted)),
            None => ("", title.to_owned()),
        };
        let tool = match entry.kind {
            ContextEditKind::Result => tool,
            ContextEditKind::Input => tool.strip_prefix("input of ").unwrap_or(tool),
            ContextEditKind::Answer => "",
        };
        let note = entry.note.map(|note| note.trim().to_owned()).filter(|note| !note.is_empty());
        TakenOut { kind: entry.kind, tool: tool.to_owned(), about, tokens: entry.tokens, note }
    }
}

/// The text that `quoted` is, after its first quotation mark, as JSON writes it. The core cuts a long title anywhere, and then the end
/// of the text is missing.
fn unquoted(quoted: &str) -> String {
    let read = |text: &str| serde_json::from_str::<String>(&format!("\"{text}\"")).ok();
    if let Some(whole) = quoted.strip_suffix('"').and_then(read) {
        return whole;
    }
    let mut text = quoted.strip_suffix('…').unwrap_or(quoted);
    // What is left of a letter that was written with a backslash goes too: at most `\u12f`.
    for _ in 0..6 {
        if let Some(read) = read(text) {
            return read + "…";
        }
        text = text.char_indices().next_back().map_or("", |(at, _)| &text[..at]);
    }
    quoted.to_owned()
}

impl ContextEdit {
    pub(crate) fn read(state: ContextEditState, sizes: (u64, u64), entries: Vec<ContextEditEntry>, detail: Option<&str>, at: Option<i64>) -> Self {
        let mut parts: Vec<_> = entries.into_iter().map(TakenOut::read).collect();
        parts.sort_by_key(|part| std::cmp::Reverse(part.tokens));
        // A failure that nobody has words for says at least its own.
        let failure = (state == ContextEditState::Failed).then(|| Failure::read(detail, detail, None, at)).flatten().map(Box::new);
        ContextEdit { state, before: sizes.0, after: sizes.1, parts, failure }
    }

    /// It in a sentence, with [`Self::sizes`] to fill in where it was done. Also the key of it in a client's catalogs.
    pub fn said(&self) -> &'static str {
        match self.state {
            ContextEditState::Running => "The head is tidying its context",
            ContextEditState::Done => "Context tidied · {{before}} → {{after}} tokens",
            ContextEditState::Kept => "The head needs all of its context: nothing was taken out",
            ContextEditState::Stopped => "Stopped before the context was tidied: nothing was taken out",
            ContextEditState::Limit => "The head did not decide in time what it no longer needs: nothing was taken out",
            ContextEditState::Failed => "The context could not be tidied: nothing was taken out",
            ContextEditState::Undone => "All that was taken out is back in the context",
        }
    }

    /// The names in [`Self::said`] and what stands for them.
    pub fn sizes(&self) -> [(&'static str, String); 2] {
        let short = |tokens: u64| short_tokens(i64::try_from(tokens).unwrap_or(i64::MAX));
        [("before", short(self.before)), ("after", short(self.after))]
    }

    /// The sentence in English, for a client without catalogs.
    pub fn line(&self) -> String {
        self.sizes().iter().fold(self.said().to_owned(), |line, (name, size)| line.replace(&format!("{{{{{name}}}}}"), size))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn edit(state: &str, entries: serde_json::Value, detail: Option<&str>) -> ContextEdit {
        let (state, entries) = (serde_json::from_value(json!(state)).unwrap(), serde_json::from_value(entries).unwrap());
        ContextEdit::read(state, (38_413, 246), entries, detail, None)
    }

    #[test]
    fn a_part_is_named_without_the_words_that_are_for_the_head() {
        let entries = json!([
            { "id": "a", "kind": "result", "title": "read \"설계 문서.md\"", "tokens": 10, "note": " the marker was ALPHA-7 " },
            { "id": "b/input/t", "kind": "input", "title": "input of write \"a \\\"b\\\".rs\"", "tokens": 2_100, "note": " " },
            { "id": "c/answer", "kind": "answer", "title": "your answer \"What I did:\"", "tokens": 900 },
            { "id": "d", "kind": "result", "title": "shell \"\"", "tokens": 900 },
            { "id": "e", "kind": "result", "title": "a name of another kind", "tokens": 1 },
        ]);
        let edit = edit("done", entries, None);
        let named: Vec<_> = edit.parts.iter().map(|part| (part.tool.as_str(), part.about.as_str(), part.tokens, part.note.as_deref())).collect();
        assert_eq!(
            named,
            [
                ("write", "a \"b\".rs", 2_100, None),
                ("", "What I did:", 900, None),
                ("shell", "", 900, None),
                ("read", "설계 문서.md", 10, Some("the marker was ALPHA-7")),
                ("", "a name of another kind", 1, None),
            ],
            "the largest first, those of one size as they came"
        );
    }

    #[test]
    fn a_title_that_was_cut_loses_no_more_than_the_letter_it_was_cut_in() {
        for (title, about) in [("cargo te…", "cargo te…"), ("say \\…", "say …"), ("tab \\u00…", "tab …"), ("a \\\\…", "a \\…"), ("…", "…")]
        {
            assert_eq!(unquoted(title), about, "{title}");
        }
        assert_eq!(unquoted("whole\""), "whole");
    }

    #[test]
    fn it_says_how_it_stands_in_one_line() {
        assert_eq!(edit("done", json!([]), None).line(), "Context tidied · 38.4k → 246 tokens");
        assert_eq!(edit("running", json!([]), None).line(), "The head is tidying its context");
        let refused = "400 {\"type\":\"error\",\"error\":{\"type\":\"invalid_request_error\",\"message\":\"the stand-in refuses\"}}";
        assert_eq!(edit("limit", json!([]), Some("a minute went by")).failure, None, "the core's own note is no failure");
        let why = |detail| edit("failed", json!([]), Some(detail)).failure.map(|failure| (failure.summary, failure.details));
        assert_eq!(why(refused), Some(("The provider rejected this request.".into(), refused.into())));
        assert_eq!(why("the edit could not be saved"), Some(("the edit could not be saved".into(), String::new())));
    }
}
