//! Which agent works when.

use std::sync::atomic::Ordering::SeqCst;

use mixdog_ultracode::Event;
use mixdog_ultracode::Limits;
use mixdog_ultracode::Run;
use mixdog_ultracode::run;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::support::Act;
use crate::support::Fake;
use crate::support::go;
use crate::support::plain;
use crate::support::say;

/// Agents answer at once, but for the slow item's first stage, which waits at a gate.
fn one_slow() -> std::sync::Arc<Fake> {
    Fake::new(|call| match call.prompt.as_str() {
        "read slow" => Act::SayAfter("slow", "slow".to_owned()),
        other => say(other.rsplit(' ').next().unwrap_or_default()),
    })
}

#[tokio::test]
async fn an_item_of_a_pipeline_does_not_wait_for_the_others() {
    let host = one_slow();
    let body = "return pipeline(['slow', 'fast'], (item) => agent('read ' + item), (text) => agent('judge ' + text))";
    let (result, ()) = tokio::join!(go(&host, body), async {
        // Agent 2 is the judge of the fast item. It starts while the slow item is still being read, or this waits for ever.
        host.started(2).await;
        assert_eq!(host.prompts(), ["read slow", "read fast", "judge fast"]);
        host.open("slow");
    });
    assert_eq!(result.unwrap(), json!(["slow", "fast"]));
    assert_eq!(host.prompts()[3], "judge slow");
}

#[tokio::test]
async fn parallel_waits_for_all_of_them() {
    let host = one_slow();
    let body = "const read = await parallel(['slow', 'fast'].map((item) => () => agent('read ' + item)))
        log('all read')
        return parallel(read.map((text) => () => agent('judge ' + text)))";
    let (result, ()) = tokio::join!(go(&host, body), async {
        host.until(|events| events.contains(&Event::AgentEnded { index: 1, result: Ok(()) })).await;
        assert_eq!(host.prompts(), ["read slow", "read fast"]);
        assert!(host.log().is_empty());
        host.open("slow");
    });
    assert_eq!(result.unwrap(), json!(["slow", "fast"]));
    assert_eq!(host.prompts()[2..], ["judge slow", "judge fast"]);
}

#[tokio::test]
async fn a_stage_gets_what_came_before_the_item_and_its_index() {
    let host = Fake::echo();
    let body = "return pipeline(['a', 'b'], (previous, item, index) => [previous, item, index], async (previous, item, index) => ({ previous, item, index }))";
    assert_eq!(
        go(&host, body).await.unwrap(),
        json!([{ "previous": ["a", "a", 0], "item": "a", "index": 0 }, { "previous": ["b", "b", 1], "item": "b", "index": 1 }])
    );
}

#[tokio::test]
async fn what_throws_leaves_null_and_a_line_in_the_log() {
    let host = Fake::echo();
    let body = "const stages = []
        const piped = await pipeline([1, 2], (n) => {
          if (n === 1) throw new TypeError('not one')
          return n
        }, (n) => { stages.push(n); return n * 10 })
        const run = await parallel([() => 'kept', () => { throw new Error('no') }, async () => missing.name])
        return { piped, stages, run }";
    assert_eq!(go(&host, body).await.unwrap(), json!({ "piped": [null, 20], "stages": [2], "run": ["kept", null, null] }));
    assert_eq!(
        host.log(),
        [
            "pipeline(): item 0 is null, because it threw: TypeError: not one (line 4)",
            "parallel(): item 1 is null, because it threw: no (line 7)",
            "parallel(): item 2 is null, because it threw: ReferenceError: missing is not defined (line 7)",
        ]
    );
}

#[tokio::test]
async fn only_so_many_agents_work_at_once_and_the_others_wait_in_order() {
    let host = Fake::new(|call| Act::SayAfter("all", call.prompt.clone()));
    let body = "return parallel(Array.from({ length: 10 }, (_, at) => () => agent(`${at}`)))";
    let run = run(Run { limits: Limits { at_once: 3, ..Limits::default() }, ..plain(body).await }, host.clone(), CancellationToken::new());
    let (result, ()) = tokio::join!(run, async {
        host.until(|events| events.iter().filter(|event| matches!(event, Event::AgentQueued(_))).count() == 10).await;
        host.started(2).await;
        assert_eq!(host.at_work.load(SeqCst), 3);
        host.open("all");
    });
    assert_eq!(result.unwrap(), json!(["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"]));
    assert_eq!(host.most_at_work.load(SeqCst), 3);
    let started: Vec<u32> = host.events().iter().filter_map(|event| if let Event::AgentStarted { index } = event { Some(*index) } else { None }).collect();
    assert_eq!(started, (0..10).collect::<Vec<_>>());
}

#[tokio::test]
async fn events_come_in_the_order_things_happen() {
    let host = Fake::echo();
    go(&host, "phase('Read'); log('one'); await agent('a', { label: 'first' }); phase('Judge'); console.log('two', { n: 2 }, [3], undefined)").await.unwrap();
    let events: Vec<String> = host
        .events()
        .iter()
        .map(|event| match event {
            Event::Phase(title) => format!("phase {title}"),
            Event::Log(line) => format!("log {line}"),
            Event::AgentQueued(call) => format!("queued {} {:?} in {:?}", call.index, call.label.as_deref().unwrap(), call.phase.as_deref().unwrap()),
            Event::AgentStarted { index } => format!("started {index}"),
            Event::AgentEnded { index, result } => format!("ended {index} {result:?}"),
            Event::AgentKept { .. } => "kept".to_owned(),
        })
        .collect();
    assert_eq!(
        events,
        ["phase Read", "log one", "queued 0 \"first\" in \"Read\"", "started 0", "ended 0 Ok(())", "phase Judge", "log two {\"n\":2} [3] undefined"]
    );
}

#[tokio::test]
async fn promises_in_place_of_functions_are_explained() {
    for (body, reason) in [
        (
            "await parallel([agent('a')])",
            "line 2: TypeError: parallel() takes functions, not promises: item 0 is a promise. Write parallel(items.map((item) => () => agent(...)))",
        ),
        ("await parallel(['a'])", "line 2: TypeError: parallel() takes functions, not values: item 0 is a string."),
        ("await parallel(agent('a'))", "line 2: TypeError: parallel() takes an array first, and this is a promise"),
        ("await pipeline({ length: 2 }, (x) => x)", "line 2: TypeError: pipeline() takes an array first, and this is an object"),
        ("await pipeline([1], agent('a'))", "line 2: TypeError: pipeline() takes a function for each stage, and stage 1 is a promise"),
        ("await parallel(new Array(4097).fill(() => 1))", "line 2: RangeError: parallel() takes at most 4096 items, and these are 4097"),
    ] {
        let error = crate::support::error(body).await;
        assert!(error.starts_with(reason), "{body}: {error}");
    }
}
