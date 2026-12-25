//! One rule and one command. The two lists read the same rule differently, each toward the safe side (ADR 0031, decision 4): the
//! allowed list wants the command to begin with the rule's words, the forbidden list finds the program, its subcommands and the rule's
//! options wherever they stand and however they are written.

use mixdog_protocol::command_rules::RuleFault;

use super::Reading;
use super::Shell;
use super::parse::Word;

/// PowerShell's own short names, and the ones it has for the programs of other shells.
const ALIASES: [(&str, &str); 62] = [
    ("%", "foreach-object"),
    ("?", "where-object"),
    ("ac", "add-content"),
    ("cat", "get-content"),
    ("cd", "set-location"),
    ("chdir", "set-location"),
    ("clc", "clear-content"),
    ("cli", "clear-item"),
    ("clp", "clear-itemproperty"),
    ("copy", "copy-item"),
    ("cp", "copy-item"),
    ("cpi", "copy-item"),
    ("cpp", "copy-itemproperty"),
    ("curl", "invoke-webrequest"),
    ("del", "remove-item"),
    ("dir", "get-childitem"),
    ("echo", "write-output"),
    ("epcsv", "export-csv"),
    ("erase", "remove-item"),
    ("foreach", "foreach-object"),
    ("gc", "get-content"),
    ("gci", "get-childitem"),
    ("gi", "get-item"),
    ("gp", "get-itemproperty"),
    ("gps", "get-process"),
    ("gsv", "get-service"),
    ("icm", "invoke-command"),
    ("iex", "invoke-expression"),
    ("ii", "invoke-item"),
    ("irm", "invoke-restmethod"),
    ("iwr", "invoke-webrequest"),
    ("kill", "stop-process"),
    ("ls", "get-childitem"),
    ("md", "mkdir"),
    ("mi", "move-item"),
    ("move", "move-item"),
    ("mp", "move-itemproperty"),
    ("mv", "move-item"),
    ("ni", "new-item"),
    ("ps", "get-process"),
    ("rd", "remove-item"),
    ("ren", "rename-item"),
    ("ri", "remove-item"),
    ("rm", "remove-item"),
    ("rmdir", "remove-item"),
    ("rni", "rename-item"),
    ("rp", "remove-itemproperty"),
    ("sajb", "start-job"),
    ("saps", "start-process"),
    ("sasv", "start-service"),
    ("select", "select-object"),
    ("si", "set-item"),
    ("sl", "set-location"),
    ("sleep", "start-sleep"),
    ("sls", "select-string"),
    ("sp", "set-itemproperty"),
    ("spps", "stop-process"),
    ("spsv", "stop-service"),
    ("start", "start-process"),
    ("tee", "tee-object"),
    ("type", "get-content"),
    ("wget", "invoke-webrequest"),
];

/// Options with a short and a long name, for the programs whose slips cost the most: program, subcommand, letter, long name.
const LONG_NAMES: [(&str, &str, char, &str); 33] = [
    ("rm", "", 'r', "recursive"),
    ("rm", "", 'R', "recursive"),
    ("rm", "", 'r', "R"),
    ("rm", "", 'R', "r"),
    ("rm", "", 'f', "force"),
    ("cp", "", 'r', "recursive"),
    ("cp", "", 'R', "recursive"),
    ("cp", "", 'f', "force"),
    ("mv", "", 'f', "force"),
    ("ln", "", 'f', "force"),
    ("chmod", "", 'R', "recursive"),
    ("chown", "", 'R', "recursive"),
    ("chgrp", "", 'R', "recursive"),
    ("git", "push", 'f', "force"),
    ("git", "push", 'd', "delete"),
    ("git", "clean", 'f', "force"),
    ("git", "add", 'f', "force"),
    ("git", "add", 'A', "all"),
    ("git", "commit", 'a', "all"),
    ("git", "commit", 'n', "no-verify"),
    ("git", "checkout", 'f', "force"),
    ("git", "switch", 'f', "force"),
    ("git", "branch", 'd', "delete"),
    ("git", "branch", 'f', "force"),
    ("git", "tag", 'd', "delete"),
    ("git", "tag", 'f', "force"),
    ("git", "rm", 'f', "force"),
    ("git", "worktree", 'f', "force"),
    ("npm", "", 'g', "global"),
    ("pnpm", "", 'g', "global"),
    ("docker", "", 'f', "force"),
    ("podman", "", 'f', "force"),
    ("curl", "", 'k', "insecure"),
];

/// Programs that take a long option shortened to any beginning of it.
const SHORTENS: [&str; 7] = ["rm", "cp", "mv", "ln", "chmod", "chown", "chgrp"];

/// Programs whose options have one hyphen and many letters, so `-delete` is no bundle of `-d`, `-e`, `-l` and `-t`.
const ONE_HYPHEN: [&str; 22] = [
    "ant",
    "cc",
    "clang",
    "clang++",
    "ffmpeg",
    "ffprobe",
    "find",
    "g++",
    "gcc",
    "go",
    "gradle",
    "java",
    "javac",
    "ld",
    "mvn",
    "nmap",
    "openssl",
    "packer",
    "qemu-img",
    "terraform",
    "tofu",
    "xcodebuild",
];

/// The options of git before its subcommand that take the next word for their value.
const GIT_VALUES: [&str; 8] = ["-C", "-c", "--git-dir", "--work-tree", "--namespace", "--config-env", "--super-prefix", "--attr-source"];
/// Options that take no value, whatever the program is.
const NO_VALUE: [&str; 15] =
    ["-q", "-v", "-vv", "-y", "--debug", "--frozen", "--global", "--help", "--json", "--locked", "--offline", "--quiet", "--silent", "--verbose", "--version"];

/// The folder a program is written with, if it is, and the name it is known by.
fn split_program(text: &str, reading: Reading) -> (Option<&str>, String) {
    let (folder, name) = match text.rfind(['/', '\\']) {
        Some(at) => (Some(&text[..=at]), &text[at + 1..]),
        None => (None, text),
    };
    let mut name = if reading.folds() { name.to_lowercase() } else { name.to_owned() };
    // `npm` is a file `npm.cmd` there.
    let endings: &[&str] = if reading.folds() { &[".exe", ".cmd", ".bat", ".com"] } else { &[".exe"] };
    if let Some(bare) = endings.iter().find_map(|ending| name.strip_suffix(ending)).filter(|bare| !bare.is_empty()) {
        name.truncate(bare.len());
    }
    if reading.shell == Shell::PowerShell && folder.is_none() {
        name = alias_of(&name).to_owned();
    }
    (folder, name)
}

/// What a short name of PowerShell stands for; any other name stands for itself.
fn alias_of(name: &str) -> &str {
    ALIASES.binary_search_by_key(&name, |(short, _)| short).map_or(name, |at| ALIASES[at].1)
}

/// The name a command's program is known by.
pub(super) fn program_name(text: &str, reading: Reading) -> String {
    split_program(text, reading).1
}

fn is_cmdlet(program: &str, reading: Reading) -> bool {
    reading.shell == Shell::PowerShell && program.contains('-') && program.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Piece {
    Text(String),
    /// `*`
    Any,
}

/// A word of a rule.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
struct Pattern(Vec<Piece>);

impl Pattern {
    fn push(&mut self, c: char) {
        match self.0.last_mut() {
            Some(Piece::Text(text)) => text.push(c),
            _ => self.0.push(Piece::Text(c.into())),
        }
    }

    fn any(&mut self) {
        if self.0.last() != Some(&Piece::Any) {
            self.0.push(Piece::Any);
        }
    }

    /// The text, where no `*` stands in it.
    fn text(&self) -> Option<&str> {
        match self.0.as_slice() {
            [] => Some(""),
            [Piece::Text(text)] => Some(text),
            _ => None,
        }
    }

    fn begins_with(&self, c: char) -> bool {
        matches!(self.0.first(), Some(Piece::Text(text)) if text.starts_with(c))
    }

    fn folded(&self) -> Self {
        let fold = |piece: &Piece| match piece {
            Piece::Text(text) => Piece::Text(text.to_lowercase()),
            Piece::Any => Piece::Any,
        };
        Self(self.0.iter().map(fold).collect())
    }

    fn matches(&self, text: &str) -> bool {
        let mut rest = text;
        // Behind a `*` the next piece may stand anywhere, and the first place leaves the most for what follows. The last piece ends the
        // word.
        let mut anywhere = false;
        for (at, piece) in self.0.iter().enumerate() {
            let Piece::Text(wanted) = piece else {
                anywhere = true;
                continue;
            };
            if anywhere && at + 1 == self.0.len() {
                return rest.ends_with(wanted.as_str());
            }
            let found = if anywhere { rest.find(wanted.as_str()) } else { rest.starts_with(wanted.as_str()).then_some(0) };
            let Some(found) = found else { return false };
            rest = &rest[found + wanted.len()..];
            anywhere = false;
        }
        anywhere || rest.is_empty()
    }
}

/// A rule as a shell would hand its words on.
#[derive(Clone, Debug)]
pub(super) struct Rule {
    /// As the person wrote it.
    pub source: String,
    words: Vec<Pattern>,
    folded: Vec<Pattern>,
    /// What the program is known by, and the folder that the person wrote before it.
    program: Pattern,
    folder: Option<String>,
}

/// The words of a rule. They are read as the shell reads them, but nothing in them is a variable, and `*` is the rule's own.
fn words_of(source: &str, reading: Reading) -> Result<Vec<Pattern>, RuleFault> {
    let powershell = reading.shell == Shell::PowerShell;
    let source = if powershell { source.trim_start().strip_prefix("& ").unwrap_or(source) } else { source };
    let mut words = Vec::new();
    let mut word: Option<Pattern> = None;
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() && c != '\n' => words.extend(word.take()),
            '\n' | ';' | '|' | '&' | '<' | '>' | '(' | ')' => return Err(RuleFault::NotOneCommand),
            '\'' | '"' => {
                let word = word.get_or_insert_default();
                loop {
                    match chars.next() {
                        None => return Err(RuleFault::OpenQuote),
                        Some(end) if end == c => break,
                        Some('\\') if c == '"' && !powershell && matches!(chars.peek(), Some('"' | '\\' | '$' | '`')) => {
                            word.push(chars.next().unwrap_or('\\'))
                        }
                        Some(c) => word.push(c),
                    }
                }
            }
            '`' if !powershell => return Err(RuleFault::NotOneCommand),
            '\\' | '`' if (c == '`') == powershell => {
                let next = chars.peek().copied();
                // A path of Windows keeps its backslashes also where a POSIX shell runs.
                let escapes = !reading.windows || powershell || next.is_some_and(|c| !c.is_alphanumeric() && !matches!(c, '.' | '_' | '-'));
                let word = word.get_or_insert_default();
                match next.filter(|_| escapes) {
                    Some(next) => {
                        word.push(next);
                        chars.next();
                    }
                    None => word.push(c),
                }
            }
            '*' => word.get_or_insert_default().any(),
            c => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    Ok(words)
}

impl Rule {
    pub fn read(source: &str, reading: Reading) -> Result<Self, RuleFault> {
        let mut words = words_of(source, reading)?;
        words.retain(|word| word.text() != Some("--"));
        let first = words.first().ok_or(RuleFault::NoProgram)?;
        let sets_a_variable = first.0.first().is_some_and(|piece| match piece {
            Piece::Text(text) => text.split_once('=').is_some_and(|(name, _)| name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')),
            Piece::Any => false,
        });
        if first.text() == Some("") || first.begins_with('-') || first.begins_with('$') || sets_a_variable {
            return Err(RuleFault::NoProgram);
        }
        let folded: Vec<Pattern> = words.iter().map(|word| if reading.folds() { word.folded() } else { word.clone() }).collect();
        let (folder, program) = match first.text() {
            Some(text) => {
                let (folder, name) = split_program(text, reading);
                let mut program = Pattern::default();
                name.chars().for_each(|c| program.push(c));
                (folder.map(str::to_owned), program)
            }
            None => (None, folded[0].clone()),
        };
        Ok(Self { source: source.trim().to_owned(), words, folded, program, folder })
    }

    fn names_program(&self, text: &str, reading: Reading) -> bool {
        let (folder, name) = split_program(text, reading);
        // `./scripts/*` is a folder and any name in it.
        let whole = || if reading.folds() { self.program.matches(&text.to_lowercase()) } else { self.program.matches(text) };
        self.program.matches(&name) || (self.program.text().is_none() && folder.is_some() && whole())
    }

    /// How many words it has.
    pub fn len(&self) -> usize {
        self.words.len()
    }

    /// Whether the command begins with the rule's words.
    pub fn covers(&self, command: &[Word], reading: Reading) -> bool {
        let Some(program) = command.first().filter(|word| word.literal) else { return false };
        if command.len() < self.words.len() || !self.names_program(&program.text, reading) {
            return false;
        }
        // A rule that names a folder means the program there, and no other of its name.
        if let Some(folder) = &self.folder {
            let spelled = |folder: &str| if reading.folds() { folder.to_lowercase().replace('\\', "/") } else { folder.to_owned() };
            if spelled(folder) != spelled(split_program(&program.text, reading).0.unwrap_or("")) {
                return false;
            }
        }
        let cmdlet = is_cmdlet(&program_name(&program.text, reading), reading);
        // `-d` and `-D` are two options of a program also where its name knows no capital letters.
        let same = |word: &Word, at: usize| {
            if reading.folds() && (cmdlet || !word.text.starts_with('-')) {
                self.folded[at].matches(&word.text.to_lowercase())
            } else {
                self.words[at].matches(&word.text)
            }
        };
        command.iter().enumerate().take(self.words.len()).skip(1).all(|(at, word)| word.literal && same(word, at))
    }

    /// Whether the rule's word at `at` is a text without `*`.
    pub fn is_exact(&self, at: usize) -> bool {
        self.words.get(at).is_some_and(|word| word.text().is_some())
    }

    pub fn forbids(&self, command: &[Word], reading: Reading) -> bool {
        let Some((program, args)) = command.split_first() else { return false };
        if !self.names_program(&program.text, reading) {
            return false;
        }
        let args = Args {
            program: program_name(&program.text, reading),
            words: args.iter().map(|word| if reading.folds() { word.text.to_lowercase() } else { word.text.clone() }).collect(),
            reading,
        };
        let is_option = |word: &Pattern| match word.0.first() {
            Some(Piece::Text(text)) => args.is_option(text) || (text == "-" && word.0.len() > 1),
            _ => false,
        };
        // A word behind an option may be its value or the next operand. Both are tried: `-X DELETE` stands anywhere, `push -f origin` in
        // its order.
        let (mut options, mut operands) = (Vec::new(), Vec::new());
        let (mut pairs, mut behind_pairs) = (Vec::new(), Vec::new());
        let mut words = self.folded[1..].iter().peekable();
        while let Some(word) = words.next() {
            if !is_option(word) {
                operands.push(word);
                behind_pairs.push(word);
                continue;
            }
            options.push(word);
            match words.next_if(|next| !is_option(next)) {
                Some(value) => {
                    pairs.push((word, value));
                    operands.push(value);
                }
                None => pairs.push((word, word)),
            }
        }
        let anywhere = |option: &Pattern| args.words.iter().any(|word| args.names(option, word)) || args.has_letters(option);
        let paired = |(option, value): &(&Pattern, &Pattern)| if option == value { anywhere(option) } else { args.has_pair(option, value) };
        (options.iter().all(|option| anywhere(option)) && args.in_order(&operands)) || (pairs.iter().all(paired) && args.in_order(&behind_pairs))
    }
}

/// The words behind a program, as the forbidden list searches them.
struct Args {
    program: String,
    words: Vec<String>,
    reading: Reading,
}

impl Args {
    fn is_option(&self, word: &str) -> bool {
        let slash = |rest: &str| !rest.is_empty() && rest.split(':').next().is_some_and(|name| name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'?'));
        (word.len() > 1 && word.starts_with('-'))
            || (self.reading.folds() && word.strip_prefix('/').is_some_and(slash))
            // `cargo +nightly test`
            || (self.program == "cargo" && word.starts_with('+'))
    }

    /// Whether `word` is the option that the rule names, with a value behind `=` or without.
    fn names(&self, option: &Pattern, word: &str) -> bool {
        self.is_option(word) && (option.matches(word) || word.split_once('=').is_some_and(|(name, _)| option.matches(name)))
    }

    /// The option in another spelling: its letters in one bundle or in several, its long name for its short one, or a parameter of
    /// PowerShell cut short.
    fn has_letters(&self, option: &Pattern) -> bool {
        let Some(text) = option.text() else { return false };
        if is_cmdlet(&self.program, self.reading) {
            return self.has_parameters(text);
        }
        if let Some(name) = text.strip_prefix("--") {
            return self.has_long(name) || self.long_names().any(|(letter, long)| long == name && self.has_letter(letter));
        }
        let Some(letters) = text.strip_prefix('-') else { return false };
        let bundle = (1..=4).contains(&letters.len()) && letters.bytes().all(|b| b.is_ascii_alphabetic()) && !ONE_HYPHEN.contains(&self.program.as_str());
        let other_name = |letter: char| {
            self.long_names()
                .any(|(short, long)| short == letter && if long.len() == 1 { long.chars().any(|c| self.has_letter(c)) } else { self.has_long(long) })
        };
        bundle && letters.chars().all(|letter| self.has_letter(letter) || other_name(letter))
    }

    fn long_names(&self) -> impl Iterator<Item = (char, &'static str)> {
        let fits = |program: &str, subcommand: &str| program == self.program && (subcommand.is_empty() || self.words.iter().any(|word| word == subcommand));
        let folds = self.reading.folds();
        LONG_NAMES
            .iter()
            .filter(move |(program, subcommand, ..)| fits(program, subcommand))
            .map(move |(_, _, letter, long)| (if folds { letter.to_ascii_lowercase() } else { *letter }, *long))
    }

    fn has_letter(&self, letter: char) -> bool {
        // A long run of letters is a value glued to its option (`-psecret`) and no bundle.
        let bundle = |word: &str| {
            word.strip_prefix('-')
                .filter(|letters| letters.bytes().all(|b| b.is_ascii_alphabetic()) && (letters.len() <= 6 || SHORTENS.contains(&self.program.as_str())))
                .is_some_and(|letters| letters.contains(letter))
        };
        self.words.iter().any(|word| bundle(word))
    }

    fn has_long(&self, name: &str) -> bool {
        self.words.iter().any(|word| {
            let Some(given) = word.strip_prefix("--").map(|word| word.split('=').next().unwrap_or(word)) else { return false };
            given == name || (SHORTENS.contains(&self.program.as_str()) && !given.is_empty() && name.starts_with(given))
        })
    }

    /// A parameter may be cut short as long as one name fits. `rm -rf` means the two of `Remove-Item` by the letters that its namesake
    /// has.
    fn has_parameters(&self, option: &str) -> bool {
        let name = option.trim_start_matches(['-', '/']);
        let wanted: Vec<&str> = if self.program == "remove-item" && !name.is_empty() && name.bytes().all(|b| matches!(b, b'r' | b'f')) {
            name.chars().map(|letter| if letter == 'r' { "recurse" } else { "force" }).collect()
        } else {
            vec![name]
        };
        let given = |word: &String| word.strip_prefix('-').and_then(|word| word.split(':').next()).filter(|word| !word.is_empty()).map(str::to_owned);
        let given: Vec<String> = self.words.iter().filter_map(given).collect();
        wanted.iter().all(|wanted| given.iter().any(|given| wanted.starts_with(given.as_str()) || given.starts_with(wanted)))
    }

    /// The option with this value: behind it, glued to it or after `=`.
    fn has_pair(&self, option: &Pattern, value: &Pattern) -> bool {
        self.words.iter().enumerate().any(|(at, word)| {
            let glued = || {
                let option = option.text()?;
                let rest = word.strip_prefix(option)?;
                Some(rest.strip_prefix('=').unwrap_or(rest)).filter(|rest| !rest.is_empty())
            };
            (self.names(option, word) && self.words.get(at + 1).is_some_and(|next| value.matches(next))) || glued().is_some_and(|rest| value.matches(rest))
        })
    }

    /// Whether the word behind this option is its value, where that is known.
    fn takes_value(&self, option: &str, before_subcommand: bool) -> Option<bool> {
        if option.contains('=') || option.starts_with(['/', '+']) || NO_VALUE.contains(&option) {
            return Some(false);
        }
        (before_subcommand && self.program == "git").then(|| GIT_VALUES.iter().any(|value| value.eq_ignore_ascii_case(option)))
    }

    /// Whether the operands begin with the rule's, in its order, with options and their values between them passed over.
    fn in_order(&self, wanted: &[&Pattern]) -> bool {
        // Which numbers of the rule's operands can have been found before the word at hand; `true` twice in a row where it is not known
        // whether an option took a word.
        let mut found = vec![vec![false; wanted.len() + 1]; self.words.len() + 2];
        found[0][0] = true;
        let mut only_operands = false;
        for (at, word) in self.words.iter().enumerate() {
            let option = !only_operands && self.is_option(word) && word != "--";
            only_operands |= word == "--";
            for count in 0..wanted.len() {
                if !found[at][count] {
                    continue;
                }
                if word == "--" {
                    found[at + 1][count] = true;
                } else if option {
                    let takes = self.takes_value(word, count == 0);
                    found[at + 1][count] |= takes != Some(true);
                    found[at + 2][count] |= takes != Some(false);
                } else if wanted[count].matches(word) {
                    found[at + 1][count + 1] = true;
                }
            }
        }
        found.iter().any(|counts| counts[wanted.len()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_short_names_are_in_the_order_that_the_search_needs() {
        assert!(ALIASES.is_sorted_by_key(|(short, _)| *short));
    }

    #[test]
    fn a_star_stands_for_any_characters_within_a_word() {
        let word = |text: &str| words_of(text, Reading::POSIX).unwrap().remove(0);
        for (rule, text, fits) in [
            ("test:*", "test:unit", true),
            ("test:*", "test", false),
            ("*:unit", "test:unit", true),
            ("*a*b", "xaybab", true),
            ("*a*b", "xayba", false),
            ("a*a", "a", false),
            ("a*b*c", "abbc", true),
            ("*", "", true),
            ("'*'", "x", false),
            (r"\*", "*", true),
        ] {
            assert_eq!(word(rule).matches(text), fits, "{rule} {text}");
        }
    }
}
