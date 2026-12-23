//! The OS stop requests (Node `standalone/daemon.mjs:1297-1310` signal handlers) and their route
//! into the lifecycle's one stop procedure.
//!
//! SIGTERM (a service stop, `kill`), SIGINT, SIGHUP (the SSH session or console ended) and, on
//! Windows, Ctrl+Break and the console close each start the ordered wind-down the same way.
//! Without these handlers the default action ends the process at once and skips the wind-down.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use crate::lifecycle::Lifecycle;
use crate::lifecycle::StopMode;
use crate::lifecycle::StopReason;

/// Which request ended the wait; [`StopSignal::name`] is the text the stop is recorded with, as
/// in Node (`shutdown('SIGTERM')`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopSignal {
    Terminate,
    Interrupt,
    HangUp,
    Break,
}

impl StopSignal {
    pub fn name(self) -> &'static str {
        match self {
            StopSignal::Terminate => "SIGTERM",
            StopSignal::Interrupt => "SIGINT",
            StopSignal::HangUp => "SIGHUP",
            StopSignal::Break => "SIGBREAK",
        }
    }
}

/// Resolves with the first stop request. The handlers are installed when this is first polled,
/// so call it before the work that must not be cut short by the default action.
#[cfg(unix)]
pub async fn stop_requested() -> io::Result<StopSignal> {
    use tokio::signal::unix::SignalKind;
    use tokio::signal::unix::signal;
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut hang_up = signal(SignalKind::hangup())?;
    Ok(tokio::select! {
        _ = terminate.recv() => StopSignal::Terminate,
        _ = interrupt.recv() => StopSignal::Interrupt,
        _ = hang_up.recv() => StopSignal::HangUp,
    })
}

/// Windows: Ctrl+C is `SIGINT`, Ctrl+Break is `SIGBREAK`, and the console closing, logoff and
/// shutdown are Node's `SIGHUP`.
#[cfg(windows)]
pub async fn stop_requested() -> io::Result<StopSignal> {
    use tokio::signal::windows;
    let mut interrupt = windows::ctrl_c()?;
    let mut brk = windows::ctrl_break()?;
    let mut close = windows::ctrl_close()?;
    let mut logoff = windows::ctrl_logoff()?;
    let mut shutdown = windows::ctrl_shutdown()?;
    Ok(tokio::select! {
        _ = interrupt.recv() => StopSignal::Interrupt,
        _ = brk.recv() => StopSignal::Break,
        _ = close.recv() => StopSignal::HangUp,
        _ = logoff.recv() => StopSignal::HangUp,
        _ = shutdown.recv() => StopSignal::HangUp,
    })
}

/// How long the work that is running may go on after a SIGTERM. The system sends that when it shuts down, and holds the shutdown up
/// for as long as the core stays (systemd: 90 s, then SIGKILL).
pub const TERMINATE_PATIENCE: Duration = Duration::from_secs(10);

/// Starts the one stop procedure for an OS stop request: `stop{whenIdle, quit}` (LR §5.1).
///
/// The drain commits at once. The idle wait ends when the busy count reaches zero, and after a SIGTERM no later than
/// [`TERMINATE_PATIENCE`] ([`cancel_what_still_runs`]). Then the final barriers, the connection close and the release run (§5.3).
/// There is deliberately no forced-exit timer: Node's `shutdown()` backstop
/// (`standalone/daemon.mjs:272`, 15 s) is the divergence `decisions.md` records, because a forced
/// exit would cut a durable write in flight.
///
/// A request that arrives while a stop is already under way is not an error.
pub fn stop_for(lifecycle: &Arc<Lifecycle>, signal: StopSignal) {
    // Node's `shutdown('SIGTERM')` (`daemon.mjs:1298-1308`): the stop steps abort the agent runs with the signal's name.
    lifecycle.note_trigger(signal.name());
    match lifecycle.stop(StopMode::WhenIdle, StopReason::Quit, None) {
        Ok(()) => tracing::info!(signal = signal.name(), "stop requested"),
        Err(error) => tracing::warn!(signal = signal.name(), %error, "stop request not taken"),
    }
}

/// After a SIGTERM, cancels the turns that still run once `patience` has passed, as the desktop's quit does. They end in good order: what
/// they wrote is kept, and the release waits for the last durable write as always.
///
/// The other requests go on waiting: a core that was started over SSH gets SIGHUP when that connection drops, and its work is to be
/// finished all the same.
pub async fn cancel_what_still_runs(lifecycle: &Arc<Lifecycle>, signal: StopSignal, patience: Duration) {
    if signal != StopSignal::Terminate {
        return;
    }
    mixdog_rt::time::sleep(patience).await;
    match lifecycle.stop(StopMode::Force, StopReason::Quit, None) {
        Ok(()) => tracing::info!(patience_ms = patience.as_millis() as u64, "the running work was cancelled for the stop"),
        // The usual case: it has stopped meanwhile.
        Err(error) => tracing::debug!(%error, "nothing left to cancel"),
    }
}

/// Waits for the first OS stop request and hands it to [`stop_for`].
pub async fn stop_on_signal(lifecycle: &Arc<Lifecycle>) -> io::Result<StopSignal> {
    let signal = stop_requested().await?;
    stop_for(lifecycle, signal);
    Ok(signal)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::AtomicBool;
    use std::sync::atomic::Ordering;
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;
    use crate::lifecycle::ActivityInfo;
    use crate::lifecycle::ActivityKind;
    use crate::lifecycle::CorePort;
    use crate::lifecycle::DrainNotice;
    use crate::lifecycle::LifecycleConfig;
    use crate::lifecycle::Ports;
    use crate::lifecycle::Running;
    use crate::lifecycle::StateName;
    use crate::lifecycle::testing::Recorder;

    /// A core whose final barrier is a durable write that stays in flight until the test lets it
    /// finish.
    struct SlowWrite {
        inner: Arc<Recorder>,
        work_held: Arc<AtomicBool>,
        started: mpsc::Sender<bool>,
        finish: Mutex<mpsc::Receiver<()>>,
    }

    impl CorePort for SlowWrite {
        fn drain_notice(&self, notice: &DrainNotice) {
            self.inner.drain_notice(notice);
        }
        fn health(&self, stalled_ms: u64) {
            self.inner.health(stalled_ms);
        }
        fn cancel_running(&self, running: &[Running]) {
            self.inner.cancel_running(running);
        }
        fn cut_new_tasks(&self) {
            self.inner.cut_new_tasks();
        }
        fn release_decision(&self, pid: u32) {
            self.inner.release_decision(pid);
        }
        fn final_barriers(&self) {
            let _ = self.started.send(self.work_held.load(Ordering::Acquire));
            let _ = self.finish.lock().unwrap().recv();
            self.inner.final_barriers();
        }
        fn close_connections(&self) {
            self.inner.close_connections();
        }
        fn close_ext_host(&self) {
            self.inner.close_ext_host();
        }
        fn close_data_handles(&self, drain: &crate::lifecycle::ManagedDrain) {
            self.inner.close_data_handles(drain);
        }
    }

    #[test]
    fn a_term_signal_waits_for_work_and_a_slow_durable_write_before_the_process_exits() {
        let recorder = Arc::new(Recorder::default());
        let work_held = Arc::new(AtomicBool::new(true));
        let (started, write_started) = mpsc::channel();
        let (finish_write, finish) = mpsc::channel();
        let root = tempfile::tempdir().unwrap();
        let lifecycle = Lifecycle::new(
            LifecycleConfig { instance_id: "instance-1".into(), version: "1.4.6".into(), runtime_root: root.path().to_owned() },
            Ports {
                core: Arc::new(SlowWrite { inner: recorder.clone(), work_held: work_held.clone(), started, finish: Mutex::new(finish) }),
                discovery: recorder.clone(),
                exiter: recorder.clone(),
            },
        );
        lifecycle.set_serving().unwrap();
        let work =
            lifecycle.begin_activity(ActivityInfo { kind: ActivityKind::Turn, thread_id: Some("t".into()), turn_id: Some("u".into()), title: "turn".into() });

        stop_for(&lifecycle, StopSignal::Terminate);
        // The idle wait: a turn runs, so the drain stays before release and starts no barrier.
        let status = lifecycle.status();
        assert_eq!(status.state, StateName::Draining);
        assert!(status.drain.as_ref().is_some_and(|drain| !drain.releasing), "release began while work was still running");
        assert!(write_started.try_recv().is_err());
        assert!(!recorder.has_exited());

        work_held.store(false, Ordering::Release);
        drop(work);
        let started_while_held = write_started.recv_timeout(Duration::from_secs(5)).expect("the final barrier never started");
        assert!(!started_while_held, "the final barrier started before the running work finished");
        // The durable write is in flight: the process is still there.
        assert!(!recorder.has_exited());

        finish_write.send(()).unwrap();
        recorder.wait_exit();
        let events = recorder.events();
        let at = |name: &str| events.iter().position(|e| e == name).unwrap_or_else(|| panic!("{name} missing in {events:?}"));
        assert!(at("final_barriers") < at("exit"), "{events:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_term_signal_cancels_the_work_that_goes_on_and_a_hang_up_leaves_it() {
        for signal in [StopSignal::Terminate, StopSignal::HangUp, StopSignal::Interrupt, StopSignal::Break] {
            let recorder = Arc::new(Recorder::default());
            let root = tempfile::tempdir().unwrap();
            let lifecycle = Lifecycle::new(
                LifecycleConfig { instance_id: "instance-1".into(), version: "1.4.6".into(), runtime_root: root.path().to_owned() },
                Ports { core: recorder.clone(), discovery: recorder.clone(), exiter: recorder.clone() },
            );
            lifecycle.set_serving().unwrap();
            let work = lifecycle.begin_activity(ActivityInfo {
                kind: ActivityKind::Turn,
                thread_id: Some("t".into()),
                turn_id: Some("u".into()),
                title: "turn".into(),
            });
            stop_for(&lifecycle, signal);
            assert_eq!(lifecycle.status().state, StateName::Draining);
            let mut patience = std::pin::pin!(cancel_what_still_runs(&lifecycle, signal, TERMINATE_PATIENCE));
            let early = mixdog_rt::time::timeout(Duration::from_secs(9), &mut patience).await;
            assert!(recorder.cancelled().is_empty(), "{signal:?} cancelled the turn too early");
            if signal == StopSignal::Terminate {
                assert!(early.is_err());
                mixdog_rt::time::timeout(Duration::from_secs(2), patience).await.expect("SIGTERM did not cancel the turn");
                let cancelled = recorder.cancelled();
                assert_eq!(cancelled.len(), 1);
                assert_eq!(cancelled[0].len(), 1);
                assert_eq!(cancelled[0][0].turn_id.as_deref(), Some("u"));
            } else {
                assert!(early.is_ok(), "{signal:?} set a timer");
                assert!(!recorder.has_exited());
            }
            drop(work);
            recorder.wait_exit();
            let events = recorder.events();
            let at = |name: &str| events.iter().position(|e| e == name).unwrap_or_else(|| panic!("{name} missing in {events:?}"));
            if signal == StopSignal::Terminate {
                assert!(at("cancel_running") < at("final_barriers"));
            }
            assert!(at("final_barriers") < at("exit"));
        }
    }

    #[test]
    fn signal_names_are_the_ones_node_records() {
        let names = [StopSignal::Terminate, StopSignal::Interrupt, StopSignal::HangUp, StopSignal::Break].map(StopSignal::name);
        assert_eq!(names, ["SIGTERM", "SIGINT", "SIGHUP", "SIGBREAK"]);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn sigterm_and_sighup_start_the_stop() {
        for (number, want) in [(libc::SIGTERM, StopSignal::Terminate), (libc::SIGHUP, StopSignal::HangUp)] {
            let wait = tokio::spawn(stop_requested());
            tokio::task::yield_now().await;
            // SAFETY: raise on our own process with a handler installed above.
            assert_eq!(unsafe { libc::raise(number) }, 0);
            assert_eq!(wait.await.unwrap().unwrap(), want);
        }
    }
}
