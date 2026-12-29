//! Markdown in what the person writes (`coy_presentation::typed_marks`): the words have their form, and the signs around them are faint, and
//! only there while the cursor is beside them. In the message field a hidden sign is an inline token of the Kit without anything in it. The
//! text that is sent, copied or undone has every sign.

use std::ops::Range;

use coy_presentation::typed_marks::{MarkKind, typed_marks};
use gpui_kit::component::input::{InlineToken, InputContent, TextDecoration};
use gpui_kit::*;

use crate::fonts;
use crate::theme::AppTheme;

/// Each sign that is hidden in the field is an element of its own.
const MOST_HIDDEN: usize = 200;

/// How a text is shown. All ranges are those of the text itself.
#[derive(Default)]
pub struct Dressed {
    /// The signs that are not seen, in their order.
    hidden: Vec<Range<usize>>,
    styles: Vec<(Range<usize>, HighlightStyle)>,
}

/// `names`: what can be called in it. `selected`: the cursor or the selection; `None` where there is none.
pub fn dress(text: &str, names: Vec<Range<usize>>, selected: Option<&Range<usize>>, app: &AppTheme) -> Dressed {
    let ink = HighlightStyle { color: Some(app.accent_ink), ..HighlightStyle::default() };
    let faint = HighlightStyle { color: Some(app.text_muted.opacity(0.6)), ..HighlightStyle::default() };
    let mut dressed = Dressed { hidden: Vec::new(), styles: names.into_iter().map(|name| (name, ink)).collect() };
    let marks = typed_marks(text);
    let folds = marks.iter().filter(|mark| !mark.shows_signs(selected)).count() * 2 <= MOST_HIDDEN;
    for mark in marks {
        dressed.styles.push((mark.inside(), form(mark.kind, app)));
        let signs = [mark.open.clone(), mark.close.clone()].into_iter().filter(|sign| !sign.is_empty());
        if folds && !mark.shows_signs(selected) {
            dressed.hidden.extend(signs);
        } else {
            dressed.styles.extend(signs.map(|sign| (sign, faint)));
        }
    }
    dressed.hidden.sort_by_key(|sign| sign.start);
    dressed
}

impl Dressed {
    /// For the message field.
    pub fn decorations(&self) -> Vec<TextDecoration> {
        self.styles.iter().map(|(range, style)| TextDecoration::new(range.clone(), *style)).collect()
    }

    /// The text of the field with its hidden signs. One that the Kit does not take stays in sight.
    pub fn content(&self, text: SharedString) -> InputContent {
        self.hidden.iter().fold(InputContent::new(text.clone()), |content, sign| {
            let token = InlineToken::new("sign", text[sign.clone()].to_owned());
            content.clone().with_token(sign.clone(), token).unwrap_or(content)
        })
    }

    /// The text as it is read, for where nobody types.
    pub fn without_signs(&self, text: &str) -> String {
        let mut shown = String::with_capacity(text.len());
        let mut at = 0;
        for sign in &self.hidden {
            shown.push_str(&text[at..sign.start]);
            at = sign.end;
        }
        shown + &text[at..]
    }

    /// Where a range of the text stands in what is read.
    pub fn moved(&self, range: &Range<usize>) -> Range<usize> {
        let moved = |at: usize| at - self.hidden.iter().map(|sign| at.min(sign.end).saturating_sub(sign.start)).sum::<usize>();
        moved(range.start)..moved(range.end)
    }

    /// The styles of what is read.
    pub fn styles(&self) -> impl Iterator<Item = (Range<usize>, HighlightStyle)> + '_ {
        self.styles.iter().map(|(range, style)| (self.moved(range), *style)).filter(|(range, _)| !range.is_empty())
    }
}

/// What a hidden sign is drawn as.
pub fn hidden() -> Div {
    div()
}

fn form(kind: MarkKind, app: &AppTheme) -> HighlightStyle {
    let plain = HighlightStyle::default();
    match kind {
        MarkKind::Bold | MarkKind::Heading => HighlightStyle { font_weight: Some(fonts::TITLE), ..plain },
        MarkKind::Italic => HighlightStyle { font_style: Some(FontStyle::Italic), ..plain },
        MarkKind::Struck => HighlightStyle { strikethrough: Some(StrikethroughStyle { thickness: px(1.), ..Default::default() }), ..plain },
        // The surface that code has elsewhere is that of the field.
        MarkKind::Code | MarkKind::Block => HighlightStyle { color: Some(app.code_ink), background_color: Some(app.text.opacity(0.1)), ..plain },
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::HighlightStyle;

    use super::Dressed;

    #[test]
    fn what_is_read_has_no_signs_and_every_range_its_place() {
        let hidden = vec![4..6, 9..11, 11..12, 13..14];
        let dressed = Dressed { hidden, styles: vec![(6..9, HighlightStyle::default()), (4..6, HighlightStyle::default())] };
        let text = "이 **가**`b`c";
        assert_eq!(dressed.without_signs(text), "이 가bc");
        let read = dressed.without_signs(text);
        let at = |part: &str| text.find(part).map(|at| at..at + part.len()).unwrap();
        assert_eq!(&read[dressed.moved(&at("가"))], "가");
        assert_eq!(&read[dressed.moved(&at("**가**`b`"))], "가b");
        let styled: Vec<_> = dressed.styles().map(|(range, _)| (range.start, range.end)).collect();
        assert_eq!(styled, [(4, 7)], "a hidden sign has no style");
        assert_eq!(dressed.content(text.into()).tokens().len(), 4);
    }
}
