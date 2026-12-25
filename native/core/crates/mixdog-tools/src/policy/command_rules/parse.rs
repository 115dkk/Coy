//! A command line taken apart into its commands. The allowed list needs a reading that is sure, so whatever a reader does not know
//! whole leaves a [`CommandDoubt`] on the command it stands in. The forbidden list takes the same commands, doubted or not.

use std::cell::Cell;

use mixdog_protocol::command_rules::CommandDoubt;

/// How deep one command may stand within another (`$( $( … ) )`) before the reader goes on without nesting: a line of brackets must not
/// use up the stack.
pub(super) const MAX_DEPTH: usize = 24;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Word {
    /// Without its quotes and escapes; a variable stays as it is written.
    pub text: String,
    /// The program gets exactly this text: no variable, pattern or other command decides about it.
    pub literal: bool,
    /// Nothing in it is quoted or escaped, so it can be a word of the shell itself.
    pub bare: bool,
}

impl Word {
    pub fn literal(text: impl Into<String>) -> Self {
        Self { text: text.into(), literal: true, bare: false }
    }
}

/// What a command reads from its input.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(super) enum Input {
    /// Nothing that the line says.
    #[default]
    Unsaid,
    /// A here-document or a here-string.
    Text(String),
    File,
    /// What the command of this number writes.
    From(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Command {
    pub number: usize,
    /// As it stands in the line.
    pub text: String,
    /// The program and its arguments. Empty for what is no command by itself: a loop's head, a variable that is set.
    pub words: Vec<Word>,
    pub doubt: Option<CommandDoubt>,
    pub input: Input,
}

/// The command being read.
#[derive(Default)]
pub(super) struct Draft {
    pub start: Option<usize>,
    pub end: usize,
    pub words: Vec<Word>,
    pub doubt: Option<CommandDoubt>,
    pub input: Input,
    /// The commands within its words. They stand behind it.
    pub nested: Vec<Command>,
    /// Its words are the head of a loop or a choice, or the text of an expression, and name no program.
    pub no_program: bool,
    /// It is a text in quotes and nothing else, which PowerShell hands on as it is.
    pub value: Option<String>,
}

impl Draft {
    /// The first doubt is the one that is told.
    pub fn doubt(&mut self, why: CommandDoubt) {
        self.doubt.get_or_insert(why);
    }

    pub fn touch(&mut self, start: usize, end: usize) {
        self.start.get_or_insert(start);
        self.end = self.end.max(end);
    }

    pub fn is_untouched(&self) -> bool {
        self.start.is_none()
    }

    /// The command, where there is one, and the ones within it. Returns its number.
    pub fn finish(self, src: &[char], numbers: &Cell<usize>, out: &mut Vec<Command>) -> Option<usize> {
        let words = if self.no_program { Vec::new() } else { self.words };
        let mut number = None;
        if !words.is_empty() || self.doubt.is_some() {
            let start = self.start.unwrap_or(0).min(src.len());
            let text: String = src[start..self.end.clamp(start, src.len())].iter().collect();
            number = Some(numbers.replace(numbers.get() + 1));
            out.push(Command { number: numbers.get() - 1, text: text.trim().to_owned(), words, doubt: self.doubt, input: self.input });
        }
        out.extend(self.nested);
        number
    }
}

/// Whether a pattern of file names or a list in braces stands in `bare`, a word with every quoted character blanked.
pub(super) fn expands(bare: &str) -> bool {
    let after = |open: char| bare.find(open).map(|at| &bare[at + open.len_utf8()..]);
    bare.contains(['*', '?'])
        || bare.starts_with('~')
        || after('[').is_some_and(|rest| rest.contains(']'))
        || after('{').is_some_and(|rest| rest.rfind('}').is_some_and(|end| rest[..end].contains(',') || rest[..end].contains("..")))
}

/// Stands for a quoted character where only the unquoted ones count.
pub(super) const QUOTED: char = '\u{0}';

/// A word being read: its text, and beside it the same with every quoted character blanked.
#[derive(Default)]
pub(super) struct Spelling {
    pub text: String,
    pub bare: String,
    /// A variable or a command decides about a part of it.
    pub open: bool,
    pub any: bool,
}

impl Spelling {
    pub fn plain(&mut self, c: char) {
        self.text.push(c);
        self.bare.push(c);
        self.any = true;
    }

    pub fn quoted(&mut self, c: char) {
        self.text.push(c);
        self.bare.push(QUOTED);
    }

    pub fn into_word(self) -> Word {
        Word { literal: !self.open && !expands(&self.bare), bare: !self.open && self.text == self.bare, text: self.text }
    }
}
