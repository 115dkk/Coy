use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn only_restart_now_confirms_and_the_desktops_refusals_reach_the_caller() {
    let net = Arc::new(MockNetwork::default());
    let (phone, told) = phone(&net, usize::MAX);
    let cases = [
        (UpdateAct::Check, json!({ "action": "check" }), None),
        (UpdateAct::Update, json!({ "action": "install" }), None),
        (UpdateAct::Restart, json!({ "action": "install" }), None),
        (UpdateAct::RestartNow, json!({ "action": "install", "confirmed": true }), None),
        (UpdateAct::Stop, json!({ "action": "stop" }), None),
        (UpdateAct::RestartNow, json!({ "action": "install", "confirmed": true }), Some("files")),
        (UpdateAct::Stop, json!({ "action": "stop" }), Some("nothing")),
    ];
    let mut expected = cases.clone().into_iter();
    let (_conn, answering) = scripted_core(&net, json!([]), move |call| {
        assert_eq!(call["method"], "update/desktop/command");
        let (_, params, why) = expected.next().unwrap();
        let mut sent = call["params"].clone();
        assert!(sent.as_object_mut().unwrap().remove("opId").is_some_and(|id| id.is_string()));
        assert_eq!(sent, params);
        match why {
            Some(why) => json!({ "ok": false, "why": why }),
            None => json!({ "ok": true }),
        }
    })
    .await;
    until(&told, "the list", |update| matches!(update, PhoneUpdate::Sessions { known: true, .. }));
    for (act, _, why) in cases {
        let result = tokio::time::timeout(WAIT, phone.update_computer(act)).await.unwrap();
        match why {
            Some(why) => assert!(matches!(result, Err(PhoneFailure::Refused { code: Some(code), .. }) if code == why)),
            None => assert_eq!(result, Ok(())),
        }
    }
    answering.abort();
    phone.disconnect().await.unwrap();
}

#[test]
fn the_binding_carries_the_desktops_report_and_ordered_actions() {
    let state = json!({
        "running": "1.0.0", "version": "1.1.0", "stand": "ready", "restarts": true,
        "waitsFor": "tasks", "tasks": 4, "commands": 2, "checkedAt": 1000
    });
    let info = coy_phone_core::CoreInfo { computer_update: Some(serde_json::from_value(state).unwrap()), ..Default::default() };
    let report = CoreInfo::from(info).computer_update.unwrap();
    assert_eq!(report.stand, UpdateStand::Ready);
    assert_eq!(report.acts, [UpdateAct::Stop, UpdateAct::RestartNow]);
    assert_eq!((report.waits_for, report.tasks, report.commands), (Some(UpdateWaitsFor::Tasks), 4, 2));
    assert_eq!((report.running.as_str(), report.version.as_deref(), report.checked_at), ("1.0.0", Some("1.1.0"), Some(1000)));
}
