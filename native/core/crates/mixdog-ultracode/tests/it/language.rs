//! What a script can say, and what it cannot.

use serde_json::json;
use tokio_util::sync::CancellationToken;

use mixdog_ultracode::Run;
use mixdog_ultracode::run;

use crate::support::Fake;
use crate::support::error;
use crate::support::go;
use crate::support::plain;
use crate::support::say;
use crate::support::value;

#[tokio::test]
async fn the_body_is_an_async_function_and_its_value_the_result() {
    assert_eq!(
        value("const x = await Promise.resolve(2)\nif (x === 2) return { x, list: [1.5, 'a', null, true, undefined], gone: undefined }\nreturn 0").await,
        json!({ "x": 2, "list": [1.5, "a", null, true, null] })
    );
    assert_eq!(value("").await, json!(null));
    assert_eq!(value("return undefined").await, json!(null));
    assert_eq!(value("return meta.name").await, json!("test"));
    assert_eq!(value("return new Date(0)").await, json!("1970-01-01T00:00:00.000Z"));
    assert_eq!(value("return 3 / 1 // a comment on the last line").await, json!(3));
}

#[tokio::test]
async fn args_are_a_copy_of_what_was_given() {
    let args = json!({ "files": ["a.rs", "b.rs"], "deep": { "n": 1.5 } });
    let body = "args.files.push('c.rs')\nreturn [args, typeof args.missing]";
    let result = run(Run { args, ..plain(body).await }, Fake::echo(), CancellationToken::new()).await.unwrap();
    assert_eq!(result, json!([{ "files": ["a.rs", "b.rs", "c.rs"], "deep": { "n": 1.5 } }, "undefined"]));
    assert_eq!(value("return typeof args").await, json!("undefined"));
}

#[tokio::test]
async fn korean_and_emoji_go_through_unharmed() {
    let host = Fake::new(|call| say(format!("답: {} 🙆‍♀️", call.prompt)));
    let body = "const 이름 = '한글 👩‍💻'\nphase('읽기 📖')\nlog(이름)\nreturn { [이름]: await agent(`${이름}을 읽어 주세요`), length: '👩'.length, cut: '👩'.slice(0, 1) }";
    let result = go(&host, body).await.unwrap();
    assert_eq!(result, json!({ "한글 👩‍💻": "답: 한글 👩‍💻을 읽어 주세요 🙆‍♀️", "length": 2, "cut": "\u{fffd}" }));
    assert_eq!(host.prompts(), ["한글 👩‍💻을 읽어 주세요"]);
    assert_eq!(host.log(), ["한글 👩‍💻"]);
}

#[tokio::test]
async fn the_language_is_the_one_a_model_writes() {
    for (body, expected) in [
        (
            "const { a = 1, ...rest } = { b: 2, c: 3 }, [x, , y = 9] = [1, 2]\nreturn { a, rest, x, y }",
            json!({ "a": 1, "rest": { "b": 2, "c": 3 }, "x": 1, "y": 9 }),
        ),
        ("const o = { a: { b: null } }\nreturn [o?.a?.b?.c ?? 'none', o.z?.(), 2 ** 10, 1_000]", json!(["none", null, 1024, 1000])),
        ("function* g() { yield* [1, 2] }\nreturn [...g(), ...new Set([3, 3])]", json!([1, 2, 3])),
        (
            "async function* g() { for (const n of [1, 2]) yield await agent(`${n}`) }\nconst all = []; for await (const text of g()) all.push(text)\nreturn all",
            json!(["<1>", "<2>"]),
        ),
        ("return 'a.rs:12'.match(/(?<file>[^:]+):(?<line>\\d+)/).groups.line", json!("12")),
        ("return Object.groupBy([1, 2, 3], (n) => (n % 2 ? 'odd' : 'even'))", json!({ "odd": [1, 3], "even": [2] })),
        ("return Promise.race([agent('a'), new Promise(() => {})])", json!("<a>")),
        (
            "outer: for (const a of [1, 2]) for (const b of [1, 2]) if (a + b === 3) { log(a); continue outer }\nreturn [3, 1, 2].toSorted((a, b) => a - b).at(-1)",
            json!(3),
        ),
        ("class Count { #n = 0; add() { return ++this.#n } }\nconst count = new Count(); count.add()\nreturn count.add()", json!(2)),
        ("try { await agent('a', { nope: 1 }) } catch (error) { return error instanceof TypeError } finally { log('done') }", json!(true)),
    ] {
        assert_eq!(value(body).await, expected, "{body}");
    }
}

/// The two places Boa uses ICU4X for, with the version the workspace has and not the one Boa asks for.
#[tokio::test]
async fn text_beyond_ascii_is_normalized_and_named_as_unicode_says() {
    assert_eq!(
        value("return ['가', 'é', 'ﬁ'].map((text) => [text.normalize('NFD').length, text.normalize('NFKD').normalize('NFC')])").await,
        json!([[2, "가"], [2, "é"], [1, "fi"]])
    );
    assert_eq!(value("const 𠮷野家 = 1, ñ = 2, ℮ = 3\nreturn 𠮷野家 + ñ + ℮").await, json!(6));
}

#[tokio::test]
async fn what_a_resumed_run_could_not_repeat_throws_and_says_why() {
    for call in ["Date.now()", "new Date()", "Date()", "Math.random()", "new Date().getTime()"] {
        let error = error(&format!("const x = {call}")).await;
        assert!(error.starts_with("line 2: ") && error.contains("because a run that starts again must decide as it did before"), "{call}: {error}");
    }
    assert_eq!(
        value("const day = new Date('2026-12-22T10:00:00Z')\nreturn [day.getHours(), day instanceof Date, day.constructor === Date, Date.UTC(2026, 0), Date.parse('2026-01-01'), new Date(2026, 0, 1).toISOString()]").await,
        json!([10, true, true, 1_767_225_600_000_i64, 1_767_225_600_000_i64, "2026-01-01T00:00:00.000Z"])
    );
}

#[tokio::test]
async fn what_a_script_does_not_have_is_named_with_what_to_do_instead() {
    for (body, reason) in [
        ("require('fs')", "require is not defined. A script cannot load anything"),
        ("await fetch('https://example.com')", "fetch is not defined. A script has no network"),
        ("setTimeout(() => {}, 1)", "setTimeout is not defined. A script has no timers"),
        ("process.exit()", "process is not defined. A script has no files and no system"),
        ("eval('1')", "eval is not defined. A script cannot make code out of text"),
        ("new Function('return 1')", "Function is not defined. A script cannot make code out of text"),
        (";(() => {}).constructor('return 1')()", "a script cannot make code out of text"),
        (";(async () => {}).constructor('return 1')()", "a script cannot make code out of text"),
        ("await workflow('other')", "workflow() is not available here"),
    ] {
        let error = error(body).await;
        assert!(error.starts_with("line 2: ") && error.contains(reason), "{body}: {error}");
    }
    assert_eq!(
        value("return [typeof WeakRef, typeof FinalizationRegistry, typeof Temporal, typeof Intl]").await,
        json!(["undefined", "undefined", "undefined", "undefined"])
    );
}

#[tokio::test]
async fn an_error_has_the_line_it_was_thrown_on() {
    for (body, expected) in [
        ("const a = 1\n\nthrow new Error('here')", "line 4: here"),
        ("const f = () => {\n  null.x\n}\nawait 1\nf()", "line 3: TypeError: cannot convert 'null' or 'undefined' to object"),
        ("await agent('a')\nawait agent('b')\nmissing()", "line 4: ReferenceError: missing is not defined"),
        ("const f = () => {\n  return missing\n}\nlog('missing')\nf()", "line 3: ReferenceError: missing is not defined"),
        ("log('one')\nundeclared = 1", "line 3: ReferenceError: "),
        ("throw 'a text'", "a text"),
        ("throw { code: 3 }", "the script threw {\"code\":3}"),
        ("throw undefined", "the script threw a value that is no error"),
        ("class Odd extends Error { get message() { throw 1 } }\nthrow new Odd()", "line 3: the script threw an error without a message"),
        ("class Odd extends Error {}\nthrow new Odd('odd')", "line 3: odd"),
    ] {
        let error = error(body).await;
        assert!(error.starts_with(expected), "{body}: {error}");
    }
}

#[tokio::test]
async fn a_result_json_cannot_hold_says_where() {
    for (body, reason) in [
        ("return { list: [1, { go() {} }] }", "the result.list[1].go is a function, which JSON cannot hold"),
        ("return [NaN]", "the result[0] is NaN, which JSON cannot hold"),
        ("return { n: 1 / 0 }", "the result.n is infinite, which JSON cannot hold"),
        ("return 1n", "the result is a BigInt, which JSON cannot hold"),
        ("return { s: Symbol('a') }", "the result.s is a symbol, which JSON cannot hold"),
        ("return new Map([[1, 2]])", "the result is a Map, which JSON cannot hold: use Object.fromEntries(map)"),
        ("return { seen: new Set() }", "the result.seen is a Set, which JSON cannot hold: use [...set]"),
        ("return [agent('a')]", "the result[0] is a promise: await it first"),
        ("return { error: new Error('x') }", "the result.error is an Error, which JSON cannot hold: use its message"),
        ("const me = {}; me.me = me; return me", "the result nests deeper than 120 levels, or holds itself: the result.me.me.me.me.me..."),
    ] {
        assert_eq!(error(body).await, reason, "{body}");
    }
    assert_eq!(error("return { get x() { throw new Error('no') } }").await, "line 2: no");
}

/// The shapes ADR 0022 is about, as a model writes them.
#[tokio::test]
async fn the_scripts_the_feature_is_for_run() {
    let host = Fake::new(|call| {
        say(match call.label.as_deref() {
            Some(label) if label.starts_with("review:") => {
                format!(r#"{{"findings":[{{"title":"{label} 1","file":"a.rs"}},{{"title":"{label} 2","file":"b.rs"}}]}}"#)
            }
            Some(label) if label.starts_with("verify:") => format!(r#"{{"isReal":{}}}"#, label.ends_with('1')),
            _ => "A summary.".to_owned(),
        })
    });
    let review = r#"
const DIMENSIONS = [{ key: 'bugs', prompt: 'Look for bugs.' }, { key: 'perf', prompt: 'Look for slow code.' }]
const FINDINGS = {
  type: 'object',
  properties: { findings: { type: 'array', items: { type: 'object', properties: { title: { type: 'string' }, file: { type: 'string' } }, required: ['title', 'file'] } } },
  required: ['findings'],
}
const VERDICT = { type: 'object', properties: { isReal: { type: 'boolean' } }, required: ['isReal'] }
phase('Review')
const results = await pipeline(
  DIMENSIONS,
  d => agent(d.prompt, { label: `review:${d.key}`, phase: 'Review', schema: FINDINGS }),
  review => parallel(review.findings.map(f => () =>
    agent(`Refute this: ${f.title}`, { label: `verify:${f.title}`, phase: 'Verify', schema: VERDICT }).then(v => ({ ...f, verdict: v }))
  ))
)
const confirmed = results.flat().filter(Boolean).filter(f => f.verdict?.isReal)
log(`${confirmed.length} confirmed`)
return { confirmed: confirmed.map(f => f.title), summary: await agent('Sum it up.') }
"#;
    assert_eq!(go(&host, review).await.unwrap(), json!({ "confirmed": ["review:bugs 1", "review:perf 1"], "summary": "A summary." }));
    assert_eq!(host.log(), ["2 confirmed"]);

    // Asks until two rounds in a row found nothing new.
    let rounds = std::sync::atomic::AtomicUsize::new(0);
    let host = Fake::new(move |_| {
        let round = rounds.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        say(json!({ "bugs": if round < 3 { vec![format!("bug {round}"), "bug 0".to_owned()] } else { vec!["bug 1".to_owned()] } }).to_string())
    });
    let until_dry = r#"
const BUGS = { type: 'object', properties: { bugs: { type: 'array', items: { type: 'string' } } }, required: ['bugs'] }
const seen = new Set()
let dry = 0
while (dry < 2) {
  const { bugs } = await agent(`Find a bug that is none of: ${[...seen].join(', ')}`, { schema: BUGS })
  const fresh = bugs.filter(b => !seen.has(b))
  dry = fresh.length ? 0 : dry + 1
  fresh.forEach(b => seen.add(b))
}
return [...seen]
"#;
    assert_eq!(go(&host, until_dry).await.unwrap(), json!(["bug 0", "bug 1", "bug 2"]));
    assert_eq!(host.prompts().len(), 5);
}
