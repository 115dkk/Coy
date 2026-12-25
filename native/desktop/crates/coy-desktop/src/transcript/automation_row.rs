//! A run of an automation in the conversation that has its runs. The core puts a paragraph of its own before what the person wrote, for the
//! model alone, and has the agent answer with one word when there is nothing to tell.

use gpui_kit::component::{Icon, h_flex};
use gpui_kit::*;
use mixdog_protocol::UserRowDetails;

use crate::attachments;
use crate::strings::t;
use crate::theme::AppTheme;

/// The whole answer of a run that has nothing to tell (`bots/routine.rs`).
const QUIET: &str = "ROUTINE_QUIET";
/// So begins the core's paragraph, which ends with an empty line.
const HEADER: &str = "[Routine trigger]";

/// The words of a message as the conversation shows them.
pub(super) fn words(text: &str, details: &UserRowDetails) -> String {
    let text = if details.attachments.is_empty() { text.to_owned() } else { attachments::shown(text) };
    if details.routine_trigger.is_none() || !text.starts_with(HEADER) {
        return text;
    }
    text.split_once("\n\n").map(|(_, words)| words.trim_start().to_owned()).unwrap_or_default()
}

pub(super) fn says_nothing(reply: &str) -> bool {
    reply.trim() == QUIET
}

/// What stands in the place of such an answer.
pub(super) fn nothing(app: &AppTheme, cx: &App) -> Div {
    div().text_size(app.font_ui).line_height(app.line_ui).text_color(app.text_muted).child(t(cx, "Nothing new to tell."))
}

/// Over the words of a run: that the person did not send them just then.
pub(super) fn sender(app: &AppTheme, cx: &App) -> Div {
    let icon = Icon::new(gpui_kit::assets::IconName::CalendarClock).size(px(13.)).flex_none().text_color(app.icon_muted);
    let line = h_flex().w_full().justify_end().gap(px(6.)).pb(px(6.)).text_size(app.font_meta).text_color(app.text_muted);
    line.child(icon).child(t(cx, "Sent by the automation"))
}

#[cfg(test)]
mod tests {
    use mixdog_protocol::UserRowDetails;
    use serde_json::json;

    use super::{says_nothing, words};

    #[test]
    fn a_run_shows_what_the_person_wrote_alone() {
        let details = |value| serde_json::from_value::<UserRowDetails>(value).unwrap();
        let of_run = details(json!({ "routineTrigger": { "kind": "schedule", "name": "Issues" } }));
        let sent = "[Routine trigger] Your schedule \"Issues\" fired. Local time: 2026-12-25 16:21.\n\nLook at the issues.\n\nSay which matter.";
        assert_eq!(words(sent, &of_run), "Look at the issues.\n\nSay which matter.");
        assert_eq!(words("As it is", &of_run), "As it is");
        assert_eq!(words(sent, &UserRowDetails::default()), sent, "somebody may write such a line");
        assert!(says_nothing(" ROUTINE_QUIET\n") && !says_nothing("ROUTINE_QUIET."));
    }
}
