use super::*;
use coy_phone_core::presentation::hooks::{Change, FolderAnswer, Page, Quiet};
use coy_phone_core::{HookFailure, HookTarget, HookView};

fn page() -> HookTarget {
    HookTarget::Page(Some("/work".into()))
}

fn folder(answer: &str) -> Value {
    let silent = match answer {
        "none" => json!("folder"),
        "no" => json!("folderNo"),
        _ => Value::Null,
    };
    json!({
        "folder":{"path":"/work", "answer":answer, "hooks":1},
        "hooks":[{"name":"project:/work/Stop/123", "source":{"kind":"project", "path":"/work"},
            "event":"Stop", "matcher":"", "kind":"command", "runs":"node /work/end.js", "on":true,
            "silent":silent, "agents":null, "models":false, "isNew":false}]
    })
}

fn list(on: bool, all: bool) -> Value {
    let mut list = folder("none");
    list["allOff"] = json!(!all);
    list["problems"] = json!([{"file":"other", "text":"not understood"}]);
    list["hooks"].as_array_mut().unwrap().push(json!({"name":"mine", "source":{"kind":"own"},
        "event":"PreToolUse", "matcher":"read|write", "kind":"command", "runs":"guard", "on":on,
        "silent":null, "agents":null, "models":false, "isNew":false}));
    list
}

impl App {
    async fn hooks(&mut self, target: HookTarget, ready: impl Fn(&HookView) -> bool) -> HookView {
        self.until("the hook view", |app| app.hooks.iter().any(|(at, view)| *at == target && ready(view))).await;
        let index = self.hooks.iter().position(|(at, view)| *at == target && ready(view)).unwrap();
        self.hooks.remove(index).1
    }

    async fn page(&mut self, ready: impl Fn(&Page) -> bool) -> Page {
        let HookView::Page(page) = self.hooks(page(), |view| matches!(view, HookView::Page(page) if ready(page))).await else { unreachable!() };
        page
    }
}

impl Core {
    async fn hook_list(&mut self, answer: Value) {
        let read = self.asked("hooks/list").await;
        assert_eq!(read["params"], json!({"projectPath":"/work"}));
        self.answer(&read, answer);
    }

    async fn hook_folder(&mut self, answer: Value) {
        let read = self.asked("hooks/folder").await;
        assert_eq!(read["params"], json!({"threadId":"a"}));
        self.answer(&read, answer);
    }
}

async fn watching() -> (Arc<MockNetwork>, Arc<Connection>, App, Core) {
    let (net, phone, mut app, mut core) = online().await;
    phone.watch_hooks(page());
    core.hook_list(list(true, true)).await;
    let shown = app.page(|_| true).await;
    assert_eq!(shown.groups[0].rows[0].matcher.as_deref(), Some("read, write"));
    assert_eq!(shown.groups[1].rows[0].quiet, Some(Quiet::Unanswered));
    assert_eq!(shown.problems[0].text, "not understood");
    (net, phone, app, core)
}

#[tokio::test]
async fn only_watched_lists_follow_the_computer_and_a_project_is_optional() {
    let (_, phone, mut app, mut core) = watching().await;
    core.tell("app", 1, "hooks/changed", json!({}));
    core.hook_list(list(false, true)).await;
    app.page(|page| !page.groups[0].rows[0].switch.on).await;
    phone.unwatch_hooks(&page());
    core.tell("app", 2, "hooks/changed", json!({}));
    let target = HookTarget::Page(None);
    phone.watch_hooks(target.clone());
    let read = core.asked("hooks/list").await;
    assert_eq!(read["params"], json!({}));
    core.answer(&read, json!({"allOff":false,"hooks":[],"folder":null,"problems":[]}));
    app.hooks(target, |view| matches!(view, HookView::Page(page) if page.folder.is_none())).await;
}

fn switching() -> Change {
    Change::Switch { name: "mine".into(), on: false }
}

#[tokio::test]
async fn a_read_between_two_changes_does_not_put_either_switch_back() {
    let (_, phone, mut app, mut core) = watching().await;
    let first = tokio::spawn({
        let phone = phone.clone();
        async move { phone.change_hooks(switching()).await }
    });
    let set = core.asked("hooks/setSwitch").await;
    assert!(set["params"]["opId"].is_string());
    assert_eq!(set["params"]["name"], "mine");
    assert_eq!(set["params"]["on"], false);
    app.page(|page| page.groups[0].rows[0].switch.is_changing).await;
    assert_eq!(phone.change_hooks(switching()).await, Err(HookFailure::Busy));
    core.answer(&set, json!({}));
    first.await.unwrap().unwrap();
    let early = core.asked("hooks/list").await;
    assert_eq!(phone.change_hooks(switching()).await, Err(HookFailure::Busy));
    let second = async {
        let all = core.asked("hooks/setAll").await;
        assert_eq!(all["params"]["on"], false);
        assert_ne!(set["params"]["opId"], all["params"]["opId"]);
        core.answer(&all, json!({}));
    };
    let (_, answer) = tokio::join!(second, phone.change_hooks(Change::All { on: false }));
    answer.unwrap();
    core.answer(&early, list(false, true));
    let between = app.page(|page| !page.groups[0].rows[0].switch.is_changing && page.all.is_changing).await;
    assert!(!between.groups[0].rows[0].switch.on && !between.all.on);
    core.hook_list(list(false, false)).await;
    let last = app.page(|page| !page.all.is_changing && !page.all.on).await;
    assert!(!last.groups[0].rows[0].switch.on);
}

#[tokio::test]
async fn a_refused_change_returns_the_computers_words_and_restores_the_switch() {
    let (_, phone, mut app, mut core) = watching().await;
    let refuse = async {
        let set = core.asked("hooks/setSwitch").await;
        core.refuse(&set, json!({"reason":"domainError", "domain":"hooks", "message":"no room"}));
    };
    let (_, answer) = tokio::join!(refuse, phone.change_hooks(switching()));
    assert_eq!(answer, Err(HookFailure::Refused("no room".into())));
    core.hook_list(list(true, true)).await;
    let page = app.page(|page| page.groups[0].rows[0].switch.refused.as_deref() == Some("no room")).await;
    let switch = &page.groups[0].rows[0].switch;
    assert!(switch.on && !switch.is_changing);
}

#[tokio::test]
async fn an_older_computer_is_asked_once_and_the_conversation_goes_on() {
    let (_, phone, mut app, mut core) = reading().await;
    phone.watch_hooks(page());
    let read = core.asked("hooks/list").await;
    core.refuse(&read, json!({"reason":"methodNotFound","method":"hooks/list"}));
    let old = |view: &HookView| *view == HookView::Failed(HookFailure::OldComputer);
    app.hooks(page(), old).await;
    let card = HookTarget::Card(Place::Session("a".into()));
    phone.watch_hooks(card.clone());
    app.hooks(card, old).await;
    assert_eq!(phone.change_hooks(switching()).await, Err(HookFailure::OldComputer));
    core.tell("a", 2, "thread/goal/updated", json!({"threadId":"a","value":{"id":"g","objective":"go","status":"active"}}));
    core.serve(app.until("goal", |a| a.state.goal.is_some())).await;
    assert_eq!(app.texts(), [("one", "first")]);
}

#[tokio::test]
async fn a_conversation_without_a_project_has_no_question() {
    let (_, phone, mut app, mut core) = reading().await;
    let card = HookTarget::Card(Place::Session("a".into()));
    phone.watch_hooks(card.clone());
    core.hook_folder(json!({"folder":null,"hooks":[]})).await;
    assert_eq!(app.hooks(card, |_| true).await, HookView::Card(None));
}

#[tokio::test]
async fn answering_on_the_computer_takes_the_question_off_the_conversation() {
    let (_, phone, mut app, mut core) = reading().await;
    let card = HookTarget::Card(Place::Session("a".into()));
    phone.watch_hooks(card.clone());
    core.hook_folder(folder("none")).await;
    let HookView::Card(Some(question)) = app.hooks(card.clone(), |_| true).await else { panic!() };
    assert_eq!(question.path, "/work");
    assert_eq!(question.rows[0].runs.name(), Some("end.js"));
    core.tell("app", 1, "hooks/changed", json!({}));
    core.hook_folder(folder("yes")).await;
    assert_eq!(app.hooks(card, |_| true).await, HookView::Card(None));
}

#[tokio::test]
async fn a_new_task_uses_the_project_and_the_folder_can_be_answered_forgotten_and_seen() {
    let (_, phone, mut app, mut core) = online().await;
    let target = HookTarget::Card(Place::Folder(Some("/work".into())));
    phone.watch_hooks(target.clone());
    core.hook_list(list(true, true)).await;
    app.hooks(target.clone(), |view| matches!(view, HookView::Card(Some(_)))).await;
    for (answer, run) in [(FolderAnswer::No, json!(false)), (FolderAnswer::None, Value::Null), (FolderAnswer::Yes, json!(true))] {
        let serve = async {
            let call = core.asked("hooks/answerFolder").await;
            assert_eq!(call["params"]["path"], "/work");
            assert_eq!(call["params"].get("run"), Some(&run));
            core.answer(&call, json!({}));
        };
        let (_, result) = tokio::join!(serve, phone.change_hooks(Change::Answer { path: "/work".into(), answer }));
        result.unwrap();
        let mut list = list(true, true);
        list["folder"]["answer"] = json!(answer);
        core.hook_list(list).await;
        app.hooks(target.clone(), |view| match view {
            HookView::Card(Some(card)) => !card.is_changing && answer == FolderAnswer::None,
            HookView::Card(None) => answer != FolderAnswer::None,
            _ => false,
        })
        .await;
    }
    let serve = async {
        let call = core.asked("hooks/markSeen").await;
        assert_eq!(call["params"]["path"], "/work");
        core.answer(&call, json!({}));
    };
    let (_, result) = tokio::join!(serve, phone.change_hooks(Change::Seen { path: "/work".into() }));
    result.unwrap();
    core.hook_list(list(true, true)).await;
}

#[tokio::test]
async fn a_lost_switch_is_not_sent_again_and_both_watches_read_the_new_connection() {
    let (net, phone, mut app, mut core) = watching().await;
    let card = HookTarget::Card(Place::Session("a".into()));
    phone.watch_hooks(card.clone());
    core.hook_folder(folder("none")).await;
    app.hooks(card.clone(), |_| true).await;
    let change = tokio::spawn({
        let phone = phone.clone();
        async move { phone.change_hooks(switching()).await }
    });
    let set = core.asked("hooks/setSwitch").await;
    app.page(|page| page.groups[0].rows[0].switch.is_changing).await;
    core.conn.server_close(1006, "gone");
    let core = Core::greet(&net).await;
    let serve = async {
        loop {
            let call = core.next().await;
            match call["method"].as_str().unwrap() {
                "initialized" => {}
                "app/subscribe" => core.answer(&call, json!({"subscription":subscription("snapshot",1)})),
                "thread/list" => core.answer(&call, json!({"data":core.threads})),
                "op/status" => {
                    let id = &set["params"]["opId"];
                    assert_eq!(call["params"]["opIds"][0], *id);
                    core.answer(&call, json!({"ops":[{"opId":id,"state":"notApplied"}]}));
                }
                "hooks/list" => core.answer(&call, list(true, false)),
                "hooks/folder" => core.answer(&call, folder("no")),
                _ => panic!("unexpected call: {call}"),
            }
        }
    };
    let check = async {
        let page = app.page(|page| !page.all.on).await;
        let switch = &page.groups[0].rows[0].switch;
        assert!(switch.on && !switch.is_changing);
        app.hooks(card, |view| *view == HookView::Card(None)).await;
        assert_eq!(change.await.unwrap(), Err(HookFailure::Away));
    };
    tokio::select! {
        () = serve => unreachable!(),
        () = soon("new reads and receipt", check) => {}
    }
}
