use super::{PgRuntimeSource, awaiting, install_of, stack_over};
use crate::memory::entries::{EntryService, Settings};
use crate::memory::error::MemoryError;
use mixdog_core_api::CoreError;
use mixdog_core_base::support::testing::{op_state, request, scopes_over, value, with_op};
use mixdog_workspace::{catalog::Catalog, lanes::Lanes};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

async fn service(dir: &std::path::Path, source: PgRuntimeSource, enabled: Arc<AtomicBool>) -> EntryService {
    let t = mixdog_rt::testing::tokens();
    let state = op_state(dir);
    let lanes = Lanes { interactive: t.interactive_io, durability: t.durability_io, maintenance: t.maintenance_io, cpu_bulk: t.cpu_bulk };
    EntryService {
        stack: stack_over(dir, source).await,
        settings: Arc::new(move || Settings { enabled: enabled.load(Ordering::SeqCst), history_paused: true }),
        catalog: Arc::new(Catalog::new(state.clone(), lanes)),
        lane: t.durability_io,
        ops: scopes_over(state, "memory").await,
    }
}

async fn read(service: &EntryService) -> Value {
    value(service, request("memory/readEntries", json!({}), None)).await.unwrap()
}

async fn change(service: &EntryService, n: u64, body: Value) -> Result<Value, CoreError> {
    value(service, request("memory/changeEntry", with_op(json!({"change":body}), n), Some(n))).await
}

fn refusal(result: Result<Value, CoreError>, expected: &str) -> Value {
    let CoreError::DomainError { domain, code, message, detail } = result.unwrap_err() else { panic!("not a domain error") };
    assert_eq!(&*domain, "memory");
    assert_eq!(code.as_deref(), Some(expected));
    if expected == "memoryRefused" {
        assert!(!message.unwrap().is_empty());
    }
    serde_json::to_value(detail).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn standing_memory_observes_the_opening_without_waiting_or_retrying() {
    let dir = tempfile::tempdir().unwrap();
    let enabled = Arc::new(AtomicBool::new(false));
    let gate = Arc::new(tokio::sync::Notify::new());
    let release = gate.clone();
    let (install, count, mut entered) = install_of(move |_, _| {
        let gate = gate.clone();
        Box::pin(async move {
            gate.notified().await;
            Err(MemoryError::Runtime("offline".into()))
        })
    });
    let service = service(dir.path(), PgRuntimeSource::Install(install), enabled.clone()).await;
    let add = json!({"type":"add","project":null,"text":"one"});
    assert_eq!(read(&service).await, json!({"enabled":false,"historyPaused":true,"state":"off","failure":null,"groups":[]}));
    refusal(change(&service, 1, add.clone()).await, "memoryOff");
    assert_eq!(count.load(Ordering::SeqCst), 0);
    enabled.store(true, Ordering::SeqCst);
    let mut starting = json!({"enabled":true,"historyPaused":true,"state":"starting","step":"MEMORY_RUNTIME_STARTING","failure":null,"groups":[]});
    assert_eq!(awaiting("first read", read(&service)).await, starting);
    awaiting("install", entered.recv()).await.unwrap();
    starting["step"] = json!("MEMORY_RUNTIME_INSTALLING");
    assert_eq!(awaiting("second read", read(&service)).await, starting);
    refusal(change(&service, 2, add.clone()).await, "memoryStarting");
    let done = Arc::new(tokio::sync::Notify::new());
    let ended = done.clone();
    service.stack.on_opening_end(Arc::new(move || ended.notify_one()));
    release.notify_one();
    awaiting("failed install", done.notified()).await;
    assert_eq!(
        read(&service).await,
        json!({"enabled":true,"historyPaused":true,"state":"failed","groups":[],
        "failure":{"code":"MEMORY_RUNTIME_FAILED","detail":"memory runtime did not become ready: postgres runtime: offline"}})
    );
    refusal(change(&service, 3, add).await, "memoryRefused");
    assert_eq!(count.load(Ordering::SeqCst), 1);
    service.stack.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "integration: needs a bundled Postgres runtime (MIXDOG_PG_RUNTIME)"]
async fn standing_memory_changes_use_the_public_directory_and_refresh_the_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let source = PgRuntimeSource::Dir(std::env::var_os("MIXDOG_PG_RUNTIME").unwrap().into());
    let service = service(dir.path(), source, Arc::new(AtomicBool::new(true))).await;
    let folder = dir.path().join("Coy");
    std::fs::create_dir_all(folder.join(".coy")).unwrap();
    std::fs::write(folder.join(".coy").join("project.id"), "known").unwrap();
    service.catalog.add(folder.to_str().unwrap(), &tokio_util::sync::CancellationToken::new(), None).await.unwrap();
    service.stack.module().ready().await.unwrap();
    let changes = Arc::new(AtomicUsize::new(0));
    let calls = changes.clone();
    service.stack.on_entries_changed(Arc::new(move || {
        calls.fetch_add(1, Ordering::SeqCst);
    }));
    let tool = service.stack.module();
    let reply = tool.memory(json!({"op":"add","agent_id":"helper","memory_caller":{"kind":"agent","agentId":"helper"},"summary":"private"})).await;
    assert!(reply.contains("core added"), "{reply}");
    assert_eq!(changes.load(Ordering::SeqCst), 0);
    let page = read(&service).await;
    let path = &page["groups"][1]["folder"];
    assert!(std::path::Path::new(path.as_str().unwrap()).ends_with("Coy"));
    assert_eq!(
        page,
        json!({"enabled":true,"historyPaused":true,"state":"ready","failure":null,"groups":[
        {"project":null,"entries":[],"revision":""},{"project":"known","name":"Coy","folder":path,"entries":[],"revision":""}]})
    );
    let add = json!({"type":"add","project":null,"text":"one"});
    let page = change(&service, 1, add.clone()).await.unwrap();
    assert_eq!(page, change(&service, 1, add.clone()).await.unwrap());
    assert_eq!(changes.load(Ordering::SeqCst), 1);
    let revision = &page["groups"][0]["revision"];
    assert!(!revision.as_str().unwrap().is_empty());
    refusal(change(&service, 2, add).await, "memoryExists");
    let edit = json!({"type":"edit","project":null,"id":1,"revision":revision,"text":"two"});
    let page = change(&service, 3, edit.clone()).await.unwrap();
    assert_eq!(page["groups"][0]["entries"], json!([{"id":1,"text":"two"}]));
    let reply = tool.memory(json!({"op":"add","summary":"three","element":"topic"})).await;
    assert!(reply.contains("core added"), "{reply}");
    assert_eq!(changes.load(Ordering::SeqCst), 3);
    refusal(change(&service, 4, edit).await, "memoryChanged");
    let page = read(&service).await;
    let rev = &page["groups"][0]["revision"];
    let updated = change(&service, 5, json!({"type":"edit","project":null,"id":2,"revision":rev,"text":"four"})).await.unwrap();
    assert_eq!(updated["groups"][0]["entries"][1], json!({"id":2,"text":"four","topic":"topic"}));
    let moved = change(&service, 6, json!({"type":"edit","project":null,"id":2,"revision":rev,"topic":"other","to":{"project":"unknown"}})).await.unwrap();
    let group = &moved["groups"][2];
    assert_eq!(group["project"], "unknown");
    assert_eq!(group["entries"], json!([{"id":1,"text":"four","topic":"other"}]));
    let deleted = change(&service, 7, json!({"type":"delete","project":"unknown","id":1,"revision":group["revision"]})).await.unwrap();
    assert_eq!(deleted["groups"].as_array().unwrap().len(), 2);
    refusal(change(&service, 8, json!({"type":"delete","project":null,"id":2,"revision":deleted["groups"][0]["revision"]})).await, "memoryChanged");
    let snapshot = crate::memory::core::snapshot::read(service.lane, dir.path()).await.unwrap();
    assert_eq!(crate::memory::core::snapshot::session_payload(&snapshot, None, "").user_lines, ["two"]);
    assert_eq!(changes.load(Ordering::SeqCst), 6);
    // The store shortens a long text for its key. That is no topic, neither after a change.
    for (n, text) in [(9, "가".repeat(600)), (10, "나".repeat(1000))] {
        let page = read(&service).await;
        let body = match page["groups"][0]["entries"].as_array().unwrap().len() {
            1 => json!({"type":"add","project":null,"text":text}),
            _ => json!({"type":"edit","project":null,"id":2,"revision":page["groups"][0]["revision"],"text":text}),
        };
        let page = change(&service, n, body).await.unwrap();
        assert_eq!(page["groups"][0]["entries"][1], json!({"id":2,"text":text}));
    }
    service.stack.stop().await.unwrap();
}

#[tokio::test]
async fn standing_memory_rejects_blank_long_and_sensitive_text_before_a_write() {
    let dir = tempfile::tempdir().unwrap();
    let stack = stack_over(dir.path(), PgRuntimeSource::Dir(dir.path().join("absent"))).await;
    let sensitive = stack.sensitive();
    sensitive.restore("conversation".into(), vec![], vec!["private-value".into()]);
    for (text, expected) in [(" \t".to_owned(), "memoryEmpty"), ("가".repeat(1001), "memoryTooLong"), ("keep private-value".to_owned(), "memoryRefused")] {
        let input = serde_json::from_value(json!({"type":"add","project":null,"text":text})).unwrap();
        let result = crate::memory::core::entries::change(&stack.db(), &sensitive, input).await;
        let detail = refusal(result.map(|()| Value::Null).map_err(crate::memory::entries::refusal), expected);
        if expected == "memoryTooLong" {
            assert_eq!(detail, json!({"type":"memoryTooLong","limit":1000}));
        }
    }
    assert_eq!(stack.readiness().await, crate::memory::boot::Readiness::NotRunning);
    stack.stop().await.unwrap();
}
