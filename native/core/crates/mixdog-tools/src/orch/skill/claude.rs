//! Render text, never a shell command. Only Claude plugin files opt in.
use std::sync::LazyLock;

use regex::Regex;
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaudeTemplate {
    pub root: String,
    pub data: String,
    pub arguments: Vec<String>,
}

impl ClaudeTemplate {
    pub fn render(&self, body: &str, args: &str, dir: &str, session: &str) -> String {
        static TOKEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\\*)\$(ARGUMENTS\[([0-9]+)\]|[0-9]+|[a-zA-Z_][a-zA-Z_0-9-]*)").unwrap());
        static SHELL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)(?:^|\s)!`[^`\n]+`|^\s*```!").unwrap());
        let words = shlex::split(args).unwrap_or_else(|| args.split_whitespace().map(str::to_owned).collect());
        let mut received = false;
        let mut text = TOKEN
            .replace_all(body, |m: &regex::Captures<'_>| {
                let key = &m[2];
                let named = self.arguments.iter().position(|name| name == key);
                let index = m.get(3).map_or(key, |i| i.as_str()).parse::<usize>().ok();
                if index.is_none() && named.is_none() && key != "ARGUMENTS" {
                    return m[0].to_owned();
                }
                if &m[1] == "\\" {
                    return m[0][1..].to_owned();
                }
                let value = if key == "ARGUMENTS" {
                    args
                } else if let Some(word) = index.or(named).and_then(|i| words.get(i)) {
                    word
                } else {
                    return if named.is_some() { m[1].to_owned() } else { m[0].to_owned() };
                };
                received = true;
                format!("{}{value}", &m[1])
            })
            .into_owned();
        if !received && !args.is_empty() {
            text.push_str(&format!("\n\nARGUMENTS: {args}"));
        }
        text = text
            .replace("${CLAUDE_PLUGIN_ROOT}", &self.root)
            .replace("${CLAUDE_PLUGIN_DATA}", &self.data)
            .replace("${CLAUDE_SKILL_DIR}", &dir.replace('\\', "/"))
            .replace("${CLAUDE_SESSION_ID}", session);
        if SHELL.is_match(body) {
            text.push_str("\n\nCoy did not run the embedded commands; you may run them with your shell tool, subject to the user's permissions.");
        }
        // Compare revisions without storing arguments a second time or declaring every expansion an edit.
        let version = Sha256::digest(format!("{self:?}\n{dir}\n{body}"));
        format!("<!-- coy-template:{version:x} -->\n{text}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn render(body: &str, args: &str) -> String {
        ClaudeTemplate { root: "/root".into(), data: "/data".into(), arguments: vec!["subject".into(), "branch".into(), "missing".into()] }
            .render(body, args, "/dir", "thread")
            .split_once('\n')
            .unwrap()
            .1
            .to_owned()
    }
    #[test]
    fn arguments_are_positional_not_recursive() {
        assert_eq!(render("$subject $1 $ARGUMENTS[0] $missing:$2 $ARGUMENTS", "'two words' $0"), "two words $0 two words :$2 'two words' $0");
        assert_eq!(render(r"\$subject \$0 \$ARGUMENTS \\$0 \$other", "yes"), r"$subject $0 $ARGUMENTS \\yes \$other");
        assert_eq!(render("$3 $missing", "input"), "$3 \n\nARGUMENTS: input");
        assert_eq!(
            render("@file ${CLAUDE_PLUGIN_ROOT} ${CLAUDE_PLUGIN_DATA} ${CLAUDE_SKILL_DIR} ${CLAUDE_SESSION_ID}", "one two"),
            "@file /root /data /dir thread\n\nARGUMENTS: one two"
        );
    }
    #[test]
    fn shell_forms_stay_literal_with_one_notice() {
        for text in ["!`do not run`", "```!\nexit 1\n```", "first !`one` then !`two`"] {
            let out = render(text, "");
            assert!(out.starts_with(text));
            assert_eq!(out.matches("Coy did not run").count(), 1);
        }
        assert_eq!(render("KEY=!`literal`", ""), "KEY=!`literal`");
    }
}
