//! The two lists as the page changes them, without a window: what a typed or pasted text becomes, what a rule is marked with before an
//! agent meets it, and how the page shows what the agent will read. A change names the entries that it takes out and puts in, and is made
//! to the lists as they are when it is saved. So what somebody else has changed in them since the page was read stays.

pub use coy_presentation::settings::rules::*;
use mixdog_protocol::command_rules::{CommandCheck, CommandList, CommandPartState, IgnoredRule, RuleFault, refusal_text};
use std::ops::Range;

/// What a person has to know of a rule before they rely on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mark {
    /// It counts for nothing.
    Fault(RuleFault),
    /// It matches every command.
    Everything,
    /// The same command stands before it on this list.
    Double,
    /// On the allowed list: this rule of the forbidden list covers it.
    Overruled(String),
    /// On the forbidden list: the allowed list has the same command.
    AlsoAllowed,
}

/// Whether each word of the rule is a `*`.
fn is_everything(command: &str) -> bool {
    !command.trim().is_empty() && command.split_whitespace().all(|word| word.chars().all(|c| c == '*'))
}

/// The marks of both lists, each by the place of its rule. `answer` is what the core says of the same lists ([`question`]); what is
/// written alike is seen without it.
pub fn marks(rules: &Rules, answer: Option<&CommandCheck>) -> [Vec<(usize, Mark)>; 2] {
    let entries = LISTS.map(|list| rules.entries(list));
    let [allowed, forbidden] = &entries;
    // The first rule of the list that is written like the command.
    fn first<'a>(of: &'a [Entry], command: &str) -> Option<&'a str> {
        of.iter().filter_map(|entry| entry.command.as_deref()).find(|other| same(other, command))
    }
    let covered = |command: &str| {
        let parts = || answer.into_iter().flat_map(|answer| &answer.parts);
        let by_core = || parts().find(|part| part.state == CommandPartState::Forbidden && part.text.trim() == command)?.rule.as_deref();
        first(forbidden, command).or_else(by_core).map(str::to_owned)
    };
    let mark = |list: CommandList, before: &[Entry], entry: &Entry| {
        let Some(command) = &entry.command else { return Some(Mark::Fault(RuleFault::Shape)) };
        let is_this = |rule: &&IgnoredRule| rule.list == list && rule.index.is_some_and(|index| index as usize == entry.at);
        if let Some(rule) = answer.and_then(|answer| answer.ignored.iter().find(is_this)) {
            return Some(Mark::Fault(rule.why));
        }
        if is_everything(command) {
            return Some(Mark::Everything);
        }
        if first(before, command).is_some() {
            return Some(Mark::Double);
        }
        match list {
            CommandList::Allow => covered(command).map(Mark::Overruled),
            CommandList::Deny => first(allowed, command).map(|_| Mark::AlsoAllowed),
        }
    };
    let of =
        |list: CommandList, all: &[Entry]| all.iter().enumerate().filter_map(|(number, entry)| Some((entry.at, mark(list, &all[..number], entry)?))).collect();
    [of(CommandList::Allow, allowed), of(CommandList::Deny, forbidden)]
}

/// The line that asks the core for all marks at once: the allowed commands, one below the other. One that comes back as forbidden is
/// never allowed. A quote that is open would swallow those below it.
pub fn question(rules: &Rules) -> String {
    let closed = |command: &String| ['"', '\''].iter().all(|quote| command.matches(*quote).count() % 2 == 0);
    let commands: Vec<String> = rules.entries(CommandList::Allow).into_iter().filter_map(|entry| entry.command).filter(closed).collect();
    commands.join("\n")
}

/// What the agent reads when the rule forbids a command, and which parts of it the person has written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub text: String,
    pub own: Vec<Range<usize>>,
}

/// A character that nobody types.
const PROBE: &str = "\u{E000}";

/// `part` is the command that was forbidden. Where none was yet, the rule stands in for it.
pub fn preview(part: Option<&str>, command: &str, message: &str) -> Preview {
    let command = Some(command.trim()).filter(|command| !command.is_empty()).unwrap_or("…");
    let part = part.unwrap_or(command);
    let message = Some(message.trim()).filter(|message| !message.is_empty());
    let text = refusal_text(part, command, message);
    // Where the words stand is seen from the same text with something else in their place. To search for them would find Coy's own
    // words where a message is as short as "not".
    let place = |probe: String| {
        let start = probe.find(PROBE)?;
        let end = (start + PROBE.len() + text.len()).checked_sub(probe.len())?;
        (start < end && text.is_char_boundary(start) && text.is_char_boundary(end)).then_some(start..end)
    };
    let rule = place(refusal_text(part, PROBE, message)).filter(|_| command != "…");
    let message = message.and_then(|_| place(refusal_text(part, command, Some(PROBE))));
    Preview { own: rule.into_iter().chain(message).collect(), text }
}

#[cfg(test)]
mod tests {
    use CommandList::{Allow, Deny};
    use mixdog_protocol::command_rules::{CommandPart, CommandVerdict};

    use super::*;
    use serde_json::{Value, json};

    fn rules(section: Value) -> Rules {
        Rules::read(Some(section))
    }

    fn some() -> Rules {
        rules(json!({
            "allow": ["npm test", "git status"],
            "deny": [{ "command": "git push --force", "message": "Ask me." }, "dd"],
        }))
    }

    fn new(list: CommandList, at: usize, command: &str) -> Draft {
        Draft { list, at, was: None, command: command.into(), message: String::new() }
    }

    /// The rule in the place `at`, being written anew.
    fn edit(rules: &Rules, list: CommandList, at: usize, command: &str) -> Draft {
        let entry = rules.entries(list).into_iter().find(|entry| entry.at == at).unwrap();
        Draft { list, at, was: Some(entry.stored), command: command.into(), message: entry.message }
    }

    fn saved(draft: &Draft, rules: &Rules) -> Value {
        rules.clone().with(&draft.change(rules).unwrap()).0
    }

    #[test]
    fn a_line_is_offered_the_rules_that_its_other_commands_lack() {
        let part = |state: CommandPartState, proposal: Option<&str>| CommandPart {
            text: "x".into(),
            state,
            rule: None,
            why: None,
            proposal: proposal.map(str::to_owned),
        };
        let check = |verdict, parts| CommandCheck { verdict, parts, text: None, ignored: Vec::new() };
        let (allowed, neither) = (CommandPartState::Allowed, CommandPartState::Neither);
        let line = |parts| offered(&check(CommandVerdict::Neither, parts));
        assert_eq!(line(vec![part(allowed, None), part(neither, Some("cargo test")), part(neither, Some("cargo  test"))]), ["cargo test"]);
        // One of them is not for a button, and then the line would be asked about all the same.
        assert!(line(vec![part(neither, Some("cargo test")), part(neither, None)]).is_empty());
        assert!(line(vec![part(CommandPartState::Unreadable, Some("cargo test"))]).is_empty());
        assert!(line(["a", "b", "c", "d"].map(|rule| part(neither, Some(rule))).into()).is_empty());
        assert!(line(vec![]).is_empty());
        assert!(offered(&check(CommandVerdict::Refused, vec![part(neither, Some("cargo test"))])).is_empty());
    }

    #[test]
    fn a_new_command_is_stored_without_the_spaces_around_it() {
        let saved = saved(&new(Allow, 1, "  cargo   test "), &some());
        assert_eq!(saved["allow"], json!(["npm test", "cargo   test", "git status"]));
        assert_eq!(saved["deny"], some().0["deny"]);
        assert_eq!(super::tests::saved(&new(Deny, 9, "rm -rf"), &Rules::default()), json!({ "deny": [{ "command": "rm -rf" }] }));
    }

    #[test]
    fn each_line_of_a_paste_is_a_rule() {
        assert_eq!(commands_in(" npm ci \r\n\n\tnpm run lint\nnpm  ci\n"), ["npm ci", "npm run lint"]);
        let lines = "npm run lint\n\n git  status\nnpm ci\nnpm ci\n";
        assert_eq!(saved(&new(Allow, 2, lines), &some())["allow"], json!(["npm test", "git status", "npm run lint", "npm ci"]), "what is there stays once");
        // Into a rule that is being changed: the first line takes its place and has its message.
        let changed = saved(&edit(&some(), Deny, 0, "git push -f\nmkfs"), &some());
        assert_eq!(changed["deny"], json!([{ "command": "git push -f", "message": "Ask me." }, { "command": "mkfs" }, "dd"]));
        assert_eq!(new(Allow, 0, "npm test\ngit status").change(&some()), None);
    }

    #[test]
    fn a_command_is_on_a_list_once() {
        let draft = new(Allow, 2, "npm  test");
        assert_eq!(draft.double(&some()).map(|entry| entry.at), Some(0));
        assert_eq!(draft.change(&some()), None);
        assert!(new(Deny, 0, "npm test").double(&some()).is_none(), "the other list is another matter");
        assert!(edit(&some(), Allow, 0, "npm test").double(&some()).is_none(), "it is no double of itself");
        let quoted = rules(json!({ "allow": ["echo \"a  b\""] }));
        assert!(new(Allow, 1, "echo \"a b\"").double(&quoted).is_none(), "spaces within quotes are part of the command");
    }

    #[test]
    fn a_change_leaves_what_the_page_does_not_know() {
        let by_hand = rules(json!({ "later": 1, "allow": ["a", 7, " "], "deny": [{ "command": "dd", "since": "2026" }, "mkfs"] }));
        let entries = by_hand.entries(Allow);
        assert_eq!(entries.iter().map(|entry| (entry.at, entry.command.as_deref())).collect::<Vec<_>>(), [(0, Some("a")), (1, None)]);
        let mut draft = edit(&by_hand, Deny, 0, "dd");
        draft.message = " No.\nNever. ".into();
        let next = by_hand.clone().with(&draft.change(&by_hand).unwrap());
        assert_eq!(next.0, json!({ "later": 1, "allow": ["a", 7, " "], "deny": [{ "command": "dd", "since": "2026", "message": "No.\nNever." }, "mkfs"] }));
        let mut draft = edit(&next, Deny, 0, "dd");
        draft.message.clear();
        assert_eq!(saved(&draft, &next), by_hand.0, "without a message there is no field for one");
        assert_eq!(saved(&edit(&by_hand, Deny, 1, "mkfs.ext4"), &by_hand)["deny"][1], json!("mkfs.ext4"), "a bare text stays one");
    }

    #[test]
    fn nothing_is_saved_where_nothing_changed() {
        assert_eq!(edit(&some(), Deny, 0, " git push --force ").change(&some()), None);
        assert_eq!(edit(&some(), Deny, 1, "dd").change(&some()), None);
        assert_eq!(new(Allow, 0, " ").change(&some()), None);
    }

    #[test]
    fn an_emptied_rule_is_removed_and_comes_back_in_its_place() {
        let removal = edit(&some(), Deny, 0, "").change(&some()).unwrap();
        assert_eq!(removal, Change::removal(Deny, &some().entries(Deny)[0]));
        let without = some().with(&removal);
        assert_eq!(without.0["deny"], json!(["dd"]));
        assert_eq!(without.with(&removal.back()), some(), "with its message");
        let paste = new(Allow, 1, "a\nb").change(&some()).unwrap();
        assert_eq!(some().with(&paste).with(&paste.back()), some());
    }

    /// Another window, or a hand in the file, was faster.
    #[test]
    fn what_others_changed_meanwhile_stays() {
        let (removal, draft) = (Change::removal(Allow, &some().entries(Allow)[1]), edit(&some(), Allow, 0, "npm run test"));
        let change = draft.change(&some()).unwrap();
        let theirs = rules(json!({ "allow": ["first", "npm test", "git status", "last"], "deny": [] }));
        assert_eq!(theirs.clone().with(&removal).with(&change).0, json!({ "allow": ["first", "npm run test", "last"], "deny": [] }));
        // The rule that is being changed is another one now: theirs stays, and the person's comes beside it.
        let theirs = rules(json!({ "allow": ["npm test -- --watch"] }));
        assert_eq!(theirs.clone().with(&change).0["allow"], json!(["npm run test", "npm test -- --watch"]));
        assert_eq!(theirs.clone().with(&removal), theirs, "and what is gone already is not taken from another");
        assert_eq!(draft.place(&theirs), None);
    }

    /// The core was lost after it had written and before it could say so.
    #[test]
    fn a_change_that_was_on_its_way_is_not_made_twice() {
        let changes = [new(Allow, 2, "ls").change(&some()).unwrap(), Change::removal(Deny, &some().entries(Deny)[1])];
        let made = after(&some(), &changes, 0);
        assert_eq!(made.0["allow"], json!(["npm test", "git status", "ls"]));
        assert_eq!(after(&made, &changes, 2), made);
        assert_eq!(after(&some(), &changes, 2), made, "it was lost before, too");
    }

    #[test]
    fn places_follow_a_change() {
        let removal = Change { list: Allow, at: 1, out: vec![json!("b")], into: vec![] };
        assert_eq!([0, 1, 2, 5].map(|at| removal.moves(Allow, at)), [0, 1, 1, 4]);
        assert_eq!(removal.moves(Deny, 5), 5);
        assert_eq!([0, 1, 2].map(|at| removal.back().moves(Allow, at)), [0, 1, 3]);
    }

    #[test]
    fn what_is_no_list_is_told_and_goes_with_the_first_rule() {
        let broken = rules(json!({ "allow": "npm test", "deny": ["dd"] }));
        assert!(broken.is_broken(Allow) && !broken.is_broken(Deny) && broken.entries(Allow).is_empty());
        assert_eq!(saved(&new(Allow, 0, "ls"), &broken), json!({ "allow": ["ls"], "deny": ["dd"] }));
        let nothing = rules(json!([1]));
        assert!(LISTS.iter().all(|list| nothing.is_broken(*list)));
        assert_eq!(saved(&new(Deny, 0, "dd"), &nothing), json!({ "deny": [{ "command": "dd" }] }));
        assert!(!Rules::default().is_broken(Allow) && !rules(json!({ "allow": null })).is_broken(Allow));
    }

    fn answer(parts: &[(&str, Option<&str>)], ignored: &[(CommandList, u32, RuleFault)]) -> CommandCheck {
        let part = |(text, rule): &(&str, Option<&str>)| CommandPart {
            text: (*text).to_owned(),
            state: if rule.is_some() { CommandPartState::Forbidden } else { CommandPartState::Allowed },
            rule: rule.map(str::to_owned),
            why: None,
            proposal: None,
        };
        let ignored = ignored.iter().map(|(list, index, why)| IgnoredRule { list: *list, index: Some(*index), why: *why });
        CommandCheck { verdict: CommandVerdict::Neither, parts: parts.iter().map(part).collect(), text: None, ignored: ignored.collect() }
    }

    #[test]
    fn rules_that_contradict_each_other_are_marked_on_both_lists() {
        let both = rules(json!({ "allow": ["git push", "ls"], "deny": [{ "command": "git  push" }, "dd"] }));
        assert_eq!(marks(&both, None), [vec![(0, Mark::Overruled("git  push".into()))], vec![(0, Mark::AlsoAllowed)]]);
        // The core knows more: the forbidden rule is another one and covers it.
        let covered = rules(json!({ "allow": ["git push --force", "git push"], "deny": ["git push -f"] }));
        assert_eq!(question(&covered), "git push --force\ngit push");
        let answer = answer(&[("git push --force", Some("git push -f")), ("git push", None)], &[]);
        assert_eq!(marks(&covered, Some(&answer)), [vec![(0, Mark::Overruled("git push -f".into()))], vec![]]);
    }

    #[test]
    fn a_rule_without_effect_or_without_an_end_is_marked() {
        let odd = rules(json!({ "allow": ["*", "a && b", 5, "* *", "* --version"], "deny": ["dd", "", "dd", "say \"x"] }));
        let answer = answer(&[], &[(Allow, 1, RuleFault::NotOneCommand), (Deny, 3, RuleFault::OpenQuote)]);
        let [allowed, forbidden] = marks(&odd, Some(&answer));
        assert_eq!(allowed, [(0, Mark::Everything), (1, Mark::Fault(RuleFault::NotOneCommand)), (2, Mark::Fault(RuleFault::Shape)), (3, Mark::Everything)]);
        assert_eq!(forbidden, [(2, Mark::Double), (3, Mark::Fault(RuleFault::OpenQuote))]);
        assert_eq!(question(&rules(json!({ "allow": ["say \"x", "ls"] }))), "ls");
    }

    /// The core judges the lists with what is being written, and names a rule by its place in them.
    #[test]
    fn what_is_written_is_judged_in_its_place() {
        let (on, at) = new(Allow, 1, "a |").on(&some());
        assert_eq!((on.0["allow"].clone(), at), (json!(["npm test", "a |", "git status"]), 1));
        let (on, at) = edit(&some(), Deny, 0, "x").on(&some());
        assert_eq!((on.0["deny"].clone(), at), (json!([{ "command": "x", "message": "Ask me." }, "dd"]), 0));
        let (on, at) = new(Deny, 9, "").on(&some());
        assert_eq!((on.entries(Deny).len(), at), (2, 2), "an empty one has its place and is no rule");
    }

    fn own(preview: &Preview) -> Vec<&str> {
        preview.own.iter().map(|own| &preview.text[own.clone()]).collect()
    }

    #[test]
    fn the_preview_marks_the_persons_words_alone() {
        let shown = preview(None, " git push --force ", "Push without --force.\nIf it diverged, ask me.\n");
        assert_eq!(shown.text, refusal_text("git push --force", "git push --force", Some("Push without --force.\nIf it diverged, ask me.")));
        assert_eq!(own(&shown), ["git push --force", "Push without --force.\nIf it diverged, ask me."]);
        assert!(shown.text[..shown.own[0].start].ends_with("(rule: "), "the first of the two is the command that was forbidden");
        // Words that Coy's own have too.
        assert_eq!(own(&preview(Some("not -x"), "not", "not")), ["not", "not"]);
        assert!(preview(None, "x", "not").text[..preview(None, "x", "not").own[1].start].ends_with("Message from the user: "));
    }

    #[test]
    fn the_preview_of_a_rule_without_a_message_says_what_coy_says_then() {
        for message in ["", " \n"] {
            let shown = preview(None, "rm -rf", message);
            assert_eq!(shown.text, refusal_text("rm -rf", "rm -rf", None));
            assert_eq!(own(&shown), ["rm -rf"]);
        }
        let blank = preview(None, "", "");
        assert!(blank.own.is_empty() && blank.text.contains("(rule: …)"));
        let long = preview(None, &format!("echo {}", "가".repeat(400)), "x");
        assert!(own(&long)[0].ends_with('…') && own(&long)[1] == "x", "a long rule is cut as the agent gets it");
    }
}
