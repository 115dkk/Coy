//! `coy-desktop --smoke`: the pre-release check of a packed desktop. The window opens and the start path runs as it always
//! does (find or start the core, connect, attach); the program ends with status 0 once the link is ready, which means the
//! core accepted this desktop's `initialize` and with it its version, and with status 1 when the link ends first or no
//! answer comes within [`LIMIT`]. The verdict goes to stderr, and to the file `COY_DESKTOP_SMOKE_REPORT` names when it is
//! set: a release build on Windows has no console of its own, so the check reads the file.

use std::sync::OnceLock;
use std::time::Duration;

use crate::connection::LinkStatus;

/// How long the start path may take: finding or starting the core, its first start in a fresh data folder, and the handshake.
pub const LIMIT: Duration = Duration::from_secs(120);

static ACTIVE: OnceLock<()> = OnceLock::new();

/// Turns the smoke run on for this process and starts its time limit.
#[allow(clippy::disallowed_methods, reason = "a thread of its own waits")]
pub fn start() {
    if ACTIVE.set(()).is_err() {
        return;
    }
    std::thread::spawn(|| {
        std::thread::sleep(LIMIT);
        finish(1, &format!("no ready link within {} s", LIMIT.as_secs()));
    });
}

/// Says the verdict and ends the process with `code`.
#[allow(clippy::disallowed_methods, reason = "the program ends here")]
fn finish(code: i32, why: &str) -> ! {
    let line = format!("coy-desktop --smoke: {why}");
    eprintln!("{line}");
    if let Some(report) = std::env::var_os("COY_DESKTOP_SMOKE_REPORT") {
        let _ = std::fs::write(report, format!("{line}\n"));
    }
    std::process::exit(code);
}

/// Whether this process is a smoke run.
pub fn active() -> bool {
    ACTIVE.get().is_some()
}

/// What a smoke run does on a link status: nothing while it is still connecting.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Wait,
    Pass(String),
    Fail(String),
}

pub fn verdict(status: &LinkStatus) -> Verdict {
    match status {
        LinkStatus::Connecting | LinkStatus::Reconnecting { .. } | LinkStatus::Replacing { .. } => Verdict::Wait,
        LinkStatus::Ready => Verdict::Pass("the core accepted this desktop and the link is ready".to_owned()),
        LinkStatus::Closed { reason, .. } => Verdict::Fail(format!("the link closed: {reason}")),
        LinkStatus::Exited { exit, .. } => Verdict::Fail(format!("the core ended: {exit}")),
        LinkStatus::OtherVersion { app, core } => Verdict::Fail(format!("the core is {core}, this desktop {app}")),
    }
}

/// Ends a smoke run on a status that decides it.
pub fn observe(status: &LinkStatus) {
    if !active() {
        return;
    }
    match verdict(status) {
        Verdict::Wait => {}
        Verdict::Pass(why) => {
            crate::updates::arrived_in_a_check();
            finish(0, &why)
        }
        Verdict::Fail(why) => finish(1, &why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_ready_link_passes_and_only_an_ended_one_fails() {
        assert_eq!(verdict(&LinkStatus::Connecting), Verdict::Wait);
        assert_eq!(verdict(&LinkStatus::Reconnecting { attempt: 2 }), Verdict::Wait);
        assert!(matches!(verdict(&LinkStatus::Ready), Verdict::Pass(_)));
        assert_eq!(
            verdict(&LinkStatus::Closed { reason: "coy: no core".to_owned(), own_core: false }),
            Verdict::Fail("the link closed: coy: no core".to_owned())
        );
        let refused = LinkStatus::OtherVersion { app: "1.5.8".to_owned(), core: "0.1.0".to_owned() };
        assert_eq!(verdict(&refused), Verdict::Fail("the core is 0.1.0, this desktop 1.5.8".to_owned()));
        assert!(matches!(verdict(&LinkStatus::Exited { exit: "exit code 2".to_owned(), told: false }), Verdict::Fail(_)));
    }
}
