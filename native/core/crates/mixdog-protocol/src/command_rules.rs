//! The person's lists of commands that always run and that never run (ADR 0031): how the settings write them, the text an agent
//! reads when one is refused, and what `commandRules/check` answers. The Settings page shows the same text, so there is one copy.

use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;

/// The section of the settings.
pub const SECTION: &str = "commandRules";

/// Both lists, as far as they read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CommandRules {
    pub allow: Vec<String>,
    pub deny: Vec<ForbiddenCommand>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForbiddenCommand {
    pub command: String,
    /// What the person tells the agent about it.
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CommandList {
    Allow,
    Deny,
}

/// Why a rule counts for nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum RuleFault {
    /// It is no text, or the section or list around it is none of its kind.
    Shape,
    /// A quote in it has no end.
    OpenQuote,
    /// It joins commands, redirects one or runs one within another: a rule is the words of a single command.
    NotOneCommand,
    /// It begins with a variable or an option, and no command is known by one.
    NoProgram,
}

/// A rule that counts for nothing, by its place in its list. It switches no other off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct IgnoredRule {
    pub list: CommandList,
    /// Counted from 0; without one the whole list does not read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<u32>,
    pub why: RuleFault,
}

fn filled(value: &Value) -> Option<String> {
    value.as_str().map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned)
}

/// An entry of the allowed list; `Ok(None)` for a blank one, which is no rule.
fn allowed(entry: &Value) -> Result<Option<String>, RuleFault> {
    if entry.is_string() { Ok(filled(entry)) } else { Err(RuleFault::Shape) }
}

/// An entry of the forbidden list. A bare text is one without a message, and a message that is no text is none: the command stays
/// forbidden either way.
fn forbidden(entry: &Value) -> Result<Option<ForbiddenCommand>, RuleFault> {
    if entry.is_string() {
        return Ok(filled(entry).map(|command| ForbiddenCommand { command, message: None }));
    }
    if !entry["command"].is_string() {
        return Err(RuleFault::Shape);
    }
    Ok(filled(&entry["command"]).map(|command| ForbiddenCommand { command, message: filled(&entry["message"]) }))
}

/// One list's rules with their places in it, and what of it does not read.
fn list<T>(section: &Value, key: &str, list: CommandList, read: fn(&Value) -> Result<Option<T>, RuleFault>) -> (Vec<(u32, T)>, Vec<IgnoredRule>) {
    let entries = match section.get(key) {
        None | Some(Value::Null) => return (Vec::new(), Vec::new()),
        Some(Value::Array(entries)) => entries,
        Some(_) => return (Vec::new(), vec![IgnoredRule { list, index: None, why: RuleFault::Shape }]),
    };
    let (mut rules, mut ignored) = (Vec::new(), Vec::new());
    for (index, entry) in (0..).zip(entries) {
        match read(entry) {
            Ok(Some(rule)) => rules.push((index, rule)),
            Ok(None) => {}
            Err(why) => ignored.push(IgnoredRule { list, index: Some(index), why }),
        }
    }
    (rules, ignored)
}

/// The section as it reads: every rule with its place in its list.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReadRules {
    pub allow: Vec<(u32, String)>,
    pub deny: Vec<(u32, ForbiddenCommand)>,
    pub ignored: Vec<IgnoredRule>,
}

/// Reads a `commandRules` section. No section is empty lists.
pub fn read(section: &Value) -> ReadRules {
    if !section.is_object() && !section.is_null() {
        let ignored = [CommandList::Allow, CommandList::Deny].map(|list| IgnoredRule { list, index: None, why: RuleFault::Shape });
        return ReadRules { ignored: ignored.into(), ..ReadRules::default() };
    }
    let (allow, mut ignored) = list(section, "allow", CommandList::Allow, allowed);
    let (deny, broken) = list(section, "deny", CommandList::Deny, forbidden);
    ignored.extend(broken);
    ReadRules { allow, deny, ignored }
}

/// How much of a forbidden command its refusal repeats. The agent knows what it asked for.
const PART_CHARS: usize = 300;

/// On one line, and not longer than [`PART_CHARS`]: a here-document or a script in quotes would bury the message.
fn one_line(text: &str) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match words.char_indices().nth(PART_CHARS) {
        Some((end, _)) => format!("{}…", &words[..end]),
        None => words,
    }
}

/// What the agent reads when a command is refused: `part` is the forbidden one of the commands in the call, `rule` the person's words
/// that forbid it, and `message` what they wrote beside them.
pub fn refusal_text(part: &str, rule: &str, message: Option<&str>) -> String {
    let next = match message.map(str::trim).filter(|message| !message.is_empty()) {
        Some(message) => format!(
            "Message from the user: {message}\n\
             Do not run it in another form. Follow the user's message; if it leaves no way on, stop and say so."
        ),
        None => "Do not run it in another form or reach the same result another way. \
                 Go on with what does not need it, or stop and say so."
            .to_owned(),
    };
    format!(
        "Error: this command is forbidden by the user's command permissions and was not run.\n\
         Forbidden: {} (rule: {})\n{next}",
        one_line(part),
        one_line(rule)
    )
}

/// Why a call was refused by the forbidden list, as its result carries it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandRuleHit {
    /// The rule as the person wrote it.
    pub rule: String,
    pub message: Option<String>,
}

/// What becomes of a command line by the lists, and by what Coy itself never runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CommandVerdict {
    /// Every command in it is on the allowed list: nobody is asked.
    Allowed,
    /// One command in it is on the forbidden list: none runs.
    Forbidden,
    /// No list forbids it, and Coy never runs it, not even where every command in it is allowed.
    Refused,
    /// Auto mode and the approvals decide, as without lists.
    Neither,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CommandPartState {
    Allowed,
    Forbidden,
    Neither,
    /// Not sure enough for the allowed list, whatever is on it. [`CommandPart::why`] says what stands in the way.
    Unreadable,
}

/// Why the allowed list cannot answer for a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CommandDoubt {
    /// A quote, a bracket or the line itself ends in the middle.
    Unfinished,
    /// The program is named by a variable, a pattern or another command.
    Program,
    /// It writes into a file.
    Output,
    /// It sets variables, for itself or for what follows.
    Variables,
    /// A loop, a condition, a function, a script block or an expression.
    Construct,
    /// It runs something that is not in the line, or with options that are not known here.
    Hidden,
}

/// One of the commands in a line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct CommandPart {
    pub text: String,
    pub state: CommandPartState,
    /// A rule the person can add for an uncovered command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposal: Option<String>,
    /// The rule that allows or forbids it, as the person wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<CommandDoubt>,
}

/// The answer of `commandRules/check`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct CommandCheck {
    pub verdict: CommandVerdict,
    /// The commands in the line, each followed by the ones it runs.
    pub parts: Vec<CommandPart>,
    /// What the agent would read of a line that does not run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The rules that count for nothing.
    pub ignored: Vec<IgnoredRule>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_broken_rule_is_left_out_and_switches_no_other_off() {
        let section = json!({
            "allow": ["npm test", 7, " ", " cargo test "],
            "deny": [{ "command": "git push --force", "message": " Ask me. " }, { "message": "x" }, { "command": "rm -rf", "message": 3 }, "dd", { "command": "" }],
        });
        let read = read(&section);
        assert_eq!(read.allow, [(0, "npm test".to_owned()), (3, "cargo test".to_owned())]);
        let forbidden = |command: &str, message: Option<&str>| ForbiddenCommand { command: command.into(), message: message.map(str::to_owned) };
        assert_eq!(read.deny, [(0, forbidden("git push --force", Some("Ask me."))), (2, forbidden("rm -rf", None)), (3, forbidden("dd", None))]);
        let ignored = |list, index| IgnoredRule { list, index: Some(index), why: RuleFault::Shape };
        assert_eq!(read.ignored, [ignored(CommandList::Allow, 1), ignored(CommandList::Deny, 1)]);
    }

    #[test]
    fn a_list_that_is_none_leaves_the_other_alone() {
        let whole = |list| IgnoredRule { list, index: None, why: RuleFault::Shape };
        let one = read(&json!({ "allow": "npm test", "deny": ["dd"] }));
        assert_eq!((one.deny.len(), one.ignored), (1, vec![whole(CommandList::Allow)]));
        assert_eq!(read(&json!([])).ignored, [whole(CommandList::Allow), whole(CommandList::Deny)]);
        assert_eq!(read(&Value::Null), ReadRules::default());
    }

    #[test]
    fn a_refusal_carries_the_persons_message_or_says_what_to_do_without_one() {
        assert_eq!(
            refusal_text("git push --force origin main", "git push --force", Some("Push without --force. If the branch has diverged, ask me.")),
            "Error: this command is forbidden by the user's command permissions and was not run.\n\
             Forbidden: git push --force origin main (rule: git push --force)\n\
             Message from the user: Push without --force. If the branch has diverged, ask me.\n\
             Do not run it in another form. Follow the user's message; if it leaves no way on, stop and say so."
        );
        assert_eq!(
            refusal_text("rm -rf build", "rm -rf", Some("  ")),
            "Error: this command is forbidden by the user's command permissions and was not run.\n\
             Forbidden: rm -rf build (rule: rm -rf)\n\
             Do not run it in another form or reach the same result another way. Go on with what does not need it, or stop and say so."
        );
    }

    #[test]
    fn a_long_command_is_named_on_one_short_line() {
        let text = refusal_text(&format!("dd <<EOF\n{}\nEOF", "가".repeat(400)), "dd", None);
        let named = text.lines().nth(1).unwrap();
        assert!(named.starts_with("Forbidden: dd <<EOF 가") && named.ends_with("가… (rule: dd)"), "{named}");
        assert_eq!(text.lines().count(), 3);
    }
}
