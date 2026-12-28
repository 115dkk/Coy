use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use async_trait::async_trait;
use bytes::Bytes;
use serde_json::Value;
use serde_json::json;

use super::observe;
use super::page;
use super::pointer::scroll;
use super::target::ActionContext;
use super::target::ActionPage;
use super::target::testing::Rig;
use super::target::testing::TestPage;
use super::target::visual_point;
use super::upload;
use crate::approval::inspect;
use crate::approval::payment::PaymentTarget;
use crate::approval::payment::probe_page_payment;
use crate::fake::Expect;
use crate::fake::FakeHost;
use crate::fake::page_facts;
use crate::port::BlobPort;
use crate::port::FilePort;
use crate::refs::access;
use crate::refs::grounding::VisualGrounding;
use crate::refs::points;
use crate::refs::ref_actions::tests::REF;
use crate::refs::ref_actions::tests::actions;
use crate::refs::ref_actions::tests::batch_done;
use crate::refs::ref_actions::tests::call;
use crate::refs::ref_set::RefSet;
use crate::refs::ref_set::tests::element;
use crate::refs::ref_set::tests::payload;
use crate::refs::target_resolve::TargetContext;
use crate::refs::target_resolve::resolve_target;
use crate::reply::reply::ReplyContext;
use crate::types::FileFacts;

struct Files;

#[async_trait]
impl FilePort for Files {
    async fn stat(&self, path: &Path) -> FileFacts {
        FileFacts { exists: true, is_file: true, size: 1, canonical: Some(path.to_owned()), modified: None }
    }

    async fn write_frame(&self, _: &Path, _: Bytes, _: &str) -> std::io::Result<PathBuf> {
        unreachable!()
    }
}

#[async_trait]
impl BlobPort for Files {
    async fn read(&self, _: &str) -> Result<Bytes, String> {
        unreachable!()
    }
}

fn run(name: &str, args: Value, result: Value) -> Expect {
    Expect::ok("host/browser/page/eval", json!({"value": result, "facts": page_facts("p1", 2)})).with_params(json!({"asset": name, "assetArgs": args}))
}

fn on_ref(name: &str, args: Value, result: Value) -> Expect {
    call(result).with_params(json!({"asset": name, "assetArgs": args}))
}

#[tokio::test]
async fn every_fixed_script_has_a_page_agent_name_and_positional_arguments() {
    let snapshot = payload("p1-s2", vec![element(REF, "button", "Save")], "https://a.test/");
    let refs = RefSet::from_payload("p1-s2", &snapshot).with_document("p1:1", 7);
    let facts = page_facts("p1", 2);
    let evidence = json!({"pageCardEvidence": false, "resolved": [{}]});
    let host = Arc::new(FakeHost::scripted(vec![
        run("visual-locator", json!(["green", 50]), Value::Null),
        run("page-geometry", json!([]), json!({"url": "https://a.test/", "width": 1280, "height": 900})),
        Expect::ok(
            "host/browser/snapshot",
            json!({"snapshotId": "p1-s2", "documentId": "p1:1", "revision": 7, "payload": snapshot, "warnings": [], "facts": facts}),
        ),
        run("selector-query", json!(["p1-s2", "#save", 50]), json!({"table": true, "count": 1, "matches": [{"ref": REF}]})),
        on_ref("connected", json!([]), json!(true)),
        on_ref("scroll-within-ref", json!([0, -20]), json!({"changed": true})),
        run("scroll-page", json!([0, null]), json!({})),
        run("scroll-text-match", json!(["save"]), json!({"found": true, "token": "t"})),
        run("scroll-text-apply", json!(["t"]), json!({"scrolled": true})),
        on_ref("editability", json!([]), Value::Null),
        on_ref("connected-key", json!([]), json!({"connected": true, "key": "k"})),
        on_ref("node-identity", json!([]), json!("k")),
        on_ref("ref-point-probe", json!([]), json!({"x": 1, "y": 2})),
        on_ref("ref-rect", json!([]), json!({"x": 1, "y": 2, "width": 3, "height": 4})),
        on_ref("fill-ref", json!(["abc"]), json!({"contentEditable": true})),
        batch_done(),
        on_ref("read-editor-text", json!([]), json!("abc")),
        on_ref("focus-ref", json!([]), json!({})),
        batch_done(),
        on_ref("read-checked", json!([]), json!({"checked": false})),
        on_ref("read-select-options", json!([]), json!({})),
        on_ref("select-native", json!([["Red"]]), json!({"custom": true})),
        on_ref("open-custom", json!([]), json!({})),
        on_ref("pick-custom", json!(["Red"]), json!({"values": ["red"]})),
        on_ref("element-probe", json!([]), json!({"fileInput": true})),
        Expect::err("host/browser/upload", crate::HostCallError::Cancelled),
        Expect::ok("host/browser/page/read", json!({"payload": {"frames": [{"frameId": "top"}]}, "truncated": false, "facts": facts})),
        run("approval-inspect", json!(["__scan_sensitive__"]), json!({"hasPopulatedSensitive": false})),
        run("approval-inspect", json!([[{"useActive": true}]]), json!([{}])),
        on_ref("approval-inspect", json!([]), json!({})),
        run("payment-evidence", json!(["__page_card__"]), evidence.clone()),
        on_ref("payment-evidence", json!([true]), evidence.clone()),
        run("payment-evidence", json!([null]), evidence.clone()),
        run("payment-evidence", json!(["__focused_activate__"]), evidence.clone()),
        run("payment-evidence", json!([{"selector": "#save", "nth": 2, "implicitSubmit": true}]), evidence.clone()),
        run("payment-evidence", json!([{"x": 3, "y": 4}]), evidence),
        Expect::ok("host/browser/page/eval", json!({"value": 1, "facts": facts})).with_params(json!({"expression": "1"})),
        call(json!(1)).with_params(json!({"args": ["1"]})),
    ]));
    let mut rig = Rig::new(Some(refs.clone()));
    let view = rig.source.view();
    let token = view.token();
    let now = Instant::now();
    let page = TestPage::with(|state| {
        state.ref_set = Some(refs.clone());
        state.grounding = Some(VisualGrounding::bind(&refs, 640.0, 450.0, now));
        state.revision = Some(7);
    });
    let locate = observe::LocateInput {
        page: observe::PageCall { host: &*host, page_id: "p1", expect: None, cancel: &view },
        blobs: &Files,
        command: &json!({"query": " Green ", "limit": 99}),
        snapshot: Default::default(),
        ref_set: &refs,
        background: false,
        now,
    };
    observe::locate(locate).await.expect_err("no locator result");
    let commands = [json!({"snapshotId": "p1-s2"}), json!({"ref": REF, "dy": -20}), json!({}), json!({"text": "Save"})];
    let mut cx =
        ActionContext { host: &*host, page: &page, command: &commands[0], cancel: &view, recovery: &mut rig.recovery, effect_baseline: &mut rig.baseline };
    visual_point(&cx, Some(&json!(10)), Some(&json!(20)), "click").await.expect("point");
    let target = TargetContext { host: &*host, page_id: "p1", expect: None, cancel: token };
    resolve_target(&target, &json!({"selector": "#save"})).await.expect("selector");
    for command in &commands[1..] {
        cx.command = command;
        scroll(&mut cx).await.expect("scroll");
    }
    let target = access::RefTarget { page_id: "p1", snapshot_id: "p1-s2", ref_id: REF, expect: None };
    access::prepare_ref_bound(&*host, &target, true, Some("k"), token).await.expect("bound");
    assert_eq!(inspect::read_ref_node_identity(&*host, &target, token).await.as_deref(), Some("k"));
    points::ref_point(&*host, &target, token).await.expect("point");
    points::ref_rect(&*host, &target, token).await.expect("rect");
    let actions = actions(host.clone());
    actions.fill_ref(REF, "abc").await.expect("fill");
    actions.type_ref(REF, "xyz").await.expect("type");
    actions.checked_ref_state(REF).await.expect("check");
    actions.list_select_options(REF).await.expect("options");
    actions.select_ref(REF, &["Red".into()]).await.expect("select");
    let upload = upload::UploadTarget { page_id: "p1", snapshot_id: "p1-s2", ref_id: Some(REF) };
    let file = if cfg!(windows) { "C:\\work\\a.txt" } else { "/work/a.txt" };
    upload::upload_files(&*host, &Files, &upload, &[file.into()], &page.facts(), None, token).await.expect_err("cancelled");
    assert!(!inspect::page_has_sensitive_snapshot_risk(&*host, "p1", &[], false, token).await);
    let focus = inspect::InspectTarget { use_active: true, ..Default::default() };
    inspect::inspect_step_targets(&*host, "p1", &[focus], &[], token).await;
    access::call_ref(&*host, &target, inspect::approval_inspect_ref_script(), Vec::new(), token).await.expect("inspect");
    let submit = PaymentTarget::Ref { ref_id: REF.into(), implicit_submit: true };
    assert!(!probe_page_payment(&*host, "p1", &[submit], &[], token).await.failed);
    let targets = [
        PaymentTarget::Focused { implicit_submit: true },
        PaymentTarget::Focused { implicit_submit: false },
        PaymentTarget::Selector { selector: "#save".into(), nth: Some(2), implicit_submit: true },
        PaymentTarget::Point { x: 3.0, y: 4.0 },
    ];
    assert!(!probe_page_payment(&*host, "p1", &targets, &[], token).await.failed);
    let page_call = page::PageCall { host: &*host, page_id: "p1", cancel: token };
    let reply = ReplyContext { files: &Files, redact: &str::to_owned };
    for input in [json!({"script": "1"}), json!({"script": "1", "ref": REF})] {
        let request = page::EvaluateRequest {
            input: input.as_object().expect("object"),
            refs: Some(&refs),
            precondition: None,
            has_postcondition: false,
            has_screenshot_options: false,
        };
        page::evaluate(&page_call, &reply, &request).await.expect("model script");
        let calls = host.calls();
        let params = &calls.last().expect("evaluate").params;
        assert!(params.get("asset").is_none() && params.get("assetArgs").is_none());
    }
    host.finish().expect("all page agent calls");
}
