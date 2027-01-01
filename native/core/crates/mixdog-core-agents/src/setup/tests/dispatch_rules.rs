//! The setup tool's dispatcher: who may change settings, what a receipt says, which actions the
//! dispatcher itself serves (voice, the desktop-hosted features, `open`, `status`) and how it
//! answers an action nobody owns.

use std::sync::Mutex;

use serde_json::Value;
use serde_json::json;

use super::*;

/// An owner that accepts the actions the gate tests name and answers that it ran.
struct Accepts;

#[async_trait]
impl SetupActions for Accepts {
    fn actions(&self) -> &'static [&'static str] {
        &[
            "create_definition",
            "delete_definition",
            "set_agent_route",
            "run_automation",
            "set_automation_enabled",
            "delete_automation",
            "save_automation",
            "read_definition",
            "connect_connector",
            "read_harness_text",
            "save_harness_text",
            "set_when_stopped",
        ]
    }
    async fn run(&self, call: &SetupCall<'_>) -> Result<Value, PortError> {
        Ok(json!({ "ran": call.action }))
    }
}

fn as_caller(world: &World, who: &str) {
    *world.caller.lock().unwrap() = who.to_owned();
}

/// A dispatcher over a fresh config; `who` calls.
async fn gate(dir: &Path, world: &Arc<World>) -> SetupService {
    let (service, ..) = settings_service(dir, json!({ "agent": {}, "desktop": { "zoom": 1 } }), world, false).await;
    service.with_actions(Arc::new(Accepts))
}

#[tokio::test]
async fn a_room_member_a_background_run_and_an_unattended_run_cannot_change_settings() {
    let dir = tempfile::tempdir().unwrap();
    let world = Arc::new(World::default());
    let service = gate(dir.path(), &world).await;
    let change = json!({ "action": "set_ai_session_titles", "enabled": true });
    for (who, refusal) in [
        ("room", "A group-room member cannot change settings (setup set_ai_session_titles)"),
        ("headless", "A background run cannot change settings (setup set_ai_session_titles)"),
        // A human session that cannot be opened has no caller record: a background run.
        ("open_fails", "A background run cannot change settings (setup set_ai_session_titles)"),
        ("unattended", "An unattended run cannot change settings (setup set_ai_session_titles)"),
    ] {
        as_caller(&world, who);
        assert_eq!(settings_call(&service, &change).await.unwrap_err(), refusal, "{who}");
    }
    // Reading is open to all of them.
    as_caller(&world, "headless");
    let status = settings_call(&service, &json!({ "action": "status", "domain": "capabilities" })).await.unwrap();
    assert_eq!(status["domain"], "capabilities");
}

#[tokio::test]
async fn an_unattended_run_may_only_manage_automations_and_its_own_agents_route() {
    let dir = tempfile::tempdir().unwrap();
    let world = Arc::new(World::default());
    let service = gate(dir.path(), &world).await;
    as_caller(&world, "unattended");
    for args in [
        json!({ "action": "run_automation" }),
        json!({ "action": "save_automation" }),
        json!({ "action": "set_automation_enabled", "enabled": true }),
        json!({ "action": "delete_automation" }),
        json!({ "action": "set_agent_route", "agent": "helper" }),
    ] {
        assert!(settings_call(&service, &args).await.is_ok(), "{args}");
    }
    let other = settings_call(&service, &json!({ "action": "set_agent_route", "agent": "someone-else" })).await.unwrap_err();
    assert_eq!(other, "This thread manages only its own agent's settings (setup set_agent_route)");
}

#[tokio::test]
async fn an_agents_thread_changes_only_its_own_settings() {
    let dir = tempfile::tempdir().unwrap();
    let world = Arc::new(World::default());
    let service = gate(dir.path(), &world).await;
    as_caller(&world, "agent");
    let own = |agent: &str| json!({ "action": "set_agent_route", "agent": agent });
    assert!(settings_call(&service, &own("helper")).await.is_ok());
    assert!(settings_call(&service, &own("  helper ")).await.is_ok(), "the name is trimmed");
    assert_eq!(settings_call(&service, &own("writer")).await.unwrap_err(), "This thread manages only its own agent's settings (setup set_agent_route)");
    assert!(settings_call(&service, &json!({ "action": "set_agent_route" })).await.is_err(), "no name is not the agent's own");
    // A human's session is not bound to one agent.
    as_caller(&world, "human");
    assert!(settings_call(&service, &own("writer")).await.is_ok());
}

#[tokio::test]
async fn a_heartbeat_turn_only_pauses_a_routine_or_runs_one() {
    let dir = tempfile::tempdir().unwrap();
    let world = Arc::new(World::default());
    let service = gate(dir.path(), &world).await;
    as_caller(&world, "heartbeat");
    let refused = |action: &str| {
        format!("A heartbeat turn only pauses a routine or runs one again (setup {action} is refused); propose other changes with session action suggest")
    };
    let read_refused =
        |action: &str| format!("A heartbeat turn cannot read setup state (setup {action} is refused); inspect routines with session action bots");
    assert!(settings_call(&service, &json!({ "action": "run_automation" })).await.is_ok());
    assert!(settings_call(&service, &json!({ "action": "set_automation_enabled", "enabled": false })).await.is_ok());
    assert_eq!(settings_call(&service, &json!({ "action": "set_automation_enabled", "enabled": true })).await.unwrap_err(), refused("set_automation_enabled"));
    assert_eq!(settings_call(&service, &json!({ "action": "delete_automation" })).await.unwrap_err(), refused("delete_automation"));
    // Reading is refused with a read-specific message pointing to session bots.
    assert_eq!(settings_call(&service, &json!({ "action": "status" })).await.unwrap_err(), read_refused("status"));
}

#[tokio::test]
async fn an_agent_definition_changes_only_from_mixy_the_person_or_a_session_acting_as_her() {
    let dir = tempfile::tempdir().unwrap();
    let world = Arc::new(World::default());
    let service = gate(dir.path(), &world).await;
    let create = json!({ "action": "create_definition", "definitionKind": "agent", "definition": { "body": "b" } });
    let denied = "Only Mixy (the representative agent) can create, edit or delete agents (setup create_definition); ask the user to do it with Mixy or in the Agents settings";
    for (who, allowed) in [("human", true), ("mixy_acting", true), ("acting", false), ("agent", false)] {
        as_caller(&world, who);
        match settings_call(&service, &create).await {
            Ok(_) => assert!(allowed, "{who} was let through"),
            Err(error) => assert!(!allowed && error == denied, "{who}: {error}"),
        }
    }
    // The rule is about agents: a workflow definition is open to an agent's thread.
    as_caller(&world, "agent");
    let workflow = json!({ "action": "create_definition", "definitionKind": "workflow", "definition": { "body": "b" } });
    assert!(settings_call(&service, &workflow).await.is_ok());
    // A room member and a background run are told what they are, not what Mixy is.
    as_caller(&world, "room");
    assert_eq!(settings_call(&service, &create).await.unwrap_err(), "A group-room member cannot change settings (setup create_definition)");
}

#[tokio::test]
async fn a_harness_text_is_saved_only_from_mixy_or_the_persons_own_session_and_read_by_any() {
    let dir = tempfile::tempdir().unwrap();
    let world = Arc::new(World::default());
    let service = gate(dir.path(), &world).await;
    let save = json!({ "action": "save_harness_text", "harnessText": { "group": "role", "id": "lead", "body": "b", "expectedRevision": "r" } });
    let denied = "Only Mixy (the representative agent) or the user's own session can change harness instruction texts (setup save_harness_text); ask the user to do it with Mixy or in Settings → Instructions";
    for (who, refusal) in [
        ("human", None),
        ("mixy_acting", None),
        // Another bot's chat, and an agent's thread (a bot or a sub-agent).
        ("acting", Some(denied.to_owned())),
        ("agent", Some(denied.to_owned())),
        ("unattended", Some("An unattended run cannot change settings (setup save_harness_text)".to_owned())),
        ("room", Some("A group-room member cannot change settings (setup save_harness_text)".to_owned())),
        ("headless", Some("A background run cannot change settings (setup save_harness_text)".to_owned())),
        // The heartbeat of this world runs as an agent's thread: the editor rule refuses it before the heartbeat rule.
        ("heartbeat", Some(denied.to_owned())),
    ] {
        as_caller(&world, who);
        match (settings_call(&service, &save).await, refusal) {
            (Ok(saved), None) => assert_eq!(saved["ran"], "save_harness_text", "{who}"),
            (Err(error), Some(refusal)) => assert_eq!(error, refusal, "{who}"),
            (other, refusal) => panic!("{who}: {other:?}, expected {refusal:?}"),
        }
    }
    // Reading changes nothing: an agent's thread may read.
    as_caller(&world, "agent");
    let read = settings_call(&service, &json!({ "action": "read_harness_text", "harnessText": { "group": "role", "id": "lead" } })).await.unwrap();
    assert_eq!(read, json!({ "ran": "read_harness_text" }));
}

#[tokio::test]
async fn the_github_connector_is_refused_before_anything_else_whoever_asks() {
    let dir = tempfile::tempdir().unwrap();
    let world = Arc::new(World::default());
    let service = gate(dir.path(), &world).await;
    let message = "GitHub uses the signed-in GitHub CLI; no connector needed. Use gh in the shell.";
    for who in ["human", "headless"] {
        as_caller(&world, who);
        for name in ["github", " GitHub "] {
            assert_eq!(settings_call(&service, &json!({ "action": "connect_connector", "connector": name })).await.unwrap_err(), message);
        }
    }
    assert!(settings_call(&service, &json!({ "action": "connect_connector", "connector": "gmail" })).await.is_ok());
}

fn answered(approved: bool) -> mixdog_protocol::ApprovalResolution {
    mixdog_protocol::ApprovalResolution::Decided {
        decision: mixdog_protocol::ToolApprovalDecision {
            approved,
            reason: None,
            answers: None,
            reply: None,
            response: None,
            edited_args: None,
            remember: None,
            scope: None,
        },
        device: "phone".into(),
        connection_kind: mixdog_protocol::ConnectionKind::Phone,
        at: 1,
    }
}

/// `set_desktop_settings` with `patch` over the `stored` desktop settings, inside a turn whose gate answers `answer`;
/// also answers the requests that reached the gate.
async fn set_desktop(
    stored: Value,
    patch: Value,
    answer: mixdog_protocol::ApprovalResolution,
) -> (Result<Value, String>, Vec<mixdog_core_api::domain::approval::ApprovalAsk>) {
    use mixdog_tools::orch::service::{CallApprovals, with_call_approvals};

    let dir = tempfile::tempdir().unwrap();
    let world = Arc::new(World::default());
    as_caller(&world, "agent");
    let (service, ..) = settings_service(dir.path(), json!({ "agent": {}, "desktop": stored }), &world, false).await;
    let gate = Arc::new(mixdog_core_api::domain::mock::MockApprovalGate { script: Mutex::new([answer].into()), asks: Mutex::default() });
    let approvals = CallApprovals { auto_approved: false, gate: gate.clone(), call_id: mixdog_protocol::ToolCallId::from("call-1") };
    let args = json!({ "action": "set_desktop_settings", "desktop": patch });
    let result = with_call_approvals(approvals, settings_call(&service, &args)).await;
    let asks = std::mem::take(&mut *gate.asks.lock().unwrap());
    (result, asks)
}

#[tokio::test]
async fn sessions_are_deleted_or_deleted_sooner_only_after_the_user_approves_once() {
    // 13 is none of the choices, so nothing is deleted while it stands there.
    let cases = [
        (json!({}), 90),
        (json!({ "sessionAutoDeleteDays": 0 }), 30),
        (json!({ "sessionAutoDeleteDays": 90 }), 7),
        (json!({ "sessionAutoDeleteDays": 13 }), 30),
    ];
    for (stored, days) in cases {
        let patch = json!({ "keepAwake": true, "sessionAutoDeleteDays": days });
        let (result, asks) = set_desktop(stored, patch.clone(), answered(true)).await;
        assert_eq!(result.unwrap()["desktopHandled"], "set_desktop_settings", "{days}");
        assert_eq!(asks.len(), 1, "{days}");
        assert!(asks[0].reason.as_deref().unwrap().starts_with(&format!("A session is deleted for good {days} days after it was archived.")));
        assert_eq!(asks[0].payload["args"]["desktop"], patch);
        assert!(asks[0].remember.is_empty() && asks[0].payload["grantAction"].is_null(), "nothing is remembered");
    }
}

#[tokio::test]
async fn a_deletion_the_user_did_not_approve_keeps_the_whole_change_out() {
    use mixdog_protocol::ApprovalResolution;
    for (answer, why) in [
        (answered(false), "the user did not approve it"),
        (ApprovalResolution::Withdrawn { at: 1 }, "the user did not approve it"),
        (ApprovalResolution::TimedOut { at: 1 }, "the approval card timed out"),
        (ApprovalResolution::Unavailable { at: 1 }, "nobody is here to approve it"),
    ] {
        let (result, _) = set_desktop(json!({}), json!({ "keepAwake": true, "sessionAutoDeleteDays": 30 }), answer).await;
        let expected = format!("Nothing was changed: {why}. The user can choose when archived sessions are deleted in Settings → Storage.");
        assert_eq!(result.unwrap_err(), expected);
    }
}

#[tokio::test]
async fn a_deletion_asked_for_outside_a_turn_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let world = Arc::new(World::default());
    as_caller(&world, "human");
    let (service, ..) = settings_service(dir.path(), json!({ "agent": {} }), &world, false).await;
    let args = json!({ "action": "set_desktop_settings", "desktop": { "sessionAutoDeleteDays": 7 } });
    assert!(settings_call(&service, &args).await.unwrap_err().contains("nobody is here to approve it"));
}

#[tokio::test]
async fn keeping_sessions_longer_and_the_other_habits_ask_nobody() {
    let stored = json!({ "sessionAutoDeleteDays": 30 });
    for patch in
        [json!({ "sessionAutoDeleteDays": 0 }), json!({ "sessionAutoDeleteDays": 30 }), json!({ "sessionAutoDeleteDays": 90 }), json!({ "keepAwake": true })]
    {
        let (result, asks) = set_desktop(stored.clone(), patch.clone(), answered(false)).await;
        assert_eq!(result.unwrap()["echo"]["desktop"], patch);
        assert!(asks.is_empty(), "{patch}");
    }
}

#[tokio::test]
async fn the_pages_and_domains_match_the_tool_and_an_unattended_open_gives_directions() {
    let schema = mixdog_tools::orch::setup_input::input_schema();
    let props = &schema["properties"];
    assert_eq!(props["target"]["enum"], json!(OPEN_TARGETS.map(|(name, _)| name)));
    assert_eq!(props["domain"]["enum"], json!(status::STATUS_DOMAINS));
    let dir = tempfile::tempdir().unwrap();
    let service = gate(dir.path(), &Arc::new(World::default())).await;
    let answer = settings_call(&service, &json!({ "action": "open", "target": "profile" })).await.unwrap();
    assert_eq!(answer["opened"], false);
    assert!(answer.get("page").is_none());
    assert!(answer["note"].as_str().unwrap().ends_with("Settings → General"));
}

#[tokio::test]
async fn an_agent_writes_auto_modes_rules_and_the_command_lists_for_the_person_it_talks_with() {
    let dir = tempfile::tempdir().unwrap();
    let world = Arc::new(World::default());
    let service = gate(dir.path(), &world).await;
    let rules = json!({ "action": "set_auto_mode", "autoMode": { "rules": { "softDeny": ["남에게 보내는 일", "게시"] } } });
    let commands = json!({ "action": "set_command_rules", "commandRules": { "deny": [{ "command": "git push --force", "message": "Ask me." }] } });
    for who in ["human", "mixy_acting"] {
        as_caller(&world, who);
        let saved = settings_call(&service, &rules).await.unwrap();
        assert_eq!(saved["autoMode"]["rules"]["softDeny"], 2, "{who}");
        assert_eq!(saved["appliesTo"], "the next tool call of every conversation, this one included", "{who}");
        assert_eq!(settings_call(&service, &commands).await.unwrap()["commandRules"]["deny"], 1, "{who}");
    }
    let held = settings_call(&service, &json!({ "action": "read_rules" })).await.unwrap();
    assert_eq!((&held["autoMode"]["rules"]["softDeny"][1], &held["commandRules"]["deny"][0]["message"]), (&json!("게시"), &json!("Ask me.")));
    let joined = json!({ "action": "set_command_rules", "commandRules": { "allow": ["npm test", "npm ci && npm test"] } });
    let refused = settings_call(&service, &joined).await.unwrap_err();
    assert_eq!(refused, "commandRules.allow.1 takes the words of one command, without &&, |, ; or a redirection; nothing was saved");
    // Nobody has asked for it there.
    for who in ["acting", "agent", "unattended", "room", "headless", "heartbeat"] {
        as_caller(&world, who);
        for call in [&rules, &commands] {
            assert!(settings_call(&service, call).await.is_err(), "{who}");
        }
    }
}

/// Coy: who goes on when a safeguard has stopped an answer (ADR 0037) decides where a conversation is sent, so it goes by the same rule.
#[tokio::test]
async fn who_goes_on_for_a_stopped_answer_is_changed_only_for_the_person_who_asks_for_it() {
    let dir = tempfile::tempdir().unwrap();
    let world = Arc::new(World::default());
    let service = gate(dir.path(), &world).await;
    let call = json!({ "action": "set_when_stopped", "whenStopped": { "by": "nobody" } });
    for who in ["acting", "agent", "unattended", "room", "headless", "heartbeat"] {
        as_caller(&world, who);
        assert!(settings_call(&service, &call).await.is_err(), "{who}");
    }
    for who in ["human", "mixy_acting"] {
        as_caller(&world, who);
        assert_eq!(settings_call(&service, &call).await.unwrap()["ran"], "set_when_stopped", "{who}");
    }
    as_caller(&world, "agent");
    let refused = settings_call(&service, &call).await.unwrap_err();
    assert!(refused.contains("can change who goes on when a safeguard stops an answer"), "{refused}");
}

#[tokio::test]
async fn even_the_persons_conversation_cannot_switch_hooks_through_setup() {
    let dir = tempfile::tempdir().unwrap();
    let world = Arc::new(World::default());
    let service = gate(dir.path(), &world).await;
    as_caller(&world, "human");
    for args in
        [json!({"action":"set_desktop_settings","desktop":{"hooks":{"allOff":true}}}), json!({"action":"set_auto_mode","autoMode":{},"hooks":{"off":{}}})]
    {
        assert!(settings_call(&service, &args).await.unwrap_err().contains("Only a person can change hooks"));
    }
}
