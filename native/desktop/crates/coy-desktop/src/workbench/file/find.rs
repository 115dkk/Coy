//! The fields at the top of a file: one to find and replace in it, and one to go to a line. The Kit's editor does the finding
//! and marks what is found; its own panel speaks no Korean, nor four other languages of Coy.

use std::ops::Range;
use std::time::Duration;

use gpui_kit::component::input::{EditorState, Enter, Escape, IndentInline, Input, InputEvent, InputState, OutdentInline, Replace, RopeExt};
use gpui_kit::component::{IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::place;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};
use crate::workbench::Spot;
use crate::workbench::side::band_button;

/// The editor goes through the whole text for every letter of the query. In one of more bytes than this it does so once the typing pauses.
const AT_ONCE: usize = 256 << 10;
const PAUSE: Duration = Duration::from_millis(200);

/// It is done with.
pub struct FindEvent;

pub struct FindBar {
    editor: Entity<EditorState>,
    query: Entity<InputState>,
    with: Entity<InputState>,
    replaces: bool,
    any_case: bool,
    whole_word: bool,
    /// The query is not looked for yet.
    later: Option<Task<()>>,
    _hears: [Subscription; 2],
}

impl EventEmitter<FindEvent> for FindBar {}

impl FindBar {
    pub fn new(editor: Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) -> FindBar {
        let (find, with) = (t(cx, "Find"), t(cx, "Replace with"));
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(find));
        let with = cx.new(|cx| InputState::new(window, cx).placeholder(with));
        let _hears = [
            cx.subscribe(&query, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    if this.editor.read(cx).text().len() <= AT_ONCE {
                        return this.look(cx);
                    }
                    this.later = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(PAUSE).await;
                        let _ = this.update(cx, |this, cx| this.look(cx));
                    }));
                }
            }),
            // The number of what is found changes with the text.
            cx.observe(&editor, |_, _, cx| cx.notify()),
        ];
        FindBar { editor, query, with, replaces: false, any_case: true, whole_word: false, later: None, _hears }
    }

    /// It is asked for, or asked for again: what is selected is what is looked for.
    pub fn begin(&mut self, replaces: bool, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.editor.read(cx);
        self.replaces = (self.replaces || replaces) && editor.is_editable();
        let selected = editor.selected_value();
        let word = !selected.is_empty() && selected.len() < 200 && !selected.contains('\n');
        self.query.update(cx, |query, cx| {
            if word {
                query.set_value(selected, window, cx);
            }
            query.select_all(window, cx);
            query.focus(window, cx);
        });
        self.look(cx);
    }

    /// The marks go, and the cursor stands at what was found last.
    pub fn end(&mut self, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            if let Some(found) = current(editor) {
                editor.set_selected_range(found, cx);
            }
            editor.close_search(cx);
        });
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        self.later = None;
        let query = self.query.read(cx).value();
        self.editor.update(cx, |editor, cx| {
            editor.set_search_whole_word(self.whole_word, cx);
            editor.set_search_query(query, self.any_case, cx);
        });
        self.reveal(cx);
        cx.notify();
    }

    /// Brings the found place into view, unless it is.
    fn reveal(&mut self, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            if let (Some(found), Some(height)) = (current(editor), editor.line_height()) {
                let line = editor.text().offset_to_point(found.start).row;
                if !editor.visible_row_range().is_some_and(|seen| seen.start < line && line + 1 < seen.end) {
                    place::center(editor, line, height, cx);
                }
            }
        });
    }

    fn step(&mut self, back: bool, cx: &mut Context<Self>) {
        if self.later.is_some() {
            // The first that is found is where it goes.
            return self.look(cx);
        }
        self.editor.update(cx, |editor, cx| if back { editor.previous_search_match(cx) } else { editor.next_search_match(cx) });
        self.reveal(cx);
        cx.notify();
    }

    fn replace(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.later.is_some() {
            self.look(cx);
        }
        let with = self.with.read(cx).value();
        self.editor.update(cx, |editor, cx| {
            if all {
                editor.replace_all_search_matches(&with, window, cx);
            } else {
                editor.replace_current_search_match(&with, window, cx);
            }
        });
        self.reveal(cx);
        cx.notify();
    }

    /// Tab goes from the one field to the other.
    fn change_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.replaces {
            let there = self.query.read(cx).focus_handle(cx).is_focused(window);
            if there { &self.with } else { &self.query }.update(cx, |field, cx| field.focus(window, cx));
        }
    }
}

fn current(editor: &EditorState) -> Option<Range<usize>> {
    let matcher = &editor.search_session().matcher;
    matcher.matched_ranges().get(matcher.current()?).cloned()
}

fn field(state: &Entity<InputState>, app: &AppTheme) -> Div {
    let input = Input::new(state).appearance(false).bordered(false).h(px(26.)).px(px(8.)).text_size(app.font_ui);
    div().flex_1().min_w_0().h(px(28.)).rounded(app.radius_md).bg(app.bg_base).border_1().border_color(app.border).child(input)
}

impl Render for FindBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let (editable, asked, found) = {
            let editor = self.editor.read(cx);
            let matcher = &editor.search_session().matcher;
            (editor.is_editable(), !editor.search_session().query.is_empty(), matcher.current().map(|at| (at + 1, matcher.len())))
        };
        let count = match found {
            Some((at, of)) => format!("{at}/{of}").into(),
            None if asked => t(cx, "No results"),
            None => SharedString::default(),
        };
        let any = found.is_some();
        let switch = |id, icon, label, on: bool| {
            let button = band_button(id, icon, t(cx, label), &app);
            button.when(on, |button| button.bg(app.pressed).text_color(app.text))
        };
        let step = |id, icon, label, back: bool| {
            let button = band_button(id, icon, t(cx, label), &app).when(!any, |button| button.opacity(0.5));
            button.on_click(cx.listener(move |this, _, _, cx| this.step(back, cx)))
        };
        let line = h_flex()
            .gap(px(2.))
            .child(field(&self.query, &app))
            .child(switch("case", IconName::CaseSensitive, "Match case", !self.any_case).on_click(cx.listener(|this, _, _, cx| {
                this.any_case = !this.any_case;
                this.look(cx);
            })))
            .child(switch("word", IconName::WholeWord, "Match whole words", self.whole_word).on_click(cx.listener(|this, _, _, cx| {
                this.whole_word = !this.whole_word;
                this.look(cx);
            })))
            .child(div().w(px(76.)).flex_none().px(px(4.)).truncate().text_center().text_size(app.font_meta).text_color(app.text_muted).child(count))
            .child(step("previous", IconName::ChevronUp, "Previous match", true))
            .child(step("next", IconName::ChevronDown, "Next match", false))
            .when(editable, |line| {
                line.child(switch("replaces", IconName::Replace, "Find and replace", self.replaces).on_click(cx.listener(|this, _, window, cx| {
                    this.replaces = !this.replaces;
                    if this.replaces { &this.with } else { &this.query }.update(cx, |field, cx| field.focus(window, cx));
                    cx.notify();
                })))
            })
            .child(band_button("done", IconName::Close, t(cx, "Close"), &app).on_click(cx.listener(|_, _, _, cx| cx.emit(FindEvent))));
        let replace = |id, label, all: bool| {
            widgets::button(id, t(cx, label), Look::Plain, any, &app)
                .when(any, |button| button.on_click(cx.listener(move |this, _, window, cx| this.replace(all, window, cx))))
        };
        let second = (self.replaces && editable).then(|| {
            h_flex().gap(px(4.)).child(field(&self.with, &app)).child(replace("replace", "Replace one", false)).child(replace(
                "replace-all",
                "Replace all",
                true,
            ))
        });
        // It has room of its own: over the text it would hide what is found in the first lines.
        v_flex()
            .w_full()
            .flex_none()
            .gap(px(4.))
            .px(px(18.))
            .pt(px(4.))
            .pb(px(6.))
            .text_size(app.font_ui)
            .text_color(app.text)
            .on_action(cx.listener(|this, enter: &Enter, window, cx| {
                let replaces = this.with.read(cx).focus_handle(cx).is_focused(window);
                if replaces { this.replace(enter.secondary, window, cx) } else { this.step(enter.shift, cx) }
            }))
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(FindEvent)))
            .on_action(cx.listener(|this, _: &IndentInline, window, cx| this.change_field(window, cx)))
            .on_action(cx.listener(|this, _: &OutdentInline, window, cx| this.change_field(window, cx)))
            .on_action(cx.listener(|this, _: &Replace, window, cx| this.begin(true, window, cx)))
            .child(line.max_w(px(560.)))
            .children(second.map(|second| second.max_w(px(560.))))
    }
}

/// The field for a line. It gives the place that was asked for, or nothing when it was put away.
pub struct GoTo {
    lines: usize,
    line: Entity<InputState>,
    _hears: Subscription,
}

impl EventEmitter<Option<Spot>> for GoTo {}

impl GoTo {
    pub fn new(lines: usize, window: &mut Window, cx: &mut Context<Self>) -> GoTo {
        let hint = t_with(cx, "Line 1 to {{last}}", &[("last", coy_i18n::Arg::Str(&lines.to_string()))]);
        let line = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        line.update(cx, |line, cx| line.focus(window, cx));
        // It goes when the person goes on elsewhere.
        let _hears = cx.subscribe(&line, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Blur) {
                cx.emit(None);
            }
        });
        GoTo { lines, line, _hears }
    }
}

/// `12`, `12:5` or `:12`.
fn spot(words: &str) -> Option<Spot> {
    let mut numbers = words.trim().trim_start_matches(':').splitn(2, [':', ',']).map(|number| number.trim().parse::<usize>());
    let line = numbers.next()?.ok()?;
    let column = numbers.next().and_then(Result::ok).unwrap_or(1);
    Some(Spot { file: None, line: line.max(1), column: column.max(1) })
}

impl Render for GoTo {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let go = |this: &mut Self, cx: &mut Context<Self>| {
            if let Some(at) = spot(&this.line.read(cx).value()) {
                cx.emit(Some(Spot { line: at.line.min(this.lines), ..at }));
            }
        };
        div()
            .occlude()
            .w(px(220.))
            .p(px(6.))
            .rounded(app.radius_lg)
            .bg(app.popup_bg)
            .border_1()
            .border_color(app.border)
            .shadow_md()
            .on_action(cx.listener(move |this, _: &Enter, _, cx| go(this, cx)))
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(None)))
            .child(field(&self.line, &app))
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn a_line_can_be_written_with_its_column() {
        let at = |words| spot(words).map(|at| (at.line, at.column));
        assert_eq!([at("12"), at(" 12:5 "), at(":12"), at("12:"), at("0")], [Some((12, 1)), Some((12, 5)), Some((12, 1)), Some((12, 1)), Some((1, 1))]);
        assert_eq!([at(""), at("abc"), at("-3")], [None; 3]);
    }
}
