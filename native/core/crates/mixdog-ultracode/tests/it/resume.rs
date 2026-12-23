//! A run that starts again from the journal of an earlier one.

use std::sync::Arc;

use mixdog_fsio::Unlaned;
use mixdog_ultracode::Entry;
use mixdog_ultracode::Event;
use mixdog_ultracode::FileJournal;
use mixdog_ultracode::Journal;
use mixdog_ultracode::Outcome;
use mixdog_ultracode::Run;
use mixdog_ultracode::run;
use serde_json::Value;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::support::Act;
use crate::support::Fake;
use crate::support::Notes;
use crate::support::plain;
use crate::support::say;

/// Runs `body` from `earlier`, and gives its result and its own journal.
async fn again(host: &Arc<Fake>, body: &str, earlier: Vec<Entry>) -> (Value, Vec<Entry>) {
    let notes = Notes::after(&earlier);
    let run = run(Run { journal: Box::new(notes.clone()), earlier, ..plain(body).await }, host.clone(), CancellationToken::new());
    (run.await.unwrap(), notes.entries())
}

/// The indexes of the calls whose answers were taken from the earlier run.
fn kept(host: &Fake) -> Vec<u32> {
    host.events().iter().filter_map(|event| if let Event::AgentKept { call, .. } = event { Some(call.index) } else { None }).collect()
}

const FOUR: &str = "const all = []\nfor (const n of ['a', 'b', 'c', 'd']) all.push(await agent(n, { label: n }))\nreturn all";

#[tokio::test]
async fn an_unchanged_script_asks_nobody() {
    let (first, journal) = again(&Fake::echo(), FOUR, Vec::new()).await;
    assert_eq!(journal.len(), 4);
    let host = Fake::echo();
    let (second, copy) = again(&host, FOUR, journal.clone()).await;
    assert_eq!(second, first);
    assert_eq!(kept(&host), [0, 1, 2, 3]);
    assert!(host.prompts().is_empty());
    assert_eq!(copy, journal, "the new journal is whole without the old one");
}

#[tokio::test]
async fn from_the_first_call_that_changed_everything_is_asked_anew() {
    let (_, journal) = again(&Fake::echo(), FOUR, Vec::new()).await;
    let host = Fake::echo();
    let (result, _) = again(&host, &FOUR.replace("'c'", "'C'"), journal).await;
    assert_eq!(result, json!(["<a>", "<b>", "<C>", "<d>"]));
    assert_eq!(kept(&host), [0, 1]);
    assert_eq!(host.prompts(), ["C", "d"]);
}

/// A run that ends without a result is as good a start as the one it came from: what it did not get to is still there.
#[tokio::test]
async fn what_a_failed_run_did_not_get_to_is_kept_for_the_next() {
    let (_, journal) = again(&Fake::echo(), FOUR, Vec::new()).await;
    let host = Fake::echo();
    let notes = Notes::after(&journal);
    let broken = FOUR.replace("all.push(", "if (n === 'c') throw new Error('no'); else all.push(");
    let failed = run(Run { journal: Box::new(notes.clone()), earlier: journal.clone(), ..plain(&broken).await }, host.clone(), CancellationToken::new()).await;
    assert!(failed.is_err() && kept(&host).len() == 2);
    assert_eq!(notes.entries(), journal);
    let host = Fake::echo();
    let (_, copy) = again(&host, FOUR, notes.entries()).await;
    assert!(host.prompts().is_empty() && copy == journal);

    // But not what comes after a call that asks for something else: it was answered to another question.
    let notes = Notes::after(&journal);
    let other = format!("{}\nthrow 1", FOUR.replace("'b'", "'B'").replace("'c', ", "").replace("return all", ""));
    let run = run(Run { journal: Box::new(notes.clone()), earlier: journal.clone(), ..plain(&other).await }, Fake::echo(), CancellationToken::new());
    assert!(run.await.is_err());
    let left: Vec<_> = notes.entries().iter().map(|entry| (entry.index, entry.digest == journal[entry.index as usize].digest)).collect();
    assert_eq!(left, [(0, true), (1, false), (2, false)]);
}

#[tokio::test]
async fn how_a_call_is_shown_is_not_what_it_asks() {
    let (_, journal) = again(&Fake::echo(), FOUR, Vec::new()).await;
    let host = Fake::echo();
    again(&host, &FOUR.replace("label: n", "label: 'agent ' + n, phase: 'All'"), journal.clone()).await;
    assert_eq!(kept(&host).len(), 4);
    let host = Fake::echo();
    again(&host, &FOUR.replace("label: n", "effort: 'low'"), journal).await;
    assert_eq!(kept(&host).len(), 0);
}

#[tokio::test]
async fn a_call_that_failed_is_asked_again_and_so_are_those_after_it() {
    let failing = Fake::new(|call| if call.prompt == "b" { Act::Fail("no credit") } else { say(call.prompt.clone()) });
    let (first, journal) = again(&failing, FOUR, Vec::new()).await;
    assert_eq!(first, json!(["a", null, "c", "d"]));
    assert_eq!(journal[1].outcome, Outcome::Failed("no credit".to_owned()));
    let host = Fake::echo();
    let (second, _) = again(&host, FOUR, journal).await;
    assert_eq!(second, json!(["a", "<b>", "<c>", "<d>"]));
    assert_eq!(kept(&host), [0]);
}

#[tokio::test]
async fn a_pipeline_whose_items_overtook_each_other_is_repeated_as_it_was() {
    let body = "return pipeline(['slow', 'fast', 'faster'], (item) => agent('read ' + item), (text) => agent('judge ' + text, { schema: { type: 'object' } }))";
    let host = Fake::new(|call| match call.prompt.lines().next().unwrap_or_default() {
        "read slow" => Act::SayAfter("slow", "slow".to_owned()),
        "read fast" => Act::SayAfter("fast", "fast".to_owned()),
        "read faster" => say("faster"),
        judge => say(json!({ "of": judge }).to_string()),
    });
    let ((first, journal), ()) = tokio::join!(again(&host, body, Vec::new()), async {
        host.until(|events| events.contains(&Event::AgentEnded { index: 3, result: Ok(()) })).await;
        host.open("fast");
        host.until(|events| events.contains(&Event::AgentEnded { index: 4, result: Ok(()) })).await;
        host.open("slow");
    });
    assert_eq!(first, json!([{ "of": "judge slow" }, { "of": "judge fast" }, { "of": "judge faster" }]));
    assert_eq!(journal.iter().map(|entry| entry.index).collect::<Vec<_>>(), [2, 3, 1, 4, 0, 5]);
    let host = Fake::echo();
    let (second, copy) = again(&host, body, journal.clone()).await;
    assert_eq!(second, first);
    assert!(host.prompts().is_empty());
    assert_eq!(copy, journal);
}

#[tokio::test]
async fn a_run_that_was_stopped_goes_on_from_what_it_had() {
    let host = Fake::new(|call| if call.prompt == "c" { Act::Never } else { say(call.prompt.clone()) });
    let notes = Notes::default();
    let cancel = CancellationToken::new();
    let running = run(Run { journal: Box::new(notes.clone()), ..plain(FOUR).await }, host.clone(), cancel.clone());
    let (stopped, ()) = tokio::join!(running, async {
        host.started(2).await;
        cancel.cancel();
    });
    assert!(stopped.is_err());
    let host = Fake::echo();
    let (result, _) = again(&host, FOUR, notes.entries()).await;
    assert_eq!(result, json!(["a", "b", "<c>", "<d>"]));
    assert_eq!(kept(&host), [0, 1]);
}

#[tokio::test]
async fn answers_already_had_cost_no_budget() {
    let (_, journal) = again(&Fake::echo(), FOUR, Vec::new()).await;
    let host = Fake::echo();
    host.spent.store(1_000, std::sync::atomic::Ordering::SeqCst);
    let result = run(Run { budget: Some(1_000), earlier: journal, ..plain(FOUR).await }, host, CancellationToken::new()).await;
    assert_eq!(result.unwrap(), json!(["<a>", "<b>", "<c>", "<d>"]));
}

#[test]
fn a_file_holds_the_entries_and_ignores_a_line_that_was_cut_off() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("journal.jsonl");
    let entries = [
        Entry { index: 1, digest: "d1".to_owned(), outcome: Outcome::Answer { value: json!("두 줄\nof text 🎉"), session: Some("s".to_owned()) } },
        Entry { index: 0, digest: "d0".to_owned(), outcome: Outcome::Failed("no".to_owned()) },
        Entry { index: 2, digest: "d2".to_owned(), outcome: Outcome::Answer { value: json!({ "n": 1.5 }), session: None } },
    ];
    let mut journal = FileJournal::create(&path, &[]).unwrap();
    for entry in &entries {
        journal.keep(entry).unwrap();
    }
    assert_eq!(FileJournal::read(&path).unwrap(), entries);
    assert!(FileJournal::create(&path, &[]).is_err(), "a journal is not written over");

    // The next run's begins with the answers, and says what of them no longer counts.
    let next = folder.path().join("next.jsonl");
    let mut journal = FileJournal::create(&next, &entries).unwrap();
    assert_eq!(FileJournal::read(&next).unwrap(), [entries[0].clone(), entries[2].clone()], "what failed is no answer");
    journal.void(2).unwrap();
    journal.keep(&entries[1]).unwrap();
    assert_eq!(FileJournal::read(&next).unwrap(), entries[..2]);

    let whole = mixdog_fsio::read(&Unlaned, &path).unwrap();
    assert_eq!(whole.iter().filter(|byte| **byte == b'\n').count(), 3);
    // Cut anywhere in the last line, its line break included.
    let second = whole.iter().enumerate().filter(|(_, byte)| **byte == b'\n').nth(1).unwrap().0 + 1;
    for end in [second, second + 1, whole.len() - 1] {
        mixdog_fsio::write(&Unlaned, &path, &whole[..end]).unwrap();
        assert_eq!(FileJournal::read(&path).unwrap(), entries[..2], "{end}");
    }
}
