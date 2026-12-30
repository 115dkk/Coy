use super::*;
use coy_phone_core::presentation::computer_update::{Act, ComputerUpdate, Stand, Trouble, WaitsFor};

async fn subscribed() -> (Arc<MockNetwork>, Arc<Connection>, App, Core) {
    let (net, phone, mut app) = phone();
    let mut core = Core::greet(&net).await;
    let subscribe = core.asked("app/subscribe").await;
    core.answer(&subscribe, json!({ "subscription": subscription("snapshot", 1) }));
    core.serve(app.until("the list", |app| !app.sessions.is_empty())).await;
    (net, Arc::new(phone), app, core)
}

fn report(app: &App) -> Option<&ComputerUpdate> {
    let Some(LinkState::Online(core)) = &app.link else { return None };
    core.computer_update.as_ref()
}

fn section(revision: u64, value: Value) -> Value {
    json!({ "section": "update", "revision": revision, "value": value })
}

#[tokio::test]
async fn the_desktop_reports_its_own_counts_and_progress_without_ending_a_file_search() {
    let (_net, phone, mut app, mut core) = subscribed().await;
    app.until("online", |app| matches!(&app.link, Some(LinkState::Online(info)) if info.computer_update.is_none())).await;
    let offer = section(1, json!({ "running": "1.0.0", "version": "1.1.0", "stand": "offered" }));
    core.tell("app", 1, "app/snapshot", json!({ "sections": [offer] }));
    app.until("an offer", |app| report(app).is_some()).await;
    let offered = report(&app).unwrap();
    assert_eq!(offered.stand, Stand::Offered);
    assert_eq!(offered.acts(), [Act::Update, Act::Check]);
    assert_eq!((offered.running.as_str(), offered.version.as_deref()), ("1.0.0", Some("1.1.0")));

    let search = files(&phone, Place::Folder(Some("/docs".into())), "file");
    let id = core.start_search("/docs").await;
    core.query(&id, "file").await;
    let progress = json!({ "running": "1.0.0", "stand": "downloading", "percent": 37, "checkedAt": 1234, "trouble": "noRoom" });
    core.tell("app", 2, "update/status/updated", section(2, progress));
    app.until("a download", |app| report(app).is_some_and(|it| it.percent == Some(37))).await;
    let downloading = report(&app).unwrap();
    assert_eq!((downloading.stand, downloading.checked_at, downloading.trouble), (Stand::Downloading, Some(1234), Some(Trouble::NoRoom)));
    core.found(&id, 1, "file", json!([{ "path": "file.txt" }]));
    assert_eq!(soon("the file", search).await.unwrap().unwrap(), ["file.txt"]);

    let ready = json!({ "stand": "ready", "restarts": true, "waitsFor": "answer", "tasks": 7, "commands": 3 });
    core.tell("app", 3, "update/status/updated", section(3, ready));
    app.until("a restart", |app| report(app).is_some_and(|it| it.restarts)).await;
    let waiting = report(&app).unwrap();
    assert_eq!((waiting.waits_for, waiting.tasks, waiting.commands), (Some(WaitsFor::Answer), 7, 3));
    assert_eq!(waiting.acts(), [Act::Stop, Act::RestartNow]);
    assert_eq!(phone.link(), app.link.clone().unwrap());
}

#[tokio::test]
async fn a_desktop_report_goes_away_when_cleared_removed_or_missing_in_a_snapshot() {
    let (_net, phone, mut app, core) = subscribed().await;
    let method = "update/status/updated";
    core.tell("app", 1, "app/snapshot", json!({ "sections": [] }));
    for (seq, how, gone) in [
        (3, method, section(3, Value::Null)),
        (5, method, section(5, json!({}))),
        (7, method, json!({ "section": "update", "revision": 7, "removed": true })),
        (9, "app/snapshot", json!({ "sections": [] })),
    ] {
        core.tell("app", seq - 1, method, section(seq - 1, json!({ "running": "1.0.0", "stand": "newest" })));
        app.until("the report", |app| report(app).is_some()).await;
        core.tell("app", seq, how, gone);
        app.until("no desktop", |app| matches!(&app.link, Some(LinkState::Online(info)) if info.computer_update.is_none())).await;
        assert_eq!(phone.link(), app.link.clone().unwrap());
    }
}
