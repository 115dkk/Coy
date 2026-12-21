//! ADR 0012: what a client that still speaks Auto reasoning effort gets from the protocol.

use mixdog_app_protocol::ClientRequest;
use mixdog_app_protocol::ErrorData;
use mixdog_app_protocol::JsonRpcRequest;
use mixdog_app_protocol::RequestId;
use mixdog_app_protocol::error::METHOD_NOT_FOUND;
use mixdog_app_protocol::v1::RemoteCapabilities;
use mixdog_app_protocol::v2::thread::ThreadRoute;
use serde_json::json;

/// The removed setter is an unknown method, not a malformed call.
#[test]
fn the_removed_auto_effort_setter_is_an_unknown_method() {
    let request = JsonRpcRequest {
        id: RequestId::Integer(1),
        method: "config/setAutoEffortBase".into(),
        params: Some(json!({ "opId": "o", "threadId": "t", "level": "medium" })),
        trace: None,
        lone_surrogates: Vec::new(),
    };
    let error = ClientRequest::from_jsonrpc(request).unwrap_err().into_error_data();
    assert_eq!(error.code(), METHOD_NOT_FOUND);
    assert!(matches!(&error, ErrorData::MethodNotFound { method } if method == "config/setAutoEffortBase"), "{error:?}");
}

/// A route and the remote capabilities an older peer sends with the retired flags read, and the flags are not kept.
#[test]
fn the_retired_auto_flags_are_read_and_dropped() {
    let route: ThreadRoute =
        serde_json::from_value(json!({ "sessionProvider": "p", "sessionModel": "m", "effort": "high", "effortAuto": true, "autoEffort": true })).unwrap();
    let route = serde_json::to_value(route).unwrap();
    assert_eq!(route["effort"], "high");
    assert!(route.get("effortAuto").is_none() && route.get("autoEffort").is_none(), "{route}");

    let mut sent = serde_json::to_value(RemoteCapabilities::default()).unwrap();
    sent["routeAutoEffort"] = json!(true);
    sent["routeEffortAuto"] = json!(true);
    let capabilities: RemoteCapabilities = serde_json::from_value(sent).unwrap();
    assert_eq!(capabilities, RemoteCapabilities::default());
}
