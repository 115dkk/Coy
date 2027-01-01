//! The person's lists of commands that always run and that never run (ADR 0031), and what they make of a command line. Nothing here
//! runs anything, reads a file or asks anybody.
//!
//! [`posix`], [`powershell`] and [`cmd`] take a line apart, [`carriers`] knows which programs run another command, [`matching`] holds a
//! rule against a command, and this module puts the answers together: one forbidden command forbids the line, and only a line whose
//! every command is on the allowed list is allowed.

use std::cell::Cell;
use std::cell::OnceCell;

use mixdog_protocol::command_rules::CommandCheck;
use mixdog_protocol::command_rules::CommandDoubt;
use mixdog_protocol::command_rules::CommandList;
use mixdog_protocol::command_rules::CommandPart;
use mixdog_protocol::command_rules::CommandPartState;
use mixdog_protocol::command_rules::CommandRules;
use mixdog_protocol::command_rules::CommandVerdict;
use mixdog_protocol::command_rules::IgnoredRule;
use mixdog_protocol::command_rules::ReadRules;
use mixdog_protocol::command_rules::refusal_text;
use serde_json::Value;

mod carriers;
mod cmd;
mod matching;
mod parse;
mod posix;
mod powershell;
mod proposal;
mod service;
#[cfg(test)]
mod tests;

pub use service::CommandRulesService;

use carriers::Load;
use matching::Rule;
use parse::Command;
use parse::Input;
use parse::Word;

use super::exec::CommandPolicy;
use super::exec::NodeCommandPolicy;

/// How often a command may run another one before nobody looks further.
const MOST_CARRIERS: usize = 12;
/// How many commands one line may hold. A line made to have more is not allowed by the list.
const MOST_COMMANDS: usize = 4_000;
/// How often one line is searched in a place where a command only may stand. One place can hold two others.
const MOST_GUESSES: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shell {
    Posix,
    PowerShell,
    /// Only behind `cmd /c`.
    Cmd,
}

/// How a line is read: the shell, and whether names know capital letters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reading {
    pub shell: Shell,
    pub windows: bool,
}

impl Reading {
    pub const POSIX: Self = Self { shell: Shell::Posix, windows: false };
    pub const POWERSHELL: Self = Self { shell: Shell::PowerShell, windows: true };

    /// As a conversation that begins now reads it, with `command` as the setting has it.
    pub fn configured(windows: bool, command: &str) -> Self {
        let kind = crate::exec::ShellKind::of_new(windows, command);
        Self { shell: if kind.powershell() { Shell::PowerShell } else { Shell::Posix }, windows }
    }

    /// The shell that a command gets on this computer.
    pub const fn of_this_computer() -> Self {
        if cfg!(windows) { Self::POWERSHELL } else { Self::POSIX }
    }

    /// Whether capital letters make no difference.
    fn folds(self) -> bool {
        self.windows || self.shell != Shell::Posix
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Judgement {
    Forbidden {
        /// The forbidden one of the commands in the line.
        part: String,
        /// The rule as the person wrote it.
        rule: String,
        message: Option<String>,
    },
    Allowed,
    /// The lists do not decide.
    Nothing,
}

/// A line's judgement, and what holds of each command in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Judged {
    pub judgement: Judgement,
    pub parts: Vec<CommandPart>,
}

/// Holds the line against the lists. A command that stands first in the line is judged first.
pub fn judge(line: &str, reading: Reading, rules: &CommandRules) -> Judged {
    let lists = Lists { rules, windows: reading.windows, read: Default::default() };
    let mut judge = Judge { lists: &lists, numbers: Cell::new(0), parts: Vec::new(), hit: None, left: MOST_COMMANDS, guesses: MOST_GUESSES };
    let commands = judge.taken_apart(line, reading.shell);
    judge.commands(&commands, Place { shell: reading.shell, depth: 0, named: None });
    let allowed = judge.left > 0 && !judge.parts.is_empty() && judge.parts.iter().all(|part| part.state == CommandPartState::Allowed);
    let judgement = judge.hit.unwrap_or(if allowed { Judgement::Allowed } else { Judgement::Nothing });
    Judged { judgement, parts: judge.parts }
}

/// Both lists as one shell reads them.
struct Read {
    allow: Vec<Rule>,
    deny: Vec<(Rule, Option<String>)>,
}

struct Lists<'a> {
    rules: &'a CommandRules,
    windows: bool,
    /// By [`Shell`]: a line of one shell can hold a text for another.
    read: [OnceCell<Read>; 3],
}

impl Lists<'_> {
    fn reading(&self, shell: Shell) -> Reading {
        Reading { shell, windows: self.windows }
    }

    fn of(&self, shell: Shell) -> &Read {
        // On Windows a person writes one list for conversations of both shells, and a rule with PowerShell's backtick is none to Bash. What either
        // shell makes of a rule is forbidden. Allowed is only what this one makes of it.
        let forbids: &[Shell] = match shell {
            Shell::Posix | Shell::PowerShell if self.windows => &[Shell::Posix, Shell::PowerShell],
            _ => std::slice::from_ref(&shell),
        };
        self.read[shell as usize].get_or_init(|| {
            let rule = |source: &str, shell: Shell| Rule::read(source, self.reading(shell)).ok();
            let deny = forbids.iter().flat_map(|shell| self.rules.deny.iter().map(move |entry| (entry, *shell)));
            Read {
                allow: self.rules.allow.iter().filter_map(|source| rule(source, shell)).collect(),
                deny: deny.filter_map(|(entry, shell)| Some((rule(&entry.command, shell)?, entry.message.clone()))).collect(),
            }
        })
    }
}

/// A rule of the allowed list that names a carrier together with what it runs, like `sudo systemctl restart`.
#[derive(Clone, Copy)]
struct Named<'r> {
    rule: &'r Rule,
    /// The rule's word that the command at hand begins with.
    from: usize,
    /// The rule has the whole text that a shell reads here, word for word.
    whole: bool,
}

/// Where a command stands.
#[derive(Clone, Copy)]
struct Place<'r> {
    shell: Shell,
    depth: usize,
    named: Option<Named<'r>>,
}

struct Judge<'r> {
    lists: &'r Lists<'r>,
    numbers: Cell<usize>,
    parts: Vec<CommandPart>,
    /// The first forbidden command.
    hit: Option<Judgement>,
    /// Of [`MOST_COMMANDS`].
    left: usize,
    /// Of [`MOST_GUESSES`].
    guesses: usize,
}

impl<'r> Judge<'r> {
    fn taken_apart(&self, text: &str, shell: Shell) -> Vec<Command> {
        match shell {
            Shell::Posix => posix::parse(text, &self.numbers),
            Shell::PowerShell => powershell::parse(text, &self.numbers),
            Shell::Cmd => cmd::parse(text, &self.numbers),
        }
    }

    fn commands(&mut self, commands: &[Command], place: Place<'r>) {
        for command in commands {
            self.command(command, commands, place);
        }
    }

    /// Judges one command and what it runs. `beside` are the ones it stands among, one of which may feed it.
    fn command(&mut self, command: &Command, beside: &[Command], place: Place<'r>) {
        if self.left == 0 {
            return;
        }
        self.left -= 1;
        let (lists, reading) = (self.lists, self.lists.reading(place.shell));
        let read = lists.of(place.shell);
        let forbidden = read.deny.iter().find(|(rule, _)| rule.forbids(&command.words, reading));
        let carried = carriers::carried(command, reading);
        let deeper = place.depth < MOST_CARRIERS;
        let doubt = command
            .doubt
            .or_else(|| command.words.first().is_some_and(|program| !program.literal).then_some(CommandDoubt::Program))
            .or(carried.doubt)
            .or_else(|| (!deeper && !carried.loads.is_empty()).then_some(CommandDoubt::Hidden));
        // Every rule that covers it: a short one may cover the carrier alone, and a longer one what it runs as well.
        let own = read.allow.iter().filter(|rule| rule.covers(&command.words, reading)).map(|rule| Named { rule, from: 0, whole: false });
        let covers: Vec<Named<'r>> = place.named.into_iter().chain(own).collect();
        let (state, rule) = match (forbidden, doubt, covers.first()) {
            (Some((rule, _)), ..) => (CommandPartState::Forbidden, Some(rule)),
            (None, Some(_), _) => (CommandPartState::Unreadable, None),
            (None, None, Some(named)) => (CommandPartState::Allowed, Some(named.rule)),
            (None, None, None) => (CommandPartState::Neither, None),
        };
        if let Some((rule, message)) = forbidden {
            self.hit.get_or_insert_with(|| Judgement::Forbidden { part: command.text.clone(), rule: rule.source.clone(), message: message.clone() });
        }
        let why = doubt.filter(|_| state == CommandPartState::Unreadable);
        let proposal = if state == CommandPartState::Neither && !carried.carrier { proposal::rule(&command.words, reading) } else { None };
        self.parts.push(CommandPart { text: command.text.clone(), state, rule: rule.map(|rule| rule.source.clone()), why, proposal });
        if !deeper {
            return;
        }
        for load in &carried.loads {
            self.load(load, command, beside, &covers, place);
        }
        for guess in &carried.guesses {
            if self.guesses == 0 {
                break;
            }
            self.guesses -= 1;
            let sure = self.parts.len();
            self.load(guess, command, beside, &[], place);
            // What only may stand there is told if it is forbidden, and is no part of the line otherwise.
            let guessed = self.parts.split_off(sure);
            self.parts.extend(guessed.into_iter().filter(|part| part.state == CommandPartState::Forbidden));
        }
    }

    fn load(&mut self, load: &Load, command: &Command, beside: &[Command], covers: &[Named<'r>], place: Place<'r>) {
        let within = |shell: Shell, named: Option<Named<'r>>| Place { shell, depth: place.depth + 1, named };
        match load {
            Load::Words { start, words } => {
                let named = covers.iter().find(|named| named.whole || named.rule.len() > named.from + start);
                let named = named.map(|named| Named { from: named.from + start, ..*named });
                let inner = Command { number: command.number, text: shown(words), words: words.clone(), doubt: None, input: command.input.clone() };
                self.command(&inner, beside, within(place.shell, named));
            }
            Load::Text { text, shell, word } => {
                // A `*` in the rule would let any other command through with the text.
                let has_text = |named: &&Named<'r>| named.whole || word.is_some_and(|at| named.rule.is_exact(named.from + at));
                let named = covers.iter().find(has_text).map(|named| Named { whole: true, ..*named });
                let commands = self.taken_apart(text, *shell);
                self.commands(&commands, within(*shell, named));
            }
            Load::Input { shell } => {
                let text = match &command.input {
                    Input::Text(text) => text.clone(),
                    Input::From(number) => beside.iter().find(|other| other.number == *number).map(printed).unwrap_or_default(),
                    Input::Unsaid | Input::File => return,
                };
                let commands = self.taken_apart(&text, *shell);
                self.commands(&commands, within(*shell, None));
            }
        }
    }
}

/// What a command writes, where the line tells it.
fn printed(command: &Command) -> String {
    let name = command.words.first().map(|program| program.text.rsplit(['/', '\\']).next().unwrap_or("").to_lowercase());
    match (name.as_deref(), &command.input) {
        (Some("echo" | "printf" | "write-output" | "write-host"), _) => {
            let words: Vec<&str> =
                command.words[1..].iter().map(|word| word.text.as_str()).skip_while(|word| matches!(*word, "-e" | "-n" | "-ne" | "-en")).collect();
            words.join(" ").replace("\\n", "\n")
        }
        (Some("cat" | "tee" | "get-content"), Input::Text(text)) => text.clone(),
        _ => String::new(),
    }
}

/// The words of a command that stands within another, as somebody would write it.
fn shown(words: &[Word]) -> String {
    let word = |word: &Word| {
        let plain = |c: char| c.is_alphanumeric() || "-_./\\:=+,@%$*?{}[]~!#^".contains(c);
        if word.text.chars().all(plain) || word.text.starts_with(['$', '`', '(']) {
            word.text.clone()
        } else if word.text.contains('\'') {
            format!("\"{}\"", word.text)
        } else {
            format!("'{}'", word.text)
        }
    };
    words.iter().map(word).collect::<Vec<_>>().join(" ").trim_end().to_owned()
}

/// The rules of a section that count, and the ones that count for nothing with their places.
pub fn read_rules(section: &Value, reading: Reading) -> (CommandRules, Vec<IgnoredRule>) {
    read_rules_for(section, reading, false)
}

/// A Windows settings file serves sessions of both kinds. The judge reads each retained rule again in the calling shell.
pub fn session_rules(section: &Value, reading: Reading) -> (CommandRules, Vec<IgnoredRule>) {
    read_rules_for(section, reading, reading.windows)
}

fn read_rules_for(section: &Value, reading: Reading, both: bool) -> (CommandRules, Vec<IgnoredRule>) {
    let ReadRules { allow, deny, mut ignored } = mixdog_protocol::command_rules::read(section);
    let mut counts = |list: CommandList, index: u32, command: &str| match Rule::read(command, reading) {
        Ok(_) => true,
        Err(_) if both && Rule::read(command, Reading { shell: Shell::Posix, windows: true }).is_ok() => true,
        Err(why) => {
            ignored.push(IgnoredRule { list, index: Some(index), why });
            false
        }
    };
    let rules = CommandRules {
        allow: allow.into_iter().filter(|(index, command)| counts(CommandList::Allow, *index, command)).map(|(_, command)| command).collect(),
        deny: deny.into_iter().filter(|(index, rule)| counts(CommandList::Deny, *index, &rule.command)).map(|(_, rule)| rule).collect(),
    };
    ignored.sort_by_key(|rule| (rule.list == CommandList::Deny, rule.index));
    (rules, ignored)
}

/// What the lists of a section, saved or not, would make of a command line.
pub fn check(line: &str, section: &Value, reading: Reading) -> CommandCheck {
    let (rules, ignored) = read_rules(section, reading);
    let Judged { judgement, parts } = judge(line, reading, &rules);
    let ours = || NodeCommandPolicy.evaluate(line).block_message();
    let (verdict, text) = match judgement {
        Judgement::Forbidden { part, rule, message } => (CommandVerdict::Forbidden, Some(refusal_text(&part, &rule, message.as_deref()))),
        // The shell's own policy comes after the lists, and no list lifts it.
        judgement => match (ours(), judgement) {
            (Some(refusal), _) => (CommandVerdict::Refused, Some(refusal)),
            (None, Judgement::Allowed) => (CommandVerdict::Allowed, None),
            (None, _) => (CommandVerdict::Neither, None),
        },
    };
    CommandCheck { verdict, parts, text, ignored }
}
