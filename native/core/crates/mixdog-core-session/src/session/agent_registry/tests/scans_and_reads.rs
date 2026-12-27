//! Scans and reads: tombstones in a scan, kept reads over the clock, and the tag facts a pass reads.

use super::*;

/// `tombstones.test.mjs` "scan decisions match the previous implementation": a tombstone
/// blocks a session created before the reap unless a row it admits proves a later turn; a
/// legacy tombstone, once its owner is resolved and it is consumed, blocks nothing.
#[tokio::test]
async fn a_tombstone_blocks_a_scan_of_its_reaped_session_only() {
    let (rig, checks) = tombstone_rig();
    let registry = rig.registry();
    registry.reload().await.unwrap();
    let initial = [true, false, true, false, true, true, false, false, false, true, true, false, false, false];
    assert_eq!(decisions(&registry, &checks), initial);

    registry.resolve_tombstone_owners().await;
    assert_eq!(decisions(&registry, &checks), initial, "the recovered owner keeps it blocked");
    let legacy = registry.tag_tombstone_for_tag("legacy", &Scope::default()).expect("legacy tombstone");
    assert_eq!(legacy.owner.parent_session_id, "lead-a", "recovered from its one session");
    registry.consume_tag_tombstone(&legacy);
    assert!(!decisions(&registry, &checks)[4]);
    assert!(rig.store.map("s-legacy").is_none(), "nothing is left on the session");

    // A turn stamped after the reap is new work again.
    let mut turned = checks.clone();
    turned[0].0.insert("turnStartedAt".into(), json!(at(NOW + 1000)));
    assert!(!decisions(&registry, &turned)[0]);
}

/// The header of an agent that a close cancelled is copied, tool list and prompt included, to lay the cancellation over it. A status
/// read copies those it lists and no others: after a run of ultracode was stopped every session's read made a copy for every agent
/// of the run, again and again (seconds of a processor for each).
#[tokio::test]
async fn a_status_read_copies_the_headers_it_lists_and_no_others() {
    let rig = Rig::new();
    let registry = rig.registry();
    let mut ids = Vec::new();
    for at_place in 0..12 {
        let (id, tag) = (format!("s-run-{at_place}"), format!("worker{at_place}"));
        let row = session(&id, &tag, &at(NOW - HOUR), json!({ "status": "running" }));
        rig.live.headers.lock().unwrap().insert(id.clone(), row);
        rig.store.write(&id, Some(worker_row(&id, &tag, json!({ "status": "running", "createdAt": at(NOW - HOUR) }))));
        ids.push(id);
    }
    registry.refresh_tags_from_index(&lead("lead-a")).await.unwrap();
    for id in &ids {
        registry.set_cancelled(id, true);
    }
    let copied = |scope: &str| {
        let before = rows::work::counts().headers_copied;
        let listed = registry.status_entries(&lead(scope));
        (listed.len(), rows::work::counts().headers_copied - before)
    };
    copied("lead-a");
    assert_eq!(copied("lead-b"), (0, 0), "another session lists none of them");
    let (listed, copies) = copied("lead-a");
    assert!(copies <= listed, "{copies} copies for {listed} rows");
}
