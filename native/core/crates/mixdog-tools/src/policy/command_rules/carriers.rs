//! Programs that run another command: `sudo`, `xargs`, `bash -c` and their like. Behind one stands a command of its own, which both lists
//! have to see. Where it begins depends on which options take a value, so each has a table. An option that is not in it makes the reading
//! unsure: the allowed list is out, and the forbidden list looks in both places.

use mixdog_protocol::command_rules::CommandDoubt;

use super::Reading;
use super::Shell;
use super::matching::program_name;
use super::parse::Command;
use super::parse::Input;
use super::parse::Word;

/// What a carrier runs.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Load {
    /// The words of its own command from `start` on.
    Words { start: usize, words: Vec<Word> },
    /// A text that a shell reads. `word` is its place, where it is one word of the command.
    Text { text: String, shell: Shell, word: Option<usize> },
    /// The same, from the input.
    Input { shell: Shell },
}

#[derive(Debug, Default)]
pub(super) struct Carried {
    pub carrier: bool,
    pub loads: Vec<Load>,
    /// Where a command may stand if the reading is wrong. The forbidden list alone looks there.
    pub guesses: Vec<Load>,
    /// Why nobody can be sure what runs.
    pub doubt: Option<CommandDoubt>,
}

impl Carried {
    fn hide(&mut self) {
        self.doubt.get_or_insert(CommandDoubt::Hidden);
    }

    fn words(&mut self, command: &[Word], start: usize) {
        if start < command.len() {
            self.loads.push(Load::Words { start, words: command[start..].to_vec() });
        }
    }

    fn guess(&mut self, command: &[Word], start: usize) {
        if start < command.len() {
            self.guesses.push(Load::Words { start, words: command[start..].to_vec() });
        }
    }
}

/// How the options of a carrier are read.
struct Options {
    names: &'static [&'static str],
    /// Letters that take a value: the rest of the word, or the next word.
    values: &'static str,
    /// Letters that take a value only when it is glued to them.
    glued: &'static str,
    flags: &'static str,
    /// Long names that take the next word, unless a value stands behind `=`.
    long_values: &'static [&'static str],
    long_flags: &'static [&'static str],
    /// How many words stand before the command: the time of `timeout`.
    before: usize,
    /// `NAME=value` may stand before the command.
    variables: bool,
}

const fn options(names: &'static [&'static str]) -> Options {
    Options { names, values: "", glued: "", flags: "", long_values: &[], long_flags: &[], before: 0, variables: false }
}

const CARRIERS: [Options; 22] = [
    Options {
        values: "CDghpRrTtUu",
        flags: "ABbEeHiKklNnPSsVv",
        long_values: &["user", "group", "prompt", "close-from", "host", "role", "type", "command-timeout", "other-user", "chdir", "chroot"],
        long_flags: &[
            "askpass",
            "background",
            "bell",
            "edit",
            "list",
            "login",
            "no-update",
            "non-interactive",
            "preserve-env",
            "preserve-groups",
            "remove-timestamp",
            "reset-timestamp",
            "set-home",
            "shell",
            "stdin",
            "validate",
        ],
        variables: true,
        ..options(&["sudo"])
    },
    Options { values: "uC", flags: "nsL", ..options(&["doas"]) },
    Options { long_values: &["user"], long_flags: &["disable-internal-agent", "keep-cwd"], ..options(&["pkexec"]) },
    Options { values: "ui", flags: "dknsw", long_values: &["user", "integrity"], long_flags: &["direct", "new", "system", "wait"], ..options(&["gsudo"]) },
    Options {
        values: "uC",
        flags: "i0v",
        long_values: &["unset", "chdir"],
        long_flags: &["ignore-environment", "null", "debug"],
        variables: true,
        ..options(&["env"])
    },
    Options { values: "n", flags: "0123456789", long_values: &["adjustment"], ..options(&["nice"]) },
    options(&["nohup", "chronic", "builtin"]),
    Options { flags: "cfw", long_flags: &["ctty", "fork", "wait"], ..options(&["setsid"]) },
    Options { flags: "p", ..options(&["command"]) },
    Options { values: "a", flags: "cl", ..options(&["exec"]) },
    Options { values: "fo", flags: "alpqv", long_values: &["format", "output"], long_flags: &["append", "portability", "verbose"], ..options(&["time"]) },
    Options {
        values: "ks",
        flags: "fpv",
        long_values: &["kill-after", "signal"],
        long_flags: &["foreground", "preserve-status", "verbose"],
        before: 1,
        ..options(&["timeout", "gtimeout"])
    },
    Options { values: "ioe", long_values: &["input", "output", "error"], ..options(&["stdbuf"]) },
    Options { values: "cn", flags: "t", long_values: &["class", "classdata"], long_flags: &["ignore"], ..options(&["ionice"]) },
    Options { flags: "abc", long_flags: &["all-tasks", "cpu-list"], before: 1, ..options(&["taskset"]) },
    Options { values: "TPD", flags: "abdfiorR", before: 1, ..options(&["chrt"]) },
    Options {
        long_values: &["reuid", "regid", "ruid", "euid", "rgid", "egid", "groups", "inh-caps", "ambient-caps", "bounding-set", "securebits", "pdeathsig"],
        long_flags: &["clear-groups", "keep-groups", "init-groups", "no-new-privs", "reset-env", "nnp"],
        ..options(&["setpriv"])
    },
    Options { flags: "dimsu", values: "tw", ..options(&["caffeinate"]) },
    Options {
        values: "nPLsEdaIJRS",
        glued: "ile",
        flags: "0rtpxo",
        long_values: &["max-args", "max-procs", "max-chars", "delimiter", "arg-file", "process-slot-var"],
        long_flags: &["null", "no-run-if-empty", "verbose", "interactive", "exit", "open-tty", "replace", "max-lines", "eof"],
        ..options(&["xargs"])
    },
    Options { long_values: &["groups", "userspec"], long_flags: &["skip-chdir"], before: 1, ..options(&["chroot"]) },
    options(&["busybox", "toybox"]),
    Options { flags: "alnp", values: "eis", ..options(&["xvfb-run"]) },
];

/// The same kind of program, but with options that are not known here. The allowed list never answers for them.
const WRAPPERS: [&str; 24] = [
    "catchsegv",
    "cpulimit",
    "dbus-run-session",
    "eatmydata",
    "entr",
    "faketime",
    "fakeroot",
    "firejail",
    "ltrace",
    "nsenter",
    "numactl",
    "parallel",
    "perf",
    "prlimit",
    "proxychains",
    "proxychains4",
    "rlwrap",
    "runcon",
    "strace",
    "systemd-run",
    "torsocks",
    "unbuffer",
    "unshare",
    "valgrind",
];

const SHELLS: [&str; 7] = ["bash", "sh", "dash", "zsh", "ksh", "ash", "fish"];

fn sets_a_variable(text: &str) -> bool {
    text.split_once('=')
        .is_some_and(|(name, _)| name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
}

/// What `command` runs besides itself, or nothing where it is no carrier.
pub(super) fn carried(command: &Command, reading: Reading) -> Carried {
    let words = &command.words;
    let Some(program) = words.first() else { return Carried::default() };
    let name = program_name(&program.text, reading).to_lowercase();
    let powershell_calls = reading.shell == Shell::PowerShell;
    let options = CARRIERS.iter().find(|options| options.names.contains(&name.as_str()));
    let mut carried = match name.as_str() {
        name if let Some(options) = options => behind_options(words, options, name),
        name if WRAPPERS.contains(&name) => wrapper(words),
        name if SHELLS.contains(&name) => shell(command, name),
        "powershell" | "pwsh" => powershell(command, name == "powershell"),
        "cmd" => cmd(words),
        "find" | "gfind" => find(words),
        "fd" | "fdfind" => fd(words),
        "eval" => joined(words, 1, Shell::Posix),
        "watch" => watch(words),
        "su" | "runuser" | "script" => text_of_option(words, &["-c", "--command", "--session-command"], Shell::Posix),
        "flock" => flock(words),
        "trap" => first_text(words),
        "source" | "." => {
            let mut carried = Carried::default();
            carried.guess(words, 1);
            carried
        }
        "ssh" => ssh(words),
        "wsl" => wsl(words),
        "invoke-expression" if powershell_calls => return Carried { carrier: true, ..first_argument(words, "command") },
        "start-process" if powershell_calls => start_process(words),
        "call" | "start" if reading.shell == Shell::Cmd => started(words),
        _ => return Carried::default(),
    };
    carried.carrier = true;
    // PowerShell drops double quotes on the way to a program, and what stood between them is read as commands there.
    let loses_quotes = |load: &Load| matches!(load, Load::Text { text, .. } if text.contains('"'));
    if powershell_calls && carried.loads.iter().any(loses_quotes) {
        carried.hide();
    }
    carried
}

/// The command behind the options of a carrier like `sudo`.
fn behind_options(words: &[Word], options: &Options, name: &str) -> Carried {
    let mut carried = Carried::default();
    let (mut at, mut before) = (1, options.before);
    let mut only_words = false;
    // What `xargs` puts in the place of its mark is in no line.
    let mut mark: Option<String> = None;
    while let Some(word) = words.get(at) {
        let text = word.text.as_str();
        if !word.literal && !only_words {
            carried.hide();
            carried.guess(words, at + 1);
        }
        if !only_words && text == "--" {
            only_words = true;
            at += 1;
        } else if let Some(long) = text.strip_prefix("--").filter(|_| !only_words) {
            let (long, value) = long.split_once('=').map_or((long, None), |(long, value)| (long, Some(value)));
            let takes_value = options.long_values.contains(&long);
            if name == "env" && long == "split-string" {
                carried.hide();
                carried.guesses.push(Load::Text { text: value.map_or_else(|| join(words, at + 1), str::to_owned), shell: Shell::Posix, word: None });
                return carried;
            }
            if !takes_value && !options.long_flags.contains(&long) {
                carried.hide();
                if value.is_none() {
                    carried.guess(words, at + 2);
                }
            }
            if long == "replace" {
                mark = Some(value.unwrap_or("{}").to_owned());
            }
            at += if takes_value && value.is_none() { 2 } else { 1 };
        } else if text.len() > 1 && text.starts_with('-') && !only_words {
            let mut taken = 1;
            for (place, letter) in text[1..].char_indices() {
                let rest = &text[1 + place + letter.len_utf8()..];
                if name == "env" && letter == 'S' {
                    carried.hide();
                    let text = format!("{rest} {}", join(words, at + 1));
                    carried.guesses.push(Load::Text { text, shell: Shell::Posix, word: None });
                    return carried;
                }
                if name == "command" && matches!(letter, 'v' | 'V') {
                    // It says what the name stands for, and runs nothing.
                    return Carried::default();
                }
                if options.values.contains(letter) || options.glued.contains(letter) {
                    if name == "xargs" && matches!(letter, 'I' | 'J' | 'i') {
                        let value = if rest.is_empty() && letter != 'i' { words.get(at + 1).map_or("", |word| &word.text) } else { rest };
                        mark = Some(if value.is_empty() { "{}".to_owned() } else { value.to_owned() });
                    }
                    taken = if rest.is_empty() && options.values.contains(letter) { 2 } else { 1 };
                    break;
                }
                if !options.flags.contains(letter) {
                    carried.hide();
                    carried.guess(words, at + 2);
                    break;
                }
            }
            at += taken;
        } else if options.variables && sets_a_variable(text) {
            carried.doubt.get_or_insert(CommandDoubt::Variables);
            at += 1;
        } else if name == "env" && text == "-" {
            at += 1;
        } else if before > 0 {
            before -= 1;
            at += 1;
        } else {
            break;
        }
    }
    // `time { …; }`
    while name == "time" && words.get(at).is_some_and(|word| word.bare && matches!(word.text.as_str(), "{" | "!")) {
        at += 1;
    }
    carried.words(words, at);
    match mark {
        Some(mark) => open_marks(&mut carried, &mark),
        // Without a mark the words from the input stand behind the command's own.
        None if name == "xargs" => {
            if let Some(Load::Words { words, .. }) = carried.loads.first_mut() {
                words.push(Word { text: String::new(), literal: false, bare: false });
            }
        }
        None => {}
    }
    carried
}

/// Words with `mark` in them are filled in later.
fn open_marks(carried: &mut Carried, mark: &str) {
    for load in &mut carried.loads {
        if let Load::Words { words, .. } = load {
            words.iter_mut().filter(|word| word.text.contains(mark)).for_each(|word| word.literal = false);
        }
    }
}

fn join(words: &[Word], from: usize) -> String {
    words.iter().skip(from).map(|word| word.text.as_str()).collect::<Vec<_>>().join(" ")
}

/// The words from `from` on, put together again for a shell to read.
fn joined(words: &[Word], from: usize, shell: Shell) -> Carried {
    let mut carried = Carried::default();
    if words.len() <= from {
        return carried;
    }
    if !words[from..].iter().all(|word| word.literal) {
        carried.hide();
    }
    carried.loads.push(Load::Text { text: join(words, from), shell, word: (words.len() == from + 1).then_some(from) });
    carried
}

/// One word that a shell reads.
fn text_at(words: &[Word], at: usize, shell: Shell) -> Carried {
    let mut carried = Carried::default();
    if let Some(word) = words.get(at) {
        if !word.literal {
            carried.hide();
        }
        carried.loads.push(Load::Text { text: word.text.clone(), shell, word: Some(at) });
    }
    carried
}

/// `bash -lc '…'`, `bash script.sh`, or `bash` that reads its input.
fn shell(command: &Command, name: &str) -> Carried {
    let words = &command.words;
    // Its language is another one.
    let mut unsure = name == "fish";
    let (mut runs_text, mut reads_input) = (false, false);
    let mut at = 1;
    while let Some(word) = words.get(at) {
        let text = word.text.as_str();
        // A variable can hold `-c` or the name of any script.
        unsure |= !word.literal;
        if text == "--" || text == "-" {
            at += 1;
            break;
        }
        if text == "--rcfile" || text == "--init-file" {
            unsure = true;
            at += 2;
        } else if text == "--command" {
            runs_text = true;
            at += 1;
        } else if text.starts_with("--") {
            unsure |= !matches!(text, "--login" | "--noprofile" | "--norc" | "--posix");
            at += 1;
        } else if text.len() > 1 && text.starts_with(['-', '+']) {
            runs_text |= text.starts_with('-') && text.contains('c');
            reads_input |= text.starts_with('-') && text.contains('s');
            unsure |= !text[1..].chars().all(|letter| "abcefhilmnoprstuvxBCEHPO".contains(letter));
            // `-o pipefail`
            at += if text.ends_with(['o', 'O']) { 2 } else { 1 };
        } else {
            break;
        }
    }
    let mut carried = if runs_text {
        text_at(words, at, Shell::Posix)
    } else if at < words.len() && !reads_input {
        // A script. Nobody sees into it, but it has a name, and `bash deploy.sh` runs what `./deploy.sh` does.
        let mut carried = Carried::default();
        carried.guess(words, at);
        carried
    } else {
        from_input(command, Shell::Posix)
    };
    if unsure {
        carried.hide();
    }
    carried
}

/// A shell without a script runs what comes in.
fn from_input(command: &Command, shell: Shell) -> Carried {
    let mut carried = Carried::default();
    if command.input != Input::Unsaid {
        carried.hide();
        carried.guesses.push(Load::Input { shell });
    }
    carried
}

fn powershell(command: &Command, reads_command_first: bool) -> Carried {
    let words = &command.words;
    let mut carried = Carried::default();
    let mut at = 1;
    while let Some(word) = words.get(at) {
        let text = word.text.as_str();
        let Some(name) = text.strip_prefix(['-', '/']).filter(|name| !name.is_empty()).map(str::to_lowercase) else {
            // Windows PowerShell takes the first word for a command, and its successor for a file.
            carried = joined(words, at, Shell::PowerShell);
            if !reads_command_first {
                carried.hide();
                carried.guesses.append(&mut carried.loads);
            }
            return carried;
        };
        // Every name may be cut short, and a few have one of two letters besides.
        let is = |full: &str, least: usize| name.len() >= least && full.starts_with(&name);
        if is("command", 1) || name == "commandwithargs" || name == "cwa" {
            if words.get(at + 1).is_some_and(|word| word.text == "-") {
                return from_input(command, Shell::PowerShell);
            }
            let mut behind = joined(words, at + 1, Shell::PowerShell);
            behind.doubt = behind.doubt.or(carried.doubt);
            return behind;
        }
        if is("encodedcommand", 1) || name == "ec" {
            carried.hide();
            if let Some(text) = words.get(at + 1).and_then(|word| decoded(&word.text)) {
                carried.guesses.push(Load::Text { text, shell: Shell::PowerShell, word: None });
            }
            return carried;
        }
        if is("file", 1) {
            return carried;
        }
        let takes_value = is("executionpolicy", 2)
            || name == "ep"
            || is("windowstyle", 1)
            || is("workingdirectory", 2)
            || name == "wd"
            || is("inputformat", 2)
            || is("outputformat", 1)
            || is("version", 1)
            || is("configurationname", 7)
            || is("psconsolefile", 2);
        let known =
            takes_value || is("noprofile", 3) || is("noninteractive", 4) || is("nologo", 3) || is("noexit", 3) || matches!(name.as_str(), "sta" | "mta");
        if !known || name == "version" || name.starts_with("psc") || name.starts_with("conf") {
            carried.hide();
        }
        at += if takes_value { 2 } else { 1 };
    }
    let input = from_input(command, Shell::PowerShell);
    carried.doubt = carried.doubt.or(input.doubt);
    carried.guesses.extend(input.guesses);
    carried
}

/// The script of `-EncodedCommand`: UTF-16 in Base64.
fn decoded(text: &str) -> Option<String> {
    let bytes = crate::exec::scan::decode_base64_lenient(text.as_bytes());
    let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
    (!units.is_empty()).then(|| String::from_utf16_lossy(&units))
}

fn cmd(words: &[Word]) -> Carried {
    let mut unsure = false;
    for (at, word) in words.iter().enumerate().skip(1) {
        // Git Bash wants `//c` for `/c`.
        let switch = word.text.to_lowercase().replace("//", "/");
        let Some(name) = switch.strip_prefix('/') else { break };
        if name.starts_with(['c', 'k', 'r']) {
            // `/cdel x`: the command may begin in the same word.
            let glued = &word.text[word.text.len() - (name.len() - 1)..];
            let mut carried = if glued.is_empty() { joined(words, at + 1, Shell::Cmd) } else { Carried::default() };
            if !glued.is_empty() {
                carried.guesses.push(Load::Text { text: format!("{glued} {}", join(words, at + 1)), shell: Shell::Cmd, word: None });
            }
            if unsure || !glued.is_empty() {
                carried.hide();
            }
            return carried;
        }
        unsure |= !matches!(name, "d" | "s" | "q");
    }
    Carried::default()
}

/// The commands behind `-exec` and its like, each up to `;` or `+`.
fn find(words: &[Word]) -> Carried {
    let mut carried = Carried::default();
    let mut at = 1;
    while at < words.len() {
        if matches!(words[at].text.as_str(), "-exec" | "-execdir" | "-ok" | "-okdir") {
            let start = at + 1;
            let ends = |at: usize| words[at].text == ";" || (words[at].text == "+" && words[at - 1].text == "{}");
            let end = (start..words.len()).find(|&at| ends(at)).unwrap_or(words.len());
            carried.words(&words[..end], start);
            at = end;
        }
        if words.get(at).is_some_and(|word| word.text.starts_with("-fprint") || word.text == "-fls") {
            carried.doubt.get_or_insert(CommandDoubt::Output);
        }
        at += 1;
    }
    open_marks(&mut carried, "{}");
    carried
}

fn fd(words: &[Word]) -> Carried {
    let mut carried = Carried::default();
    if let Some(at) = words.iter().position(|word| matches!(word.text.as_str(), "-x" | "-X" | "--exec" | "--exec-batch")) {
        let end = (at + 1..words.len()).find(|&at| words[at].text == ";").unwrap_or(words.len());
        carried.words(&words[..end], at + 1);
        open_marks(&mut carried, "{");
    }
    carried
}

/// `watch` gives its words to a shell.
fn watch(words: &[Word]) -> Carried {
    let options = Options {
        values: "nq",
        glued: "d",
        flags: "bcegprtwx",
        long_values: &["interval", "equexit"],
        long_flags: &["beep", "color", "differences", "errexit", "chgexit", "precise", "no-title", "no-wrap", "exec"],
        ..options(&["watch"])
    };
    let behind = behind_options(words, &options, "watch");
    let Some(Load::Words { start, .. }) = behind.loads.first() else { return behind };
    let mut carried = joined(words, *start, Shell::Posix);
    carried.doubt = carried.doubt.or(behind.doubt);
    carried.guesses = behind.guesses;
    carried
}

/// The text behind one of these options. What stands around it is not read, so nobody is sure.
fn text_of_option(words: &[Word], names: &[&str], shell: Shell) -> Carried {
    let mut carried = Carried::default();
    for (at, word) in words.iter().enumerate().skip(1) {
        let glued = word.text.split_once('=').filter(|(name, _)| names.contains(name)).map(|(_, text)| text.to_owned());
        let behind = || names.contains(&word.text.as_str()).then(|| words.get(at + 1).map(|word| word.text.clone())).flatten();
        if let Some(text) = glued.or_else(behind) {
            carried.hide();
            carried.guesses.push(Load::Text { text, shell, word: None });
        }
    }
    carried
}

fn flock(words: &[Word]) -> Carried {
    let mut carried = text_of_option(words, &["-c", "--command"], Shell::Posix);
    if carried.guesses.is_empty() {
        let options = Options {
            values: "wE",
            flags: "censuxoFv",
            long_values: &["timeout", "conflict-exit-code"],
            long_flags: &["close", "exclusive", "nonblock", "no-fork", "shared", "unlock", "verbose"],
            before: 1,
            ..options(&["flock"])
        };
        carried = behind_options(words, &options, "flock");
    }
    carried
}

/// `trap '…' EXIT` runs its text later.
fn first_text(words: &[Word]) -> Carried {
    let mut carried = text_at(words, 1, Shell::Posix);
    if words.get(1).is_some_and(|word| matches!(word.text.as_str(), "-" | "" | "-p" | "-l")) {
        return Carried::default();
    }
    carried.hide();
    carried
}

/// The command may begin at any of the first words that are no options.
fn wrapper(words: &[Word]) -> Carried {
    let mut carried = Carried::default();
    if words.len() > 1 {
        carried.hide();
        let end = words.iter().position(|word| word.text.starts_with(":::")).unwrap_or(words.len());
        for start in (1..end).filter(|&at| !words[at].text.starts_with('-')).take(3) {
            carried.guess(&words[..end], start);
        }
    }
    carried
}

/// The command runs on another computer. The person who forbids it means it there, too; to the allowed list `ssh` is the program.
fn ssh(words: &[Word]) -> Carried {
    let mut carried = Carried::default();
    let mut at = 1;
    while let Some(word) = words.get(at).filter(|word| word.text.starts_with('-')) {
        let takes_value = word.text.len() == 2 && word.text.ends_with(|c| "BbcDEeFIiJLlmOoPpRSWw".contains(c));
        at += if takes_value { 2 } else { 1 };
    }
    if at + 1 < words.len() {
        carried.guesses.push(Load::Text { text: join(words, at + 1), shell: Shell::Posix, word: None });
    }
    carried
}

fn wsl(words: &[Word]) -> Carried {
    let mut carried = Carried::default();
    let mut at = 1;
    while let Some(word) = words.get(at).filter(|word| word.text.starts_with('-')) {
        let takes_value = matches!(word.text.as_str(), "-d" | "-u" | "--distribution" | "--user" | "--cd" | "--shell-type");
        at += if takes_value { 2 } else { 1 };
        if matches!(word.text.as_str(), "--" | "-e" | "--exec") {
            break;
        }
    }
    if at < words.len() {
        carried.hide();
        carried.guesses.push(Load::Text { text: join(words, at), shell: Shell::Posix, word: None });
    }
    carried
}

/// The first argument of a cmdlet, also where its parameter is written out.
fn first_argument(words: &[Word], parameter: &str) -> Carried {
    let named = |word: &Word| word.text.strip_prefix('-').is_some_and(|name| !name.is_empty() && parameter.starts_with(&name.to_lowercase()));
    let at = if words.get(1).is_some_and(named) { 2 } else { 1 };
    text_at(words, at, Shell::PowerShell)
}

/// `Start-Process git -ArgumentList 'push', '--force'`: the program and its arguments stand in two parameters.
fn start_process(words: &[Word]) -> Carried {
    let mut carried = Carried::default();
    let mut found: Vec<Word> = Vec::new();
    let mut at = 1;
    while let Some(word) = words.get(at) {
        let name = word.text.strip_prefix('-').map(|name| name.split(':').next().unwrap_or(name).to_lowercase());
        match name.as_deref() {
            Some(name) if !name.is_empty() && ("filepath".starts_with(name) || "argumentlist".starts_with(name) || name == "args") => {}
            Some(name) if ["workingdirectory", "windowstyle", "verb", "credential"].iter().any(|full| !name.is_empty() && full.starts_with(name)) => at += 1,
            Some("wait" | "nonewwindow" | "passthru" | "usenewenvironment" | "loaduserprofile") => {}
            _ => {
                let split = |text: &str| text.split([',', ' ']).filter(|word| !word.is_empty()).map(Word::literal).collect::<Vec<_>>();
                if found.is_empty() { found.push(Word::literal(word.text.as_str())) } else { found.extend(split(&word.text)) }
            }
        }
        at += 1;
    }
    if !found.is_empty() {
        carried.hide();
        carried.guesses.push(Load::Words { start: 0, words: found });
    }
    carried
}

/// `start "" /wait program` and `call program` of `cmd`.
fn started(words: &[Word]) -> Carried {
    let mut carried = Carried::default();
    let start = (1..words.len()).find(|&at| !words[at].text.is_empty() && !words[at].text.starts_with('/'));
    if let Some(start) = start {
        carried.hide();
        carried.guess(words, start);
        carried.guess(words, start + 1);
    }
    carried
}
