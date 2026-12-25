//! The two lists as the page changes them, without a window: what a typed or pasted text becomes, what a rule is marked with before an
//! agent meets it, and how the page shows what the agent will read. A change names the entries that it takes out and puts in, and is made
//! to the lists as they are when it is saved. So what somebody else has changed in them since the page was read stays.

use std::ops::Range;

use mixdog_protocol::command_rules::{CommandCheck, CommandList, CommandPartState, IgnoredRule, RuleFault, refusal_text};
use serde_json::{Value, json};

/// Both, in the order of the page.
pub const LISTS: [CommandList; 2] = [CommandList::Allow, CommandList::Deny];

fn name(list: CommandList) -> &'static str {
    match list {
        CommandList::Allow => "allow",
        CommandList::Deny => "deny",
    }
}

/// An entry of a list.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Its place in the list as the settings have it, by which the core names a rule that counts for nothing.
    pub at: usize,
    /// `None` for one that is no command. Only somebody who writes the file by hand can make one.
    pub command: Option<String>,
    /// What the agent is told; empty on the allowed list.
    pub message: String,
    pub stored: Value,
}

fn read(list: CommandList, at: usize, stored: &Value) -> Entry {
    let command = match (list, stored) {
        (_, Value::String(command)) => Some(command.as_str()),
        (CommandList::Deny, stored) => stored["command"].as_str(),
        (CommandList::Allow, _) => None,
    };
    let message = stored["message"].as_str().filter(|_| list == CommandList::Deny).unwrap_or_default();
    Entry { at, command: command.map(|command| command.trim().to_owned()), message: message.trim().to_owned(), stored: stored.clone() }
}

pub fn command_of(list: CommandList, stored: &Value) -> Option<String> {
    read(list, 0, stored).command
}

/// The entry as the settings have it. What else somebody has written into `was` stays there.
fn stored(list: CommandList, was: Option<&Value>, command: &str, message: &str) -> Value {
    if list == CommandList::Allow || (message.is_empty() && was.is_some_and(Value::is_string)) {
        return json!(command);
    }
    let mut entry = was.filter(|was| was.is_object()).cloned().unwrap_or_else(|| json!({}));
    entry["command"] = json!(command);
    if message.is_empty() {
        entry.as_object_mut().map(|entry| entry.remove("message"));
    } else {
        entry["message"] = json!(message);
    }
    entry
}

/// The section `commandRules` of the settings.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Rules(Value);

impl Rules {
    pub fn read(section: Option<Value>) -> Self {
        Rules(section.unwrap_or_default())
    }

    pub fn value(&self) -> &Value {
        &self.0
    }

    /// Whether something stands in the place of the list that is none.
    pub fn is_broken(&self, list: CommandList) -> bool {
        !(self.0.is_null() || self.0.is_object()) || !matches!(self.0.get(name(list)), None | Some(Value::Null | Value::Array(_)))
    }

    /// How many entries the list has, with those that nobody sees.
    pub fn long(&self, list: CommandList) -> usize {
        self.all(list).len()
    }

    fn all(&self, list: CommandList) -> &[Value] {
        self.0.get(name(list)).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
    }

    /// The entries that a person sees. A blank one is no rule, and stays where it is.
    pub fn entries(&self, list: CommandList) -> Vec<Entry> {
        let all = self.all(list).iter().enumerate().map(|(at, stored)| read(list, at, stored));
        all.filter(|entry| entry.command.as_deref() != Some("")).collect()
    }

    /// The first entry with this command. It is the one that counts.
    pub fn find(&self, list: CommandList, command: &str) -> Option<Entry> {
        self.entries(list).into_iter().find(|entry| entry.command.as_deref().is_some_and(|other| same(other, command)))
    }

    /// The place of the entry nearest to `at` that is stored so.
    pub fn nearest(&self, list: CommandList, stored: &Value, at: usize) -> Option<usize> {
        let places = self.all(list).iter().enumerate().filter(|(_, other)| *other == stored);
        places.map(|(place, _)| place).min_by_key(|place| place.abs_diff(at))
    }

    /// The lists after the change. An entry that it takes out and that is there no more is left out of it, and what it puts in comes all
    /// the same.
    pub fn with(mut self, change: &Change) -> Self {
        let mut place = None;
        for gone in &change.out {
            if let Some(at) = self.nearest(change.list, gone, change.at) {
                self.0[name(change.list)].as_array_mut().map(|all| all.remove(at));
                place.get_or_insert(at);
            }
        }
        if change.into.is_empty() {
            return self;
        }
        if !self.0.is_object() {
            self.0 = json!({});
        }
        let list = &mut self.0[name(change.list)];
        if !list.is_array() {
            *list = json!([]);
        }
        if let Some(all) = list.as_array_mut() {
            let place = place.unwrap_or(change.at).min(all.len());
            all.splice(place..place, change.into.iter().cloned());
        }
        self
    }
}

/// The lists after several changes. The first `tried` were on their way to the core when it was lost or failed, and may have been made
/// already: those are not made twice.
pub fn after(rules: &Rules, changes: &[Change], tried: usize) -> Rules {
    let made = |change: &Change| {
        let there = |stored: &Value| rules.nearest(change.list, stored, change.at).is_some();
        change.into.iter().all(there) && !change.out.iter().any(there)
    };
    let open = changes.iter().enumerate().filter(|(number, change)| *number >= tried || !made(change));
    open.fold(rules.clone(), |rules, (_, change)| rules.with(change))
}

/// What the person has done to one of the lists.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub list: CommandList,
    /// Where, as the page had the list.
    pub at: usize,
    pub out: Vec<Value>,
    pub into: Vec<Value>,
}

impl Change {
    pub fn removal(list: CommandList, entry: &Entry) -> Self {
        Change { list, at: entry.at, out: vec![entry.stored.clone()], into: Vec::new() }
    }

    /// The one that undoes it.
    pub fn back(&self) -> Self {
        Change { list: self.list, at: self.at, out: self.into.clone(), into: self.out.clone() }
    }

    /// Where a place of the list is after it.
    pub fn moves(&self, list: CommandList, at: usize) -> usize {
        if list == self.list && self.at < at { (at + self.into.len()).saturating_sub(self.out.len()).max(self.at) } else { at }
    }
}

/// Whether two commands are written alike. Spaces between words do not matter, and within quotes they do.
fn same(one: &str, other: &str) -> bool {
    let literal = |text: &str| text.contains(['"', '\'', '\\', '`']);
    if literal(one) || literal(other) { one.trim() == other.trim() } else { one.split_whitespace().eq(other.split_whitespace()) }
}

/// The commands of a text, one a line, each of them once.
pub fn commands_in(text: &str) -> Vec<&str> {
    let mut commands: Vec<&str> = Vec::new();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        if !commands.iter().any(|command| same(command, line)) {
            commands.push(line);
        }
    }
    commands
}

/// A rule that is being written.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub list: CommandList,
    pub at: usize,
    /// The entry that it takes the place of; `None` for a new one.
    pub was: Option<Value>,
    pub command: String,
    pub message: String,
}

impl Draft {
    fn entry(&self) -> Value {
        stored(self.list, self.was.as_ref(), self.command.trim(), self.message.trim())
    }

    /// The other entry of its list with the same command: two of them would do no more than one.
    pub fn double(&self, rules: &Rules) -> Option<Entry> {
        let own = self.place(rules);
        rules.entries(self.list).into_iter().find(|entry| Some(entry.at) != own && entry.command.as_deref().is_some_and(|other| same(other, &self.command)))
    }

    /// Where the entry that it takes the place of is now.
    pub fn place(&self, rules: &Rules) -> Option<usize> {
        rules.nearest(self.list, self.was.as_ref()?, self.at)
    }

    /// What saving it does; `None` where it does nothing. An empty text removes the rule. Each line is a rule of its own: the first one
    /// has the place and the message, and what the list has already is left out.
    pub fn change(&self, rules: &Rules) -> Option<Change> {
        let at = self.place(rules).unwrap_or(self.at);
        let commands = commands_in(&self.command);
        let alone = |command: &&str| Draft { command: (*command).to_owned(), ..self.clone() }.double(rules).is_none();
        let fresh: Vec<&str> = commands.iter().copied().filter(alone).collect();
        if fresh.is_empty() && !commands.is_empty() {
            return None;
        }
        let into: Vec<Value> = fresh
            .iter()
            .enumerate()
            .map(
                |(at, command)| if at == 0 { stored(self.list, self.was.as_ref(), command, self.message.trim()) } else { stored(self.list, None, command, "") },
            )
            .collect();
        let out: Vec<Value> = self.was.iter().cloned().collect();
        (into != out).then_some(Change { list: self.list, at, out, into })
    }

    /// The lists as they would be with it, for the core to judge, and its place in them. A place is kept for one that is empty.
    pub fn on(&self, rules: &Rules) -> (Rules, usize) {
        let own = self.place(rules);
        let at = own.unwrap_or(self.at).min(rules.long(self.list));
        let out = own.and(self.was.clone()).into_iter().collect();
        (rules.clone().with(&Change { list: self.list, at, out, into: vec![self.entry()] }), at)
    }
}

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
