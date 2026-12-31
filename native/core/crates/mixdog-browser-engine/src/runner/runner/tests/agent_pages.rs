use super::*;

fn example(action: &str) -> Option<Value> {
    Some(match action {
        "navigate" => json!({"url":"https://b.test/"}),
        "locate" => json!({"query":"Go"}),
        "evaluate" => json!({"script":"document.title"}),
        "click" | "hover" => json!({"ref":"p1-s1-e1"}),
        "fill" | "type" => json!({"ref":"p1-s1-e1","text":"hello"}),
        "select" => json!({"ref":"p1-s1-e1","value":"hello"}),
        "handle_dialog" => json!({"accept":true}),
        "press" => json!({"key":"Enter"}),
        "scroll" => json!({"direction":"down"}),
        "sequence" => json!({"steps":[{"action":"press","key":"Tab"},{"action":"press","key":"Tab"}]}),
        "extract" => json!({"selector":"button"}),
        "close_tab" => json!({"all":true}),
        "wait" => json!({"url":"a.test"}),
        "snapshot" | "back" | "read" | "status" | "list_tabs" | "open" | "hide" | "console" => json!({}),
        _ => return None,
    })
}

fn page(action: &'static str) -> Arc<DynamicHost> {
    DynamicHost::new(move |method, params| {
        let facts = page_facts("p1", 1);
        let mut row = page_row("p1", "v1");
        if action == "close_tab" {
            row["background"] = json!(true);
            row["tabId"] = json!("work");
        }
        if action == "handle_dialog" {
            row["facts"] = facts_with_dialog("p1", 1, "p1:1");
        }
        let role = match action {
            "type" | "fill" => "textbox",
            "select" => "combobox",
            _ => "button",
        };
        Ok(match method.trim_start_matches("host/browser/") {
            "pages/resolve" => json!({"page":row,"leaseId":"lease-1","placement":"shown"}),
            "pages/list" => json!({"pages":[row],"activePageId":"p1"}),
            "pages/close" => json!({"closed":true}),
            "pages/surface" | "signIn" | "turn" => json!({}),
            "snapshot" => {
                let body = payload("p1-s1", vec![element("p1-s1-e1", role, "Go")], "https://a.test/");
                json!({"snapshotId":"p1-s1","documentId":"p1:1","revision":1,"payload":body,"warnings":[],"facts":facts})
            }
            "page/eval" if params["asset"] == "visual-locator" => json!({"value":{"candidates":[],"total":0},"facts":facts}),
            "screenshot" => {
                json!({"mimeType":"image/png","width":1,"height":1,"data":"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=","facts":facts})
            }
            "page/eval" => {
                let value = if params["asset"] == "payment-evidence" { json!({"pageCardEvidence":false,"resolved":[]}) } else { json!([]) };
                json!({"value":value,"facts":facts})
            }
            "page/read" => json!({"payload":{"text":"Go"},"truncated":false,"facts":facts}),
            "ref/mint" => json!({"count":0,"matches":[],"facts":facts}),
            "ref/call" if params["asset"] == "connected" => {
                json!({"value":true,"facts":facts})
            }
            "ref/call" if params["asset"] == "payment-evidence" => {
                json!({"value":{"pageCardEvidence":false,"resolved":[{"index":0,"commitLabel":false,"payLabel":false}]},"facts":facts})
            }
            "ref/call" => {
                json!({"value":{"resolved":true,"connected":true,"key":"k1","elementKey":"k1","role":role,"pageCardEvidence":false,"resolvedTargets":[],"isNavigatingLink":true,"isButtonLike":false,"isSubmitControl":false,"focused":true,"editable":true,"x":10,"y":10,"ok":true},"facts":facts})
            }
            "input/batch" => json!({"outcome":"completed","completedSteps":1,"timing":{"inputMs":1,"keyEvents":1,"mouseEvents":0},"facts":facts}),
            "page/navigate" => {
                let mut moved = page_facts("p1", 2);
                moved["documentId"] = json!("p1:2");
                moved["url"] = json!("https://b.test/");
                json!({"facts":moved})
            }
            "page/renderCheckpoint" => json!({"reached":true,"facts":facts}),
            "page/domQuiet" => json!({"quiet":true,"mutations":0,"facts":facts}),
            "page/dialog/answer" => json!({"answered":true,"facts":facts}),
            "revision" => json!({"revision":1,"facts":facts}),
            other => return Err(HostCallError::Failed { message: format!("not served: {other}") }),
        })
    })
}

#[tokio::test(start_paused = true)]
async fn agent_page_requests() {
    let mut failures = Vec::new();
    for action in Action::ALL {
        let name = action.name();
        let Some(input) = example(name) else { continue };
        let host = page(name);
        let engine = engine_for_host(host.clone());
        engine.use_agent_pages();
        if input.get("ref").is_some() {
            run(&engine, "snapshot", json!({})).await.expect("initial snapshot");
        }
        let start = host.calls().len();
        let result = run(&engine, name, input).await;
        let calls = host.calls();
        if name == "navigate" {
            assert_eq!(calls[start].1["open"]["url"], "https://b.test/");
        }
        let mut requests = Vec::new();
        for (method, _) in &calls[start..] {
            let request = method.trim_start_matches("host/browser/");
            if !requests.contains(&request) {
                requests.push(request);
            }
        }
        println!("{name}: {}", requests.join(", "));
        if let Err(error) = result {
            failures.push(format!("{name}: {}", error.message_for_model));
        }
        let supported = [
            "pages/list",
            "pages/resolve",
            "pages/close",
            "pages/surface",
            "signIn",
            "turn",
            "page/navigate",
            "page/stop",
            "page/eval",
            "page/read",
            "page/domQuiet",
            "page/renderCheckpoint",
            "page/dialog/answer",
            "page/sync",
            "snapshot",
            "revision",
            "ref/call",
            "ref/mint",
            "input/batch",
            "screenshot",
        ];
        if requests.is_empty() || requests.iter().any(|name| !supported.contains(name)) {
            failures.push(format!("{name}: {requests:?}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn shared_page(dialog: Option<&str>) -> Expect {
    let mut row = page_row("p1", "p1");
    row["shared"] = json!(true);
    if let Some(kind) = dialog {
        row["facts"]["pendingDialog"] = json!({"type":kind,"message":"Delete this draft?", "openedAt":1,"bridge":false});
    }
    Expect::ok("host/browser/pages/resolve", json!({"page":row,"leaseId":"lease-1"}))
}

#[tokio::test]
async fn shared_tab_dialog_acceptance_asks_about_the_question_but_dismissal_is_free() {
    for (kind, accept, ask) in
        [("confirm", true, true), ("beforeunload", true, true), ("prompt", true, true), ("alert", true, false), ("confirm", false, false)]
    {
        let mut calls = vec![shared_page(Some(kind))];
        if !ask {
            calls.push(Expect::err("host/browser/page/dialog/answer", HostCallError::Failed { message: "answered".into() }));
        }
        let host = Arc::new(FakeHost::scripted(calls));
        let approvals = Asked::answering(false);
        let engine = engine_asking(&host, &approvals, ActionPolicy::from_env(None, None, None, is_action));
        engine.use_agent_pages();
        let _ = run(&engine, "handle_dialog", json!({"tab":"p1","accept":accept})).await;
        assert_eq!(approvals.prompts().len(), usize::from(ask), "{kind}");
        if ask {
            assert!(approvals.prompts()[0].target.contains("Delete this draft?"));
            assert!(sent(&host, "host/browser/page/dialog/answer").is_empty());
        } else {
            assert_eq!(sent(&host, "host/browser/page/dialog/answer")[0]["accept"], accept);
        }
        host.finish().unwrap();
    }
}

#[tokio::test]
async fn shared_tab_forbidden_actions_never_raise_an_approval() {
    for (action, input) in
        [("evaluate", json!({"script":"1"})), ("navigate", json!({"url":"https://other.test/"})), ("back", json!({})), ("close_tab", json!({}))]
    {
        let mut row = page_row("p1", "p1");
        row["shared"] = json!(true);
        let first = if action == "close_tab" { Expect::ok("host/browser/pages/list", json!({"pages":[row]})) } else { shared_page(None) };
        let host = Arc::new(FakeHost::scripted(vec![first]));
        let approvals = Asked::answering(false);
        let engine = engine_asking(&host, &approvals, ActionPolicy::from_env(Some("*"), None, None, is_action));
        engine.use_agent_pages();
        let mut input = input;
        input["tab"] = json!("p1");
        let error = run(&engine, action, input).await.unwrap_err();
        assert!(approvals.prompts().is_empty(), "{action}");
        if action == "back" {
            assert_eq!(error.message_for_model, "Go to an address of this site instead.");
        } else {
            assert!(error.message_for_model.contains("person"), "{action}");
        }
        host.finish().unwrap();
    }
}

#[tokio::test]
async fn shared_tab_script_buttons_are_personal_even_for_a_bot_session() {
    let inspected = Expect::ok(
        "host/browser/ref/call",
        json!({"value":{"resolved":true,"elementKey":"k1","text":"Delete",
        "isButtonLike":true,"isSubmitControl":false},"facts":page_facts("p1",2)}),
    );
    let mut calls = vec![shared_page(None), inspected];
    calls.extend(no_payment_evidence());
    let host = Arc::new(FakeHost::scripted(calls));
    let approvals = Asked::answering(false);
    let engine = engine_asking(&host, &approvals, ActionPolicy::from_env(None, None, None, is_action));
    engine.use_agent_pages();
    let _ = run_in(&engine, "sess_home_ann", "click", json!({"tab":"p1","ref":"p1-s1-e1"})).await;
    assert_eq!(approvals.prompts().first().map(|p| p.submit_risk), Some(crate::types::SubmitRisk::Delete));
    host.finish().unwrap();
}

fn waiting_card(calls: Vec<Expect>, allow: bool) -> (BrowserEngine, Arc<FakeHost>, Arc<Asked>) {
    let host = Arc::new(FakeHost::scripted(calls));
    let approvals = Arc::new(Asked { prompts: Mutex::default(), allow, wait: Some(tokio::sync::Notify::new()) });
    let engine = engine_asking(&host, &approvals, ActionPolicy::from_env(None, None, None, is_action));
    engine.use_agent_pages();
    (engine, host, approvals)
}

async fn pending<F: Future>(mut f: std::pin::Pin<&mut F>) {
    std::future::poll_fn(|cx| std::task::Poll::Ready(assert!(f.as_mut().poll(cx).is_pending()))).await;
}

fn delete_button() -> Vec<Expect> {
    let inspect = Expect::ok(
        "host/browser/ref/call",
        json!({"value":{"resolved":true,"elementKey":"k1","text":"Delete",
        "isButtonLike":true},"facts":page_facts("p1",2)}),
    );
    let mut calls = vec![shared_page(None), inspect];
    calls.extend(no_payment_evidence());
    calls
}

#[tokio::test(start_paused = true)]
async fn shared_tab_card_holds_other_agents_actions_but_not_observations() {
    let mut calls = delete_button();
    calls.extend([shared_page(None), shared_page(None), shared_page(None), shared_page(None)]);
    let (engine, host, card) = waiting_card(calls, false);
    let mut click = std::pin::pin!(run(&engine, "click", json!({"tab":"p1","ref":"p1-s1-e1"})));
    pending(click.as_mut()).await;
    assert_eq!(card.prompts().len(), 1);
    let input = json!({"tab":"p1","ref":"p1-s1-e1","text":"other"});
    let mut fill = std::pin::pin!(run_in(&engine, "worker", "fill", input.clone()));
    pending(fill.as_mut()).await;
    run_in(&engine, "reader", "status", json!({"tab":"p1"})).await.expect("status while the card is open");
    let cancel = CancellationToken::new();
    let other = ThreadId::from("other");
    let mut cancelled = std::pin::pin!(engine.run(&other, "fill", input.as_object().unwrap(), &cancel));
    pending(cancelled.as_mut()).await;
    cancel.cancel();
    assert_eq!(cancelled.await.unwrap_err().error.code, ToolErrorCode::Cancelled);
    assert!(fill.await.unwrap_err().message_for_model.contains("timed out"));
    let mut last = std::pin::pin!(run_in(&engine, "worker", "fill", input.clone()));
    pending(last.as_mut()).await;
    assert_eq!(sent(&host, "host/browser/ref/call").len(), 2);
    card.wait.as_ref().unwrap().notify_one();
    assert_eq!(click.await.unwrap_err().code, ToolErrorCode::PermissionDenied);
    // It has its turn: what it gets now is the page's answer to a ref of no snapshot, and no word of waiting.
    assert_eq!(last.await.unwrap_err().message_for_model, "ref p1-s1-e1 is not from the latest snapshot; take a fresh snapshot first");
}

#[tokio::test(start_paused = true)]
async fn shared_tab_end_dismisses_an_open_card_without_an_answer() {
    let (engine, host, card) = waiting_card(delete_button(), true);
    let mut click = std::pin::pin!(run(&engine, "click", json!({"tab":"p1","ref":"p1-s1-e1"})));
    pending(click.as_mut()).await;
    assert_eq!(card.prompts().len(), 1);
    engine.page_closed("p1");
    let result = tokio::time::timeout(std::time::Duration::from_secs(1), click).await.expect("card dismissed");
    assert_eq!(result.unwrap_err().message_for_model, "This tab is not open in this conversation.");
    host.finish().unwrap();
}

fn dialog_row(message: &str, person: bool) -> Value {
    let mut row = page_row("p1", "p1");
    row["shared"] = json!(true);
    row["facts"]["pendingDialog"] = json!({"type":"prompt","message":message,"openedAt":1,"bridge":false,"askedPerson":person});
    row
}

#[tokio::test]
async fn shared_tab_prompt_shows_the_redacted_answer_even_without_a_question() {
    for (message, question) in [("Which?", "Which?"), ("", "\u{2026}")] {
        let row = dialog_row(message, false);
        let host = Arc::new(FakeHost::scripted(vec![Expect::ok("host/browser/pages/resolve", json!({"page":row}))]));
        let approvals = Asked::answering(false);
        let engine = engine_asking(&host, &approvals, ActionPolicy::from_env(None, None, None, is_action));
        let _ = run(&engine, "handle_dialog", json!({"tab":"p1","accept":true,"promptText":"prod hunter2"})).await;
        let prompt = &approvals.prompts()[0];
        assert_eq!(prompt.target, format!("{question}\n\u{2192} prod [secret]"));
        assert_eq!(prompt.details, prompt.target);
        host.finish().unwrap();
    }
}

#[tokio::test]
async fn shared_tab_persons_question_blocks_answers_and_other_actions_without_a_card() {
    for (action, args) in [("handle_dialog", json!({"accept":true})), ("handle_dialog", json!({"accept":false})), ("click", json!({"ref":"p1-s1-e1"}))] {
        let row = dialog_row("Which?", true);
        let host = Arc::new(FakeHost::scripted(vec![Expect::ok("host/browser/pages/resolve", json!({"page":row}))]));
        let approvals = Asked::answering(false);
        let engine = engine_asking(&host, &approvals, ActionPolicy::from_env(None, None, None, is_action));
        let mut args = args;
        args["tab"] = json!("p1");
        let answer = run(&engine, action, args).await.map(|r| r.text).unwrap_or_else(|e| e.message_for_model);
        assert_eq!(
            answer,
            if action == "handle_dialog" {
                "The person was asked this. Only they can answer it."
            } else {
                "The page asks the person a question. Go on when they have answered it."
            }
        );
        assert!(approvals.prompts().is_empty());
        host.finish().unwrap();
    }
}

#[tokio::test]
async fn shared_tab_person_can_take_the_question_while_the_card_is_open() {
    let row = dialog_row("Which?", false);
    let (engine, host, card) = waiting_card(vec![Expect::ok("host/browser/pages/resolve", json!({"page":row}))], true);
    let mut answer = std::pin::pin!(run(&engine, "handle_dialog", json!({"tab":"p1","accept":true})));
    pending(answer.as_mut()).await;
    assert_eq!(card.prompts().len(), 1);
    let mut facts = page_facts("p1", 2);
    facts["pendingDialog"] = dialog_row("Which?", true)["facts"]["pendingDialog"].clone();
    let sink = engine.sink(Arc::new(crate::lane::sink::EngineSinkImpl::new(engine.inner.ports.mirror.clone(), engine.inner.ports.hold.clone())));
    sink.facts(serde_json::from_value(json!({"pageId":"p1","seq":2,"facts":facts})).unwrap());
    card.wait.as_ref().unwrap().notify_one();
    assert_eq!(answer.await.unwrap_err().message_for_model, "The person was asked this. Only they can answer it.");
    host.finish().unwrap();
}

#[tokio::test]
async fn shared_tab_deletion_by_a_link_asks_only_on_the_persons_tab() {
    for shared in [true, false] {
        let inspect = Expect::ok(
            "host/browser/ref/call",
            json!({"value":{"resolved":true,"elementKey":"k1","text":"Delete",
            "isNavigatingLink":true,"role":"link"},"facts":page_facts("p1",2)}),
        );
        let first = if shared { shared_page(None) } else { resolved("p1") };
        let host = Arc::new(FakeHost::scripted(vec![first, inspect]));
        let approvals = Asked::answering(false);
        let engine = engine_asking(&host, &approvals, ActionPolicy::from_env(None, None, None, is_action));
        engine.use_agent_pages();
        let _ = run(&engine, "click", json!({"tab":"p1","ref":"p1-s1-e1"})).await;
        assert_eq!(approvals.prompts().first().map(|p| p.submit_risk), shared.then_some(crate::types::SubmitRisk::Delete));
        if shared {
            host.finish().unwrap();
        }
    }
}

#[tokio::test]
async fn outside_tabs_refuse_before_inspection_approval_or_the_first_step() {
    for (action, mut input) in [
        ("type", json!({"text":"a"})),
        ("press", json!({"key":"Enter"})),
        ("hover", json!({})),
        ("drag", json!({})),
        ("select", json!({})),
        ("navigate", json!({"url":"https://a.test/"})),
        ("evaluate", json!({"script":"1"})),
        ("upload", json!({})),
        ("handle_dialog", json!({})),
        ("click", json!({"ref":"e1","modifiers":["ctrl"]})),
        ("click", json!({"ref":"e1","doubleClick":true})),
        ("click", json!({"x":2,"y":3})),
        ("click", json!({"ref":"e1","button":"right"})),
        ("snapshot", json!({"mode":"visual"})),
        ("snapshot", json!({"mode":"both"})),
        ("scroll", json!({"includeScreenshot":true})),
        ("sequence", json!({"steps":[{"action":"fill"},{"action":"type"}]})),
    ] {
        let mut row = page_row("p1", "p1");
        row["shared"] = json!(true);
        row["outside"] = json!(true);
        let host = Arc::new(FakeHost::scripted(vec![Expect::ok("host/browser/pages/resolve", json!({"page":row,"leaseId":"lease-1"}))]));
        let approvals = Asked::answering(false);
        let engine = engine_asking(&host, &approvals, ActionPolicy::from_env(Some("*"), None, None, is_action));
        engine.use_agent_pages();
        input["tab"] = json!("p1");
        assert_eq!(run(&engine, action, input).await.unwrap_err().message_for_model, OUTSIDE_TAB, "{action}");
        assert!(approvals.prompts().is_empty());
        host.finish().unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn outside_tabs_run_the_supported_gestures_and_a_sequence() {
    for name in ["snapshot", "read", "scroll", "click", "fill", "sequence"] {
        let source = page(name);
        let host = DynamicHost::new(move |method, params| {
            let mut result = (source.handler)(method, params)?;
            if method == "host/browser/pages/resolve" {
                result["page"]["shared"] = json!(true);
                result["page"]["outside"] = json!(true);
                result["page"]["tabId"] = json!("p1");
            }
            Ok(result)
        });
        let engine = engine_for_host(host.clone());
        engine.use_agent_pages();
        let mut input = example(name).unwrap();
        if name == "sequence" {
            input = json!({"steps":[{"action":"scroll","dy":100},{"action":"scroll","dy":100}]});
        }
        input["tab"] = json!("p1");
        if input.get("ref").is_some() {
            run(&engine, "snapshot", json!({"tab":"p1"})).await.unwrap();
        }
        if let Err(e) = run(&engine, name, input).await {
            panic!("{name}: {}", e.message_for_model);
        }
        for (method, params) in host.calls() {
            if matches!(method.as_str(), "host/browser/page/eval" | "host/browser/ref/call") {
                assert!(params["asset"].is_string());
            }
            assert_ne!(method, "host/browser/screenshot");
        }
    }
}

#[tokio::test]
async fn own_open_checks_the_action_before_asking_for_a_site_or_tab() {
    for input in [json!({"own":true}), json!({"own":true,"url":"https://a.test/"})] {
        let host = Arc::new(FakeHost::scripted(vec![]));
        let engine = engine_with(&host, None, ActionPolicy::from_env(None, Some("open"), None, is_action));
        engine.use_agent_pages();
        let error = run(&engine, "open", input).await.unwrap_err();
        assert!(error.message_for_model.contains("Browser Use action is denied by policy"), "{error:?}");
        assert!(host.calls().is_empty());
    }
}

#[tokio::test]
async fn own_open_checks_the_url_before_asking_for_a_site() {
    let host = Arc::new(FakeHost::scripted(vec![]));
    let mut engine = engine(&host, None);
    Arc::get_mut(&mut engine.inner).unwrap().ports.urls.allowed_domains = vec!["a.test".into()];
    engine.use_agent_pages();
    for (url, reason) in [
        ("https://b.test/", "navigation to b.test is blocked by the Browser Use domain policy"),
        ("https://metadata.google.internal/", "navigation to cloud metadata endpoints is blocked"),
        ("https://me:secret@a.test/", "URLs containing embedded credentials are not allowed"),
    ] {
        let error = run(&engine, "open", json!({"own":true,"url":url,"reload":true})).await.unwrap_err();
        assert!(error.message_for_model.contains(reason), "{error:?}");
        assert!(host.calls().is_empty());
    }
}

#[tokio::test]
async fn own_open_reports_the_allowed_sites_and_does_not_try_an_agent_tab() {
    let sites = "Sites that you may open in the person's own browser with own:true: https://a.test (Chrome)";
    let host = Arc::new(FakeHost::scripted(vec![
        Expect::ok("host/browser/pages/list", json!({"pages":[],"ownSites":sites})),
        Expect::err("host/browser/pages/resolve", HostCallError::Failed { message: sites.into() }),
    ]));
    let engine = engine(&host, None);
    engine.use_agent_pages();
    assert!(run(&engine, "list_tabs", json!({})).await.unwrap().text.ends_with(sites));
    let error = run(&engine, "open", json!({"own":true,"url":"https://b.test"})).await.unwrap_err();
    assert!(error.message_for_model.contains(sites), "{}", error.message_for_model);
}

/// The person takes their time over the question, and then their browser has to start.
struct Unhurried(Arc<DynamicHost>);

#[async_trait]
impl crate::port::HostWire for Unhurried {
    async fn call(&self, method: &'static str, params: Value, cancel: &CancellationToken) -> Result<Value, HostCallError> {
        if method == "host/browser/pages/resolve" {
            mixdog_rt::time::sleep(crate::limits::COMMAND_TIMEOUT * 5).await;
        }
        self.0.call(method, params, cancel).await
    }

    fn notify(&self, method: &'static str, params: Value) -> Result<(), HostCallError> {
        self.0.notify(method, params)
    }
}

#[tokio::test(start_paused = true)]
async fn own_open_waits_for_the_person_and_takes_a_page_or_the_tab_in_front() {
    for (input, opened, words) in [
        (json!({"own":true,"url":"https://a.test"}), true, "Opened tab p1 in the person's browser."),
        (json!({"own":true}), false, "The person shares the tab in front. It is tab p1 in the person's browser."),
    ] {
        let host = DynamicHost::new(move |method, _| {
            assert_eq!(method, "host/browser/pages/resolve");
            let mut row = page_row("p1", "p1");
            (row["shared"], row["outside"], row["opened"]) = (json!(true), json!(true), json!(opened));
            Ok(json!({"page":row,"leaseId":"lease-1"}))
        });
        let engine = engine_for_host(Arc::new(Unhurried(host.clone())));
        engine.use_agent_pages();
        assert_eq!(run(&engine, "open", input.clone()).await.unwrap().text, words);
        let asked = host.calls().iter().find(|(method, _)| method == "host/browser/pages/resolve").unwrap().1["open"].clone();
        let mut expected = json!({"own":true,"reveal":false});
        if opened {
            expected["url"] = json!("https://a.test/");
        }
        assert_eq!(asked, expected);
    }
}
