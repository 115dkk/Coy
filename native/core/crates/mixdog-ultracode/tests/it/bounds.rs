//! What a script may do inside its engine. What it does to its process is in `process.rs`.

use std::sync::Arc;
use std::sync::atomic::Ordering::SeqCst;

use mixdog_ultracode::Event;
use mixdog_ultracode::Limits;
use mixdog_ultracode::Run;
use mixdog_ultracode::RunError;
use mixdog_ultracode::run;
use serde_json::Value;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::support::Fake;
use crate::support::plain;

/// Bounds small enough for a test to reach in an unoptimised build.
fn small() -> Limits {
    Limits { loop_iterations: 10_000, instructions: 2_000_000, value_bytes: 10_000, log_bytes: 1_000, ..Limits::default() }
}

async fn bounded(host: &Arc<Fake>, body: &str) -> Result<Value, RunError> {
    run(Run { limits: small(), ..plain(body).await }, host.clone(), CancellationToken::new()).await
}

#[tokio::test]
async fn a_script_that_never_ends_is_ended() {
    for (body, reason) in [
        ("while (true) {}", "the script went through a loop more than 10000 times in one function call"),
        ("await agent('a')\nfor (;;) {}", "the script went through a loop more than 10000 times in one function call"),
        ("try { while (true) {} } catch { return 'caught' }", "the script went through a loop"),
        ("while (true) await null", "the script went through a loop"),
        (
            "const spin = () => { for (let i = 0; i < 9999; i++) {} }\nfor (let i = 0; i < 9999; i++) spin()",
            "the script computed for more than 2000000 instructions",
        ),
        ("const spin = () => {\n  while (true) {}\n}\nspin()", "line 2: the script went through a loop more than 10000 times in one function call"),
        ("async function* spin() { yield 1; for (;;) {} }\nfor await (const n of spin()) log(n)", "the script went through a loop"),
        ("async function* spin() { await null; for (;;) {} }\nawait spin().next()", "the script went through a loop"),
        ("function* spin() { for (;;) {} }\nawait null\nspin().next()", "the script went through a loop"),
        ("await agent('a').then(() => { for (;;) {} })", "the script went through a loop"),
        ("await parallel([async () => { await agent('a'); for (;;) {} }])", "the script went through a loop"),
        ("const next = () => Promise.resolve().then(next)\nawait next()", "the script computed for more than 2000000 instructions"),
        ("const deep = (n) => deep(n + 1) + 1\nreturn deep(0)", "line 2: the script called functions more than 512 deep"),
        ("const deep = () => [0].map(deep)\nreturn deep()", "line 2: the script called functions more than 512 deep"),
        ("const o = { get x() { return this.x } }\nreturn o.x", "line 2: the script called functions more than 512 deep"),
    ] {
        let error = bounded(&Fake::echo(), body).await.unwrap_err();
        assert!(matches!(error, RunError::Limit { .. }), "{body}: {error:?}");
        assert!(error.to_string().contains(reason), "{body}: {error}");
    }
}

#[tokio::test]
async fn work_left_behind_by_a_script_that_returned_does_not_hold_it() {
    let body = "const next = () => Promise.resolve().then(next)\nnext()\nreturn 'done'";
    assert_eq!(bounded(&Fake::echo(), body).await, Ok(json!("done")));
}

#[tokio::test]
async fn a_huge_text_is_refused_wherever_it_would_go() {
    for (body, reason) in [
        ("return 'x'.repeat(10_001)", "the result is larger than 10000 bytes"),
        ("return new Array(100000)", "the result is larger than 10000 bytes"),
        ("await agent('x'.repeat(10_001))", "the prompt has 10001 bytes, and at most 10000 are sent"),
        ("await agent('a', { label: 'x'.repeat(10_001) })", "opts is larger than 10000 bytes"),
        ("return 'x'.repeat(2 ** 40).length", "repeat() would make a text of more than 10000000 characters"),
        ("return 'x'.repeat(1_000_001).length", "repeat() would repeat a text more than 1000000 times"),
        ("return 'x'.padEnd(2 ** 31).length", "padEnd() would make a text of more than 10000000 characters"),
        ("return Array.from({ length: budget.remaining() })", "from() would make more than 1000000 items"),
        ("return new Array(4e9).fill(0)", "fill() would make more than 1000000 items"),
        ("throw new Error('x'.repeat(9_000))", "xxx"),
    ] {
        let error = bounded(&Fake::echo(), body).await.unwrap_err().to_string();
        assert!(error.contains(reason) && error.len() < 5_000, "{body}: {error}");
    }
}

#[tokio::test]
async fn a_value_that_nests_without_end_does_not_reach_native_code() {
    let nest = "let nest = []; for (let i = 0; i < 9000; i++) nest = [nest]\n";
    for (body, reason) in [
        ("return nest", "the result nests deeper than 120 levels"),
        ("return JSON.stringify(nest)", "stringify() was given a value that nests deeper than 100 levels"),
        ("return nest.flat(Infinity)", "flat() was given a value that nests deeper than 100 levels"),
        ("await agent('a', { schema: { type: 'object', properties: nest } })", "opts nests deeper than 120 levels"),
        ("return JSON.parse('['.repeat(9000) + ']'.repeat(9000))", "SyntaxError"),
    ] {
        let error = bounded(&Fake::echo(), &format!("{nest}{body}")).await.unwrap_err().to_string();
        assert!(error.contains(reason), "{body}: {error}");
    }
    let host = Fake::echo();
    assert_eq!(bounded(&host, &format!("{nest}log(nest); throw nest")).await.unwrap_err().to_string(), "the script threw a value that is no error");
    assert_eq!(host.log(), ["[object]"]);
}

#[tokio::test]
async fn the_log_takes_only_so_much() {
    let host = Fake::echo();
    bounded(&host, "for (let i = 0; i < 500; i++) { log('x'.repeat(84)); phase('p') }").await.unwrap();
    let log = host.log();
    assert_eq!(log.len(), 9);
    assert!(log[8].ends_with(" [the log is full: nothing after this is told]"), "{log:?}");
    assert_eq!(host.events().iter().filter(|event| matches!(event, Event::Phase(_))).count(), 8);
}

#[tokio::test]
async fn a_list_handed_over_as_arguments_may_be_long() {
    let body = "const all = []\nall.push(...Array.from({ length: 5000 }, (_, i) => i))\nreturn Math.max(...all)";
    assert_eq!(bounded(&Fake::echo(), body).await, Ok(json!(4999)));
}

#[tokio::test]
async fn args_that_nest_too_deep_are_refused() {
    let args = (0..200).fold(json!(1), |inner, _| json!([inner]));
    let host = Fake::echo();
    let result = run(Run { args, ..plain("return 1").await }, host.clone(), CancellationToken::new()).await;
    assert_eq!(result, Err(RunError::Value("args nests deeper than 120 levels".to_owned())));
    assert_eq!(host.at_work.load(SeqCst), 0);
}

/// Boa parses, compiles and runs these on the native stack.
#[tokio::test]
async fn what_nests_as_deep_as_it_may_runs_without_harm() {
    for (open, close, times) in [
        ("[", "]", 390),
        ("(()=>{", "})", 130),
        ("({a(){", "}})", 130),
        ("!", "", 7_000),
        ("- ", "", 7_900),
        ("a=>", "", 3_900),
        ("1,", "", 90_000),
        ("1+", "", 7_900),
        ("if(a){}else ", "", 1_900),
    ] {
        let body = format!("const a = 0;\n{}1{}\nreturn 'ran'", open.repeat(times), close.repeat(times));
        let result = run(plain(&body).await, Fake::echo(), CancellationToken::new()).await;
        assert_eq!(result, Ok(json!("ran")), "{open}");
    }
}

/// `Script::read` finds a name that two `let`, `const` or `class` declare. What else declares a name twice is left to the engine.
#[tokio::test]
async fn a_name_declared_twice_in_another_way_does_not_break_the_engine() {
    for body in ["let a = 1; var a = 2", "let a = 1; function a() {}", "function a() {} function a() {}\nreturn a()", "{ let a = 1; { var a = 2 } }"] {
        let source = format!("export const meta = {{ name: 'a', description: 'b' }};\n{body}");
        let Ok(script) = mixdog_ultracode::Script::read(&crate::support::engine(), &source).await else { continue };
        let result = run(Run { script, ..plain("").await }, Fake::echo(), CancellationToken::new()).await;
        assert!(!matches!(result, Err(RunError::Engine(_))), "{body}: {result:?}");
    }
}
