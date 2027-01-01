//! How wide the text of a conversation runs (upstream's `conversation-width-preference.ts`), and its row on the Appearance page.

use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde::{Deserialize, Serialize};

use crate::prefs::Prefs;
use crate::strings::t;
use crate::theme::AppTheme;
use crate::transcript::TEXT_INSET;
use crate::widgets::{self, Look};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConversationWidth {
    #[default]
    Default,
    Wide,
    /// As wide as the pane.
    Full,
}

const ALL: [(ConversationWidth, &str); 3] =
    [(ConversationWidth::Default, "Default"), (ConversationWidth::Wide, "Wide"), (ConversationWidth::Full, "Full width")];

impl ConversationWidth {
    pub fn is_plain(&self) -> bool {
        *self == Self::default()
    }

    /// The widest that the column gets: its text and the insets on each side (12-transcript.css `--pane-column`).
    fn column(self) -> Pixels {
        let text = match self {
            Self::Default => 768.,
            Self::Wide => 1120.,
            // More than any pane has.
            Self::Full => 100_000.,
        };
        px(text + 2. * TEXT_INSET)
    }
}

/// The widest that the column of a conversation gets now.
pub fn column(cx: &App) -> Pixels {
    Prefs::get(cx).conversation_width.column()
}

/// The row on the Appearance page.
pub fn setting(app: &AppTheme, cx: &App) -> AnyElement {
    let held = Prefs::get(cx).conversation_width;
    let buttons = ALL.iter().enumerate().map(|(at, (width, label))| {
        let (on, width) = (*width == held, *width);
        let look = if on { Look::Primary } else { Look::Plain };
        widgets::button(("conversation-width", at), t(cx, label), look, true, app).when(!on, |button| {
            button.on_click(move |_, _, cx| {
                Prefs::update(cx, |prefs| prefs.conversation_width = width);
                cx.refresh_windows();
            })
        })
    });
    widgets::setting(t(cx, "Conversation width"), None, h_flex().flex_none().gap(px(6.)).children(buttons), false, app)
}

#[cfg(test)]
mod tests {
    use gpui_kit::px;

    use super::ConversationWidth::{Default, Full, Wide};

    #[test]
    fn each_choice_is_wider_than_the_one_before_it() {
        assert_eq!(Default.column(), px(848.));
        assert!(Default.column() < Wide.column() && Wide.column() < Full.column());
    }
}
