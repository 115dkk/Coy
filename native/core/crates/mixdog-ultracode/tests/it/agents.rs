//! `agent()`: what it hands over, what it refuses, and what it gives back.

use std::sync::atomic::Ordering::SeqCst;

use mixdog_ultracode::AgentCall;
use mixdog_ultracode::AgentFailure;
use mixdog_ultracode::Event;
use mixdog_ultracode::Limits;
use mixdog_ultracode::Run;
use mixdog_ultracode::run;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::support::Act;
use crate::support::Fake;
use crate::support::error;
use crate::support::go;
use crate::support::plain;
use crate::support::say;

#[tokio::test]
async fn every_option_reaches_the_host() {
    let host = Fake::echo();
    let body = "phase('First')
        await agent('a', { label: 'l', phase: 'p', model: 'm', provider: 'v', effort: 'high', agentType: 'reviewer', isolation: 'worktree' })
        await agent('b', { label: undefined, model: null, effort: '' })
        await agent('c')";
    go(&host, body).await.unwrap();
    let text = |text: &str| Some(text.to_owned());
    let bare = AgentCall {
        index: 1,
        prompt: "b".to_owned(),
        label: None,
        phase: text("First"),
        schema: None,
        model: None,
        provider: None,
        effort: None,
        agent: None,
        isolated: false,
    };
    let calls = host.calls.lock().unwrap().clone();
    assert_eq!(
        calls[0],
        AgentCall {
            index: 0,
            prompt: "a".to_owned(),
            label: text("l"),
            phase: text("p"),
            schema: None,
            model: text("m"),
            provider: text("v"),
            effort: text("high"),
            agent: text("reviewer"),
            isolated: true,
        }
    );
    assert_eq!(calls[1], bare);
    assert_eq!(calls[2], AgentCall { index: 2, prompt: "c".to_owned(), ..bare });
}

#[tokio::test]
async fn a_call_that_makes_no_sense_throws_where_it_stands() {
    for (call, reason) in [
        ("agent()", "TypeError: agent() takes a prompt first"),
        ("agent('  ')", "TypeError: agent() takes a prompt first"),
        ("agent({ prompt: 'a' })", "TypeError: agent() takes a prompt first"),
        ("agent('a', 'b')", "TypeError: agent() takes its options as an object"),
        ("agent('a', { lable: 'x' })", "TypeError: agent() has no option `lable`. It has label, phase, schema, model, provider, effort, agentType, isolation"),
        ("agent('a', { label: 3 })", "TypeError: opts.label must be a string"),
        ("agent('a', { isolation: 'remote' })", "TypeError: opts.isolation can only be 'worktree', and this is \"remote\""),
        ("agent('a', { schema: { type: 'array' } })", "TypeError: the root of opts.schema must be an object"),
        ("agent('a', { schema: { type: 'object', properties: { a: { type: 'text' } } } })", "TypeError: opts.schema is not a JSON Schema"),
        ("agent('a', { schema: { type: 'object', properties: { check() {} } } })", "TypeError: opts.schema.properties.check is a function"),
    ] {
        let error = error(&format!("const before = 1\nawait {call}")).await;
        assert!(error.starts_with(&format!("line 3: {reason}")), "{call}: {error}");
    }
}

#[tokio::test]
async fn an_agent_that_failed_or_was_stopped_is_null_and_an_event() {
    let host = Fake::new(|call| match call.prompt.as_str() {
        "fail" => Act::Fail("no credit"),
        "stop" => Act::Stop,
        _ => say("fine"),
    });
    let body = "return parallel(['fail', 'stop', 'work'].map((prompt) => () => agent(prompt)))";
    assert_eq!(go(&host, body).await.unwrap(), json!([null, null, "fine"]));
    let ended: Vec<_> = host.events().into_iter().filter(|event| matches!(event, Event::AgentEnded { .. })).collect();
    assert_eq!(
        ended,
        [
            Event::AgentEnded { index: 0, result: Err(AgentFailure::Failed("no credit".to_owned())) },
            Event::AgentEnded { index: 1, result: Err(AgentFailure::Stopped) },
            Event::AgentEnded { index: 2, result: Ok(()) },
        ]
    );
}

#[tokio::test]
async fn a_call_for_something_there_is_none_of_throws() {
    let host = Fake::new(|call| if call.model.is_some() { Act::Refuse("there is no model \"x\"") } else { say("fine") });
    let body = "try { await agent('a', { model: 'x' }) } catch (error) { return [error.message, await agent('b')] }";
    assert_eq!(go(&host, body).await.unwrap(), json!(["there is no model \"x\"", "fine"]));
    let refused = AgentFailure::Failed("there is no model \"x\"".to_owned());
    assert!(host.events().contains(&Event::AgentEnded { index: 0, result: Err(refused) }));
}

#[tokio::test]
async fn past_the_number_of_agents_a_call_throws() {
    let host = Fake::echo();
    let body = "const got = []
        try { for (;;) got.push(await agent('a')) } catch (error) { return { got: got.length, why: error.message } }";
    let limits = Limits { agents: 3, ..Limits::default() };
    let result = run(Run { limits, ..plain(body).await }, host.clone(), CancellationToken::new()).await.unwrap();
    assert_eq!(result, json!({ "got": 3, "why": "this run has asked for 3 agents, which is as many as it may" }));
    assert_eq!(host.prompts().len(), 3);
}

#[tokio::test]
async fn the_budget_is_what_the_host_counts_and_ends_the_asking() {
    let host = Fake::echo();
    host.cost.store(400, SeqCst);
    let body = "const seen = [[budget.total, budget.spent(), budget.remaining()]]
        while (budget.remaining() > 0) { await agent('a'); seen.push(budget.remaining()) }
        try { await agent('one more') } catch (error) { seen.push(error.message) }
        return seen";
    let result = run(Run { budget: Some(1_000), ..plain(body).await }, host.clone(), CancellationToken::new()).await.unwrap();
    assert_eq!(result, json!([[1000, 0, 1000], 600, 200, 0, "the token budget of this run is spent, so no more agents are asked"]));
    assert_eq!(host.prompts().len(), 3);
}

#[tokio::test]
async fn without_a_budget_there_is_no_end_to_it() {
    let result = go(&Fake::echo(), "return [budget.total, budget.spent(), budget.remaining() === Infinity]").await;
    assert_eq!(result.unwrap(), json!([null, 0, true]));
}

#[tokio::test]
async fn agents_that_wait_when_the_budget_runs_out_are_not_started() {
    let host = Fake::echo();
    host.cost.store(600, SeqCst);
    let body = "const all = await Promise.allSettled([1, 2, 3, 4].map((n) => agent(`${n}`)))
        return all.map((one) => one.value ?? one.reason.message)";
    let limits = Limits { at_once: 1, ..Limits::default() };
    let result = run(Run { budget: Some(1_000), limits, ..plain(body).await }, host.clone(), CancellationToken::new()).await.unwrap();
    let spent = "the token budget of this run is spent, so no more agents are asked";
    assert_eq!(result, json!(["<1>", "<2>", spent, spent]));
    assert_eq!(host.prompts(), ["1", "2"]);
    assert!(!host.events().contains(&Event::AgentStarted { index: 2 }));
}

#[tokio::test]
async fn an_error_nobody_waits_for_is_told() {
    let host = Fake::echo();
    go(&host, "agent('a', { lable: 'x' })\nreturn 1").await.unwrap();
    assert_eq!(host.log().len(), 1);
    assert!(host.log()[0].starts_with("an error nobody waited for: line 2: TypeError: agent() has no option `lable`"), "{:?}", host.log());
}

#[tokio::test]
async fn a_very_long_answer_is_cut_and_says_so() {
    let host = Fake::new(|_| say("가".repeat(1_000)));
    let limits = Limits { value_bytes: 100, ..Limits::default() };
    let body = "const text = await agent('a')\nreturn [text.slice(0, 34), text.slice(34)].map((part) => part.length > 40 ? part : part.length)";
    let result = run(Run { limits, ..plain(body).await }, host, CancellationToken::new()).await.unwrap();
    assert_eq!(result, json!([34, "[cut here: the answer has 3000 bytes, and at most 100 are kept]"]));
}
