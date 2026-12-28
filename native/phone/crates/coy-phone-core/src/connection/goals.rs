//! Goals follow the conversation's feed. An answer to a call is not a new state.

use coy_presentation::GoalState;
use mixdog_app_server_client::{CallOptions, ProtocolClient};
use serde_json::{Value, json};

use super::Connection;
use crate::PhoneError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoalAct {
    Pause,
    Resume,
    End,
    PutAway,
}

impl Connection {
    /// A reached goal makes room for a new one. Editing a paused goal starts it again.
    pub async fn set_goal(&self, session: &str, words: &str, minutes: Option<u32>) -> Result<(), PhoneError> {
        match self.inner.model.goal(session).map(|goal| goal.state) {
            None | Some(GoalState::Reached) => {
                let mut goal = json!({ "action": "create", "objective": words });
                if let Some(minutes) = minutes {
                    goal["timeLimitMs"] = json!(u64::from(minutes) * 60_000);
                }
                self.goal_call("thread/goal/set", json!({ "threadId": session, "goal": goal })).await
            }
            Some(state) => {
                let args = json!({ "objective": words, "time_limit_minutes": minutes.unwrap_or(0) });
                self.goal_control(session, "edit", args).await?;
                if state != GoalState::Active {
                    self.goal_control(session, "resume", json!({})).await?;
                }
                Ok(())
            }
        }
    }

    /// Where the agent waits for a message, a message is what goes on with it: the app sends one, in the person's language.
    pub async fn control_goal(&self, session: &str, act: GoalAct) -> Result<(), PhoneError> {
        let action = match act {
            GoalAct::Pause => "pause",
            GoalAct::Resume => "resume",
            GoalAct::End => "stop",
            GoalAct::PutAway => "dismiss",
        };
        self.goal_control(session, action, json!({})).await
    }

    async fn goal_control(&self, session: &str, action: &str, args: Value) -> Result<(), PhoneError> {
        self.goal_call("thread/goal/control", json!({ "threadId": session, "action": action, "args": args })).await
    }

    async fn goal_call(&self, method: &str, params: Value) -> Result<(), PhoneError> {
        let client = self.inner.client().await?;
        let answer = client.call_raw(method, params, CallOptions::default()).await?;
        // A refusal can come in an ordinary answer.
        if answer["ok"] == false {
            let message = answer["message"].as_str().unwrap_or_default().to_owned();
            return Err(PhoneError::Refused { code: None, message });
        }
        Ok(())
    }
}
