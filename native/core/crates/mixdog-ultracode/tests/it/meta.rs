//! Reading a script without running it.

use mixdog_ultracode::Meta;
use mixdog_ultracode::Phase;
use mixdog_ultracode::Script;

use crate::support::engine;

async fn wrong(source: &str) -> String {
    match Script::read(&engine(), source).await {
        Ok(script) => panic!("read as {:?}\n{source}", script.meta()),
        Err(error) => error.to_string(),
    }
}

#[tokio::test]
async fn meta_is_read_with_its_phases() {
    let source = "// A comment, 한글 and all\n/* and\nanother */ export const meta = {
        name: 'review-changes',
        'description': `Reviews what changed. 바뀐 것을 봅니다 🎉`,
        phases: [{ title: 'Read' }, { title: \"Judge\", detail: 'one agent for each finding', model: 'any' }],
        whenToUse: null, retries: -1, deep: [[1.5, true]],
    };
    return 1";
    let script = crate::support::read(source).await;
    let phase = |title: &str, detail: Option<&str>| Phase { title: title.to_owned(), detail: detail.map(str::to_owned) };
    assert_eq!(
        script.meta(),
        &Meta {
            name: "review-changes".to_owned(),
            description: "Reviews what changed. 바뀐 것을 봅니다 🎉".to_owned(),
            phases: vec![phase("Read", None), phase("Judge", Some("one agent for each finding"))],
        }
    );
    assert_eq!(script.source(), source);
}

#[tokio::test]
async fn a_script_begins_with_meta() {
    for source in [
        "",
        "return 1",
        "const meta = { name: 'a', description: 'b' }",
        "export default {}",
        "export let meta = {}",
        "export const metadata = {}",
        "// only words",
        "/* open",
    ] {
        assert!(wrong(source).await.contains("a script begins with `export const meta = { name: '...', description: '...' }`"), "{source}");
    }
    assert!(wrong("\n\nlog('first')\nexport const meta = { name: 'a', description: 'b' }").await.starts_with("line 3: a script begins with"));
}

#[tokio::test]
async fn meta_must_be_a_pure_literal() {
    for (value, what) in [
        ("{ name: NAME, description: 'b' }", "the variable `NAME`"),
        ("{ name, description: 'b' }", "an object with the variable `name`"),
        ("{ name: 'a' + 'b', description: 'b' }", "a calculation"),
        ("{ name: `a${1}`, description: 'b' }", "a template with ${...}"),
        ("{ name: title(), description: 'b' }", "a call"),
        ("{ name: new String('a'), description: 'b' }", "a call"),
        ("{ ...rest, name: 'a', description: 'b' }", "an object with a spread"),
        ("{ name: 'a', description: 'b', phases: [...more] }", "a spread"),
        ("{ ['name']: 'a', description: 'b' }", "an object with a computed key"),
        ("{ name() {}, description: 'b' }", "an object with a function"),
        ("{ name: () => 'a', description: 'b' }", "a function"),
        ("{ name: 'a', description: 'b', big: 1n }", "a BigInt"),
        ("{ name: 'a', description: 'b', list: [1, , 2] }", "an array with a hole"),
        ("{ name: true ? 'a' : 'b', description: 'b' }", "a calculation"),
        ("META", "the variable `META`"),
    ] {
        let error = wrong(&format!("export const meta =\n  {value}\nreturn 1")).await;
        assert_eq!(
            error,
            format!(
                "line 2: `meta` is read without running the script, so it must be a pure literal, and this is {what}{}",
                if what == "a calculation" { ": write the result" } else { "" }
            )
        );
    }
}

#[tokio::test]
async fn meta_must_say_what_it_must() {
    for (value, reason) in [
        ("{ description: 'b' }", "meta.name is missing"),
        ("{ name: 'a' }", "meta.description is missing"),
        ("{ name: ' ', description: 'b' }", "meta.name is empty"),
        ("{ name: 1, description: 'b' }", "meta.name must be a string"),
        ("['a']", "`meta` is an object"),
        ("{ name: 'a', description: 'b', phases: 'Read' }", "meta.phases must be an array"),
        ("{ name: 'a', description: 'b', phases: ['Read'] }", "meta.phases[0] must be an object"),
        ("{ name: 'a', description: 'b', phases: [{ title: 'Read' }, { detail: 'x' }] }", "meta.phases[1].title is missing: `{ title: '...', detail: '...' }`"),
        ("{ name: 'a', description: 'b', phases: [{ title: 'Read', detail: 1 }] }", "meta.phases[0].detail must be a string"),
        ("{ name: 'a', description: 'b' }, other = 1", "`meta` is declared alone"),
    ] {
        let error = wrong(&format!("export const meta = {value}\nreturn 1")).await;
        assert!(error.contains(reason), "{value}: {error}");
    }
}

#[tokio::test]
async fn a_syntax_error_has_its_line_and_the_reason_a_parser_cannot_know() {
    let meta = "export const meta = { name: 'a', description: 'b' }\n";
    for (body, line, reason) in [
        ("const a = ;", 2, "syntax error"),
        ("log('one')\nconst names: string[] = []", 3, "take TypeScript's type annotations out"),
        ("const read = (file: File) => 1", 2, "take TypeScript's type annotations out"),
        ("interface Finding { title: string }", 2, "take TypeScript's type annotations out"),
        ("const a = 1 as number", 2, "take TypeScript's type annotations out"),
        ("import fs from 'node:fs'", 2, "A script cannot import anything"),
        ("log('one')\n\nconst fs = await import('node:fs')", 4, "a script cannot import anything"),
        ("export const other = 1", 2, "Only `meta` is exported"),
    ] {
        let error = wrong(&format!("{meta}{body}")).await;
        assert!(error.starts_with(&format!("line {line}: ")) && error.contains(reason), "{body}: {error}");
    }
    assert_eq!(wrong(&format!("{meta}log(`never closed")).await, "syntax error: unterminated template literal");
    assert_eq!(wrong(&format!("{meta}const a = 1\nlet b, a")).await, "syntax error: `a` is declared twice");
    for escape in ["}); log('outside'); (async () => {", "})(); (async () => {", "})(async () => {", "}), (async () => {", "})() + (async () => {"] {
        let error = wrong(&format!("{meta}return 1\n{escape}")).await;
        assert_eq!(error, "syntax error: a closing bracket ends the script before its end", "{escape}");
    }
    let error = wrong(&format!("{meta}if (true) {{\n  log('one')\n")).await;
    assert_eq!(error, "line 3: the script ends in the middle of something: a bracket or a quote is not closed");
    assert!(wrong("export const meta: Meta = { name: 'a', description: 'b' }").await.contains("take the type off `meta`"));
}

#[tokio::test]
async fn a_source_too_long_or_too_deep_is_refused_before_it_is_parsed() {
    let meta = "export const meta = { name: 'a', description: 'b' }\n";
    assert!(wrong(&format!("{meta}log('{}')", "x".repeat(200_000))).await.contains("at most 200000 are read"));
    for row in ["[", "(", "!", "a=>", "1+", "if(a)", "`${"] {
        let error = wrong(&format!("{meta}{}", row.repeat(30_000))).await;
        assert!(error.starts_with("line 2: the script nests too deep here"), "{row}: {error}");
    }
}
