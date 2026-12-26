//! What the window does with the goal of a session: it hands each session's to its message field, and tells the core what the person wants of it.
//! A new task can begin with one in the place of a first message.

use mixdog_app_server_client::CallOptions;
use serde_json::{Value, json};

use super::*;
use crate::confirm::{Question, ask};
use crate::goal_strip::{GoalAct, GoalStrip};

/// A goal that a new task begins with, and how many minutes it may take.
pub(super) type FirstGoal = Option<u32>;

/// The longest title that is made from a goal, in characters.
const TITLE: usize = 60;

fn title_from(words: &str) -> String {
    let line = words.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= TITLE { line } else { line.chars().take(TITLE - 1).chain(['\u{2026}']).collect() }
}

impl Core {
    async fn goal_call(client: Arc<Client>, method: &str, params: Value) -> Result<(), ClientError> {
        let answer = client.call_raw(method, params, CallOptions::default()).await?;
        // The core refuses a second goal in an answer like any other.
        match answer["ok"] == false {
            true => Err(ClientError::ProtocolViolation(answer["message"].as_str().unwrap_or_default().to_owned())),
            false => Ok(()),
        }
    }

    /// Sets the goal of a session that has none, or whose last one was reached. The agent begins at once.
    async fn set_goal(client: Arc<Client>, thread: String, words: String, minutes: Option<u32>) -> Result<(), ClientError> {
        let mut goal = json!({ "action": "create", "objective": words });
        if let Some(minutes) = minutes {
            goal["timeLimitMs"] = json!(u64::from(minutes) * 60_000);
        }
        Self::goal_call(client, "thread/goal/set", json!({ "threadId": thread, "goal": goal })).await
    }

    /// Sets the goal that a new task begins with. The core makes a title from the first message, and there is none.
    pub(super) async fn begin_with_goal(client: Arc<Client>, thread: String, words: String, minutes: Option<u32>) -> Result<(), ClientError> {
        let title = title_from(&words);
        Self::set_goal(client.clone(), thread.clone(), words, minutes).await?;
        if let Err(error) = Self::rename(client, thread, title).await {
            log::warn!("the title of a task with a goal: {error}");
        }
        Ok(())
    }

    async fn goal_control(client: Arc<Client>, thread: String, action: &str, args: Value) -> Result<(), ClientError> {
        Self::goal_call(client, "thread/goal/control", json!({ "threadId": thread, "action": action, "args": args })).await
    }

    /// Changes a goal. One that does not go on then goes on: whoever gives it more time means that.
    async fn edit_goal(client: Arc<Client>, thread: String, words: String, minutes: Option<u32>, resume: bool) -> Result<(), ClientError> {
        let args = json!({ "objective": words, "time_limit_minutes": minutes.unwrap_or(0) });
        Self::goal_control(client.clone(), thread.clone(), "edit", args).await?;
        if resume { Self::goal_control(client, thread, "resume", json!({})).await } else { Ok(()) }
    }
}

impl Shell {
    pub(super) fn follow_goal(strip: &Entity<GoalStrip>, window: &Window, cx: &mut Context<Self>) -> Subscription {
        cx.subscribe_in(strip, window, |this, strip, act: &GoalAct, window, cx| {
            let Some(index) = this.tabs.iter().position(|tab| tab.composer.read(cx).goal() == strip) else { return };
            this.act_on_goal(index, act.clone(), window, cx);
        })
    }

    fn act_on_goal(&mut self, index: usize, act: GoalAct, window: &mut Window, cx: &mut Context<Self>) {
        let tab = &mut self.tabs[index];
        let composer = tab.composer.clone();
        let Some(thread) = tab.thread_id.clone() else {
            if let GoalAct::Set { words, minutes } = act {
                let picker = composer.read(cx).picker().clone();
                if !picker.read(cx).has_route() {
                    return picker.update(cx, |picker, cx| picker.open_models(true, window, cx));
                }
                composer.read(cx).goal().clone().update(cx, |strip, cx| strip.close(cx));
                // Where the task cannot begin, the words come back into the field.
                tab.goal = Some(minutes);
                self.send(index, Prompt { text: words, ..Prompt::default() }, window, cx);
            }
            return;
        };
        let held = self.core.as_ref().and_then(|core| core.model.goal(&thread)).map(|goal| goal.state);
        use coy_presentation::GoalState::{Active, Reached};
        composer.read(cx).goal().clone().update(cx, |strip, cx| strip.close(cx));
        match act {
            GoalAct::Set { words, minutes } => match held {
                None | Some(Reached) => self.change_session(|client| Core::set_goal(client, thread, words, minutes), cx),
                Some(state) => self.change_session(|client| Core::edit_goal(client, thread, words, minutes, state != Active), cx),
            },
            GoalAct::Pause => self.control_goal(thread, "pause", cx),
            GoalAct::Resume => self.control_goal(thread, "resume", cx),
            GoalAct::PutAway => self.control_goal(thread, "dismiss", cx),
            GoalAct::GoOn => {
                let text = t(cx, "Keep working towards the goal.").to_string();
                self.send(index, Prompt { text, ..Prompt::default() }, window, cx);
            }
            GoalAct::End => {
                let about = t(cx, "The agent stops, and the session has no goal any more. What was done so far stays.");
                let question = Question { title: t(cx, "End goal"), about, confirm: t(cx, "End goal"), look: ButtonVariant::Danger };
                let shell = cx.entity().downgrade();
                ask(question, window, cx, move |_, cx| {
                    let _ = shell.update(cx, |shell, cx| shell.control_goal(thread, "stop", cx));
                });
            }
        }
        composer.update(cx, |composer, cx| composer.focus(window, cx));
    }

    fn control_goal(&mut self, thread: String, action: &'static str, cx: &mut Context<Self>) {
        self.change_session(|client| Core::goal_control(client, thread, action, json!({})), cx);
    }

    /// Hands every message field the goal of its session.
    pub(super) fn sync_goals(&self, cx: &mut Context<Self>) {
        let model = self.core.as_ref().map(|core| core.model.clone());
        let lanes = model.as_ref().map(|model| model.lanes()).unwrap_or_default();
        let ready = self.state.status == LinkStatus::Ready;
        for tab in &self.tabs {
            let goal = tab.thread_id.as_ref().zip(model.as_ref()).and_then(|(thread, model)| model.goal(thread));
            let working = tab.thread_id.as_ref().is_some_and(|thread| {
                let lane = lanes.iter().find(|lane| lane.thread_id == *thread);
                lane.is_some_and(|lane| lane.working) || model.as_ref().is_some_and(|model| model.activity(thread).is_some())
            });
            let steps = tab.thread_id.as_ref().zip(model.as_ref()).and_then(|(thread, model)| model.steps(thread));
            let (strip, line) = (tab.composer.read(cx).goal().clone(), tab.composer.read(cx).steps().clone());
            strip.update(cx, |strip, cx| strip.set(goal, steps.as_ref().map(|steps| steps.pace), !working, ready && tab.first.is_none(), cx));
            line.update(cx, |line, cx| line.set(steps, cx));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{TITLE, title_from};

    #[test]
    fn a_long_goal_makes_a_short_title() {
        assert_eq!(title_from("  모든 테스트가\n통과한다 "), "모든 테스트가 통과한다");
        let title = title_from(&"낱말 ".repeat(40));
        assert!(title.chars().count() == TITLE && title.ends_with('\u{2026}'));
    }
}
