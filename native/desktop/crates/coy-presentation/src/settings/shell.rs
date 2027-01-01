use super::*;

/// The one setting of it.
pub const KEY: &str = "command";
pub const GROUP: &str = words::RUNNING_COMMANDS;
pub const SHELL: &str = words::SHELL_PROGRAM;
pub const IN_USE: &str = words::IN_USE_PATH;
pub const AUTOMATIC: &str = words::CHOSEN_AUTOMATICALLY;
pub const OWN: &str = words::ANOTHER_PROGRAM;
pub const PATH: &str = words::PATH_OF_THE_PROGRAM;
pub const COYS_BASH: &str = words::COYS_BASH;
pub const ITS_TOOLS: &str = words::INCLUDED_IN_COY_WITH_GREP_FIND_SED;
pub const NEW_SESSIONS: &str = words::A_CHANGE_BETWEEN_POWERSHELL_AND_BASH;

/// What the core calls its own bash.
pub const COY_BASH: &str = "coy-bash";

/// The file name of the program at `path`, without its ending.
fn stem(path: &str) -> String {
    let file = path.rsplit(['\\', '/']).next().unwrap_or(path).to_lowercase();
    file.strip_suffix(".exe").map(str::to_owned).unwrap_or(file)
}

/// The name of the program at `path`, with the version that tells the two PowerShells apart. The newer one is installed into a folder
/// named after its version, and `powershell.exe` is 5.1 on every Windows that Coy runs on, although its folder is called `v1.0`.
pub fn name_of(path: &str) -> String {
    match stem(path).as_str() {
        "pwsh" => {
            let folder = path.rsplit(['\\', '/']).nth(1).unwrap_or_default().to_lowercase();
            let (version, preview) = folder.strip_suffix("-preview").map_or((folder.as_str(), ""), |version| (version, " Preview"));
            let version = if !version.is_empty() && version.bytes().all(|b| b.is_ascii_digit()) { version } else { "7" };
            format!("PowerShell {version}{preview}")
        }
        "powershell" => "Windows PowerShell 5.1".into(),
        other => other.into(),
    }
}

/// What there is to know about the program at `path`, or Coy's own bash, before one is chosen.
pub fn about(path: &str) -> Option<&'static str> {
    match stem(path).as_str() {
        COY_BASH => Some(ITS_TOOLS),
        "pwsh" => Some(words::INSTALLED_SEPARATELY_THE_CURRENT_VERSION),
        "powershell" => Some(words::INCLUDED_IN_WINDOWS_AN_OLDER_VERSION),
        _ => None,
    }
}

/// What is taken where nobody has chosen: Coy's own bash, a program, or nothing that `answer` knows of.
pub fn automatic<'a>(answer: &'a Value, installed: &[&'a str]) -> &'a str {
    let text = |key: &str| answer[key].as_str().filter(|text| !text.is_empty());
    // A core from before 2027 says it only while nothing is chosen.
    let effective = || text("effective").filter(|_| text("command").is_none());
    text("automatic").or_else(effective).or(installed.first().copied()).unwrap_or_default()
}

/// Whether the programs that were found stand in the list. Where there is one alone and it is the automatic one, it does already.
pub fn are_choices(automatic: &str, installed: usize) -> bool {
    installed > 1 || installed == 1 && automatic == COY_BASH
}

/// Where the program at `path` lies, if another of `installed` has the same name.
pub fn place<'a>(path: &'a str, installed: &[&str]) -> Option<&'a str> {
    let name = name_of(path);
    installed.iter().any(|other| !other.eq_ignore_ascii_case(path) && name_of(other) == name).then_some(path)
}

/// The shells that the computer has, for somebody who is not at it: a path is chosen and never typed. None where there is nothing to choose.
pub(super) fn choice(answer: &Value) -> Option<Setting> {
    let text = |key: &str| answer[key].as_str().unwrap_or_default();
    let installed: Option<Vec<&str>> = answer["installed"].as_array().map(|all| all.iter().filter_map(Value::as_str).collect());
    // Only on Windows does the core go by it. One from before 2026-12-30 does not say what there is.
    if installed.as_ref().is_some_and(Vec::is_empty) {
        return None;
    }
    let installed = installed.unwrap_or_default();
    let held = text("command");
    let at = |path: &str, under: Option<&str>| {
        let mut entry = option(path, own(name_of(path))).help(about(path).unwrap_or_default());
        entry.under = under.map(own).or(entry.under);
        entry
    };
    let by_itself = automatic(answer, &installed);
    let mut first = option("", say(AUTOMATIC));
    first.under = (!by_itself.is_empty()).then(|| if by_itself == COY_BASH { say(COYS_BASH) } else { own(name_of(by_itself)) });
    let mut options = vec![first];
    if answer["coyBashAvailable"] == true || held == COY_BASH {
        options.push(option(COY_BASH, COYS_BASH).help(ITS_TOOLS));
    }
    if are_choices(by_itself, installed.len()) {
        options.extend(installed.iter().map(|path| at(path, place(path, &installed))));
    }
    let chosen = match options.iter().find(|one| one.id.eq_ignore_ascii_case(held)) {
        Some(one) => one.id.clone(),
        None => {
            // Somebody has typed it at the computer: where it lies is what tells it from the others.
            options.push(at(held, Some(held)));
            held.to_owned()
        }
    };
    (options.len() > 1).then(|| one(KEY, SHELL, chosen, options).help(NEW_SESSIONS))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEWER: &str = "C:\\Program Files\\PowerShell\\7\\pwsh.exe";
    const BUNDLED: &str = "C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe";

    /// The id, the name and what stands below it.
    type Row = (String, String, String);

    /// The one chosen, and the list.
    fn shown(answer: Value) -> Option<(Option<String>, Vec<Row>)> {
        let SettingKind::OneOf { chosen, options } = choice(&answer)?.kind else { panic!("nobody types a path") };
        Some((chosen, options.into_iter().map(|one| (one.id, one.title.text, one.under.map(|under| under.text).unwrap_or_default())).collect()))
    }

    fn row(id: &str, title: &str, under: &str) -> Row {
        (id.into(), title.into(), under.into())
    }

    #[test]
    fn the_shells_of_the_computer_are_listed_by_their_versions() {
        let answer = |command: &str| json!({ "command": command, "effective": command, "coyBashAvailable": true, "installed": [NEWER, BUNDLED] });
        let all = vec![
            row("", AUTOMATIC, "PowerShell 7"),
            row(COY_BASH, COYS_BASH, ITS_TOOLS),
            row(NEWER, "PowerShell 7", words::INSTALLED_SEPARATELY_THE_CURRENT_VERSION),
            row(BUNDLED, "Windows PowerShell 5.1", words::INCLUDED_IN_WINDOWS_AN_OLDER_VERSION),
        ];
        assert_eq!(shown(answer("")), Some((Some(String::new()), all.clone())));
        assert_eq!(shown(answer(COY_BASH)), Some((Some(COY_BASH.into()), all.clone())));
        assert_eq!(shown(answer(&BUNDLED.to_uppercase())), Some((Some(BUNDLED.into()), all.clone())), "as Windows reads a path");
        let other = "D:\\tools\\pwsh.exe";
        let with_it = all.into_iter().chain([row(other, "PowerShell 7", other)]).collect();
        assert_eq!(shown(answer(other)), Some((Some(other.into()), with_it)), "one that somebody has typed at the computer");
    }

    #[test]
    fn each_powershell_has_its_version_and_says_what_it_does() {
        let folder = "C:\\Program Files\\PowerShell\\";
        let named = |path: &str| name_of(&format!("{folder}{path}"));
        assert_eq!([named("7\\pwsh.exe"), named("7-preview\\pwsh.exe"), named("8\\pwsh.exe")], ["PowerShell 7", "PowerShell 7 Preview", "PowerShell 8"]);
        assert_eq!(name_of("C:\\Users\\me\\AppData\\Local\\Microsoft\\WindowsApps\\pwsh.exe"), "PowerShell 7", "the one of the Store");
        assert_eq!(name_of(BUNDLED), "Windows PowerShell 5.1", "its folder says v1.0");
        assert!(about(NEWER).is_some() && about(BUNDLED).is_some() && about(NEWER) != about(BUNDLED));
        let twice = [NEWER, "D:\\PowerShell\\7\\pwsh.exe", BUNDLED];
        assert_eq!(twice.map(|path| place(path, &twice).is_some()), [true, true, false], "a path stands where the name does not tell");
    }

    #[test]
    fn a_variable_names_what_is_taken_by_itself() {
        let answer = json!({ "command": "", "effective": "pwsh-preview", "coyBashAvailable": true, "installed": [BUNDLED] });
        assert_eq!(shown(answer).unwrap().1, [row("", AUTOMATIC, "pwsh-preview"), row(COY_BASH, COYS_BASH, ITS_TOOLS)]);
    }

    #[test]
    fn coys_bash_is_taken_where_nobody_has_chosen_and_one_powershell_is_a_choice_then() {
        let answer = |command: &str| {
            let effective = if command.is_empty() { COY_BASH } else { command };
            json!({ "command": command, "effective": effective, "automatic": COY_BASH, "coyBashAvailable": true, "installed": [BUNDLED] })
        };
        let all = vec![
            row("", AUTOMATIC, COYS_BASH),
            row(COY_BASH, COYS_BASH, ITS_TOOLS),
            row(BUNDLED, "Windows PowerShell 5.1", words::INCLUDED_IN_WINDOWS_AN_OLDER_VERSION),
        ];
        assert_eq!(shown(answer("")), Some((Some(String::new()), all.clone())));
        assert_eq!(shown(answer(BUNDLED)), Some((Some(BUNDLED.into()), all)), "the automatic one stays what it is");
    }

    #[test]
    fn there_is_nothing_where_the_setting_has_no_effect_or_one_choice() {
        assert_eq!(shown(json!({ "command": "", "effective": "", "coyBashAvailable": false, "installed": [] })), None, "Linux and macOS");
        assert_eq!(shown(json!({ "command": "/bin/zsh", "effective": "/bin/zsh", "installed": [] })), None);
        assert_eq!(shown(json!({ "command": "", "effective": "", "coyBashAvailable": false, "installed": [BUNDLED] })), None);
    }

    /// Up to 0.24 the computer does not say what it has.
    #[test]
    fn an_older_computer_offers_what_it_tells_of() {
        let bash = row(COY_BASH, COYS_BASH, ITS_TOOLS);
        assert_eq!(shown(json!({ "command": "", "effective": "", "coyBashAvailable": true })).unwrap().1, [row("", AUTOMATIC, ""), bash]);
        assert_eq!(shown(json!({ "command": "pwsh" })), Some((Some("pwsh".into()), vec![row("", AUTOMATIC, ""), row("pwsh", "PowerShell 7", "pwsh")])));
        assert_eq!(shown(json!({ "command": "" })), None);
    }
}
