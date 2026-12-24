//! Find and settle Git conflict blocks without changing the surrounding text.

use std::ops::Range;

/// Lines are counted from 0, ends exclusive; the markers are in `whole` only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    /// The block including both outer markers.
    pub whole: Range<usize>,
    /// Lines on our side.
    pub ours: Range<usize>,
    /// Common ancestor lines in a diff3 block.
    pub base: Option<Range<usize>>,
    /// Lines on their side.
    pub theirs: Range<usize>,
    /// Trimmed label after `<<<<<<<`.
    pub ours_name: String,
    /// Trimmed label after `>>>>>>>`.
    pub theirs_name: String,
}

/// Which lines replace a conflict block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    /// Keep our lines.
    Ours,
    /// Keep their lines.
    Theirs,
    /// Keep our lines followed by theirs.
    Both,
}

fn label<'a>(line: &'a str, marker: &str) -> Option<&'a str> {
    let rest = line.strip_prefix(marker)?;
    (rest.is_empty() || rest.starts_with(' ')).then(|| rest.trim())
}

struct Start<'a> {
    line: usize,
    name: &'a str,
    base: Option<usize>,
    divider: Option<usize>,
    invalid: bool,
    saved: usize,
}

/// Find complete, non-nested conflicts in file order.
pub fn conflicts(text: &str) -> Vec<Conflict> {
    let mut found = Vec::new();
    let mut stack: Vec<Start<'_>> = Vec::new();
    for (i, raw) in text.split_terminator('\n').enumerate() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(name) = label(line, "<<<<<<<") {
            if let Some(parent) = stack.last_mut() {
                parent.invalid = true;
            }
            stack.push(Start { line: i, name, base: None, divider: None, invalid: false, saved: found.len() });
        } else if let Some(name) = label(line, ">>>>>>>") {
            let Some(start) = stack.pop() else { continue };
            // A later block is ours to skip only if the outer block actually closes.
            found.truncate(start.saved);
            if let Some(divider) = start.divider.filter(|_| !start.invalid) {
                found.push(Conflict {
                    whole: start.line..i + 1,
                    ours: start.line + 1..start.base.unwrap_or(divider),
                    base: start.base.map(|base| base + 1..divider),
                    theirs: divider + 1..i,
                    ours_name: start.name.to_owned(),
                    theirs_name: name.to_owned(),
                });
            }
        } else if let Some(start) = stack.last_mut() {
            if line == "=======" {
                start.invalid |= start.divider.replace(i).is_some();
            } else if label(line, "|||||||").is_some() {
                start.invalid |= start.divider.is_some() || start.base.replace(i).is_some();
            }
        }
    }
    found
}

/// The text with this conflict settled; the others stay. `None` when there is no such conflict.
pub fn settled(text: &str, conflict: usize, keep: Keep) -> Option<String> {
    let blocks = conflicts(text);
    let block = blocks.get(conflict)?;
    let lines: Vec<_> = text.split_inclusive('\n').collect();
    let ending = if lines.first()?.ends_with("\r\n") { "\r\n" } else { "\n" };
    let mut out = String::with_capacity(text.len());
    let ours = (keep != Keep::Theirs).then_some(block.ours.clone());
    let theirs = (keep != Keep::Ours).then_some(block.theirs.clone());
    for range in [Some(0..block.whole.start), ours, theirs, Some(block.whole.end..lines.len())].into_iter().flatten() {
        for line in lines.get(range)? {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push_str(ending);
            }
            out.push_str(line);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_base_is_not_part_of_either_choice() {
        let s = "pre\r\n<<<<<<<  here  \r\na\r\n||||||| base\r\nold\r\n=======\r\nb\n>>>>>>>  there\r\ntail";
        assert_eq!(conflicts(s), [Conflict { whole: 1..8, ours: 2..3, base: Some(4..5), theirs: 6..7, ours_name: "here".into(), theirs_name: "there".into() }]);
        assert_eq!(settled(s, 0, Keep::Both).unwrap(), "pre\r\na\r\nb\ntail");
        assert_eq!(settled(s, 0, Keep::Ours).unwrap(), "pre\r\na\r\ntail");
        assert_eq!(settled(s, 0, Keep::Theirs).unwrap(), "pre\r\nb\ntail");
        assert_eq!(settled(s, 1, Keep::Both), None);
    }

    #[test]
    fn only_the_chosen_block_changes() {
        let first = "<<<<<<<\na\n=======\n>>>>>>>\n";
        let s = format!("{first}<<<<<<<\n=======\nx\n>>>>>>>");
        assert_eq!(settled(&s, 1, Keep::Ours).unwrap(), first);
        assert_eq!(settled(&s, 1, Keep::Both).unwrap(), format!("{first}x\n"));
        assert_eq!(settled(first, 0, Keep::Theirs).unwrap(), "");
    }

    #[test]
    fn close_lookalikes_are_plain_text() {
        let s = "<<<<<<<x\n<<<<<<<<\n<<<<<<<\tname\n <<<<<<<\n<<<<<<<\n======= extra\n========\n||||||||\n=======\n>>>>>>>x\n>>>>>>>>\n>>>>>>>\r";
        let blocks = conflicts(s);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].ours, 5..8);
        assert_eq!(blocks[0].theirs, 9..11);
        assert!(conflicts("").is_empty());
    }

    #[test]
    fn broken_blocks_do_not_hide_later_ones() {
        let valid = "<<<<<<< good\n=======\n>>>>>>> ok\n";
        let s = format!("<<<<<<<\n{valid}=======\n>>>>>>>\n<<<<<<<\n=======\n=======\n>>>>>>>\n<<<<<<< unfinished\n{valid}");
        let blocks = conflicts(&s);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].whole, 11..14);
        assert_eq!(blocks[0].ours_name, "good");
    }
}
