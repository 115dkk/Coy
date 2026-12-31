use mixdog_protocol::command_rules::{CommandCheck, CommandList, CommandPartState, CommandVerdict};
use serde_json::{Value, json};

/// Both, in the order of the page.
pub const LISTS: [CommandList; 2] = [CommandList::Allow, CommandList::Deny];

pub fn name(list: CommandList) -> &'static str {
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

pub fn read(list: CommandList, at: usize, stored: &Value) -> Entry {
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
pub fn stored(list: CommandList, was: Option<&Value>, command: &str, message: &str) -> Value {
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
pub struct Rules(pub Value);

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

    pub fn all(&self, list: CommandList) -> &[Value] {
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
pub fn same(one: &str, other: &str) -> bool {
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

/// More rules than these are not for one button.
const OFFERED: usize = 3;

/// The rules that would let the line of `check` run without a question from now on; none where they would not, or where one of its
/// commands is for the person to judge on the page.
pub fn offered(check: &CommandCheck) -> Vec<String> {
    let mut rules: Vec<String> = Vec::new();
    for part in check.parts.iter().filter(|part| part.state != CommandPartState::Allowed) {
        match &part.proposal {
            Some(rule) if part.state == CommandPartState::Neither => {
                if !rules.iter().any(|other| same(other, rule)) {
                    rules.push(rule.clone());
                }
            }
            _ => return Vec::new(),
        }
    }
    if check.verdict == CommandVerdict::Neither && rules.len() <= OFFERED { rules } else { Vec::new() }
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
