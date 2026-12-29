//! The Windows process manager must see an argv request. Its shell requests start PowerShell.

use std::path::PathBuf;
use std::sync::Arc;

use mixdog_core_api::domain::process::{CommandSpec, EnvSpec};
use mixdog_rt::{LaneToken, SpawnIo};
use tokio_util::sync::CancellationToken;

use super::own_shell::{OwnShell, ShellLayout};
use super::scan::{is_assignment, split_segments, strip_quoted_and_heredoc, tokenize};
use super::spill;

const LOOKUP_ENV: &str = "COY_SHELL_LOOKUP";

pub(super) async fn prepare(layout: Option<Arc<ShellLayout>>, lane: SpawnIo, cancel: &CancellationToken) -> Result<OwnShell, String> {
    const MISSING: &str = "this copy of Coy came without its bash";
    let layout = layout.ok_or(MISSING)?;
    lane.submit(cancel, move |_| layout.get())
        .map_err(|_| "the shell lane is full")?
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| format!("Coy could not prepare its bash: {error}"))?
        .ok_or_else(|| MISSING.to_owned())
}

/// Bash finds `tool` and `tool.exe`, but no `tool.cmd`. In a variable of its own the script keeps its text and its line numbers.
const LOOKUP: &str = r#"command_not_found_handle() {
    local name=$1 dir suffix
    shift
    local -a dirs
    case $name in
        */*) dirs=("${name%/*}") ;;
        *) IFS=: read -r -a dirs <<< "$PATH" ;;
    esac
    for dir in "${dirs[@]}"; do
        for suffix in cmd bat; do
            if [[ -f ${dir:-.}/${name##*/}.$suffix ]]; then
                command "${dir:-.}/${name##*/}.$suffix" "$@"
                return
            fi
        done
    done
    printf 'bash: %s: command not found\n' "$name" >&2
    return 127
}
"#;

/// What stands before the program of a command.
const BEFORE: [&str; 10] = ["if", "then", "elif", "else", "while", "until", "do", "!", "{", "time"];

/// Bash does not ask the handler for a name with a slash, such as `./gradlew`. So each one that the script calls gets a function of its own.
/// Only plain path characters can stand in the name of a function.
pub(super) fn lookup(command: &str) -> String {
    let mut text = LOOKUP.to_owned();
    let mut seen = std::collections::HashSet::new();
    for segment in split_segments(&tokenize(&strip_quoted_and_heredoc(command))) {
        let words = segment.iter().map(|word| word.trim_start_matches(['$', '(', '`']).trim_end_matches([')', '`']));
        let Some(name) = words.into_iter().find(|word| !word.is_empty() && !BEFORE.contains(word) && !is_assignment(word)) else { continue };
        let plain = name.contains('/') && !name.ends_with('/') && name.chars().all(|c| c.is_alphanumeric() || "_./-+:".contains(c));
        if plain && seen.insert(name.to_owned()) {
            text.push_str(&format!(
                "function {name} {{ if [[ -e {name} || -e {name}.exe ]]; then command {name} \"$@\"; else command_not_found_handle {name} \"$@\"; fi; }}\n"
            ));
        }
    }
    text
}

pub(super) async fn invocation(
    lane: SpawnIo,
    cancel: &CancellationToken,
    shell: &OwnShell,
    command: &str,
    env: &mut EnvSpec,
    path: &str,
) -> Option<(CommandSpec, Option<PathBuf>)> {
    let bin = shell.bin.to_string_lossy();
    let entries = std::iter::once(bin.as_ref()).chain(path.split(';').filter(|part| !part.is_empty() && !part.eq_ignore_ascii_case(&bin)));
    let path = entries.collect::<Vec<_>>().join(";");
    env.set.retain(|(key, _)| !key.eq_ignore_ascii_case("PATH"));
    env.set.push(("PATH".into(), path));
    env.remove.extend(["BASH_ENV".into(), "ENV".into()]);
    env.set.push((LOOKUP_ENV.into(), lookup(command)));
    let (body, file) = if command.encode_utf16().count() + "COY_SHELL_SCRIPT=".len() < 32_767 {
        env.set.push(("COY_SHELL_SCRIPT".into(), command.to_owned()));
        (super::invocation::EVAL_SCRIPT, None)
    } else {
        let file = spill::write_hoist_file(lane, cancel, ".sh", command).await?;
        env.set.push(("COY_SHELL_FILE".into(), file.to_string_lossy().replace('\\', "/")));
        (r#"source "${COY_SHELL_FILE:?}""#, Some(file))
    };
    let args = vec!["-c".into(), format!("eval \"${LOOKUP_ENV}\"; unset {LOOKUP_ENV}; {body}")];
    Some((CommandSpec::Argv { program: shell.bash.to_string_lossy().into_owned(), args }, file))
}

/// A leading cd may become the process cwd before Bash gets a chance to resolve its drive mount.
pub(super) fn native_cwd(path: String) -> String {
    match path.as_bytes() {
        [b'/', drive, b'/', ..] if drive.is_ascii_alphabetic() => format!("{}:{}", drive.to_ascii_uppercase() as char, &path[2..]),
        [b'/', drive] if drive.is_ascii_alphabetic() => format!("{}:/", drive.to_ascii_uppercase() as char),
        _ => path,
    }
}
