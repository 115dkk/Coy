use super::*;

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

/// The name of the program at `path`.
pub fn name_of(path: &str) -> String {
    let file = path.rsplit(['\\', '/']).next().unwrap_or(path);
    let stem = file.to_lowercase();
    match stem.strip_suffix(".exe").unwrap_or(&stem) {
        "pwsh" => "PowerShell".into(),
        "powershell" => "Windows PowerShell".into(),
        other => other.into(),
    }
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
    let (held, effective) = (text("command"), text("effective"));
    let at = |id: &str, title: Say, path: &str| {
        let mut entry = option(id, title);
        entry.under = (!path.is_empty()).then(|| own(path));
        entry
    };
    let by_itself = if held.is_empty() && !effective.is_empty() { effective } else { installed.first().copied().unwrap_or_default() };
    let mut options = vec![at("", say(AUTOMATIC), by_itself)];
    if answer["coyBashAvailable"] == true || held == COY_BASH {
        options.push(option(COY_BASH, COYS_BASH).help(ITS_TOOLS));
    }
    // Where there is one alone, the choice of it is the automatic one.
    if installed.len() > 1 {
        options.extend(installed.iter().map(|path| at(path, own(name_of(path)), path)));
    }
    let chosen = match options.iter().find(|one| one.id.eq_ignore_ascii_case(held)) {
        Some(one) => one.id.clone(),
        None => {
            options.push(at(held, own(name_of(held)), held));
            held.to_owned()
        }
    };
    (options.len() > 1).then(|| one("command", SHELL, chosen, options).help(NEW_SESSIONS))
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
    fn the_shells_of_the_computer_are_listed_with_their_paths() {
        let answer = |command: &str| json!({ "command": command, "effective": command, "coyBashAvailable": true, "installed": [NEWER, BUNDLED] });
        let all =
            vec![row("", AUTOMATIC, NEWER), row(COY_BASH, COYS_BASH, ITS_TOOLS), row(NEWER, "PowerShell", NEWER), row(BUNDLED, "Windows PowerShell", BUNDLED)];
        assert_eq!(shown(answer("")), Some((Some(String::new()), all.clone())));
        assert_eq!(shown(answer(COY_BASH)), Some((Some(COY_BASH.into()), all.clone())));
        assert_eq!(shown(answer(&BUNDLED.to_uppercase())), Some((Some(BUNDLED.into()), all.clone())), "as Windows reads a path");
        let other = "D:\\tools\\pwsh.exe";
        let with_it = all.into_iter().chain([row(other, "PowerShell", other)]).collect();
        assert_eq!(shown(answer(other)), Some((Some(other.into()), with_it)), "one that somebody has typed at the computer");
    }

    #[test]
    fn a_variable_names_what_is_taken_by_itself() {
        let answer = json!({ "command": "", "effective": "pwsh-preview", "coyBashAvailable": true, "installed": [BUNDLED] });
        assert_eq!(shown(answer).unwrap().1, [row("", AUTOMATIC, "pwsh-preview"), row(COY_BASH, COYS_BASH, ITS_TOOLS)]);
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
        assert_eq!(shown(json!({ "command": "pwsh" })), Some((Some("pwsh".into()), vec![row("", AUTOMATIC, ""), row("pwsh", "PowerShell", "pwsh")])));
        assert_eq!(shown(json!({ "command": "" })), None);
    }
}
