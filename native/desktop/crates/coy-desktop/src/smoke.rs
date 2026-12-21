//! `coy-desktop --smoke`: the pre-release check of a packed desktop. The window opens and the start path runs as it always
//! does (find or start the core, connect, attach); the program ends with status 0 once the link is ready, which means the
//! core accepted this desktop's `initialize` and with it its version, and with status 1 when the link ends first or no
//! answer comes within [`LIMIT`]. Every line goes to stderr, for the release job's log.

use std::sync::OnceLock;
use std::time::Duration;

use crate::connection::LinkStatus;

/// How long the start path may take: finding or starting the core, its first start in a fresh data folder, and the handshake.
pub const LIMIT: Duration = Duration::from_secs(120);

static ACTIVE: OnceLock<()> = OnceLock::new();

/// Turns the smoke run on for this process and starts its time limit.
pub fn start() {
    if ACTIVE.set(()).is_err() {
        return;
    }
    std::thread::spawn(|| {
        std::thread::sleep(LIMIT);
        eprintln!("coy-desktop --smoke: no ready link within {} s", LIMIT.as_secs());
        std::process::exit(1);
    });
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
        LinkStatus::Connecting | LinkStatus::Reconnecting { .. } => Verdict::Wait,
        LinkStatus::Ready => Verdict::Pass("the core accepted this desktop and the link is ready".to_owned()),
        LinkStatus::Closed { reason } => Verdict::Fail(format!("the link closed: {reason}")),
        LinkStatus::Exited { exit } => Verdict::Fail(format!("the core ended: {exit}")),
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
            eprintln!("coy-desktop --smoke: {why}");
            std::process::exit(0);
        }
        Verdict::Fail(why) => {
            eprintln!("coy-desktop --smoke: {why}");
            std::process::exit(1);
        }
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
        let refused = LinkStatus::Closed { reason: "coy: version refused: serverOutdated (core 0.1.0, this program 1.5.8)".to_owned() };
        assert_eq!(verdict(&refused), Verdict::Fail("the link closed: coy: version refused: serverOutdated (core 0.1.0, this program 1.5.8)".to_owned()));
        assert!(matches!(verdict(&LinkStatus::Exited { exit: "exit code 2".to_owned() }), Verdict::Fail(_)));
    }
}
