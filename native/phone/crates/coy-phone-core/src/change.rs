//! A preview of the edit the person is being asked about. Only the arguments are known here, never the file on disk.

use serde_json::Value;

const LIMIT: usize = 2_000;

/// The first path and all the hunks. A patch can name more than one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    pub hunks: Vec<Hunk>,
    /// More lines were present than the preview can show.
    pub cut: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    pub path: String,
    /// Line numbers are relative to the excerpt when the call gives no file position.
    pub relative: bool,
    pub lines: Vec<ChangeLine>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeLine {
    pub kind: LineKind,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Context,
    Added,
    Removed,
}

#[derive(Default)]
struct Preview {
    hunks: Vec<Hunk>,
    count: usize,
    relative: bool,
    old: u32,
    new: u32,
    fresh: bool,
}

impl Preview {
    fn begin(&mut self, start: Option<(u32, u32)>) {
        self.fresh = true;
        self.relative = start.is_none();
        (self.old, self.new) = start.unwrap_or((1, 1));
    }

    fn push(&mut self, path: &str, kind: LineKind, text: &str) -> bool {
        self.count += 1;
        if self.count > LIMIT {
            return false;
        }
        if self.fresh {
            self.hunks.push(Hunk { path: path.into(), relative: self.relative, lines: Vec::new() });
            self.fresh = false;
        }
        let old = (kind != LineKind::Added).then_some(self.old);
        let new = (kind != LineKind::Removed).then_some(self.new);
        self.old = self.old.saturating_add(u32::from(old.is_some()));
        self.new = self.new.saturating_add(u32::from(new.is_some()));
        self.hunks.last_mut().expect("a hunk begins before its lines").lines.push(ChangeLine { kind, old, new, text: text.into() });
        true
    }

    fn finish(self) -> Option<Change> {
        let path = self.hunks.first()?.path.clone();
        Some(Change { path, hunks: self.hunks, cut: self.count > LIMIT })
    }
}

fn position(header: &str) -> Option<(u32, u32)> {
    let mut words = header.strip_prefix("@@ ")?.split_whitespace();
    let old = words.next()?.strip_prefix('-')?.split(',').next()?.parse().ok()?;
    let new = words.next()?.strip_prefix('+')?.split(',').next()?.parse().ok()?;
    Some((old, new))
}

fn patch(text: &str, fallback: &str, single: bool) -> Option<Change> {
    let mut preview = Preview::default();
    let mut lines = text.lines().peekable();
    let mut path = fallback;
    let mut inside = false;
    while let Some(line) = lines.next() {
        if !single
            && let Some(file) =
                line.strip_prefix("*** Update File: ").or_else(|| line.strip_prefix("*** Add File: ")).or_else(|| line.strip_prefix("*** Delete File: "))
        {
            path = file.trim();
            inside = true;
            preview.begin(None);
        } else if !single
            && let Some(old) = line.strip_prefix("--- ")
            && let Some(new) = lines.peek().and_then(|s| s.strip_prefix("+++ "))
        {
            let file =
                if new.split('\t').next()?.trim() == "/dev/null" { old.strip_prefix("a/").unwrap_or(old) } else { new.strip_prefix("b/").unwrap_or(new) };
            path = file.split('\t').next()?.trim();
            lines.next();
            inside = false;
        } else if line.starts_with("@@") {
            let start = position(line);
            inside = !single || start.is_some();
            preview.begin(start);
        } else if inside && !path.is_empty() {
            let kind = match line.as_bytes().first() {
                Some(b'+') => LineKind::Added,
                Some(b'-') => LineKind::Removed,
                Some(b' ') => LineKind::Context,
                _ => continue,
            };
            if !preview.push(path, kind, &line[1..]) {
                break;
            }
        }
    }
    preview.finish()
}

impl Change {
    // We already know the name, even when Git quoted it. A removed and an added line can look like a pair of file headers.
    pub(crate) fn unified(text: &str, path: &str) -> Option<Self> {
        patch(text, path, true)
    }

    pub(crate) fn read(tool: &str, body: &Value) -> Option<Self> {
        let args = body.get("args").unwrap_or(body);
        let path = ["file_path", "path", "filePath"].iter().find_map(|key| args[key].as_str()).unwrap_or_default();
        if matches!(tool, "apply_patch" | "edit")
            && let Some(text) = args["patch"].as_str()
        {
            return patch(text, path, false);
        }
        if !tool.eq_ignore_ascii_case("edit") || path.is_empty() {
            return None;
        }
        let old = args["old_string"].as_str().or_else(|| args["old_str"].as_str())?;
        let new = args["new_string"].as_str().or_else(|| args["new_str"].as_str())?;
        let mut preview = Preview::default();
        preview.begin(None);
        let removed = old.lines().map(|line| (LineKind::Removed, line));
        let added = new.lines().map(|line| (LineKind::Added, line));
        for (kind, line) in removed.chain(added) {
            if !preview.push(path, kind, line) {
                break;
            }
        }
        preview.finish()
    }
}
