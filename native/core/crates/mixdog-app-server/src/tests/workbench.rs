//! What the workbench of the desktop adds: a search that its client gives up, and options that only a local client may use.

use std::sync::Arc;

use mixdog_core_api::CoreError;
use mixdog_core_api::CoreRequest;
use mixdog_core_api::Reply;
use mixdog_core_api::service::Admit;
use mixdog_core_api::service::DomainService;
use mixdog_protocol::Origin;
use serde_json::Value;
use serde_json::json;

use super::Rig;
use super::reason;
use super::settle;

/// A search that finds nothing until it is told to stop.
struct Endless;

#[async_trait::async_trait]
impl DomainService for Endless {
    fn methods(&self) -> &'static [&'static str] {
        &["projectFs/searchText"]
    }

    async fn call(&self, req: CoreRequest) -> Result<Reply, CoreError> {
        req.ctx.cancel.cancelled().await;
        Err(CoreError::Cancelled { by: "caller".into() })
    }

    fn notify(&self, _: mixdog_core_api::ids::Method, _: Value, _: mixdog_core_api::ids::ConnectionId) -> Admit {
        Admit::Accepted
    }
}

fn search() -> Value {
    json!({ "root": "/w", "options": { "query": "abc" } })
}

fn cancel(id: Value) -> Value {
    json!({ "method": "$/cancelRequest", "params": { "id": id } })
}

#[tokio::test(start_paused = true)]
async fn a_search_ends_when_its_client_gives_it_up_and_no_other_does() {
    let rig = Rig::new();
    rig.core.serve(Arc::new(Endless));
    let (client, other) = (rig.ready(1, json!({})), rig.ready(2, json!({})));
    client.request(7, "projectFs/searchText", search());
    client.request(8, "projectFs/searchText", search());
    other.request(7, "projectFs/searchText", search());
    settle().await;
    for nothing in [json!(99), json!("7"), Value::Null] {
        client.send(cancel(nothing));
    }
    settle().await;
    assert!(client.drain().is_empty() && other.drain().is_empty());

    client.send(cancel(json!(7)));
    assert_eq!(reason(&client.response(7).await), "cancelled");
    settle().await;
    assert!(client.drain().is_empty() && other.drain().is_empty(), "each id is a search of its own connection");

    // The id is free again.
    client.request(7, "projectFs/searchText", search());
    settle().await;
    client.send(cancel(json!(7)));
    assert_eq!(reason(&client.response(7).await), "cancelled");
}

#[tokio::test(start_paused = true)]
async fn a_paired_device_can_do_no_more_with_its_methods_than_before() {
    let rig = Rig::new();
    let phone = rig.connect(1, Origin::Relay);
    phone.initialize(super::VERSION, json!({}));
    phone.response(0).await;
    let desktop = rig.ready(2, json!({}));
    let mut id = 0;
    for (method, plain, option) in [
        ("git/diff", json!({ "cwd": "/w", "path": "a" }), json!({ "context": 0 })),
        ("git/showFile", json!({ "cwd": "/w", "path": "a", "rev": "HEAD" }), json!({ "encoding": "base64" })),
        ("git/deleteBranch", json!({ "cwd": "/w", "opId": "op", "input": { "branch": "b" } }), json!({ "input": { "branch": "b", "force": true } })),
        ("projectFs/copy", json!({ "root": "/w", "opId": "op", "rel": "a", "targetDirRel": "" }), json!({ "name": "b" })),
        ("thread/search", json!({ "query": "a" }), json!({ "includeReason": true })),
    ] {
        id += 2;
        phone.request(id, method, plain.clone());
        let answer = phone.response(id).await;
        assert!(answer.get("error").is_none_or(|_| reason(&answer) != "permissionDenied"), "{method}: {answer}");
        let mut more = plain;
        more.as_object_mut().unwrap().extend(option.as_object().unwrap().clone());
        phone.request(id + 1, method, more.clone());
        assert_eq!(reason(&phone.response(id + 1).await), "permissionDenied", "{method}");
        desktop.request(id, method, more);
        let answer = desktop.response(id).await;
        assert!(answer.get("error").is_none_or(|_| reason(&answer) != "permissionDenied"), "{method}: {answer}");
    }
    for method in ["git/init", "git/checkIgnore", "git/stashDiff"] {
        id += 2;
        phone.request(id, method, json!({ "cwd": "/w", "opId": "op", "paths": [], "ref": "stash@{0}" }));
        assert_eq!(reason(&phone.response(id).await), "permissionDenied", "{method}");
    }
}
