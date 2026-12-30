use mixdog_core_api::CallContext;
use mixdog_protocol::Origin;
use mixdog_rt::CancellationToken;

use super::*;

async fn press(rig: &Rig, op: u64, params: Value) -> Result<Value, CoreError> {
    let mut req = request("update/desktop/command", with_op(params, op), Some(op));
    req.ctx = CallContext::connection(ConnectionId(3), Origin::Relay, CancellationToken::new());
    value(&*rig.service, req).await
}

#[tokio::test]
async fn a_phone_gets_the_desktops_answer_and_a_retry_does_not_repeat_the_command() {
    let rig = rig(closed(), Arc::new(ManualInstaller), "1.4.5").await;
    let command = Method("host/update/command");
    let install = json!({ "action": "install" });
    assert!(matches!(press(&rig, 1, install.clone()).await, Err(CoreError::CapabilityUnavailable { .. })));
    rig.host.claim(HostCapability::Updater);
    let confirmed = json!({ "action": "install", "confirmed": true });
    for (op, input, expected, answer) in [
        (2, json!({ "action": "check" }), json!({ "action": "check" }), json!({ "ok": true })),
        (3, install.clone(), install, json!({ "ok": false, "why": "files" })),
        (4, confirmed.clone(), confirmed, json!({ "ok": true })),
        (5, json!({ "action": "stop", "confirmed": true }), json!({ "action": "stop" }), json!({ "ok": false, "why": "nothing" })),
    ] {
        rig.host.reply(command, answer.clone());
        assert_eq!(press(&rig, op, input.clone()).await.unwrap(), answer);
        assert_eq!(press(&rig, op, input).await.unwrap(), answer);
        let sent = rig.host.sent();
        assert_eq!(sent.len() as u64, op - 1);
        assert_eq!(sent.last(), Some(&(HostCapability::Updater, command, expected)));
    }
}
