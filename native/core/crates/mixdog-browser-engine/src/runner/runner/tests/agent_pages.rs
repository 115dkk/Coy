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
