//! Runs that end before their script does.

use std::future::Future;
use std::sync::atomic::Ordering::SeqCst;

use mixdog_ultracode::Limits;
use mixdog_ultracode::Run;
use mixdog_ultracode::RunError;
use mixdog_ultracode::run;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::support::Act;
use crate::support::Fake;
use crate::support::Notes;
use crate::support::go;
use crate::support::plain;
use crate::support::say;

const THREE: &str = "return parallel([1, 2, 3].map((n) => () => agent(`${n}`)))";

#[tokio::test]
async fn cancelling_drops_every_agent() {
    let host = Fake::new(|_| Act::Never);
    let cancel = CancellationToken::new();
    let (result, ()) = tokio::join!(run(plain(THREE).await, host.clone(), cancel.clone()), async {
        host.started(2).await;
        assert_eq!(host.at_work.load(SeqCst), 3);
        cancel.cancel();
    });
    assert_eq!(result, Err(RunError::Stopped));
    assert_eq!(host.at_work.load(SeqCst), 0);
}

#[tokio::test]
async fn dropping_the_run_drops_every_agent() {
    let host = Fake::new(|_| Act::Never);
    let mut running = Box::pin(run(plain(THREE).await, host.clone(), CancellationToken::new()));
    tokio::select! {
        _ = &mut running => panic!("it cannot end"),
        () = host.started(2) => {}
    }
    drop(running);
    assert_eq!(host.at_work.load(SeqCst), 0);
}

#[tokio::test]
async fn a_run_that_was_stopped_before_it_began_asks_nobody() {
    let host = Fake::echo();
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert_eq!(run(plain(THREE).await, host.clone(), cancel).await, Err(RunError::Stopped));
    assert!(host.events().is_empty());
}

#[tokio::test]
async fn cancelling_does_not_wait_for_a_script_that_computes() {
    let host = Fake::echo();
    let cancel = CancellationToken::new();
    let limits = Limits { loop_iterations: u64::MAX, instructions: 50_000_000, ..Limits::default() };
    let (result, ()) = tokio::join!(run(Run { limits, ..plain("log('computing')\nwhile (true) {}").await }, host.clone(), cancel.clone()), async {
        host.until(|events| !events.is_empty()).await;
        cancel.cancel();
    });
    assert_eq!(result, Err(RunError::Stopped));
}

#[tokio::test]
async fn a_script_that_returns_does_not_wait_for_agents_it_let_go() {
    let host = Fake::new(|call| if call.prompt == "slow" { Act::Never } else { say("quick") });
    assert_eq!(go(&host, "agent('slow')\nreturn agent('quick')").await.unwrap(), json!("quick"));
    assert_eq!(host.at_work.load(SeqCst), 0);
}

#[tokio::test]
async fn a_script_that_waits_for_nothing_is_told_so() {
    let host = Fake::echo();
    assert_eq!(go(&host, "await agent('a')\nawait new Promise(() => {})").await, Err(RunError::Stuck));
}

#[tokio::test]
async fn a_journal_that_cannot_be_written_is_told_once() {
    struct Full;
    impl mixdog_ultracode::Journal for Full {
        fn keep(&mut self, _: &mixdog_ultracode::Entry) -> std::io::Result<()> {
            Err(std::io::Error::other("the disk is full"))
        }
        fn void(&mut self, _: u32) -> std::io::Result<()> {
            Ok(())
        }
    }
    let host = Fake::echo();
    let result = run(Run { journal: Box::new(Full), ..plain(THREE).await }, host.clone(), CancellationToken::new()).await;
    assert_eq!(result.unwrap(), json!(["<1>", "<2>", "<3>"]));
    assert_eq!(host.log().len(), 1);
    assert!(host.log()[0].ends_with("the disk is full"));
}

#[tokio::test]
async fn a_run_can_move_between_threads() {
    fn is_send<T: Future + Send>(future: T) -> T {
        future
    }
    let notes = Notes::default();
    let host = Fake::echo();
    let result = is_send(run(Run { journal: Box::new(notes.clone()), ..plain(THREE).await }, host, CancellationToken::new())).await;
    assert!(result.is_ok());
    assert_eq!(notes.entries().len(), 3);
}
