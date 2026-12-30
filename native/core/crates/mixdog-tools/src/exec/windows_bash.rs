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

/// Bash finds `tool` and `tool.exe`, but no `tool.cmd`. This stands in a variable of its own, so that the script keeps its text and its line
/// numbers. A path is called by a function of its own ([`lookup`]), and the line is that of the function's caller.
const LOOKUP: &str = r#"command_not_found_handle() {
    local name=$1 dir suffix line=${BASH_LINENO[0]}
    [[ ${FUNCNAME[1]} == "$1" ]] && line=${BASH_LINENO[1]}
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
    printf 'bash: line %s: %s: command not found\n' "$line" "$name" >&2
    return 127
}
"#;

/// Windows takes 32,767 characters for a variable.
const MOST: usize = 24_000;

/// What stands before the program of a command.
const BEFORE: [&str; 10] = ["if", "then", "elif", "else", "while", "until", "do", "!", "{", "time"];

/// Bash does not ask the handler for a name with a slash, such as `./gradlew`. So each one that the script calls gets a function of its own.
/// Only plain path characters can stand in the name of a function.
pub(super) fn lookup(command: &str) -> String {
    let mut text = LOOKUP.to_owned();
    let mut seen = std::collections::HashSet::new();
    // What stands in parentheses is a command as well, and strings are gone from the text by then. So `"$(./run)"` is looked for in the whole.
    let open = strip_quoted_and_heredoc(command).replace(['(', ')', '`'], ";");
    let segments = split_segments(&tokenize(&open));
    let first = segments.iter().filter_map(|words| words.iter().map(String::as_str).find(|word| !BEFORE.contains(word) && !is_assignment(word)));
    let inside = command.split("$(").skip(1).filter_map(|rest| rest.split(|c: char| c.is_whitespace() || c == ')').next());
    for name in first.chain(inside) {
        let plain = name.contains('/') && !name.ends_with('/') && name.chars().all(|c| c.is_alphanumeric() || "_./-+:".contains(c));
        if plain && text.len() < MOST && seen.insert(name.to_owned()) {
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
    for (_, folder) in env.set.iter_mut().filter(|(key, _)| key == super::SCRATCH_VAR || key == "TMPDIR") {
        *folder = bash_path(folder);
    }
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

/// A folder as Bash can work with it, and Windows as well. Backslashes in an unquoted `$COY_SCRATCH/*.json`, in a pattern of `case` or
/// in the words of `sed` and `echo -e` are escapes, and the files would not be found. TEMP and TMP keep the form of Windows: they are
/// for its programs, and `cmd` takes a slash for a switch.
fn bash_path(path: &str) -> String {
    if path.starts_with(r"\\?\") { path.to_owned() } else { path.replace('\\', "/") }
}

/// A leading cd may become the process cwd before Bash gets a chance to resolve its drive mount.
pub(super) fn native_cwd(path: String) -> String {
    match path.as_bytes() {
        [b'/', drive, b'/', ..] if drive.is_ascii_alphabetic() => format!("{}:{}", drive.to_ascii_uppercase() as char, &path[2..]),
        [b'/', drive] if drive.is_ascii_alphabetic() => format!("{}:/", drive.to_ascii_uppercase() as char),
        _ => path,
    }
}
