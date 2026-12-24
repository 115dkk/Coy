//! The list of a `<select>`. It opens at the field and stays inside the tab, as wide as the field at least: under it, or over it where there is
//! no room below.
//!
//! **The page keeps the keys while the list is open**, and what is pressed goes to the list before it would go to the page. If the page lost
//! them, the engine would take the list back, and an answer after that counts for nothing.
//!
//! One option is chosen by a press, and the list is gone with it. Where several may be chosen a press puts a mark or takes it away, and what is
//! marked counts when the list is left: there is no button that would say so, and a mark that is seen is a mark that was made. Escape alone
//! leaves everything as it was.

use std::time::{Duration, Instant};

use coy_page_link::{Choice, Row, ToEngine};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Icon, IconName, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::{PageDocument, one_line, says};
use crate::fonts::{self, Fonts};
use crate::theme::AppTheme;

/// The height of a row, and what is around all of them.
const ROW: f32 = 28.;
const AROUND: f32 = 5.;
/// How much of a list is seen at the most.
const SEEN: f32 = 12.5;
/// How wide a list becomes for its words. A label may be a whole sentence, and a list that is as wide as the page stands at no field.
const WIDEST: f32 = 400.;
/// The room that is left free beside the list, and between it and its field.
const FREE: f32 = 6.;
const GAP: f32 = 2.;
/// What a row has besides its words: the room at its ends, the mark and the way from there to the words.
const BESIDE: f32 = 8. + 14. + 6. + 12.;
/// How far an option stands in below the heading of its group.
const IN: f32 = 10.;
/// How long letters that follow one another are one word.
const WORD: Duration = Duration::from_secs(1);

pub(super) struct List {
    choice: Choice,
    /// The row that the keys or the pointer are at.
    at: Option<usize>,
    /// Something was marked or unmarked.
    changed: bool,
    /// What was typed to find an option, and when.
    typed: String,
    since: Option<Instant>,
    /// How wide the list has to be for its longest row.
    widest: f32,
    scroll: UniformListScrollHandle,
}

fn can(row: &Row) -> bool {
    !row.heading && !row.disabled
}

/// The option that is `by` options from there, or the last one before there are no more. What cannot be chosen is passed over.
fn step(rows: &[Row], from: Option<usize>, by: isize) -> Option<usize> {
    let able = |at: &usize| can(&rows[*at]);
    let way: Box<dyn Iterator<Item = usize>> = if by > 0 {
        Box::new((from.map_or(0, |from| from + 1)..rows.len()).filter(able))
    } else {
        Box::new((0..from.unwrap_or(rows.len())).rev().filter(able))
    };
    way.take(by.unsigned_abs()).last()
}

/// The next option that begins with what was typed. A letter by itself, once or again and again, goes from one to the one after it.
fn find(rows: &[Row], from: Option<usize>, typed: &str) -> Option<usize> {
    let typed = typed.to_lowercase();
    let first = typed.chars().next()?;
    let same = typed.chars().all(|letter| letter == first);
    let search = |word: &str, start: usize| {
        let begins = |at: &usize| can(&rows[*at]) && rows[*at].label.trim_start().to_lowercase().starts_with(word);
        (start..rows.len()).chain(0..start.min(rows.len())).find(begins)
    };
    let here = from.unwrap_or(0);
    let after = from.map_or(0, |from| from + 1);
    let whole = if typed.chars().count() == 1 { None } else { search(&typed, here) };
    whole.or_else(|| same.then(|| search(&first.to_string(), after)).flatten())
}

/// Where the list stands, from the page's corner on, for a field there, a page of that size, that many rows and rows that wide.
fn place(field: Bounds<f32>, page: gpui_kit::Size<f32>, rows: usize, widest: f32) -> Bounds<f32> {
    let (top, bottom) = (field.top().clamp(0., page.height), field.bottom().clamp(0., page.height));
    let (above, below) = ((top - GAP - FREE).max(0.), (page.height - bottom - GAP - FREE).max(0.));
    let wanted = (rows as f32).min(SEEN) * ROW + 2. * AROUND;
    let least = 3.5 * ROW + 2. * AROUND;
    let under = below >= wanted || below >= above;
    let mut height = wanted.min(if under { below } else { above });
    let mut from = if under { bottom + GAP } else { top - GAP - height };
    // Neither side has room for a list, so it lies over its field.
    if height < wanted.min(least) {
        height = wanted.min((page.height - 2. * FREE).max(0.));
        from = from.min(page.height - FREE - height).max(FREE);
    }
    // A field that is as wide as the page has a list as wide.
    let free = FREE.min((page.width - field.size.width).max(0.) / 2.);
    let width = widest.min(WIDEST).max(field.size.width).min((page.width - 2. * free).max(0.));
    let left = field.left().min(page.width - free - width).max(free);
    Bounds::new(point(left, from), size(width, height))
}

/// How wide the longest row is. Of ten thousand labels only those are measured that have the most letters, a letter that is not Latin for two.
fn widest(rows: &[Row], window: &Window, cx: &App) -> f32 {
    let app = AppTheme::global(cx);
    let letters = |row: &Row| row.label.chars().map(|letter| 1 + u32::from(!letter.is_ascii())).sum::<u32>();
    let mut longest: Vec<_> = rows.iter().map(|row| (letters(row), row)).collect();
    longest.sort_by_key(|(letters, _)| std::cmp::Reverse(*letters));
    let width = |row: &Row| {
        let text = SharedString::from(row.label.clone());
        let font = Fonts::global(cx).interface_font(if row.heading { fonts::LABEL } else { fonts::BODY });
        let run = TextRun { len: text.len(), font, color: app.text, background_color: None, underline: None, strikethrough: None };
        let line = window.text_system().shape_line(text, app.font_ui, &[run], None);
        line.width().as_f32() + if row.within { IN } else { 0. }
    };
    let text = longest.into_iter().take(8).map(|(_, row)| width(row)).fold(0., f32::max);
    (text + BESIDE + 2. * AROUND).ceil()
}

impl PageDocument {
    pub(super) fn open_list(&mut self, mut choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_open(window, cx);
        // The page wrote the words, and a row is one line.
        for row in &mut choice.rows {
            row.label = row.label.replace(char::is_control, " ");
        }
        if !self.is_theirs(window) || !choice.rows.iter().any(|row| !row.heading) {
            return self.say(ToEngine::Leave { id: choice.id });
        }
        let at = choice.rows.iter().position(|row| row.chosen);
        let scroll = UniformListScrollHandle::new();
        if let Some(at) = at {
            scroll.scroll_to_item(at, ScrollStrategy::Center);
        }
        let widest = widest(&choice.rows, window, cx);
        self.list = Some(List { choice, at, changed: false, typed: String::new(), since: None, widest, scroll });
        cx.notify();
    }

    /// The person goes elsewhere. Nothing changes but what was marked.
    pub(super) fn leave_list(&mut self, cx: &mut Context<Self>) {
        let Some(list) = self.close_list(None, cx) else { return };
        let id = list.choice.id;
        self.say(if list.changed { ToEngine::Choose { id, options: chosen(&list.choice.rows) } } else { ToEngine::Leave { id } });
    }

    /// Takes the list away, if it is this one.
    pub(super) fn close_list(&mut self, id: Option<u64>, cx: &mut Context<Self>) -> Option<List> {
        let list = self.list.take_if(|list| id.is_none_or(|id| list.choice.id == id))?;
        // What is still being composed was for the list.
        self.composing = None;
        cx.notify();
        Some(list)
    }

    fn take_row(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(list) = &mut self.list else { return };
        let Some(row) = list.choice.rows.get_mut(at).filter(|row| can(row)) else { return };
        self.hand.acts();
        if list.choice.multiple {
            row.chosen = !row.chosen;
            (list.at, list.changed) = (Some(at), true);
            return cx.notify();
        }
        let option = number(&list.choice.rows, at);
        if let Some(list) = self.close_list(None, cx) {
            self.say(ToEngine::Choose { id: list.choice.id, options: vec![option] });
        }
    }

    fn mark_row(&mut self, at: Option<usize>, cx: &mut Context<Self>) {
        if let Some(list) = &mut self.list
            && let Some(at) = at
        {
            list.at = Some(at);
            list.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    /// A key while the list is open. The page hears of none of them.
    pub(super) fn list_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(list) = &self.list else { return };
        let at = list.at;
        let step = |from, by| step(&list.choice.rows, from, by);
        let Keystroke { key, key_char, modifiers, .. } = &event.keystroke;
        let seen = list.scroll.0.borrow().base_handle.bounds().size.height.as_f32() / ROW;
        let page = (seen as isize - 1).max(1);
        let to = match key.as_str() {
            "escape" => {
                if let Some(list) = self.close_list(None, cx) {
                    self.say(ToEngine::Leave { id: list.choice.id });
                }
                return;
            }
            "tab" => return self.leave_list(cx),
            "up" | "down" if modifiers.alt => return self.leave_list(cx),
            // Within a word a space is one of its letters.
            "space" if list.is_typed(Instant::now()) => return self.type_in_list(" ", false, cx),
            "enter" | "space" => return at.into_iter().for_each(|at| self.take_row(at, cx)),
            "up" => step(at, -1),
            "down" => step(at, 1),
            "pageup" => step(at, -page),
            "pagedown" => step(at, page),
            "home" => step(None, 1),
            "end" => step(None, -1),
            _ => {
                if let Some(text) = key_char.as_ref().filter(|_| !modifiers.control && !modifiers.platform) {
                    self.type_in_list(text, false, cx);
                }
                return;
            }
        };
        self.mark_row(to, cx);
    }

    /// Goes to the option that begins with what is typed. What is still being composed may change yet, and is not kept.
    pub(super) fn type_in_list(&mut self, text: &str, composing: bool, cx: &mut Context<Self>) {
        let Some(list) = &mut self.list else { return };
        let now = Instant::now();
        if !list.is_typed(now) {
            list.typed.clear();
        }
        let typed = format!("{}{text}", list.typed);
        list.since = Some(now);
        let found = find(&list.choice.rows, list.at, &typed);
        if !composing {
            list.typed = typed;
        }
        self.mark_row(found, cx);
    }

    /// Where the window of the input method goes while somebody types to find an option.
    pub(super) fn list_field(&self) -> Option<Bounds<Pixels>> {
        let Choice { x, y, width, height, .. } = self.list.as_ref()?.choice;
        Some(Bounds::new(point(px(x), px(y)), size(px(width), px(height))))
    }

    pub(super) fn list(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (list, page) = (self.list.as_ref()?, self.room?.logical());
        let Choice { id, x, y, width, height, ref rows, .. } = list.choice;
        let place = place(Bounds::new(point(x, y), size(width, height)), page, rows.len(), list.widest);
        // The names that the list cuts can be read in full.
        let cut = list.widest > place.size.width;
        let lines = uniform_list(
            ("rows", id as usize),
            rows.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let app = AppTheme::global(cx).clone();
                range.filter_map(|at| this.row(at, cut, &app, cx)).collect()
            }),
        );
        let plate = div()
            .id(("list", id as usize))
            .role(Role::ListBox)
            .aria_label(one_line(&self.facts.title))
            .absolute()
            .left(px(place.left()))
            .top(px(place.top()))
            .w(px(place.size.width))
            .h(px(place.size.height))
            .occlude()
            .p(px(AROUND - 1.))
            .rounded(app.radius_lg)
            .border_1()
            .border_color(app.border)
            .bg(app.popup_bg)
            .shadow_lg()
            .child(lines.track_scroll(&list.scroll).size_full())
            .vertical_scrollbar(&list.scroll);
        Some(plate.into_any_element())
    }

    fn row(&self, at: usize, cut: bool, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let list = self.list.as_ref()?;
        let row = list.choice.rows.get(at)?;
        let label = SharedString::from(row.label.clone());
        let line = h_flex().id(("row", at)).w_full().h(px(ROW)).px(px(8.)).gap(px(6.)).rounded(app.radius_md).text_size(app.font_ui).line_height(app.line_ui);
        let line = line.when(cut, |line| line.tooltip(says(label.clone())));
        let words = div().flex_1().min_w_0().truncate().child(label.clone());
        if row.heading {
            return Some(line.text_color(app.text_muted).font_weight(fonts::LABEL).child(words).into_any_element());
        }
        let mark = if list.choice.multiple {
            let mark = div().size(px(14.)).flex_none().flex().items_center().justify_center().rounded(app.radius_sm).border_1();
            if row.chosen {
                mark.border_color(app.accent_bg).bg(app.accent_bg).child(Icon::new(IconName::Check).size(px(10.)).text_color(app.accent_fg))
            } else {
                mark.border_color(app.border_strong)
            }
        } else {
            div().size(px(14.)).flex_none().when(row.chosen, |mark| mark.child(Icon::new(IconName::Check).size(px(14.)).text_color(app.icon)))
        };
        let line = line
            .role(Role::ListBoxOption)
            .aria_selected(row.chosen)
            .aria_label(label)
            .aria_position_in_set(number(&list.choice.rows, at) as usize + 1)
            .child(mark.when(row.disabled, |mark| mark.opacity(0.4)))
            .child(words.when(row.within, |words| words.pl(px(IN))));
        if row.disabled {
            return Some(line.text_color(app.text_muted).opacity(0.6).into_any_element());
        }
        let line = line
            .cursor_pointer()
            .text_color(app.text)
            .when(list.at == Some(at), |line| line.bg(app.pressed).aria_active_descendant())
            // The page keeps the keys.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            // Not when the rows move under a pointer that rests.
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if let Some(list) = this.list.as_mut().filter(|list| list.at != Some(at)) {
                    list.at = Some(at);
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.take_row(at, cx)));
        Some(line.into_any_element())
    }
}

impl List {
    /// Whether what was typed may go on.
    fn is_typed(&self, now: Instant) -> bool {
        !self.typed.is_empty() && self.since.is_some_and(|since| now.saturating_duration_since(since) <= WORD)
    }
}

/// The number that the engine has for the option in a row: headings have none.
fn number(rows: &[Row], at: usize) -> u32 {
    rows[..at].iter().filter(|row| !row.heading).count() as u32
}

fn chosen(rows: &[Row]) -> Vec<u32> {
    let options = rows.iter().filter(|row| !row.heading).enumerate();
    options.filter(|(_, row)| row.chosen).map(|(number, _)| number as u32).collect()
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    fn rows(labels: &[&str]) -> Vec<Row> {
        // `#` is a heading and `-` cannot be chosen.
        let row = |label: &&str| Row {
            label: label.trim_start_matches(['#', '-']).into(),
            heading: label.starts_with('#'),
            disabled: label.starts_with('-'),
            ..Row::default()
        };
        labels.iter().map(row).collect()
    }

    #[test]
    fn the_keys_pass_over_what_cannot_be_chosen_and_stop_at_the_ends() {
        let rows = rows(&["#a", "one", "-two", "#b", "three", "four"]);
        assert_eq!([step(&rows, None, 1), step(&rows, Some(1), 1), step(&rows, Some(4), -1), step(&rows, None, -1)], [Some(1), Some(4), Some(1), Some(5)]);
        assert_eq!([step(&rows, Some(1), 9), step(&rows, Some(5), -9)], [Some(5), Some(1)]);
        assert_eq!([step(&rows, Some(5), 1), step(&rows, Some(1), -1), step(&[], None, 1)], [None; 3]);
        assert_eq!([number(&rows, 1), number(&rows, 4), number(&rows, 5)], [0, 2, 3]);
    }

    #[test]
    fn an_option_is_found_by_its_first_letters() {
        let rows = rows(&["#Sea", "Seoul", "-Sofia", "Suwon", "서울", "  부산", "Sejong"]);
        assert_eq!(find(&rows, Some(1), "s"), Some(3), "the next one");
        assert_eq!(find(&rows, Some(3), "ss"), Some(6), "and the one after that");
        assert_eq!(find(&rows, Some(6), "sss"), Some(1), "from the last to the first");
        assert_eq!(find(&rows, Some(1), "se"), Some(1), "the one that is there will do");
        assert_eq!(find(&rows, Some(1), "SEJ"), Some(6));
        assert_eq!((find(&rows, None, "부"), find(&rows, None, "서"), find(&rows, None, "so")), (Some(5), Some(4), None));
        assert_eq!(find(&rows, None, ""), None);
    }

    #[test]
    fn a_list_is_under_its_field_or_over_it_and_never_out_of_the_page() {
        let page = size(600., 500.);
        let field = |x: f32, y: f32, width: f32| Bounds::new(point(x, y), size(width, 30.));
        let at = |x: f32, y: f32, width: f32, height: f32| Bounds::new(point(x, y), size(width, height));
        let whole = SEEN * ROW + 2. * AROUND;
        assert_eq!(place(field(20., 40., 200.), page, 3, 100.), at(20., 72., 200., 3. * ROW + 10.));
        assert_eq!(place(field(20., 40., 200.), page, 120, 100.), at(20., 72., 200., whole));
        assert_eq!(place(field(20., 440., 80.), page, 120, 130.), at(20., 438. - whole, 130., whole), "over it, and wider");
        // Room for some of it, below more than above.
        assert_eq!(place(field(20., 200., 80.), page, 120, 80.), at(20., 232., 80., 500. - 232. - FREE));
        assert_eq!(place(field(500., 40., 80.), page, 3, 300.), at(294., 72., 300., 94.), "at the right edge it moves to the left");
        assert_eq!(place(field(20., 40., 80.), page, 3, 900.), at(20., 72., 400., 94.), "a sentence is cut");
        assert_eq!(place(field(20., 40., 80.), size(300., 500.), 3, 900.), at(6., 72., 288., 94.), "no wider than the page");
        assert_eq!(place(field(0., 40., 600.), page, 3, 900.), at(0., 72., 600., 94.));
        // A tab that is hardly higher than the field.
        assert_eq!(place(field(20., 40., 80.), size(600., 110.), 120, 80.), at(20., 6., 80., 98.));
        // The field is scrolled out of sight.
        assert_eq!(place(field(20., -300., 80.), page, 3, 80.), at(20., 2., 80., 94.));
    }
}
