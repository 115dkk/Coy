use super::*;
use coy_phone_core::{Back, GoingBack, Left};

async fn at_message() -> (Arc<MockNetwork>, Arc<Connection>, App, Core) {
    let (net, phone, mut app, core) = reading().await;
    let message = |id: &str, turn: Option<&str>| {
        json!({
            "id":id, "type":"userMessage", "content":[], "displayText":"Go", "countsForPromptHistory":true,
            "meta":{"turnId":turn, "ext":{"historyPosition":format!("p-{id}")}}
        })
    };
    let items = [message("mine", Some("t")), message("old", None)];
    core.tell("a", 2, "thread/snapshot", json!({"thread":summary("a", 2, json!({})), "items":items}));
    app.until("the messages", |a| a.rows.len() == 2).await;
    (net, phone, app, core)
}

async fn preview(core: &mut Core, token: &str, files: bool) {
    let call = core.asked("thread/undo/preview").await;
    assert_eq!(call["params"], json!({"threadId":"a", "position":"p-mine"}));
    let changes = if files { json!([{"path":"one", "state":"revertable"}]) } else { json!([]) };
    core.answer(
        &call,
        json!({
            "position":"p-mine", "previewToken":token, "removedTurns":1, "removedMessages":2, "files":changes, "turns":[],
            "stoppedWork":{"agentTasks":[], "shellJobs":[]}, "fixedLimitations":[],
            "choices":[{"mode":"conversationOnly", "available":true}, {"mode":"conversationAndFiles", "available":files}]
        }),
    );
}

fn receipt(kind: &str) -> Value {
    json!({"outcome":{"kind":kind}, "removedTurns":0, "removedMessages":0})
}

#[tokio::test]
async fn the_conversation_went_on_so_the_person_gets_the_new_question_and_not_a_second_undo() {
    let (_net, phone, _app, mut core) = at_message().await;
    let looking = tokio::spawn({
        let phone = phone.clone();
        async move { phone.outlook("a", "mine").await }
    });
    preview(&mut core, "before", true).await;
    let GoingBack::Ask { asked, choices } = looking.await.unwrap().unwrap() else { panic!() };
    assert_eq!(asked.files[0].name.text, "one");
    assert_eq!(choices.len(), 2);
    let doing = tokio::spawn(async move { phone.go_back("a", &choices[1]).await });
    let undo = core.asked("thread/undo").await;
    assert_eq!(undo["params"]["mode"], "conversationAndFiles");
    assert_eq!(undo["params"]["previewToken"], "before");
    core.answer(&undo, receipt("scopeChanged"));
    preview(&mut core, "after", false).await;
    let Some(GoingBack::Ask { asked, choices }) = doing.await.unwrap().unwrap().changed else { panic!() };
    assert!(asked.notes[0].text.starts_with("The conversation has changed"));
    assert!(asked.files.is_empty());
    assert_eq!(choices, [Back::Undo { position: "p-mine".into(), token: "after".into(), files: false }]);
}

#[tokio::test]
async fn an_inherited_message_comes_back_without_touching_files() {
    let (_net, phone, _app, mut core) = at_message().await;
    let looking = tokio::spawn({
        let phone = phone.clone();
        async move { phone.outlook("a", "old").await }
    });
    let call = core.asked("thread/undo/preview").await;
    core.refuse(&call, json!({"reason":"domainError", "domain":"session", "code":"notTurnStart"}));
    let GoingBack::Ask { choices, .. } = looking.await.unwrap().unwrap() else { panic!() };
    let doing = tokio::spawn(async move { phone.go_back("a", &choices[0]).await });
    let call = core.asked("thread/rewind").await;
    assert_eq!(call["params"]["itemId"], "p-old");
    let file = json!({"type":"file", "filename":"one.pdf", "data":"JVBERi0=", "mimeType":"application/pdf"});
    core.answer(&call, json!({"text":"Hello\n[File #1: one.pdf]", "content":[file]}));
    let prompt = doing.await.unwrap().unwrap().prompt.unwrap();
    assert_eq!(prompt.text, "Hello");
    assert_eq!(prompt.attachments[0].bytes.as_deref(), Some(b"%PDF-".as_slice()));
}

#[tokio::test]
async fn an_undo_waits_until_the_person_retries_it_or_gives_it_up() {
    let (_net, phone, mut app, mut core) = at_message().await;
    let back = Back::Undo { position: "p-mine".into(), token: "before".into(), files: true };
    let doing = tokio::spawn({
        let phone = phone.clone();
        async move { phone.go_back("a", &back).await }
    });
    let call = core.asked("thread/undo").await;
    let op = call["params"]["opId"].as_str().unwrap().to_owned();
    let mut answer = receipt("needsAttention");
    answer["outcome"]["reason"] = json!("fileConflict");
    core.answer(&call, answer.clone());
    let went = doing.await.unwrap().unwrap();
    assert_eq!(went.operation.as_ref(), Some(&op));
    assert!(matches!(went.left, Some(Left::Stuck(_))));
    let value = json!({"opId":op, "position":"p-mine", "mode":"conversationAndFiles", "phase":"needsAttention", "receipt":answer});
    core.tell("a", 3, "thread/pendingUndo/updated", json!({"threadId":"a", "value":value}));
    app.until("the choice", |a| a.state.undo.is_some()).await;
    let undo = app.state.undo.as_ref().unwrap();
    assert!(undo.unfinished && !undo.goes_on && undo.kept == went.left);
    for go_on in [true, false] {
        let settling = tokio::spawn({
            let (phone, op) = (phone.clone(), op.clone());
            async move { phone.settle_undo("a", &op, go_on).await }
        });
        let call = core.asked(if go_on { "thread/undo" } else { "thread/undo/abandon" }).await;
        assert_eq!(call["params"], json!({"threadId":"a", "opId":op}));
        let mut abandoned = receipt("abandoned");
        abandoned["outcome"]["reason"] = json!("userAbandoned");
        core.answer(&call, if go_on { answer.clone() } else { abandoned });
        assert_eq!(settling.await.unwrap().unwrap().operation.is_some(), go_on);
    }
}

/// A turn that has replied twice, a reply that is not saved, and the end of each.
async fn at_reply() -> (Arc<MockNetwork>, Arc<Connection>, App, Core) {
    let (net, phone, mut app, core) = at_message().await;
    let meta = |turn: &str, position: Option<&str>| json!({"turnId":turn, "ext":{"historyPosition":position}});
    let reply = |id: &str, turn: &str, position: Option<&str>| json!({"id":id, "type":"agentMessage", "text":id, "meta":meta(turn, position)});
    let end = |turn: &str| json!({"id":format!("end-{turn}"), "type":"turnEnd", "status":"done", "elapsedMs":1, "meta":meta(turn, None)});
    let items = [
        json!({
            "id":"mine", "type":"userMessage", "content":[], "displayText":"Go", "countsForPromptHistory":true, "meta":meta("t", Some("p-mine"))
        }),
        reply("first", "t", Some("p-first")),
        reply("last", "t", Some("p-last")),
        end("t"),
        reply("unsaved", "u", None),
        end("u"),
    ];
    core.tell("a", 3, "thread/snapshot", json!({"thread":summary("a", 3, json!({})), "items":items}));
    app.until("the replies", |a| a.rows.len() == 6).await;
    (net, phone, app, core)
}

#[tokio::test]
async fn a_new_conversation_goes_on_from_a_message_that_comes_back_or_from_the_last_reply_of_a_turn() {
    use coy_phone_core::Branch;
    let (_net, phone, mut app, mut core) = at_reply().await;
    for (row, asked, id) in
        [("mine", json!({"threadId":"a", "beforePosition":"p-mine"}), "ahead"), ("end-t", json!({"threadId":"a", "throughPosition":"p-last"}), "after")]
    {
        let branching = tokio::spawn({
            let phone = phone.clone();
            async move { phone.branch_off("a", row).await }
        });
        let fork = core.asked("thread/fork").await;
        let mut params = fork["params"].clone();
        params.as_object_mut().unwrap().remove("opId");
        assert_eq!(params, asked, "the computer gives it all that the conversation runs on");
        let mut answer = json!({"thread":summary(id, 4, json!({"title":id})), "messages":2});
        if row == "mine" {
            answer["restoredPrompt"] = json!({"text":"Go"});
        }
        core.answer(&fork, answer);
        let Branch::Opened { session, prompt } = branching.await.unwrap().unwrap() else { panic!() };
        assert_eq!((session.id.as_str(), prompt.map(|prompt| prompt.text)), (id, (row == "mine").then(|| "Go".to_owned())));
        app.until("the new one in the list", |a| a.sessions.iter().any(|name| name == id)).await;
    }
}

#[tokio::test]
async fn a_new_conversation_that_is_not_made_as_asked_says_so() {
    use coy_phone_core::Branch;
    let (_net, phone, app, mut core) = at_reply().await;
    for refused in [true, false] {
        let branching = tokio::spawn({
            let phone = phone.clone();
            async move { phone.branch_off("a", "mine").await }
        });
        let fork = core.asked("thread/fork").await;
        if refused {
            core.refuse(&fork, json!({"reason":"domainError", "domain":"session", "message":"copy failed"}));
        } else {
            // As a computer that is too old for this answers, which copies the whole conversation.
            core.answer(&fork, json!({"thread":summary("whole", 4, json!({"title":"Whole"})), "messages":4}));
        }
        let Branch::Refused(told) = branching.await.unwrap().unwrap() else { panic!() };
        assert_eq!(told.line.text, "Couldn’t continue in a new task");
        assert!(!told.about.is_empty(), "and why");
    }
    for row in ["first", "end-u", "gone"] {
        let Branch::Refused(told) = phone.branch_off("a", row).await.unwrap() else { panic!("{row}") };
        assert_eq!(told.line.text, "Couldn’t continue in a new task", "{row}");
    }
    assert_eq!(app.sessions, ["a"], "nothing of it is shown");
}

#[tokio::test]
async fn going_on_restores_text_and_files_but_only_the_name_of_an_unsupported_document() {
    let (_net, phone, _app, mut core) = at_message().await;
    let going = tokio::spawn(async move { phone.settle_undo("a", "op", true).await });
    let call = core.asked("thread/undo").await;
    let mut answer = receipt("committed");
    let part = json!({"type":"file", "filename":"report.docx", "mimeType":"application/msword", "data":"eA=="});
    let file = json!({"id":1, "text":"line", "filename":"notes.md", "source":"file", "mimeType":"text/markdown"});
    answer["restoredPrompt"] = json!({
        "opId":"op", "device":"Pixel", "text":"Compare [File #1: notes.md] with this.", "attachments":[part], "pastedTexts":{"1":file}
    });
    core.answer(&call, answer);
    let went = going.await.unwrap().unwrap();
    assert!(went.left.is_none() && went.operation.is_none());
    let prompt = went.prompt.unwrap();
    assert_eq!(prompt.text, "Compare notes.md with this.");
    let [document, text] = &prompt.attachments[..] else { panic!() };
    assert!(prompt.lost && document.bytes.is_none());
    assert_eq!(document.name, "report.docx");
    assert_eq!(text.bytes.as_deref(), Some(b"line".as_slice()));
}
