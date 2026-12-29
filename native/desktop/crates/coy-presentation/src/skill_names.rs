//! Where a text calls a skill: `$name` anywhere in it, or `/plugin:name` at its start. The core reads a prompt by the same rule
//! (`skill_mention_candidates` of mixdog-mcp).

use std::ops::Range;

use mixdog_view_model::display::skill_mentions::{is_in_markdown_code, is_reserved_mention_name};

/// The name of a skill with what stands before it, in bytes. `is_skill` knows which names mean something.
pub fn calls(text: &str, is_skill: impl Fn(&str) -> bool) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let begins = text.len() - text.trim_start().len();
    if let Some(command) = text[begins..].strip_prefix('/').and_then(|rest| rest.split_whitespace().next())
        && command.contains(':')
        && is_skill(command)
    {
        found.push(begins..begins + 1 + command.len());
    }
    let mut rest = 0;
    while let Some(sign) = text[rest..].find('$').map(|at| rest + at) {
        rest = sign + 1;
        let ahead = text[..sign].chars().next_back();
        if !ahead.is_none_or(|c| c.is_whitespace() || "([{\"'`".contains(c)) {
            continue;
        }
        let Some(name) = name_at(&text[rest..]).filter(|name| is_skill(name) && !is_reserved_mention_name(name)) else { continue };
        rest += name.len();
        if !is_in_markdown_code(text, text[..sign].encode_utf16().count() as i64) {
            found.push(sign..rest);
        }
    }
    found
}

fn is_own(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'
}

fn goes_on(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}

/// The name that begins here. One of a plugin has the plugin's name and a colon before its own.
fn name_at(text: &str) -> Option<&str> {
    let bytes = text.as_bytes();
    let run = |from: usize, of: fn(u8) -> bool| from + bytes[from..].iter().take_while(|b| of(**b)).count();
    let part = |b: u8| goes_on(b) || b == b'.';
    let mut end = run(0, part);
    let first = end;
    while bytes.get(end) == Some(&b':') && bytes.get(end + 1).is_some_and(|b| part(*b)) {
        end = run(end + 1, part);
    }
    if end == first {
        end = run(0, is_own);
    } else {
        // They end the sentence.
        end = text[..end].trim_end_matches('.').len();
    }
    (end > 0 && !text.starts_with('-') && !bytes.get(end).is_some_and(|b| goes_on(*b))).then(|| &text[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn called(text: &str) -> Vec<&str> {
        calls(text, |name| ["review", "demo:db:migrate", "path"].contains(&name)).into_iter().map(|range| &text[range]).collect()
    }

    #[test]
    fn a_skill_is_called_by_its_name_and_only_by_that() {
        assert_eq!(called("이걸 $review로 봐 줘"), ["$review"], "a particle ends a name");
        assert_eq!(called("Take $review: then $demo:db:migrate..."), ["$review", "$demo:db:migrate"]);
        assert_eq!(called("($review) $PATH $path $5 a$review $reviews $review_env $-review $"), ["$review"]);
        assert_eq!(called("`$review` and\n```\n$review\n```\n$review"), ["$review"], "in code it is a variable of a shell");
    }

    #[test]
    fn a_command_of_a_plugin_stands_at_the_start() {
        assert_eq!(called(" /demo:db:migrate main"), ["/demo:db:migrate"]);
        assert_eq!(called("/demo:db:drop"), Vec::<&str>::new());
        assert_eq!(called("run /demo:db:migrate"), Vec::<&str>::new());
        assert_eq!(called("/review"), Vec::<&str>::new());
    }
}
