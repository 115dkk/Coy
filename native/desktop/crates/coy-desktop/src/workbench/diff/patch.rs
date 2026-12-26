//! Read, display and select Git patches, and undo one hunk in a file's new text.

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;
use std::iter::Peekable;
use std::ops::Range;
use std::str::SplitInclusive;
use std::sync::Arc;

use super::super::fs::CONTEXT;

/// Which of the two texts a line belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    /// Before the change.
    Old,
    /// After the change.
    New,
}

/// How a line appears in a unified diff.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Context on both sides.
    Same,
    /// Only in the old file.
    Removed,
    /// Only in the new file.
    Added,
}

impl Kind {
    fn mark(self) -> char {
        match self {
            Self::Same => ' ',
            Self::Removed => '-',
            Self::Added => '+',
        }
    }
}

/// A line of context or a change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// Which sides carry the text.
    pub kind: Kind,
    /// Without its line feed; a carriage return before it stays.
    pub text: String,
    /// The text ends here without a line feed (`\ No newline at end of file` follows).
    pub unended: bool,
}

/// One run of changes with its surrounding context.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    /// First old line from 1, or the line before for a count of zero.
    pub old: usize,
    /// Number of old lines.
    pub old_count: usize,
    /// First new line from 1, or the line before for a count of zero.
    pub new: usize,
    /// Number of new lines.
    pub new_count: usize,
    /// Trimmed function name after the second `@@`, if present.
    pub scope: String,
    /// Lines in patch order.
    pub lines: Vec<Line>,
}

/// What a patch says of one file.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Section {
    /// Everything before the first hunk, including line feeds.
    pub head: String,
    /// Unquoted old path without its prefix, or `None` for a new file.
    pub old_path: Option<String>,
    /// Unquoted new path without its prefix, or `None` for a deletion.
    pub new_path: Option<String>,
    /// `Binary files ... differ` or `GIT binary patch`.
    pub binary: bool,
    /// Old and new modes when the mode changed.
    pub modes: Option<(String, String)>,
    /// A combined merge diff has no hunks and keeps all its text in `head`.
    pub combined: bool,
    /// Unified hunks in file order.
    pub hunks: Vec<Hunk>,
}

pub fn without_cr(text: &str) -> &str {
    text.strip_suffix('\r').unwrap_or(text)
}

fn body(line: &str) -> &str {
    line.strip_suffix('\n').unwrap_or(line)
}

// Octal escapes are bytes, not Unicode code points.
fn unquote(text: &str) -> (String, &str) {
    let mut bytes = Vec::new();
    let mut rest = text.bytes().skip(1).peekable();
    while let Some(b) = rest.next() {
        match b {
            b'"' => break,
            b'\\' => match rest.next() {
                Some(b @ b'0'..=b'7') => {
                    let mut value = b - b'0';
                    for _ in 0..2 {
                        if let Some(digit) = rest.next_if(|b| matches!(b, b'0'..=b'7')) {
                            value = (value << 3) | (digit - b'0');
                        } else {
                            break;
                        }
                    }
                    bytes.push(value);
                }
                Some(b) => bytes.push(match b {
                    b'a' => 7,
                    b'b' => 8,
                    b't' => 9,
                    b'n' => 10,
                    b'v' => 11,
                    b'f' => 12,
                    b'r' => 13,
                    _ => b,
                }),
                None => break,
            },
            _ => bytes.push(b),
        }
    }
    (String::from_utf8_lossy(&bytes).into_owned(), &text[text.len() - rest.len()..])
}

fn name(text: &str) -> String {
    if text.starts_with('"') { unquote(text).0 } else { text.split_once('\t').map_or(text, |(path, _)| path).to_owned() }
}

fn prefix(path: &str) -> Option<&str> {
    match path.as_bytes() {
        [b'a' | b'b' | b'i' | b'w' | b'c' | b'o' | b'1' | b'2', b'/', ..] => Some(&path[2..]),
        _ => None,
    }
}

fn paths(old: String, new: String) -> (Option<String>, Option<String>) {
    let strip = old.as_bytes().first() != new.as_bytes().first() && [old.as_str(), new.as_str()].iter().all(|s| *s == "/dev/null" || prefix(s).is_some());
    let clean = |path: String| {
        if path == "/dev/null" {
            None
        } else if strip && let Some(short) = prefix(&path) {
            Some(short.to_owned())
        } else {
            Some(path)
        }
    };
    (clean(old), clean(new))
}

fn diff_paths(pair: &str) -> (Option<String>, Option<String>) {
    if pair.starts_with('"') {
        let (old, rest) = unquote(pair);
        return paths(old, name(rest.strip_prefix(' ').unwrap_or(rest)));
    }
    // Git leaves spaces unquoted. Equal names on either side give an exact split.
    let middle = pair.len() / 2;
    let split = pair.split_at_checked(middle).and_then(|(a, rest)| {
        let b = rest.strip_prefix(' ')?;
        (a == b || prefix(a).is_some_and(|p| Some(p) == prefix(b))).then_some((a, b))
    });
    let split = split.or_else(|| {
        pair.match_indices(' ').find_map(|(i, _)| {
            let right = &pair[i + 1..];
            (right.starts_with('"') || prefix(right).is_some()).then_some((&pair[..i], right))
        })
    });
    let (old, new) = split.or_else(|| pair.split_once(' ')).unwrap_or((pair, pair));
    paths(old.to_owned(), name(new))
}

fn interval(field: &str) -> Option<(usize, usize)> {
    let (start, count) = field.split_once(',').unwrap_or((field, "1"));
    Some((start.parse().ok()?, count.parse().ok()?))
}

fn header(line: &str) -> Option<Hunk> {
    let (old, rest) = line.strip_prefix("@@ -")?.split_once(" +")?;
    let (new, scope) = rest.split_once(" @@")?;
    let (old, old_count) = interval(old)?;
    let (new, new_count) = interval(new)?;
    Some(Hunk { old, old_count, new, new_count, scope: scope.trim().into(), lines: Vec::new() })
}

const NO_FEED: &str = "\\ No newline at end of file";

fn fill(hunk: &mut Hunk, input: &mut Peekable<SplitInclusive<'_, char>>) {
    let (mut old, mut new) = (0, 0);
    while let Some(&raw) = input.peek() {
        let line = body(raw);
        let (kind, text) = match line.as_bytes().first() {
            Some(b'+') if new < hunk.new_count => (Kind::Added, &line[1..]),
            Some(b'-') if old < hunk.old_count => (Kind::Removed, &line[1..]),
            Some(b' ') | None if old < hunk.old_count && new < hunk.new_count => (Kind::Same, line.strip_prefix(' ').unwrap_or(line)),
            _ => break,
        };
        input.next();
        old += usize::from(kind != Kind::Added);
        new += usize::from(kind != Kind::Removed);
        let unended = input.next_if(|s| without_cr(body(s)) == NO_FEED).is_some();
        hunk.lines.push(Line { kind, text: text.into(), unended });
    }
    hunk.old_count = old;
    hunk.new_count = new;
}

/// Split Git or plain unified diffs, ignoring text before the first file.
pub fn sections(patch: &str) -> Vec<Section> {
    let mut input = patch.split_inclusive('\n').peekable();
    let mut files: Vec<Section> = Vec::new();
    let mut paired = false;
    let mut moved = false;
    let mut mode = None;
    while let Some(raw) = input.next() {
        let line = without_cr(body(raw));
        let git = line.strip_prefix("diff --git ");
        let merge = line.strip_prefix("diff --cc ").or_else(|| line.strip_prefix("diff --combined "));
        let pair = line
            .strip_prefix("--- ")
            .filter(|_| !paired || !files.last().is_some_and(|s| s.combined))
            .and_then(|old| Some((old, without_cr(body(input.peek()?)).strip_prefix("+++ ")?)));
        if git.is_some() || merge.is_some() || (pair.is_some() && (files.is_empty() || paired || files.last().is_some_and(|s| !s.hunks.is_empty()))) {
            let mut file = Section::default();
            if let Some(names) = git {
                (file.old_path, file.new_path) = diff_paths(names);
            } else if let Some(path) = merge {
                file.combined = true;
                file.old_path = Some(name(path));
                file.new_path = file.old_path.clone();
            }
            files.push(file);
            paired = false;
            moved = false;
            mode = None;
        }
        let Some(file) = files.last_mut() else { continue };
        if let Some((old, new)) = pair {
            paired = true;
            let (old, new) = (name(old), name(new));
            // With --no-prefix a real directory can be named a, b or i. The diff line disambiguates /dev/null.
            if new == "/dev/null" && file.old_path.as_ref() == Some(&old) {
                file.new_path = None;
            } else if old == "/dev/null" && file.new_path.as_ref() == Some(&new) {
                file.old_path = None;
            } else if !moved {
                // Rename and copy records already gave us the paths without any prefixes.
                (file.old_path, file.new_path) = paths(old, new);
            }
            file.head.push_str(raw);
            if let Some(next) = input.next() {
                file.head.push_str(next);
            }
            continue;
        }
        if line.starts_with("@@@") {
            file.combined = true;
        }
        if !file.combined
            && !file.binary
            && let Some(mut hunk) = header(line)
        {
            fill(&mut hunk, &mut input);
            file.hunks.push(hunk);
            continue;
        }
        if !file.hunks.is_empty() {
            continue;
        }
        file.head.push_str(raw);
        if line.starts_with("new file mode ") {
            file.old_path = None;
        } else if line.starts_with("deleted file mode ") {
            file.new_path = None;
        } else if let Some(old) = line.strip_prefix("old mode ") {
            mode = Some(old.to_owned());
        } else if let Some(new) = line.strip_prefix("new mode ") {
            if let Some(old) = mode.take() {
                file.modes = Some((old, new.to_owned()));
            }
        } else if let Some(path) = line.strip_prefix("rename from ").or_else(|| line.strip_prefix("copy from ")) {
            file.old_path = Some(name(path));
        } else if let Some(path) = line.strip_prefix("rename to ").or_else(|| line.strip_prefix("copy to ")) {
            file.new_path = Some(name(path));
            moved = true;
        } else if line == "GIT binary patch" || (line.starts_with("Binary files ") && line.ends_with(" differ")) {
            file.binary = true;
        }
    }
    files
}

fn on_disk(path: &str, side: char) -> String {
    if !path.bytes().any(|b| b.is_ascii_control() || matches!(b, b'"' | b'\\')) {
        return format!("{side}/{path}");
    }
    let mut out = format!("\"{side}/");
    for ch in path.chars() {
        match ch {
            '\x07' => out.push_str("\\a"),
            '\x08' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\x0b' => out.push_str("\\v"),
            '\x0c' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_ascii_control() => {
                let _ = write!(out, "\\{:03o}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn file_label(path: &str) -> &str {
    if path.contains(' ') { "\t" } else { "" }
}

fn count(out: &mut String, start: usize, len: usize) {
    let _ = write!(out, "{start}");
    if len != 1 {
        let _ = write!(out, ",{len}");
    }
}

impl Hunk {
    /// Whether it says what is in the file. The core gives a text that is not UTF-8 with a sign in place of what it could not read, and a
    /// patch made of that would write the sign into the file.
    pub fn is_text(&self) -> bool {
        !self.lines.iter().any(|line| line.text.contains(char::REPLACEMENT_CHARACTER))
    }

    fn write_to(&self, out: &mut String) {
        out.push_str("@@ -");
        count(out, self.old, self.old_count);
        out.push_str(" +");
        count(out, self.new, self.new_count);
        out.push_str(" @@");
        if !self.scope.is_empty() {
            out.push(' ');
            out.push_str(&self.scope);
        }
        out.push('\n');
        for line in &self.lines {
            out.push(line.kind.mark());
            out.push_str(&line.text);
            out.push('\n');
            if line.unended {
                out.push_str(NO_FEED);
                out.push('\n');
            }
        }
    }
}

impl Section {
    /// The new path, falling back to the old one for deletions.
    pub fn path(&self) -> &str {
        self.new_path.as_deref().or(self.old_path.as_deref()).unwrap_or_default()
    }

    /// Whether all of it says what is in the file ([`Hunk::is_text`]).
    pub fn is_text(&self) -> bool {
        self.hunks.iter().all(Hunk::is_text)
    }

    /// Lines added and lines removed, in that order.
    pub fn counts(&self) -> (usize, usize) {
        self.hunks
            .iter()
            .flat_map(|h| &h.lines)
            .fold((0, 0), |(added, removed), line| (added + usize::from(line.kind == Kind::Added), removed + usize::from(line.kind == Kind::Removed)))
    }

    /// Write this file's patch in Git's unified format.
    pub fn text(&self) -> String {
        let mut out = self.head.clone();
        for hunk in &self.hunks {
            hunk.write_to(&mut out);
        }
        out
    }

    /// Write a single hunk without staging unrelated mode changes. A renamed file has its new name on both sides: the hunk goes in or out
    /// where the file is known by that name already, and taking a hunk out must not take back the name with it.
    pub fn alone(&self, hunk: usize) -> Option<String> {
        let hunk = self.hunks.get(hunk).filter(|hunk| hunk.is_text())?;
        let mut out = if self.old_path.is_some() && self.new_path.is_some() {
            let a = on_disk(self.path(), 'a');
            let b = on_disk(self.path(), 'b');
            format!("diff --git {a} {b}\n--- {a}{}\n+++ {b}{}\n", file_label(&a), file_label(&b))
        } else {
            self.head.clone()
        };
        hunk.write_to(&mut out);
        Some(out)
    }
}

// Internally a zero-length interval and a nonempty one both start at a byte-independent line offset.
fn offset(start: usize, count: usize) -> usize {
    start.saturating_sub(usize::from(count != 0))
}

fn location(start: usize, count: usize) -> usize {
    start.saturating_add(usize::from(count != 0))
}

fn matches_at(rows: &[&str], pattern: &[&str], start: usize) -> bool {
    rows.get(start..start.saturating_add(pattern.len()))
        .is_some_and(|slice| slice.len() == pattern.len() && slice.iter().zip(pattern).all(|(line, &want)| without_cr(body(line)) == want))
}

// Prefix lengths let a failed match reuse overlapping context, even in a file of identical lines.
fn only_match(rows: &[&str], pattern: &[&str]) -> Option<usize> {
    if pattern.is_empty() || pattern.len() > rows.len() {
        return None;
    }
    let mut prefix = vec![0; pattern.len()];
    let mut n = 0;
    for i in 1..pattern.len() {
        while n > 0 && pattern[i] != pattern[n] {
            n = prefix[n - 1];
        }
        n += usize::from(pattern[i] == pattern[n]);
        prefix[i] = n;
    }
    n = 0;
    let mut found = None;
    for (i, row) in rows.iter().enumerate() {
        let text = without_cr(body(row));
        while n > 0 && text != pattern[n] {
            n = prefix[n - 1];
        }
        n += usize::from(text == pattern[n]);
        if n == pattern.len() {
            if found.replace(i + 1 - n).is_some() {
                return None;
            }
            n = prefix[n - 1];
        }
    }
    found
}

fn ending(row: &str) -> Option<&'static str> {
    row.ends_with('\n').then_some(if row.ends_with("\r\n") { "\r\n" } else { "\n" })
}

fn local_ending(rows: &[&str], at: usize) -> &'static str {
    rows.get(at)
        .and_then(|row| ending(row))
        .or_else(|| at.checked_sub(1).and_then(|i| ending(rows.get(i)?)))
        .or_else(|| rows.first().and_then(|row| ending(row)))
        .unwrap_or("\n")
}

/// Undo a hunk at its recorded location or, failing that, its unique match elsewhere.
pub fn taken_back(text: &str, hunk: &Hunk) -> Option<String> {
    if !hunk.is_text() {
        return None;
    }
    let rows: Vec<_> = text.split_inclusive('\n').collect();
    let pattern: Vec<_> = hunk.lines.iter().filter(|line| line.kind != Kind::Removed).map(|line| without_cr(&line.text)).collect();
    if pattern.len() != hunk.new_count {
        return None;
    }
    let expected = offset(hunk.new, hunk.new_count);
    let start = if matches_at(&rows, &pattern, expected) { expected } else { only_match(&rows, &pattern)? };
    let mut out = String::with_capacity(text.len());
    for row in &rows[..start] {
        out.push_str(row);
    }
    let mut at = start;
    for line in &hunk.lines {
        if line.kind != Kind::Added {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push_str(local_ending(&rows, at));
            }
            if line.kind == Kind::Same {
                out.push_str(rows.get(at)?);
            } else {
                if line.unended {
                    // Without a following LF a final carriage return belongs to the text.
                    out.push_str(&line.text);
                } else {
                    out.push_str(without_cr(&line.text));
                    out.push_str(local_ending(&rows, at));
                }
            }
        }
        at += usize::from(line.kind != Kind::Removed);
    }
    if at < rows.len() && !out.is_empty() && !out.ends_with('\n') {
        out.push_str(local_ending(&rows, at));
    }
    for row in &rows[at..] {
        out.push_str(row);
    }
    Some(out)
}

/// What stands over a hunk (or below the last): the hidden lines before it, and where that is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Band {
    /// The hunk below, or the number of hunks for the final gap.
    pub gap: usize,
    /// Hidden new line numbers from 1, end exclusive. Empty for open gaps.
    pub hidden: Range<usize>,
    /// Last shown line above the band, or `None` at the top.
    pub under: Option<(Side, usize)>,
}

/// What is known of the new text below the last hunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tail {
    /// The whole text has so many lines.
    Of(usize),
    /// Nobody has looked yet. There is nothing when the hunk has fewer lines after its last change than Git gives where it can.
    Unknown,
    /// The patch has every line of the file.
    Nothing,
}

impl Band {
    /// It stands for the rest of the file, and nobody knows yet how long that is.
    pub fn is_rest(&self) -> bool {
        self.hidden.end == usize::MAX
    }
}

/// Locate the bands between visible hunks and any hidden tail of the file.
pub fn bands(section: &Section, tail: Tail, open: &BTreeSet<usize>) -> Vec<Band> {
    let mut result = Vec::new();
    let mut under = None;
    let mut end = 0usize;
    for (gap, hunk) in section.hunks.iter().enumerate() {
        let before = offset(hunk.new, hunk.new_count);
        let first = end.saturating_add(1);
        let shown = open.contains(&gap) && before > end;
        if shown {
            under = Some((Side::New, before));
        }
        let limit = if shown { first } else { before.saturating_add(1).max(first) };
        result.push(Band { gap, hidden: first..limit, under });
        end = before.saturating_add(hunk.new_count);
        if let Some(last) = hunk.lines.last() {
            under =
                Some(if last.kind == Kind::Removed { (Side::Old, offset(hunk.old, hunk.old_count).saturating_add(hunk.old_count)) } else { (Side::New, end) });
        }
    }
    let gap = section.hunks.len();
    let ends = match tail {
        Tail::Of(total) => (total > end).then(|| total.saturating_add(1)),
        Tail::Unknown => {
            let after = section.hunks.last().map_or(0, |hunk| hunk.lines.iter().rev().take_while(|line| line.kind == Kind::Same).count());
            (after >= CONTEXT).then_some(usize::MAX)
        }
        Tail::Nothing => None,
    };
    if let Some(ends) = ends.filter(|_| !open.contains(&gap)) {
        result.push(Band { gap, hidden: end + 1..ends, under });
    }
    result
}

fn context(rows: &[&str]) -> impl Iterator<Item = Line> {
    rows.iter().map(|row| Line { kind: Kind::Same, text: body(row).into(), unended: !row.ends_with('\n') })
}

fn extend(hunk: &mut Hunk, rows: &[&str], next: Option<&Hunk>) {
    let old = offset(hunk.old, hunk.old_count);
    let new = offset(hunk.new, hunk.new_count);
    hunk.old_count += rows.len();
    hunk.new_count += rows.len();
    hunk.lines.extend(context(rows));
    if let Some(next) = next {
        hunk.old_count += next.old_count;
        hunk.new_count += next.new_count;
        hunk.lines.extend_from_slice(&next.lines);
    }
    // Adding context can turn an empty side into a nonempty one.
    hunk.old = location(old, hunk.old_count);
    hunk.new = location(new, hunk.new_count);
}

fn expand(section: &Section, rows: &[&str], open: &BTreeSet<usize>) -> Option<Section> {
    let mut out = Section {
        hunks: Vec::new(),
        head: section.head.clone(),
        old_path: section.old_path.clone(),
        new_path: section.new_path.clone(),
        modes: section.modes.clone(),
        binary: section.binary,
        combined: section.combined,
    };
    let (mut old_end, mut new_end) = (0, 0);
    for (gap, hunk) in section.hunks.iter().enumerate() {
        let old = offset(hunk.old, hunk.old_count);
        let new = offset(hunk.new, hunk.new_count);
        let space = rows.get(new_end..new)?;
        if old.checked_sub(old_end)? != space.len() {
            return None;
        }
        old_end = old.checked_add(hunk.old_count)?;
        new_end = new.checked_add(hunk.new_count)?;
        let actual = rows.get(new..new_end)?;
        let expected = hunk.lines.iter().filter(|line| line.kind != Kind::Removed);
        if !expected.map(|line| (line.text.as_str(), line.unended)).eq(actual.iter().map(|row| (body(row), !row.ends_with('\n')))) {
            return None;
        }
        if hunk.lines.iter().filter(|l| l.kind != Kind::Added).count() != hunk.old_count {
            return None;
        }
        if let Some(prev) = out.hunks.last_mut()
            && (space.is_empty() || open.contains(&gap))
        {
            extend(prev, space, Some(hunk));
        } else if gap == 0 && open.contains(&gap) && !space.is_empty() {
            let mut first = Hunk { old: 1, new: 1, old_count: old_end, new_count: new_end, scope: String::new(), lines: context(space).collect() };
            first.lines.extend_from_slice(&hunk.lines);
            out.hunks.push(first);
        } else {
            out.hunks.push(hunk.clone());
        }
    }
    if open.contains(&section.hunks.len()) {
        extend(out.hunks.last_mut()?, rows.get(new_end..)?, None);
    }
    Some(out)
}

/// Reveal selected gaps as context. `None` when the patch was made of another text.
pub fn widened(section: &Section, new_text: &str, open: &BTreeSet<usize>) -> Option<Section> {
    if open.is_empty() || section.hunks.is_empty() {
        return Some(section.clone());
    }
    let rows: Vec<_> = new_text.split_inclusive('\n').collect();
    expand(section, &rows, open)
}

/// The whole new text, from a patch that has every line of it. `None` when it has not.
pub fn new_text(section: &Section) -> Option<Arc<str>> {
    let [hunk] = section.hunks.as_slice() else { return None };
    if hunk.new > 1 {
        return None;
    }
    let mut text = String::new();
    for line in hunk.lines.iter().filter(|line| line.kind != Kind::Removed) {
        text.push_str(&line.text);
        if !line.unended {
            text.push('\n');
        }
    }
    Some(text.into())
}

/// Make a Git patch for an untracked regular file.
pub fn as_new(path: &str, text: &str) -> Section {
    let a = on_disk(path, 'a');
    let b = on_disk(path, 'b');
    let mut section = Section { head: format!("diff --git {a} {b}\nnew file mode 100644\n"), new_path: Some(path.into()), ..Section::default() };
    if !text.is_empty() {
        let _ = writeln!(section.head, "--- /dev/null\n+++ {b}{}", file_label(&b));
        let lines: Vec<_> = text.split_inclusive('\n').map(|s| Line { kind: Kind::Added, text: body(s).into(), unended: !s.ends_with('\n') }).collect();
        section.hunks.push(Hunk { old: 0, old_count: 0, new: 1, new_count: lines.len(), scope: String::new(), lines });
    }
    section
}

/// The hunks of a file that come without a head, as GitHub gives them: Git's own head is put before them. `None` when there is no hunk.
pub fn named(old: Option<&str>, new: Option<&str>, hunks: &str) -> Option<Section> {
    let known = new.or(old)?;
    let (a, b) = (on_disk(old.unwrap_or(known), 'a'), on_disk(new.unwrap_or(known), 'b'));
    let side = |path: Option<&str>, name: &str| path.map_or_else(|| "/dev/null".to_owned(), |_| format!("{name}{}", file_label(name)));
    let became = match (old, new) {
        (None, _) => "new file mode 100644\n".to_owned(),
        (_, None) => "deleted file mode 100644\n".to_owned(),
        (Some(old), Some(new)) if old != new => {
            let bare = |path: &str, side: char| on_disk(path, side).replacen(&format!("{side}/"), "", 1);
            format!("rename from {}\nrename to {}\n", bare(old, 'a'), bare(new, 'b'))
        }
        _ => String::new(),
    };
    let patch = format!("diff --git {a} {b}\n{became}--- {}\n+++ {}\n{}\n", side(old, &a), side(new, &b), hunks.trim_end_matches('\n'));
    sections(&patch).into_iter().next().filter(|section| !section.hunks.is_empty())
}

/// What leads from one text to another, each change with some of the lines around it. Two texts that say the same have no hunks.
pub fn between(path: &str, old: &str, new: &str, around: usize) -> Section {
    let [a, b] = ['a', 'b'].map(|side| on_disk(path, side));
    let head = format!("diff --git {a} {b}\n--- {a}{}\n+++ {b}{}\n", file_label(&a), file_label(&b));
    // By line feeds alone, as Git does it: to `similar` a carriage return ends a line too, wherever it stands.
    let [was, is] = [old, new].map(|text| text.split_inclusive('\n').collect::<Vec<_>>());
    let compared = similar::TextDiff::configure().timeout(std::time::Duration::from_secs(1)).diff_slices(&was, &is);
    let line = |change: similar::Change<&str>| {
        let kind = match change.tag() {
            similar::ChangeTag::Equal => Kind::Same,
            similar::ChangeTag::Delete => Kind::Removed,
            similar::ChangeTag::Insert => Kind::Added,
        };
        Line { kind, text: body(change.value()).to_owned(), unended: !change.value().ends_with('\n') }
    };
    let lines: Vec<Line> = compared.iter_all_changes().map(line).collect();
    // The runs of lines that belong together. `similar` can write a patch itself, but its numbers are wrong where it has moved a change.
    let mut runs: Vec<Range<usize>> = Vec::new();
    for at in (0..lines.len()).filter(|at| lines[*at].kind != Kind::Same) {
        let run = at.saturating_sub(around)..(at + 1 + around).min(lines.len());
        match runs.last_mut().filter(|last| last.end >= run.start) {
            Some(last) => last.end = run.end,
            None => runs.push(run),
        }
    }
    let count = |lines: &[Line], without: Kind| lines.iter().filter(|line| line.kind != without).count();
    let hunk = |run: Range<usize>| {
        let (before, lines) = (&lines[..run.start], &lines[run]);
        let (old_count, new_count) = (count(lines, Kind::Added), count(lines, Kind::Removed));
        let (old, new) = (location(count(before, Kind::Added), old_count), location(count(before, Kind::Removed), new_count));
        Hunk { old, old_count, new, new_count, scope: String::new(), lines: lines.to_vec() }
    };
    let hunks = runs.into_iter().map(hunk).collect();
    Section { head, old_path: Some(path.into()), new_path: Some(path.into()), hunks, ..Section::default() }
}

#[derive(Clone, Copy)]
struct Row<'a> {
    old: Option<usize>,
    new: Option<usize>,
    line: &'a Line,
}

impl Row<'_> {
    fn at(&self, (side, number): (Side, usize)) -> bool {
        match side {
            Side::Old => self.old == Some(number),
            Side::New => self.new == Some(number),
        }
    }
}

fn numbered(section: &Section) -> impl Iterator<Item = Row<'_>> {
    section.hunks.iter().flat_map(|h| {
        let mut old = offset(h.old, h.old_count);
        let mut new = offset(h.new, h.new_count);
        h.lines.iter().map(move |line| {
            old = old.saturating_add(usize::from(line.kind != Kind::Added));
            new = new.saturating_add(usize::from(line.kind != Kind::Removed));
            Row { old: (line.kind != Kind::Added).then_some(old), new: (line.kind != Kind::Removed).then_some(new), line }
        })
    })
}

/// Two places in a section, from the one to the other: the side, and the number of the line there.
pub type Selection = ((Side, usize), (Side, usize));

/// The lines from one place to another in patch order, both included.
fn selected(section: &Section, (from, to): Selection) -> Option<Vec<Row<'_>>> {
    let rows: Vec<_> = numbered(section).collect();
    let a = rows.iter().position(|row| row.at(from))?;
    let b = rows.iter().position(|row| row.at(to))?;
    Some(rows[a.min(b)..=a.max(b)].to_vec())
}

/// The lines of a section, or of a selection in it.
pub fn lines_of(section: &Section, selection: Option<Selection>) -> Vec<&Line> {
    match selection {
        Some(selection) => selected(section, selection).unwrap_or_default().into_iter().map(|row| row.line).collect(),
        None => section.hunks.iter().flat_map(|hunk| &hunk.lines).collect(),
    }
}

/// Quote an inclusive selection in patch order, using new line numbers when possible.
pub fn quoted(section: &Section, path: &str, from: (Side, usize), to: (Side, usize)) -> Option<String> {
    let selection = &selected(section, (from, to))?[..];
    let old = selection.iter().all(|row| row.new.is_none());
    let mut numbers = selection.iter().filter_map(|row| if old { row.old } else { row.new });
    let first = numbers.next()?;
    let last = numbers.next_back().unwrap_or(first);
    let mut out = format!("`{path}:{first}");
    if first != last {
        let _ = write!(out, "-{last}");
    }
    if old {
        out.push_str(" (old)");
    }
    out.push_str("`\n");
    let diff = selection.iter().any(|row| row.line.kind != Kind::Same);
    let mut width = 3;
    for row in selection {
        let mut run = 0;
        for byte in row.line.text.bytes() {
            run = if byte == b'`' { run + 1 } else { 0 };
            width = width.max(run + 1);
        }
    }
    let fence = "`".repeat(width);
    out.push_str(&fence);
    if diff {
        out.push_str("diff");
    }
    out.push('\n');
    for row in selection {
        if diff {
            out.push(row.line.kind.mark());
        }
        out.push_str(without_cr(&row.line.text));
        out.push('\n');
    }
    out.push_str(&fence);
    Some(out)
}

/// A line as it is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown<'a> {
    /// File containing this line.
    pub path: &'a str,
    /// Context belongs to the new side.
    pub side: Side,
    /// Line number from 1 on that side.
    pub line: usize,
    /// Content without the diff column or line feed.
    pub text: &'a str,
}

/// Every line in one-column patch order, with context shown only on the new side.
pub fn shown(sections: &[Section]) -> Vec<Shown<'_>> {
    let mut out = Vec::new();
    for section in sections {
        let path = section.path();
        for row in numbered(section) {
            if let Some(line) = row.new {
                out.push(Shown { path, side: Side::New, line, text: &row.line.text });
            } else if let Some(line) = row.old {
                out.push(Shown { path, side: Side::Old, line, text: &row.line.text });
            }
        }
    }
    out
}

// A long path is shared by all the lines of one section.
fn same_file(a: &str, b: &str) -> bool {
    std::ptr::eq(a, b) || a == b
}

fn neighbours(before: &[Shown<'_>], after: &[Shown<'_>], a: usize, b: usize) -> usize {
    [-2, -1, 1, 2, 3, 4]
        .into_iter()
        .filter(|&delta| {
            let Some(left) = a.checked_add_signed(delta).and_then(|i| before.get(i)) else { return false };
            let Some(right) = b.checked_add_signed(delta).and_then(|i| after.get(i)) else { return false };
            same_file(before[a].path, left.path) && same_file(after[b].path, right.path) && left.text == right.text
        })
        .count()
}

fn nearby_file(before: &[Shown<'_>], after: &[Shown<'_>], at: usize) -> Option<usize> {
    let mut files = HashMap::new();
    let mut start = 0;
    for group in after.chunk_by(|a, b| same_file(a.path, b.path)) {
        let end = start + group.len();
        files.entry(group[0].path).or_insert((start, end - 1)).1 = end - 1;
        start = end;
    }
    for group in before[at + 1..].chunk_by(|a, b| same_file(a.path, b.path)) {
        if let Some(&(first, _)) = files.get(group[0].path) {
            return Some(first);
        }
    }
    for group in before[..at].chunk_by(|a, b| same_file(a.path, b.path)).rev() {
        if let Some(&(_, last)) = files.get(group[0].path) {
            return Some(last);
        }
    }
    None
}

/// Where the line `at` of `before` stands in `after`, or a nearby surviving line.
pub fn place_now(before: &[Shown<'_>], after: &[Shown<'_>], at: usize) -> Option<usize> {
    let anchor = before.get(at)?;
    let mut index: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut nearest = None;
    let mut start = 0;
    for group in after.chunk_by(|a, b| same_file(a.path, b.path)) {
        if group[0].path == anchor.path {
            for (k, line) in group.iter().enumerate() {
                let i = start + k;
                index.entry(line.text).or_default().push(i);
                let rank = (line.line.abs_diff(anchor.line), line.side != anchor.side, i);
                nearest = Some(nearest.map_or(rank, |prev| rank.min(prev)));
            }
        }
        start += group.len();
    }
    if index.is_empty() {
        return nearby_file(before, after, at);
    }
    let ahead = (at..before.len()).take(41).take_while(|&i| same_file(before[i].path, anchor.path));
    let behind = (0..at).rev().take(40).take_while(|&i| same_file(before[i].path, anchor.path));
    for i in ahead.chain(behind) {
        let line = before[i];
        let Some(candidates) = index.get(line.text) else { continue };
        let weak = line.text.trim().chars().nth(1).is_none();
        let best = candidates
            .iter()
            .filter_map(|&j| {
                let score = neighbours(before, after, i, j);
                (!weak || score >= 2).then_some((std::cmp::Reverse(score), line.line.abs_diff(after[j].line), j))
            })
            .min();
        if let Some((_, _, j)) = best {
            return Some(j);
        }
    }
    nearest.map(|(_, _, i)| i)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Side::{New, Old};

    fn one(text: &str) -> Section {
        let mut files = sections(text);
        assert_eq!(files.len(), 1);
        files.pop().unwrap()
    }

    fn simple(hunks: &str) -> Section {
        one(&format!("--- a/f\n+++ b/f\n{hunks}"))
    }

    #[test]
    fn two_texts_are_compared_with_numbers_that_hold() {
        // A change that can stand in many places, as in a file of lines that are all the same.
        let mine = format!("first\n{}", "x\n".repeat(29));
        let mut cases =
            vec![("x\nx y\n", mine.as_str()), ("a\n", "b"), ("", "a\nb\n"), ("a\nb", "a\nc\n"), ("a\nb\nc\nd\ne\nf\ng\nh\n", "a\nB\nc\nd\ne\nf\ng\nH\n")];
        // A carriage return alone ends no line, as in what a progress bar has written.
        cases.extend([("one\rtwo\nthree\n", "one\rtwo\nfour\n"), ("a\r\nb\r\n", "a\nb\r\n"), ("a\r", "a\r\r\n")]);
        for &(old, new) in &cases {
            let section = between("새 파일.txt", old, new, 2);
            assert_eq!(sections(&section.text()), std::slice::from_ref(&section), "it is read back as it was written");
            // Each line stands where its number says.
            let [olds, news] = [old, new].map(|text| text.split_inclusive('\n').map(body).collect::<Vec<_>>());
            for row in numbered(&section) {
                assert!(row.old.is_none_or(|at| olds[at - 1] == row.line.text) && row.new.is_none_or(|at| news[at - 1] == row.line.text), "{old:?} {new:?}");
            }
        }
        assert_eq!(between("a", cases[4].0, cases[4].1, 1).hunks.len(), 2);
        assert!(between("a", "same\n", "same\n", 3).hunks.is_empty());
    }

    #[test]
    fn unrelated_text_is_ignored() {
        for text in ["", "garbage\n@@ -9 +9 @@\n", "--- not a pair\n+++\n", "한글\n"] {
            assert!(sections(text).is_empty());
        }
        let patch = "--- old\n+++ new\n@@ -1 +1 @@\n--- a\n+++ b\n--- x\n+++ y\n@@ -2 +2 @@\n-one\n+two\n";
        let files = sections(&format!("preamble\n{patch}"));
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].hunks[0].lines[0].text, "-- a");
        assert_eq!(files[0].hunks[0].lines[1].text, "++ b");
        assert_eq!(files.iter().map(Section::text).collect::<String>(), patch);
    }

    #[test]
    fn only_present_lines_count_in_a_cut_hunk() {
        let s = simple("@@ -1,200 +1,500 @@  scope  \n\n-one\n+two\n partial");
        let h = &s.hunks[0];
        assert_eq!((h.old_count, h.new_count), (3, 3));
        assert_eq!(h.scope, "scope");
        assert_eq!(h.lines[0].text, "");
        assert_eq!(h.lines[3].text, "partial");
        let files = sections("--- a/f\n+++ b/f\n@@ -1,5 +1,5 @@\n-old\ndiff --git a/g b/g\n");
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].hunks[0].new_count, 0);
    }

    #[test]
    fn extreme_numbers_and_broken_names_do_not_break_a_view() {
        let max = usize::MAX;
        let s = simple(&format!("@@ -{max},{max} +{max},{max} @@\n abc\n def\n@@ -{max}0 +0 @@\n"));
        assert_eq!(shown(std::slice::from_ref(&s)).len(), 2);
        assert_eq!(bands(&s, Tail::Of(max), &BTreeSet::new()).len(), 1);
        assert_eq!(widened(&s, "", &BTreeSet::from([0])), None);
        assert_eq!(taken_back("", &s.hunks[0]), None);
        assert_eq!(one("diff --git a/f \"b/\\377\"\n").path(), "�");
        assert!(!one("diff --git \"a/한글\\").head.is_empty());
    }

    #[test]
    fn quoted_and_plain_paths_agree() {
        let s = one("diff --git \"a/\\354\\203\\210.md\" \"b/\\354\\203\\210.md\"\n");
        assert_eq!(s.path(), "새.md");
        assert_eq!(s.old_path.as_deref(), Some("새.md"));
        let plain = one("diff --git i/새 문서 w/새 문서\r\n--- i/새 문서\t\r\n+++ w/새 문서\t\r\n");
        assert_eq!(plain.path(), "새 문서");
        assert_eq!(one("diff --git c/name with spaces o/name with spaces\n").path(), "name with spaces");
        assert_eq!(one("diff --git plain name plain name\n").path(), "plain name");
        assert_eq!(one("diff --git a/f a/f\ndeleted file mode 100644\n--- a/f\n+++ /dev/null\n").path(), "a/f");
        assert_eq!(one("--- x\tdate\n+++ y\tdate\n").path(), "y");
    }

    #[test]
    fn hunks_without_a_head_get_the_names_of_the_file() {
        let hunks = "@@ -1,2 +1,2 @@ fn a()\n same\n-old\n+new\n\\ No newline at end of file";
        for (old, new) in [(Some("a b.md"), Some("새 \"이름\".md")), (Some("same.rs"), Some("same.rs")), (None, Some("x")), (Some("x"), None)] {
            let section = named(old, new, hunks).unwrap();
            assert_eq!((section.old_path.as_deref(), section.new_path.as_deref(), section.counts()), (old, new, (1, 1)), "{}", section.head);
            assert_eq!(one(&section.text()), section, "it is a patch as Git writes it");
        }
        assert_eq!(named(Some("x"), Some("x"), ""), None);
    }

    #[test]
    fn renames_and_copies_keep_both_names() {
        let moved = one("diff --git a/x b/y\nrename from a/x\nrename to b/y\n--- a/x\n+++ b/y\n@@ -1 +1 @@\n-x\n+y\n");
        assert_eq!(moved.old_path.as_deref(), Some("a/x"));
        assert_eq!(moved.path(), "b/y");
        for operation in ["rename", "copy"] {
            let head = format!("diff --git a/old name b/new name\nsimilarity index 90%\n{operation} from old name\n{operation} to new name\n");
            let s = one(&head);
            assert_eq!(s.old_path.as_deref(), Some("old name"));
            assert_eq!(s.path(), "new name");
            assert_eq!(s.text(), head);
            assert!(s.alone(0).is_none());
            let patch = format!("{head}--- a/old name\t\n+++ b/new name\t\n@@ -1 +1 @@\n-x\n+y\n");
            let alone = "diff --git a/new name b/new name\n--- a/new name\t\n+++ b/new name\t\n@@ -1 +1 @@\n-x\n+y\n";
            assert_eq!((one(&patch).alone(0).unwrap().as_str(), one(&patch).text()), (alone, patch));
        }
    }

    #[test]
    fn a_hunk_goes_back_alone() {
        let mode = "diff --git a/f b/f\nold mode 100644\nnew mode 100755\n";
        let s = one(mode);
        assert_eq!(s.modes, Some(("100644".into(), "100755".into())));
        assert!(s.hunks.is_empty());
        let last = "@@ -9 +10 @@ fn example()\n-old\n+new\n";
        let s = one(&format!("{mode}index 123..456\n--- a/f\n+++ b/f\n@@ -1 +1,2 @@\n x\n+y\n{last}"));
        assert_eq!(s.alone(1).unwrap(), format!("diff --git a/f b/f\n--- a/f\n+++ b/f\n{last}"));
        assert_eq!(s.counts(), (2, 1));
        assert_eq!(s.alone(2), None);
    }

    #[test]
    fn what_was_not_utf8_is_not_written_back() {
        let s = simple("@@ -1,3 +1,3 @@\n one\n-\u{fffd}\u{471}\u{fffd}\n+two\n three\n@@ -9 +9 @@\n-x\n+y\n");
        assert_eq!((s.alone(0), taken_back("one\ntwo\nthree\n", &s.hunks[0])), (None, None));
        assert!(s.alone(1).is_some() && !s.is_text(), "another part of the file can be taken");
        assert_eq!(simple("@@ -1 +1 @@\n-x\n+\u{fffd}\n").alone(0), None);
    }

    #[test]
    fn binary_and_combined_files_stay_whole() {
        for patch in ["diff --git a/x b/x\nBinary files a/x and b/x differ\n", "diff --git a/x b/x\nGIT binary patch\nliteral 8\nxyz\n\n"] {
            let s = one(patch);
            assert!(s.binary);
            assert_eq!(s.head, patch);
        }
        for intro in ["diff --cc x\n", "diff --combined x\n", ""] {
            let patch = format!("{intro}--- a/x\n+++ b/x\n@@@ -1 -1 +1 @@@\n--- x\n+++ x\n");
            let s = one(&patch);
            assert!(s.combined && s.hunks.is_empty());
            assert_eq!(s.head, patch);
        }
    }

    #[test]
    fn a_new_file_quotes_only_what_git_needs() {
        let path = "새/\t\n\"\\\x01\x7f";
        let file = as_new(path, "one\r\ntwo");
        assert!(file.head.contains(r#""b/새/\t\n\"\\\001\177""#));
        assert_eq!(one(&file.text()), file);
        assert_eq!(file.alone(0).unwrap(), file.text());
        assert_eq!(file.counts(), (2, 0));
        assert_eq!(taken_back("one\r\ntwo", &file.hunks[0]).unwrap(), "");
        let empty = as_new("p", "");
        assert_eq!(empty.text(), "diff --git a/p b/p\nnew file mode 100644\n");
        assert_eq!(one(&empty.text()), empty);
    }

    #[test]
    fn deleted_files_have_no_new_path() {
        let patch = "diff --git a/x b/x\ndeleted file mode 100644\n--- a/x\n+++ /dev/null\n@@ -1 +0,0 @@\n-x\n";
        let s = one(patch);
        assert_eq!(s.path(), "x");
        assert!(s.new_path.is_none());
        assert_eq!(s.alone(0).unwrap(), patch);
        assert_eq!(taken_back("", &s.hunks[0]).unwrap(), "x\n");
    }

    #[test]
    fn either_side_can_lack_a_final_line_feed() {
        for old in ["old", "old\n"] {
            for new in ["new", "new\n"] {
                let mark = |s: &str| if s.ends_with('\n') { "" } else { "\\ No newline at end of file\n" };
                let patch = format!("--- a/f\n+++ b/f\n@@ -1 +1 @@\n-old\n{}+new\n{}", mark(old), mark(new));
                let s = one(&patch);
                assert_eq!(s.text(), patch);
                assert_eq!(taken_back(new, &s.hunks[0]).unwrap(), old);
                assert_eq!(taken_back("new\nmore", &s.hunks[0]).unwrap(), "old\nmore");
            }
        }
    }

    #[test]
    fn local_line_endings_win_over_patch_endings() {
        let s = simple("@@ -1,2 +1,2 @@\n a\r\n-b\r\n+c\r\n");
        let h = &s.hunks[0];
        assert_eq!(h.lines[1].text, "b\r");
        assert_eq!(taken_back("a\nc\n", h).unwrap(), "a\nb\n");
        assert_eq!(taken_back("a\r\nc\r\n", h).unwrap(), "a\r\nb\r\n");
        let s = simple("@@ -3 +2,0 @@\n-back\n");
        assert_eq!(taken_back("one\r\ntwo", &s.hunks[0]).unwrap(), "one\r\ntwo\r\nback\r\n");
        assert_eq!(taken_back("one\n", &s.hunks[0]), None);
    }

    #[test]
    fn only_one_displaced_match_is_safe() {
        let s = simple("@@ -1 +1,2 @@\n-old\n+x\n+x\n");
        let h = &s.hunks[0];
        assert_eq!(taken_back("z\nx\nx\n", h).unwrap(), "z\nold\n");
        assert_eq!(taken_back("z\nx\nx\nx\n", h), None);
        assert_eq!(taken_back("z\nx\n", h), None);
        assert_eq!(taken_back("x\nx\nx\n", h).unwrap(), "old\nx\n");
    }

    #[test]
    fn a_patch_with_all_lines_gives_the_new_text() {
        let whole = simple("@@ -1,4 +1,4 @@\n top\r\n-old\n+new\n middle\n tail\n\\ No newline at end of file\n");
        assert_eq!(new_text(&whole).as_deref(), Some("top\r\nnew\nmiddle\ntail"));
        let short = simple("@@ -2,2 +2,2 @@\n-old\n+new\n middle\n");
        assert_eq!(new_text(&short), None);
        let text = new_text(&whole).unwrap();
        assert_eq!(widened(&short, &text, &BTreeSet::from([0, 1])).unwrap().hunks[0].lines.len(), 5);
        assert_eq!(widened(&whole, &text, &BTreeSet::from([1])), Some(whole), "there is nothing below, and that is no other text");
    }

    #[test]
    fn the_rest_of_a_file_is_offered_where_there_may_be_one() {
        let rest = |patch: &str, tail| bands(&simple(patch), tail, &BTreeSet::new()).last().filter(|band| band.gap == 1).map(Band::is_rest);
        let whole = "@@ -1,4 +1,4 @@\n-a\n+A\n b\n c\n d\n";
        assert_eq!([Tail::Unknown, Tail::Of(9), Tail::Of(4), Tail::Nothing].map(|tail| rest(whole, tail)), [Some(true), Some(false), None, None]);
        assert_eq!(rest("@@ -1,3 +1,3 @@\n-a\n+A\n b\n c\n", Tail::Unknown), None, "Git had no more to give");
    }

    #[test]
    fn empty_sides_anchor_gaps_to_the_preceding_line() {
        let s = simple("@@ -2 +1,0 @@\n-deleted\n@@ -3,0 +3 @@\n+added\n");
        let gap = bands(&s, Tail::Of(4), &BTreeSet::new());
        assert_eq!(
            gap,
            [
                Band { gap: 0, hidden: 1..2, under: None },
                Band { gap: 1, hidden: 2..3, under: Some((Old, 2)) },
                Band { gap: 2, hidden: 4..5, under: Some((New, 3)) }
            ]
        );
        let open = BTreeSet::from([0, 1, 2]);
        let gap = bands(&s, Tail::Of(4), &open);
        assert_eq!(gap.len(), 2);
        assert!(gap.iter().all(|b| b.hidden.is_empty()));
        assert_eq!(gap[0].under, Some((New, 1)));
        assert_eq!(gap[1].under, Some((New, 2)));
        let text = "top\nmiddle\nadded\ntail";
        let wide = widened(&s, text, &open).unwrap();
        assert_eq!(wide, simple("@@ -1,4 +1,4 @@\n top\n-deleted\n middle\n+added\n tail\n\\ No newline at end of file\n"));
        assert_eq!(taken_back(text, &wide.hunks[0]).unwrap(), "top\ndeleted\nmiddle\ntail");
        let middle = widened(&s, text, &BTreeSet::from([1])).unwrap();
        assert_eq!(middle, simple("@@ -2,2 +2,2 @@\n-deleted\n middle\n+added\n"));
        assert_eq!(
            widened(&s, text, &BTreeSet::from([2])).unwrap(),
            simple("@@ -2 +1,0 @@\n-deleted\n@@ -4 +3,2 @@\n+added\n tail\n\\ No newline at end of file\n")
        );
        assert_eq!(widened(&s, "top\nmiddle\nchanged\n", &open), None);
        assert_eq!(widened(&s, text, &BTreeSet::new()), Some(s));
    }

    #[test]
    fn quotes_follow_patch_order_and_outgrow_backticks() {
        let s = simple("@@ -12,4 +12,3 @@\n fn a() {\r\n-old\r\n-also old\r\n+new\r\n ````\r\n");
        assert_eq!(quoted(&s, "p", (New, 13), (Old, 12)).unwrap(), "`p:12-13`\n```diff\n fn a() {\n-old\n-also old\n+new\n```");
        assert_eq!(quoted(&s, "p", (Old, 13), (Old, 14)).unwrap(), "`p:13-14 (old)`\n```diff\n-old\n-also old\n```");
        assert_eq!(quoted(&s, "p", (Old, 15), (New, 14)).unwrap(), "`p:14`\n`````\n````\n`````");
        assert_eq!(quoted(&s, "p", (New, 15), (Old, 15)), None);
        let rows = shown(std::slice::from_ref(&s));
        assert_eq!(rows.iter().map(|row| (row.side, row.line)).collect::<Vec<_>>(), [(New, 12), (Old, 13), (Old, 14), (New, 13), (New, 14)]);
    }

    fn display<'a>(path: &'a str, text: &'a str) -> Vec<Shown<'a>> {
        text.split(' ').enumerate().map(|(i, text)| Shown { path, side: New, line: i + 1, text }).collect()
    }

    #[test]
    fn matches_use_neighbours_then_line_distance_then_order() {
        let before = display("x", "first focus last");
        let after = display("x", "other focus other first focus last");
        assert_eq!(place_now(&before, &after, 1), Some(4));
        let after = display("x", "focus other focus");
        assert_eq!(place_now(&before, &after, 1), Some(0));
        assert_eq!(place_now(&before, &display("x", "first last"), 1), Some(1));
        assert_eq!(place_now(&before, &display("x", "first"), 1), Some(0));
        assert_eq!(place_now(&before, &after, usize::MAX), None);
    }

    #[test]
    fn braces_need_support_on_nearby_lines() {
        let before = display("x", "first } last");
        assert_eq!(place_now(&before, &display("x", "other } last"), 1), Some(2));
        assert_eq!(place_now(&before, &display("x", "other } last first } last"), 1), Some(4));
        let mut after = display("x", "newer older");
        after[0].side = Old;
        after[0].line = 2;
        assert_eq!(place_now(&before, &after, 1), Some(1));
    }

    #[test]
    fn vanished_files_fall_forward_then_back() {
        let mut before = display("a", "one two");
        before.extend(display("b", "gone"));
        before.extend(display("c", "three four"));
        let mut after = display("a", "one two");
        assert_eq!(place_now(&before, &after, 2), Some(1));
        after.extend(display("c", "three four"));
        assert_eq!(place_now(&before, &after, 2), Some(2));
        assert_eq!(place_now(&before, &[], 2), None);
    }

    #[test]
    fn a_large_patch_keeps_its_place() {
        let mut patch = String::from("--- /dev/null\n+++ b/f\n@@ -0,0 +1,200000 @@\n");
        for i in 0..200_000 {
            let _ = writeln!(patch, "+line {}", i % 50000);
        }
        let start = std::time::Instant::now();
        let files = sections(&patch);
        let parsed = start.elapsed();
        let rows = shown(&files);
        let listed = start.elapsed();
        assert_eq!(rows.len(), 200_000);
        assert_eq!(place_now(&rows, &rows, 123456), Some(123456));
        let end = start.elapsed();
        eprintln!("200000 lines: sections {parsed:?}, shown {:?}, place_now {:?}", listed - parsed, end - listed);
        if !cfg!(debug_assertions) {
            assert!(end < std::time::Duration::from_secs(1));
        }
    }
}
