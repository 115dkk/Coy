//! The shell of those who have chosen none, on Windows: Coy's bash (ADR 0054), as long as it runs on this computer. Programs that nobody
//! has signed can be held back there, and a conversation keeps the shell that it has begun with.

use std::sync::Arc;
use std::time::Duration;

use mixdog_rt::{LaneToken, MaintenanceIo};
use mixdog_services::tidy::process::{Processes, RunOptions};
use mixdog_tools::exec::own_shell::ShellLayout;
use mixdog_tools::exec::take_bash_where_none_is_chosen;
use tokio_util::sync::CancellationToken;

use crate::domain_seams::settings_effects::ConfiguredShell;

pub(crate) async fn offer(shell: &ConfiguredShell, layout: Arc<ShellLayout>, lane: MaintenanceIo, processes: Processes, cancel: CancellationToken) {
    let asked = layout.clone();
    let shipped = match lane.submit(&cancel, move |_| asked.shipped()) {
        Ok(probe) => probe.await.unwrap_or(false),
        Err(_) => false,
    };
    let _ = shell.available.set(shipped);
    let named = std::env::var("COY_SHELL").is_ok_and(|name| !name.trim().is_empty());
    if !cfg!(windows) || !shipped || named {
        return;
    }
    take_bash_where_none_is_chosen(true);
    if !shell.get().is_empty() {
        return;
    }
    // The person's copy of the shell is made here, beside the start of the core and not in its way.
    drop(mixdog_rt::spawn("unchosen-shell", mixdog_rt::TaskClass::Work, async move {
        if let Err(reason) = runs(layout, lane, &processes, &cancel).await {
            take_bash_where_none_is_chosen(false);
            mixdog_rt::node_stderr!("[shell] Coy's bash does not run on this computer, so new conversations get PowerShell: {reason}");
        }
    }));
}

async fn runs(layout: Arc<ShellLayout>, lane: MaintenanceIo, processes: &Processes, cancel: &CancellationToken) -> Result<(), String> {
    let laid = lane.submit(cancel, move |_| layout.get()).map_err(|_| "the lane is full")?.await.map_err(|error| error.to_string())?;
    let bash = laid.map_err(|error| error.to_string())?.ok_or("it is not there")?.bash;
    let cwd = std::env::temp_dir();
    let mut options = RunOptions::new(&cwd);
    options.timeout = Duration::from_secs(60);
    options.cancel = Some(cancel);
    let end = processes.run(&bash.to_string_lossy(), &["-c".into(), "exit 0".into()], options).await;
    match (end.timed_out, end.error.is_empty(), end.code) {
        (true, ..) => Err("it did not end within a minute".into()),
        (_, false, _) => Err(end.error),
        (_, _, 0) => Ok(()),
        (_, _, code) => Err(format!("it ended with {code}")),
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "a test may wait")]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_shell_that_cannot_be_started_is_told_from_one_that_runs() {
        let dir = tempfile::tempdir().unwrap();
        let shipped = dir.path().join("shell");
        for folder in ["usr/bin", "usr/lib/perl", "etc", "licenses"] {
            std::fs::create_dir_all(shipped.join(folder)).unwrap();
        }
        for name in ["bash", "awk", "jq", "lines", "perl", "unixtools", "winuxcmd"] {
            std::fs::write(shipped.join(format!("usr/bin/{name}.exe")), "no program").unwrap();
        }
        std::fs::write(shipped.join("etc/fstab"), "").unwrap();
        std::fs::write(shipped.join("usr/lib/perl/strict.pm"), "").unwrap();
        std::fs::write(shipped.join("shell.json"), r#"{"id":"stub","links":{}}"#).unwrap();
        let tokens = mixdog_rt::testing::tokens();
        let processes =
            Processes::new(Arc::new(mixdog_spawn::LocalProcessManager::new(tokens.spawn_io, mixdog_spawn::ProcessConfig::default())), tokens.durability_io);
        let layout = Arc::new(ShellLayout::new(shipped.clone(), dir.path().join("data")));
        assert!(runs(layout, tokens.maintenance_io, &processes, &CancellationToken::new()).await.is_err());
        let gone = Arc::new(ShellLayout::new(dir.path().join("none"), dir.path().join("data")));
        assert_eq!(runs(gone, tokens.maintenance_io, &processes, &CancellationToken::new()).await, Err("it is not there".into()));
    }
}
