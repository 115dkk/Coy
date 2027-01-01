//! Coy: what a finished command left that is soon gone. `gh` hands its usage statistics to a process of its own as it ends, and so do
//! npm and others. Such a process is no work of the command's, and a warning about it has an agent look after nothing.

use std::sync::Arc;
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use super::ShellKind;
use super::jobs::{ExecRuntime, Job};
use super::scan::strip_quoted_and_heredoc;

const MOMENT: Duration = Duration::from_secs(2);

/// Whether all that `job` left has ended within a moment. What a command has put into the background itself is meant to stay, and is
/// told of without that moment.
pub(super) async fn soon_gone(runtime: &Arc<ExecRuntime>, job: &Arc<Job>) -> bool {
    let Some(watch) = runtime.config.survivors.clone().filter(|_| !leaves_on_purpose(&job.command, job.kind)) else { return false };
    let never = CancellationToken::new();
    matches!(mixdog_rt::time::timeout(MOMENT, watch.wait_gone(&job.handle, &never)).await, Ok(true))
}

/// Whether a line of `command` ends in `&`, or names a program that starts others to stay.
fn leaves_on_purpose(command: &str, kind: ShellKind) -> bool {
    let text: Vec<char> = strip_quoted_and_heredoc(command).chars().collect();
    let background = |at: usize| {
        // Not `&&`, and not a redirection: `2>&1`, `&> file`.
        let joined = |c: Option<&char>| matches!(c, Some('&' | '>' | '<'));
        if joined(at.checked_sub(1).and_then(|before| text.get(before))) || joined(text.get(at + 1)) {
            return false;
        }
        // PowerShell calls a program with a leading `&`.
        !kind.powershell() || matches!(text[at + 1..].iter().find(|c| !matches!(c, ' ' | '\t')), None | Some('\n' | '\r' | ';' | ')'))
    };
    (0..text.len()).any(|at| text[at] == '&' && background(at))
        || text.split(|c| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))).any(|word| {
            let word = word.iter().collect::<String>().to_lowercase();
            matches!(word.as_str(), "nohup" | "setsid" | "start" | "start-process" | "start-job" | "disown")
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_that_starts_something_to_stay_is_told_from_one_that_does_not() {
        for line in ["gh api repos/a/b 2>&1 | head", "a && b", "make &> log", "echo 'x &'", "git log --format='%h & %s'", "cat <<E\na & b\nE"] {
            assert!(!leaves_on_purpose(line, ShellKind::Posix), "{line}");
        }
        for line in ["npm run dev &", "(sleep 9 &)", "a & b", "nohup x", "x &\nwait"] {
            assert!(leaves_on_purpose(line, ShellKind::CoyBash), "{line}");
        }
        assert!(!leaves_on_purpose("& gh api x", ShellKind::PowerShell) && leaves_on_purpose("npm run dev &", ShellKind::PowerShell));
        assert!(leaves_on_purpose("Start-Process notepad", ShellKind::PowerShell));
    }
}
