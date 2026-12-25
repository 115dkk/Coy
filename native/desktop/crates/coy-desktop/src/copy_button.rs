//! The copy button of a reply and of a code block: as large as the buttons around it, and for two seconds after a click it says
//! that the text is on the clipboard.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, IconName, Sizable, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::strings::t;
use crate::theme::AppTheme;

/// The side of the button, and what a line that holds one must leave for it.
pub const SIDE: Pixels = px(28.);

type Text = Rc<dyn Fn(&mut App) -> Option<String>>;

#[derive(IntoElement)]
pub struct CopyButton {
    id: ElementId,
    label: SharedString,
    text: Text,
    says_before: bool,
    says_nothing: bool,
}

/// Runs while the button says that it has copied.
#[derive(Default)]
struct Copied(Option<Task<()>>);

impl CopyButton {
    /// `label`: what it copies, for the tooltip and a screen reader. `text` is asked for on the click; without one nothing happens.
    pub fn new(id: impl Into<ElementId>, label: SharedString, text: impl Fn(&mut App) -> Option<String> + 'static) -> Self {
        Self { id: id.into(), label, text: Rc::new(text), says_before: false, says_nothing: false }
    }

    /// The confirmation stands before the button, for one at the right end of its line.
    pub fn says_before(mut self) -> Self {
        self.says_before = true;
        self
    }

    /// Only its picture and its tooltip change, for a place where a word would move what stands beside it.
    pub fn says_nothing(mut self) -> Self {
        self.says_nothing = true;
        self
    }
}

impl RenderOnce for CopyButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let state = window.use_keyed_state((self.id.clone(), "copied"), cx, |_, _| Copied::default());
        let copied = state.read(cx).0.is_some();
        let said = (copied && !self.says_nothing).then(|| div().flex_none().text_size(app.font_meta).text_color(app.text_muted).child(t(cx, "Copied")));
        let label = if copied { t(cx, "Copied") } else { self.label };
        let text = self.text;
        let button = Button::new(self.id)
            .ghost()
            // The Kit draws the icon of a button of this size at 16px.
            .with_size(px(16. / 0.75))
            .size(SIDE)
            .icon(Icon::new(if copied { IconName::Check } else { IconName::Copy }).text_color(if copied { app.success } else { app.text_muted }))
            .tooltip(label.clone())
            .accessibility_label(label)
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                let Some(text) = text(cx) else { return };
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                state.update(cx, |state, cx| {
                    state.0 = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(Duration::from_secs(2)).await;
                        let _ = this.update(cx, |state, cx| {
                            state.0 = None;
                            cx.notify();
                        });
                    }));
                    cx.notify();
                });
            });
        h_flex().flex_none().gap(px(4.)).map(|line| if self.says_before { line.children(said).child(button) } else { line.child(button).children(said) })
    }
}
