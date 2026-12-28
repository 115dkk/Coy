use super::*;
use coy_phone_core::presentation::side_chat::{SideModel, SideState, SideWhy};

fn exchange(state: &str, answer: &str) -> Value {
    json!({"id":"x", "asked":"why?", "askedAt":123, "answer":answer, "state":state, "error":null, "provider":"p", "model":"moon", "usage":null})
}

fn chat(exchanges: Vec<Value>) -> Value {
    json!({"threadId":"a", "exchanges":exchanges, "model":null, "answers":{"provider":"p","model":"moon"}, "next":{"tokens":52300,"again":40000}})
}

impl Core {
    fn beside(&self, seq: u64, exchange: Value) {
        self.tell("a", seq, "sideChat/updated", json!({"threadId":"a", "exchange":exchange}));
    }

    async fn side_read(&mut self, answer: Value) {
        let read = self.asked("sideChat/read").await;
        assert_eq!(read["params"], json!({"threadId":"a"}));
        self.answer(&read, answer);
    }

    async fn names(&mut self) {
        let models = self.asked("model/list").await;
        self.answer(&models, json!([{"provider":"p","id":"moon","display":"Moon"},{"provider":"q","id":"sun","display":"Sun"}]));
    }
}

async fn watching() -> (Arc<MockNetwork>, Arc<Connection>, App, Core) {
    let (net, phone, mut app, mut core) = reading().await;
    phone.watch_side_chat("a");
    let read = async {
        core.side_read(chat(vec![])).await;
        core.names().await;
    };
    tokio::join!(read, app.until("the model name", |a| a.side.as_ref().and_then(|s| s.answers.as_ref()).is_some_and(|who| who.name == "Moon")));
    let info = app.side.as_ref().unwrap();
    assert!(info.is_read && info.supported && info.chosen.is_none());
    assert_eq!(info.next, Some((52300, true)));
    (net, phone, app, core)
}

#[tokio::test]
async fn a_stream_replaces_just_its_exchange_and_the_end_reads_the_next_cost() {
    let (_net, phone, mut app, mut core) = watching().await;
    let main = app.main_updates;
    phone.ask_beside("a", "why?".into());
    let send = core.asked("sideChat/send").await;
    assert_eq!(send["params"]["text"], "why?");
    app.until("the question on its way", |a| a.side.as_ref().unwrap().sending.as_deref() == Some("why?")).await;
    core.beside(2, exchange("running", "so"));
    app.until("the beginning", |a| !a.exchanges.is_empty()).await;
    core.answer(&send, json!({"exchangeId":"x"}));
    core.beside(3, exchange("running", "so far"));
    app.until("more", |a| a.exchanges[0].exchange.answer == "so far").await;
    assert!(app.replaced);
    assert_eq!(app.exchanges[0].name, "Moon");
    assert!(app.side.as_ref().unwrap().sending.is_none());
    let done = exchange("done", "so far so good");
    core.beside(4, done.clone());
    let mut next = chat(vec![done]);
    next["next"] = json!({"tokens":15,"again":0});
    tokio::join!(core.side_read(next), app.until("next cost", |a| a.side.as_ref().unwrap().next.is_none()));
    assert_eq!(app.exchanges[0].exchange.state, SideState::Done);
    assert_eq!(app.main_updates, main);
}

#[tokio::test]
async fn the_answer_while_away_and_a_clear_on_the_computer() {
    let (_net, phone, mut app, mut core) = watching().await;
    phone.unwatch_side_chat("a");
    let done = exchange("done", "while away");
    core.beside(2, done.clone());
    core.tell("a", 3, "thread/goal/updated", json!({"threadId":"a","value":{"id":"g","objective":"go","status":"active"}}));
    core.serve(app.until("the feed past the answer", |a| a.state.goal.is_some())).await;
    assert!(app.exchanges.is_empty());
    // A round trip ensures no read was sent while nobody watched.
    let lists = tokio::spawn({
        let phone = phone.clone();
        async move { phone.projects().await }
    });
    let call = core.asked("project/list").await;
    core.answer(&call, json!({"projects":[]}));
    lists.await.unwrap().unwrap();
    phone.watch_side_chat("a");
    let read = async {
        core.side_read(chat(vec![done])).await;
        core.names().await;
    };
    tokio::join!(read, app.until("the answer", |a| !a.exchanges.is_empty()));
    assert_eq!(app.exchanges[0].exchange.answer, "while away");
    core.beside(4, Value::Null);
    tokio::join!(core.side_read(chat(vec![])), app.until("cleared", |a| a.exchanges.is_empty()));
}

#[tokio::test]
async fn an_old_computer_does_without_side_chats_alone() {
    let (_net, phone, mut app, mut core) = reading().await;
    phone.watch_side_chat("a");
    let old = async {
        let read = core.asked("sideChat/read").await;
        core.refuse(&read, json!({"reason":"methodNotFound","method":"sideChat/read"}));
    };
    tokio::join!(old, app.until("not available", |a| a.side.as_ref().is_some_and(|s| !s.supported)));
    assert!(!app.side.as_ref().unwrap().is_read);
    core.tell("a", 2, "thread/goal/updated", json!({"threadId":"a","value":{"id":"g","objective":"go","status":"active"}}));
    core.serve(app.until("the conversation goes on", |a| a.state.goal.is_some())).await;
    assert_eq!(app.texts(), [("one", "first")]);
}

#[tokio::test]
async fn a_busy_refusal_after_leaving_still_goes_to_its_field() {
    let (_net, phone, mut app, mut core) = watching().await;
    phone.ask_beside("a", "lost?".into());
    let send = core.asked("sideChat/send").await;
    phone.unwatch_side_chat("a");
    core.refuse(&send, json!({"reason":"domainError", "message":"Wait for the answer, or stop it."}));
    app.until("the refused words", |a| !a.refused.is_empty()).await;
    assert_eq!(app.refused.len(), 1);
    assert_eq!((app.refused[0].question.as_str(), app.refused[0].trouble.why), ("lost?", SideWhy::Busy));
}

#[tokio::test]
async fn losing_the_link_returns_a_question_not_taken_and_reads_the_chat_again() {
    let (net, phone, mut app, mut core) = watching().await;
    phone.ask_beside("a", "again?".into());
    let first = core.asked("sideChat/send").await;
    core.conn.server_close(1006, "gone");
    let core = Core::greet(&net).await;
    let serve = async {
        loop {
            let call = core.next().await;
            match call["method"].as_str().unwrap() {
                "initialized" => {}
                "app/subscribe" => core.answer(&call, json!({"subscription":subscription("snapshot",1)})),
                "thread/resume" => core.answer(&call, json!({"thread":summary("a",1,json!({})),"subscription":subscription("resume",2)})),
                "thread/list" => core.answer(&call, json!({"data":core.threads})),
                "ultracode/list" => core.answer(&call, json!({"runs":[]})),
                "config/getPromptCacheSettings" => core.answer(&call, Value::Null),
                "op/status" => {
                    let id = &first["params"]["opId"];
                    assert_eq!(call["params"]["opIds"][0], *id);
                    core.answer(&call, json!({"ops":[{"opId":id,"state":"notApplied"}]}));
                }
                "sideChat/read" => core.answer(&call, chat(vec![exchange("done", "while offline")])),
                _ => panic!("unexpected call: {call}"),
            }
        }
    };
    tokio::select! {
        () = serve => unreachable!(),
        () = app.until("the question and the new read", |a| !a.refused.is_empty() && !a.exchanges.is_empty()) => {}
    }
    assert_eq!(app.exchanges[0].exchange.answer, "while offline");
    assert_eq!((app.refused[0].question.as_str(), app.refused[0].trouble.why), ("again?", SideWhy::Unreachable));
    assert!(app.side.as_ref().unwrap().sending.is_none());
}

#[tokio::test]
async fn a_choice_on_the_computer_and_a_return_to_automatic() {
    let (_net, phone, mut app, mut core) = watching().await;
    let sun = json!({"provider":"q","model":"sun"});
    core.tell("app", 1, "config/updated", json!({"section":"config","key":"sideChat","revision":1,"value":{"model":sun}}));
    let mut chosen = chat(vec![]);
    chosen["model"] = sun.clone();
    chosen["answers"] = sun;
    tokio::join!(core.side_read(chosen), app.until("another model", |a| a.side.as_ref().unwrap().chosen.is_some()));
    let who = app.side.as_ref().unwrap().chosen.as_ref().unwrap();
    assert_eq!(who.name, "Sun");
    assert_eq!(who.choice, SideModel { provider: "q".into(), model: "sun".into() });
    let choose = async {
        let call = core.asked("sideChat/setModel").await;
        assert_eq!(call["params"].get("model"), Some(&Value::Null));
        core.answer(&call, json!({}));
    };
    let ((), trouble) = tokio::join!(choose, phone.choose_side_model(None));
    assert!(trouble.is_none());
    tokio::join!(core.side_read(chat(vec![])), app.until("automatic", |a| a.side.as_ref().unwrap().answers.as_ref().unwrap().name == "Moon"));
    assert!(app.side.as_ref().unwrap().chosen.is_none());
}

#[tokio::test]
async fn stop_clear_and_a_choice_only_go_to_the_side_chat() {
    let (_net, phone, mut app, mut core) = watching().await;
    core.beside(2, exchange("running", "half"));
    app.until("the answer", |a| !a.exchanges.is_empty()).await;
    let stop = async {
        let call = core.asked("sideChat/stop").await;
        assert_eq!(call["params"]["threadId"], "a");
        core.answer(&call, json!({}));
        core.beside(3, exchange("stopped", "half"));
    };
    let ((), trouble) = tokio::join!(stop, phone.stop_side_chat("a"));
    assert!(trouble.is_none());
    let stopped = chat(vec![exchange("stopped", "half")]);
    tokio::join!(core.side_read(stopped), app.until("stopped", |a| a.exchanges[0].exchange.state == SideState::Stopped));
    assert_eq!(app.exchanges[0].exchange.answer, "half");
    let clear = async {
        let call = core.asked("sideChat/clear").await;
        assert_eq!(call["params"]["threadId"], "a");
        core.answer(&call, json!({}));
        core.beside(4, Value::Null);
    };
    let ((), trouble) = tokio::join!(clear, phone.clear_side_chat("a"));
    assert!(trouble.is_none());
    tokio::join!(core.side_read(chat(vec![])), app.until("cleared", |a| a.exchanges.is_empty()));
    let model = SideModel { provider: "q".into(), model: "sun".into() };
    let pick = async {
        let call = core.asked("sideChat/setModel").await;
        assert_eq!(call["params"]["model"], json!(model));
        core.answer(&call, json!({}));
    };
    let ((), trouble) = tokio::join!(pick, phone.choose_side_model(Some(model.clone())));
    assert!(trouble.is_none());
    let mut chosen = chat(vec![]);
    chosen["model"] = json!(model);
    chosen["answers"] = json!(model);
    tokio::join!(core.side_read(chosen), app.until("sun", |a| a.side.as_ref().unwrap().chosen.is_some()));
    assert_eq!(app.texts(), [("one", "first")]);
}

#[tokio::test]
async fn the_last_refusal_precedes_the_end_of_the_connection() {
    let (_net, phone, mut app, mut core) = watching().await;
    phone.ask_beside("a", "mine?".into());
    core.asked("sideChat/send").await;
    let closing = phone.close();
    let ended = app.until("the end", |a| matches!(a.link, Some(LinkState::Closed(_))));
    tokio::join!(closing, ended);
    assert_eq!(app.refused.len(), 1);
    assert_eq!((app.refused[0].question.as_str(), app.refused[0].trouble.why), ("mine?", SideWhy::Unreachable));
    assert!(!app.take().await);
}
