//! A command waits independently of a turn or an approval, in the app feed.

use super::*;
use coy_phone_core::{CommandQuestion, Request, ShellPromptKind};

const CARD: &str = "command:task:1";
const OUTPUT: &str = "thread/backgroundTerminals/output";

fn question(kind: &str, interactive: bool) -> Value {
    json!({ "promptId": "task:1", "threadId": "a", "originThreadId": "worker", "taskId": "task", "command": "install", "cwd": "/w/src",
        "question": "Continue? [Y/n]", "kind": kind, "certainty": "asked", "description": "Installs it", "interactive": interactive,
        "canRunInteractively": !interactive, "askedAt": 6 })
}

fn section(revision: u64, prompts: Value) -> Value {
    json!({ "section": "shellPrompts", "revision": revision, "value": { "prompts": prompts } })
}

fn command(request: &Request) -> &CommandQuestion {
    let RequestKind::Command(asked) = &request.kind else { panic!("not a command") };
    asked
}

async fn show(core: &mut Core, app: &mut App, prompt: Value) {
    core.tell("app", 1, "app/snapshot", json!({ "sections": [section(1, json!([prompt]))] }));
    app.until("the question", |app| !app.requests.is_empty()).await;
    let read = core.asked(OUTPUT).await;
    core.refuse(&read, json!({"reason": "methodNotFound"}));
}

#[tokio::test]
async fn a_command_stands_among_the_other_requests_before_its_lines_arrive() {
    let (_net, phone, mut app, mut core) = online().await;
    let mut later = approval("later", 2);
    later["params"]["requestedAt"] = json!(7);
    core.conn.server_send(&later);
    core.conn.server_send(&approval("first", 1));
    let prompt = question("yesNo", true);
    core.tell("app", 1, "app/snapshot", json!({"sections": []}));
    core.tell("app", 2, "shell/prompts/updated", section(2, json!([prompt])));
    app.until("all three", |app| app.requests.len() == 3).await;
    assert_eq!(app.requests.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["first", CARD, "later"]);
    let request = &app.requests[1];
    assert_eq!((request.session.as_str(), request.folder.as_deref(), &request.reason), ("a", Some("/w/src"), &None));
    assert_eq!((request.asked_at, request.expires_at), (6, None));
    assert_eq!(
        command(request),
        &CommandQuestion {
            command: "install".into(),
            said: Some("Installs it".into()),
            sure: true,
            question: "Continue? [Y/n]".into(),
            before: vec![],
            kind: ShellPromptKind::YesNo,
            yes_no: Some(("Y".into(), "n".into())),
            takes_answer: true,
            can_run_again: false,
        }
    );
    let session = &phone.sessions().items[0];
    assert!(session.needs_approval && session.has_question);
    let read = core.asked(OUTPUT).await;
    assert_eq!(read["params"]["threadId"], "worker");
    assert_eq!(read["params"]["taskId"], "task");
    let output = |text: &str| json!({"found":true,"running":true,"status":"running","text":text,"offset":0,"nextOffset":42,"truncated":false});
    core.answer(&read, output(""));
    core.tell("app", 3, "shell/prompts/updated", section(3, json!([prompt])));
    let tail = core.asked(OUTPUT).await;
    assert_eq!(tail["params"]["offset"], 0);
    core.answer(&tail, output("Building\nReady\nContinue? [Y/n]"));
    app.until("the lines", |app| command(&app.requests[1]).before == ["Building", "Ready"]).await;
    core.conn.server_send(&resolved("first", true));
    app.until("one approval left", |app| app.requests.len() == 2).await;
    assert_eq!(app.requests[0].id, CARD);
    core.tell("app", 4, "shell/prompts/updated", section(4, json!([])));
    app.until("only the later approval", |app| app.requests.len() == 1).await;
    assert!(!phone.sessions().items[0].has_question);
    assert_eq!(phone.answer(CARD, Answer::Stop).await, Err(PhoneError::NotAsked));
    assert_eq!(phone.answer("later", Answer::Stop).await, Err(PhoneError::WrongAnswer));
    let stop = phone.stop("a");
    tokio::join!(async { stop.await.unwrap() }, async {
        let call = core.asked("turn/interrupt").await;
        core.answer(&call, json!({"cancelRequested":true,"aborted":true,"restoreText":"","restoredSubmissionIds":[]}));
    });
}

#[tokio::test]
async fn only_an_answer_that_fits_is_sent_and_only_accepted_counts() {
    for (kind, interactive, answer, method, params, outcome) in [
        ("yesNo", true, Answer::Type("Y".into()), "answer", json!({"text":"Y"}), "accepted"),
        ("key", true, Answer::Type(String::new()), "answer", json!({"text":""}), "accepted"),
        ("password", true, Answer::TypeSecret("  word ".into()), "provideSecret", json!({"secret":"  word "}), "accepted"),
        ("code", true, Answer::TypeSecret("1234".into()), "provideSecret", json!({"secret":"1234"}), "ended"),
        ("text", true, Answer::TypeSecret("private".into()), "provideSecret", json!({"secret":"private"}), "gone"),
        ("text", false, Answer::RunAgain, "act", json!({"action":"runInteractively"}), "accepted"),
        ("text", false, Answer::Stop, "act", json!({"action":"stop"}), "accepted"),
        ("text", true, Answer::Dismiss, "act", json!({"action":"dismiss"}), "accepted"),
    ] {
        let (_net, phone, mut app, mut core) = online().await;
        show(&mut core, &mut app, question(kind, interactive)).await;
        let mut wrong = vec![Answer::Allow, Answer::Reply("yes".into()), Answer::Type("two\nlines".into()), Answer::TypeSecret("a".repeat(4097))];
        if interactive {
            wrong.push(Answer::RunAgain);
        } else {
            wrong.push(Answer::TypeSecret("private".into()));
        }
        if !interactive || matches!(kind, "password" | "code") {
            wrong.push(Answer::Type("plain".into()));
        }
        for answer in wrong {
            assert_eq!(soon("a local refusal", phone.answer(CARD, answer)).await, Err(PhoneError::WrongAnswer));
        }
        let (result, ()) = tokio::join!(phone.answer(CARD, answer), async {
            let call = core.asked(&format!("shell/prompt/{method}")).await;
            let mut expected = params;
            expected["promptId"] = json!("task:1");
            assert_eq!(call["params"], expected);
            core.answer(&call, json!({"outcome":outcome}));
        });
        assert_eq!(result, if outcome == "accepted" { Ok(()) } else { Err(PhoneError::NotAsked) });
    }
}

/// It keeps its name when it turns out to be a question, and is not a second one.
#[tokio::test]
async fn what_may_only_be_a_question_says_so_until_it_is_one() {
    let (_net, phone, mut app, mut core) = online().await;
    let mut unsure = question("text", true);
    (unsure["certainty"], unsure["description"]) = (json!("maybe"), json!(" \n"));
    show(&mut core, &mut app, unsure).await;
    let asked = command(&app.requests[0]);
    assert_eq!((asked.sure, asked.said.as_deref(), asked.kind), (false, None, ShellPromptKind::Text));
    core.tell("app", 2, "shell/prompts/updated", section(2, json!([question("password", true)])));
    app.until("a password", |app| command(&app.requests[0]).sure).await;
    let asked = command(&app.requests[0]);
    assert_eq!((app.requests.len(), asked.said.as_deref(), asked.kind), (1, Some("Installs it"), ShellPromptKind::Password));
    drop(phone);
}

#[tokio::test]
async fn the_question_survives_a_lost_connection_but_the_answer_is_not_repeated() {
    let (net, phone, mut app, mut core) = online().await;
    let prompt = question("password", true);
    show(&mut core, &mut app, prompt.clone()).await;
    let (lost, ()) = tokio::join!(soon("the lost answer", phone.answer(CARD, Answer::TypeSecret("once".into()))), async {
        core.asked("shell/prompt/provideSecret").await;
        core.conn.server_close(1006, "gone");
    });
    assert_eq!(lost, Err(PhoneError::Lost));
    for still in [true, false] {
        app.until("the loss", |app| matches!(app.link, Some(LinkState::Reconnecting { .. }))).await;
        assert_eq!(app.requests[0].id, CARD);
        let mut core = Core::greet(&net).await;
        let subscribe = core.asked("app/subscribe").await;
        assert_eq!(phone.requests()[0].id, CARD);
        core.answer(&subscribe, json!({"subscription": subscription("snapshot", 1)}));
        let sections = if still { vec![section(1, json!([prompt]))] } else { vec![] };
        core.tell("app", 1, "app/snapshot", json!({"sections":sections}));
        core.serve(app.until("online again", |app| matches!(app.link, Some(LinkState::Online(_))))).await;
        if still {
            // No new output read or secret reply may precede this call.
            let (result, ()) = tokio::join!(phone.answer(CARD, Answer::Stop), async {
                let call = core.asked("shell/prompt/act").await;
                core.answer(&call, json!({"outcome":"gone"}));
            });
            assert_eq!(result, Err(PhoneError::NotAsked));
            assert_eq!(app.requests[0].id, CARD);
            core.conn.server_close(1006, "gone");
        } else {
            core.serve(app.until("the empty snapshot", |app| app.requests.is_empty())).await;
            assert!(!phone.sessions().items[0].has_question);
        }
    }
}

#[tokio::test]
async fn an_older_core_without_the_section_still_asks_for_leave() {
    let (_net, phone, mut app, core) = online().await;
    core.tell("app", 1, "app/snapshot", json!({"sections":[]}));
    core.conn.server_send(&approval("1", 1));
    app.until("the approval", |app| app.requests.len() == 1).await;
    assert_eq!(app.requests[0].id, "1");
    assert!(!phone.sessions().items[0].has_question);
    assert_eq!(phone.answer(CARD, Answer::Type(String::new())).await, Err(PhoneError::NotAsked));
}

#[test]
fn even_a_plain_command_answer_is_not_printed() {
    for answer in [Answer::Type("hidden".into()), Answer::TypeSecret("hidden".into())] {
        assert!(!format!("{answer:#?}").contains("hidden"));
    }
}
