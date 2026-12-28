use super::*;
use coy_phone_core::{GoalAct, GoalState};

async fn goal(core: &Core, app: &mut App, seq: u64, words: &str, status: &str, state: GoalState) {
    let value = json!({"id":"g", "objective":words, "status":status, "turnCount":2, "timeLimitMs":60000, "timeUsedMs":1500, "snapshotAt":3000});
    core.tell("a", seq, "thread/goal/updated", json!({"threadId":"a", "value":value}));
    app.until(status, |app| app.state.goal.as_ref().is_some_and(|g| g.state == state && g.words == words)).await;
    let g = app.state.goal.as_ref().unwrap();
    assert_eq!((g.limit_ms, g.turns, g.used_ms), (Some(60000), 2, 1500));
    assert_eq!(g.runs_since, (state == GoalState::Active).then_some(3000));
}

async fn control(core: &mut Core, action: &str, args: Value) {
    let call = core.asked("thread/goal/control").await;
    assert_eq!(call["params"]["action"], action);
    assert_eq!(call["params"]["args"], args);
    core.answer(&call, json!({"ok":true}));
}

#[tokio::test]
async fn a_goal_is_set_paused_changed_reached_and_put_away() {
    let (_net, phone, mut app, mut core) = reading().await;
    let set = |words: &'static str, minutes| {
        let phone = phone.clone();
        tokio::spawn(async move { phone.set_goal("a", words, minutes).await })
    };
    let act = |act| {
        let phone = phone.clone();
        tokio::spawn(async move { phone.control_goal("a", act).await })
    };
    let creating = set("First", Some(1));
    let call = core.asked("thread/goal/set").await;
    assert_eq!(call["params"]["goal"], json!({"action":"create", "objective":"First", "timeLimitMs":60000}));
    core.answer(&call, json!({"ok":true}));
    creating.await.unwrap().unwrap();
    goal(&core, &mut app, 2, "First", "active", GoalState::Active).await;
    let editing = set("Second", None);
    control(&mut core, "edit", json!({"objective":"Second", "time_limit_minutes":0})).await;
    editing.await.unwrap().unwrap();
    let pausing = act(GoalAct::Pause);
    control(&mut core, "pause", json!({})).await;
    pausing.await.unwrap().unwrap();
    goal(&core, &mut app, 3, "Second", "paused", GoalState::Paused).await;
    let changing = set("Third", Some(1));
    control(&mut core, "edit", json!({"objective":"Third", "time_limit_minutes":1})).await;
    control(&mut core, "resume", json!({})).await;
    changing.await.unwrap().unwrap();
    goal(&core, &mut app, 4, "Third", "active", GoalState::Active).await;
    goal(&core, &mut app, 5, "Third", "complete", GoalState::Reached).await;
    let putting = act(GoalAct::PutAway);
    control(&mut core, "dismiss", json!({})).await;
    putting.await.unwrap().unwrap();
    core.tell("a", 6, "thread/goal/cleared", json!({"threadId":"a"}));
    app.until("no goal", |a| a.state.goal.is_none()).await;
    let creating = set("Again", None);
    let call = core.asked("thread/goal/set").await;
    assert_eq!(call["params"]["goal"], json!({"action":"create", "objective":"Again"}));
    core.answer(&call, json!({"ok":false,"message":"Already set"}));
    assert!(matches!(creating.await.unwrap(), Err(PhoneError::Refused {message, ..}) if message == "Already set"));
}
