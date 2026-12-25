//! The end of a goal in the conversation: the call by which the agent says that it is reached, or that it cannot go on. The line over the field
//! says the same only until the next message.

use coy_presentation::ToolCard;
use gpui_kit::component::{Icon, IconName, h_flex};
use gpui_kit::*;

use super::between_rules;
use crate::rows::{self, ToolState};
use crate::strings::t;
use crate::theme::AppTheme;

/// Whether the card says that a goal was reached (`true`) or given up; `None` for any other card, and for a call that the core refused.
pub(super) fn ended(card: &ToolCard) -> Option<bool> {
    let mut words = card.label_text.split(' ');
    let (verb, noun) = (words.next()?, words.next_back()?);
    if noun != "goal" || card.label_text.contains(',') || card.pending || rows::tool_state(card) == ToolState::Failed {
        return None;
    }
    match verb {
        "Completed" => Some(true),
        "Blocked" => Some(false),
        _ => None,
    }
}

pub(super) fn line(is_reached: bool, app: &AppTheme, cx: &App) -> Div {
    let icon = if is_reached { Icon::new(gpui_kit::assets::IconName::Goal) } else { Icon::new(IconName::TriangleAlert) };
    let icon = icon.size(px(16.)).flex_none().text_color(if is_reached { app.success } else { app.warning });
    let words = t(cx, if is_reached { "The goal is reached" } else { "The goal was given up" });
    between_rules(h_flex().min_w_0().gap(px(8.)).child(icon).child(div().text_color(app.text).child(words)), app)
}

#[cfg(test)]
mod tests {
    use coy_presentation::{Row, ToolCard};
    use serde_json::{Value, json};

    use super::ended;

    fn card(name: &str, input: Value, result: &str, failed: bool) -> ToolCard {
        let status = if failed { "failed" } else { "completed" };
        let run = json!({ "result": result, "isError": failed, "startedAt": 1, "completedAt": 2 });
        let item = json!({ "type": "toolCall", "id": "c", "name": name, "input": input, "run": run, "meta": { "status": status } });
        let Some(Row::ToolCall { card, .. }) = Row::read(&item) else { panic!("no card: {item}") };
        *card
    }

    #[test]
    fn the_agents_last_word_on_a_goal_is_known_however_it_was_called() {
        let done = r#"{"goal":{"id":"g","status":"complete"}}"#;
        assert_eq!(ended(&card("goal", json!({ "action": "complete" }), done, false)), Some(true));
        assert_eq!(ended(&card("call_tool", json!({ "name": "goal", "arguments": { "action": "block", "blocker": "No key" } }), done, false)), Some(false));
        assert_eq!(ended(&card("goal", json!({ "action": "status" }), done, false)), None);
        assert_eq!(ended(&card("shell", json!({ "command": "echo goal" }), "goal", false)), None);
        assert_eq!(ended(&card("goal", json!({ "action": "complete" }), "The Goal objective changed since this turn began", true)), None);
    }
}
