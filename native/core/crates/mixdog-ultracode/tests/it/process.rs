//! The process a script runs in: what a script can do to it, and what the core makes of its end.

use std::io::Read;
use std::io::Write;
use std::time::Duration;
use std::time::Instant;

use mixdog_spawn::owned::OwnedChild;
use mixdog_spawn::owned::Reaped;
use mixdog_ultracode::Engine;
use mixdog_ultracode::Limits;
use mixdog_ultracode::OwnedCommand;
use mixdog_ultracode::Run;
use mixdog_ultracode::RunError;
use mixdog_ultracode::Script;
use mixdog_ultracode::run;
use serde_json::Value;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::support::Act;
use crate::support::Fake;
use crate::support::Notes;
use crate::support::engine;
use crate::support::plain;
use crate::support::plain_on;
use crate::support::say;
use crate::support::source;

const WORKER: fn() -> String = || mixdog_testkit::bin_exe!("ultracode_worker");

/// Computes in native code for longer than anybody waits: no loop of the script's is counted.
const ENDLESS: &str = "const found = /^(\\w+\\s?)*:$/.exec('the agent wrote one ordinary line of prose here and no colon')";

async fn ends(body: &str, engine: &Engine) -> RunError {
    let limits = Limits { loop_iterations: u64::MAX, ..Limits::default() };
    run(Run { limits, ..plain_on(engine, body).await }, Fake::echo(), CancellationToken::new()).await.expect_err(body)
}

#[tokio::test]
async fn a_script_that_overflows_the_stack_ends_its_run_and_nothing_else() {
    for body in [
        "return JSON.stringify({ a: 1 }, (key, value) => ({ key, value }))",
        "const f = () => ({ get a() { return f() } })\nreturn JSON.stringify(f())",
        "const f = () => ({ toJSON() { return { a: f() } } })\nreturn JSON.stringify(f())",
    ] {
        assert_eq!(ends(body, &engine()).await, RunError::Depth, "{body}");
    }
}

#[tokio::test]
async fn a_script_that_eats_memory_ends_its_run_and_nothing_else() {
    for body in ["let s = 'x'\nwhile (s.length < 1e13) s += s\nreturn s.length", "const all = []\nfor (;;) all.push('0123456789'.repeat(999_999) + all.length)"]
    {
        assert_eq!(ends(body, &engine()).await, RunError::Memory { mebibytes: 512 }, "{body}");
    }
}

#[tokio::test]
async fn a_script_that_computes_without_asking_for_anything_is_ended() {
    let engine = engine().computing(Duration::from_secs(1));
    // The last computes in small steps, none of which is a loop of its own.
    let steps = "const next = () => Promise.resolve().then(next)\nawait next()";
    for body in [ENDLESS, "return new Array(4294967295).indexOf(1)", &format!("await agent('a')\n{ENDLESS}"), steps] {
        assert_eq!(ends(body, &engine).await, RunError::Computed { seconds: 1 }, "{body}");
    }
    // Only an agent that is asked puts the end off, and a run has so many of them. A script that says more than is kept, or asks
    // for agents it cannot have, gets nowhere by it.
    let limits = Limits { agents: 3, log_bytes: 1_000, loop_iterations: u64::MAX, ..Limits::default() };
    for said in ["log('on')", "phase('on')", "try { await agent('a') } catch {}", "agent('a').catch(() => {})"] {
        let body = format!("while (true) {{ {said}; await null }}");
        let result = run(Run { limits: limits.clone(), ..plain_on(&engine, &body).await }, Fake::echo(), CancellationToken::new()).await;
        assert_eq!(result, Err(RunError::Computed { seconds: 1 }), "{body}");
    }
    // Its schemas are as much its own as its code is, and each of these doubles the work of the one before.
    let host = Fake::new(|_| say(r#"{"a":"text"}"#));
    let body = "const $defs = { d0: { type: 'number' } }\nfor (let i = 1; i < 60; i++) $defs[`d${i}`] = { anyOf: [1, 2].map(() => ({ $ref: `#/$defs/d${i - 1}` })) }\n\
                return agent('a', { schema: { type: 'object', properties: { a: { $ref: '#/$defs/d59' } }, $defs } })";
    let result = run(plain_on(&engine, body).await, host, CancellationToken::new()).await;
    assert_eq!(result, Err(RunError::Computed { seconds: 1 }));
}

/// The time counts from the last thing asked for, so a script that asks for much may take much.
#[tokio::test]
async fn a_script_that_asks_again_and_again_may_compute_for_longer() {
    let limit = Duration::from_millis(700);
    let engine = engine().computing(limit);
    // A fast machine needs more rounds to compute for longer than the limit.
    for rounds in [40, 160, 640] {
        let body = format!(
            "const some = () => {{ for (let i = 0; i < 900_000; i++) {{}} }}\nfor (let i = 0; i < {rounds}; i++) {{ await agent('a'); some() }}\nreturn 'done'"
        );
        let began = Instant::now();
        assert_eq!(run(plain_on(&engine, &body).await, Fake::echo(), CancellationToken::new()).await, Ok(json!("done")));
        if began.elapsed() > limit * 2 {
            return;
        }
    }
    panic!("it did not compute for long enough to show anything");
}

#[tokio::test]
async fn a_stop_does_not_wait_for_native_code() {
    let (host, cancel) = (Fake::echo(), CancellationToken::new());
    let running = run(plain(&format!("log('computing')\n{ENDLESS}")).await, host.clone(), cancel.clone());
    let (result, stopped) = tokio::join!(running, async {
        host.until(|events| !events.is_empty()).await;
        mixdog_rt::time::sleep(Duration::from_millis(100)).await;
        cancel.cancel();
        Instant::now()
    });
    assert_eq!(result, Err(RunError::Stopped));
    // The process goes at the end of its input. One that does not is killed after a second.
    assert!(stopped.elapsed() < Duration::from_secs(5), "{:?}", stopped.elapsed());
}

/// What a core that ended leaves: its process sees its input end, whatever the script is in the middle of.
#[tokio::test]
async fn the_process_ends_with_its_input() {
    let (child, mut pipes) = OwnedChild::spawn(&OwnedCommand::new(WORKER()).bare()).await.unwrap();
    let guard = json!({ "computing": 600_000, "memory": 1_u64 << 40 });
    let begin = json!({ "args": null, "budget": null, "spent": 0, "limits": serde_json::to_value(Limits::default()).unwrap() });
    for line in [json!({ "read": { "source": source(ENDLESS), "guard": guard } }), json!({ "begin": begin })] {
        pipes.input.write_all(format!("{line}\n").as_bytes()).unwrap();
    }
    let mut heard = [0; 10];
    pipes.output.read_exact(&mut heard).unwrap();
    assert_eq!(&heard, br#"{"script":"#);
    mixdog_rt::time::sleep(Duration::from_millis(200)).await;
    assert!(child.reaped().now().is_none(), "it computes");
    drop(pipes.input);
    let reaped = mixdog_rt::time::timeout(Duration::from_secs(20), child.reaped().wait()).await.expect("it ends");
    assert!(matches!(reaped, Reaped::Exited(status) if status.success()), "{reaped:?}");
}

/// What the agents answered before the script broke its process stands in the journal, that which it had not heard included.
#[tokio::test]
async fn a_run_goes_on_from_one_whose_process_ended() {
    let notes = Notes::default();
    let host = Fake::echo();
    let body = "const early = agent('early')\nconst first = await agent('first')\nif (args) JSON.stringify({ a: 1 }, (key, value) => ({ key, value }))\n\
                return [await early, first]";
    let broken = Run { args: json!(true), journal: Box::new(notes.clone()), ..plain(body).await };
    assert_eq!(run(broken, host, CancellationToken::new()).await, Err(RunError::Depth));
    assert_eq!(notes.entries().len(), 2);
    let host = Fake::echo();
    let again = Run { earlier: notes.entries(), ..plain(body).await };
    assert_eq!(run(again, host.clone(), CancellationToken::new()).await, Ok(json!(["<early>", "<first>"])));
    assert!(host.prompts().is_empty());
}

/// The calls of a run that wait take only so much of the core's memory.
#[tokio::test]
async fn calls_that_wait_take_only_so_much() {
    let host = Fake::new(|_| Act::Never);
    let body = "const text = 'x'.repeat(1_000_000)\nfor (let i = 0; i < 100; i++) agent(text).catch((error) => log(`${i}: ${error.message}`))\n\
                await new Promise(() => {})";
    let cancel = CancellationToken::new();
    let (result, ()) = tokio::join!(run(plain(body).await, host.clone(), cancel.clone()), async {
        host.until(|_| host.log().len() == 100 - 67).await;
        cancel.cancel();
    });
    assert_eq!(result, Err(RunError::Stopped));
    assert!(host.log()[0].starts_with("67: the prompts of the agents that wait take more than 64 MiB together"), "{}", host.log()[0]);
}

/// A process that a script has broken can say anything. None of it is believed.
#[tokio::test]
async fn what_no_engine_says_ends_the_run() {
    let call = |index: u32, prompt: &str| json!({ "ask": { "index": index, "prompt": prompt, "label": null, "phase": null, "schema": null, "model": null, "provider": null, "effort": null, "agent": null, "isolated": false } });
    let nest = |levels: usize| (0..levels).fold(json!(1), |inner, _| json!([inner]));
    let two = Limits { agents: 2, value_bytes: 100, log_bytes: 100, ..Limits::default() };
    for (lines, why) in [
        (vec![json!("nonsense")], "unknown variant"),
        (vec![json!({ "ask": { "index": 0 } })], "missing field"),
        (vec![call(1, "a")], "a call that is not the next one"),
        (vec![call(0, "a"), call(0, "a")], "a call that is not the next one"),
        (vec![call(0, "a"), call(1, "a"), call(2, "a")], "a call that is not the next one"),
        (vec![call(0, &"a".repeat(101))], "a call of a size there is not"),
        (vec![call(0, " ")], "a call of a size there is not"),
        (vec![json!({ "log": "x".repeat(300) })], "more log lines than it may"),
        (vec![json!({ "phase": "" }); 20], "more log lines than it may"),
        (vec![call(0, "a"), json!("waits"), json!({ "log": "x" })], "it went on without an answer"),
        (vec![call(0, "a"), json!("waits"), json!("waits")], "it went on without an answer"),
        (vec![json!({ "checked": { "index": 0, "result": { "Ok": 1 } } })], "an answer was checked twice"),
        (vec![json!({ "script": { "Ok": { "name": "a", "description": "b" } } })], "something out of its turn"),
        (vec![json!({ "ended": { "Err": "Stopped" } })], "an end that is not its own to tell"),
        (vec![json!({ "ended": { "Ok": nest(122) } })], "a result that nests too deep"),
        (vec![json!({ "ended": { "Ok": nest(127) } })], "recursion limit exceeded"),
    ] {
        let lines: Vec<String> = lines.iter().map(Value::to_string).collect();
        let broken = Engine::new(OwnedCommand::new(WORKER()).args(&lines));
        let host = Fake::new(|_| Act::Never);
        let result = run(Run { limits: two, ..plain_on(&broken, "").await }, host, CancellationToken::new()).await;
        let error = result.expect_err(why).to_string();
        assert!(error.starts_with("the script engine failed: its process said what no engine says: ") && error.contains(why), "{lines:?}: {error}");
    }
}

/// One that no longer measures itself is ended by the core's own clock, but not while it is the core that owes it an answer.
#[tokio::test]
async fn a_process_that_says_nothing_is_ended() {
    let says = |lines: &[&str]| Engine::new(OwnedCommand::new(WORKER()).args(lines)).silence(Duration::from_millis(300));
    let result = run(plain_on(&says(&[r#"{"log":"last words"}"#]), "").await, Fake::echo(), CancellationToken::new()).await;
    assert_eq!(result, Err(RunError::Silent { seconds: 0 }));

    let engine = engine().silence(Duration::from_millis(1_500));
    let host = Fake::new(|call| Act::SayAfter("late", call.prompt.clone()));
    let (result, ()) = tokio::join!(run(plain_on(&engine, "return agent('a')").await, host.clone(), CancellationToken::new()), async {
        host.started(0).await;
        mixdog_rt::time::sleep(Duration::from_secs(2)).await;
        host.open("late");
    });
    assert_eq!(result, Ok(json!("a")), "the agent takes its time");
}

#[tokio::test]
async fn a_program_that_is_not_there_is_an_error_of_the_script() {
    let error = Script::read(&Engine::new(OwnedCommand::new("/nowhere/coyd")), &source("return 1")).await.err().expect("no process");
    assert!(error.message.starts_with("the process of the script could not be started: "), "{error}");
}
