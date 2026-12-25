//! How the search is drawn: its fields, the line that says how much was found, and the list. Only the rows that are seen are drawn.

use std::ops::Range;

use coy_i18n::Arg;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, Sizable, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;

use super::results::{FILES, Hit, cut};
use super::*;
use crate::fonts::{self, CodeText};
use crate::search_field::{clear_button, plate, switch};
use crate::theme::AppTheme;
use crate::widgets::{self, fact};
use crate::workbench::DraggedFile;
use crate::workbench::side::{LINE, band, band_button, reachable, says, small_button};
use crate::working_mark::WorkingMark;

/// How much of a line is seen before what was found in it.
const AHEAD: usize = 14;

pub(super) fn results(count: usize, cx: &App) -> SharedString {
    t_with(cx, "{{count}} results", &[("count", Arg::Int(count as i64))])
}

pub(super) fn files(count: usize, cx: &App) -> SharedString {
    t_with(cx, "{{count}} files", &[("count", Arg::Int(count as i64))])
}

/// The line of a result: as it is, and with what comes in the place of the found part behind it.
fn marked(hit: &Hit, instead: Option<&str>, app: &AppTheme) -> (String, Vec<(Range<usize>, HighlightStyle)>) {
    let cut = cut(hit, AHEAD);
    let (mut text, found) = (cut.text, cut.found);
    let wash = |color: Hsla| HighlightStyle { background_color: Some(color), ..HighlightStyle::default() };
    let Some(instead) = instead else { return (text, vec![(found, wash(app.warning.opacity(0.24)))]) };
    let instead: String = instead.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    text.insert_str(found.end, &instead);
    let gone = HighlightStyle { strikethrough: Some(StrikethroughStyle { thickness: px(1.), color: None }), ..wash(app.danger.opacity(0.18)) };
    let come = found.end..found.end + instead.len();
    (text, [(found, gone), (come, wash(app.success.opacity(0.22)))].into_iter().filter(|(range, _)| !range.is_empty()).collect())
}

/// What was not looked in although it was asked for, so that nobody takes the list for all there is.
fn left_out(outcome: &Outcome, cx: &App) -> Vec<SharedString> {
    let more = outcome.more_files.then(|| {
        let words = "Only the first {{count}} files of this folder were searched. List folders in .gitignore that need no search to reach the others.";
        t_with(cx, words, &[("count", Arg::Int(FILES as i64))])
    });
    let large = match outcome.too_large {
        0 => None,
        1 => Some(t(cx, "1 file over 2 MB was not searched.")),
        count => Some(t_with(cx, "{{count}} files over 2 MB were not searched.", &[("count", Arg::Int(count as i64))])),
    };
    more.into_iter().chain(large).collect()
}

impl SearchView {
    fn head(&self, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let toggle = |id, icon: Lucide, label: SharedString, on: bool| {
            let button = band_button(id, Icon::new(icon), label, app).aria_selected(on);
            button.when(on, |button| button.bg(app.pressed).text_color(app.text))
        };
        let replace = toggle("search-replace", Lucide::Replace, t(cx, "Replace in files"), self.replaces).on_click(cx.listener(|this, _, window, cx| {
            this.replaces = !this.replaces;
            this.make_rule(cx);
            let field = if this.replaces { &this.replacement } else { &this.field };
            field.update(cx, |field, cx| field.take_keys(window, cx));
            cx.notify();
        }));
        let choose =
            toggle("search-files", Lucide::SlidersHorizontal, t(cx, "Choose files"), self.chooses_files).on_click(cx.listener(|this, _, window, cx| {
                this.chooses_files = !this.chooses_files;
                let field = if this.chooses_files { &this.include } else { &this.field };
                field.update(cx, |field, cx| field.take_keys(window, cx));
                this.search_after(Duration::ZERO, cx);
            }));
        let some = !self.rows.is_empty();
        let label = t(cx, if self.all_folded() { "Expand all" } else { "Collapse all" });
        let fold = band_button("search-fold", Icon::new(Lucide::ListCollapse), label, app).on_click(cx.listener(|this, _, _, cx| this.fold_all(cx)));
        let again = band_button("search-again", Icon::new(Lucide::RefreshCw), t(cx, "Search again"), app)
            .on_click(cx.listener(|this, _, _, cx| this.search_after(Duration::ZERO, cx)));
        let buttons = [some.then_some(fold), self.answered.is_some().then_some(again), Some(replace), Some(choose)];
        band(t(cx, "Search"), buttons.into_iter().flatten().map(IntoElement::into_any_element), app)
    }

    fn fields(&self, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let flip = |id, icon: Lucide, label: &str, on: bool, change: fn(&mut Asked), cx: &mut Context<Self>| {
            let face = Icon::new(icon).size(px(15.));
            let click = cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                change(&mut this.switches);
                this.search_after(Duration::ZERO, cx);
            });
            reachable(switch(id, face, t(cx, label), on, app), app).on_click(click).into_any_element()
        };
        let Asked { match_case, whole_word, regex, .. } = self.switches;
        let switches = [
            flip("match-case", Lucide::CaseSensitive, "Match case", match_case, |asked| asked.match_case = !asked.match_case, cx),
            flip("whole-word", Lucide::WholeWord, "Match whole words", whole_word, |asked| asked.whole_word = !asked.whole_word, cx),
            flip("regex", Lucide::Regex, "Use regular expression", regex, |asked| asked.regex = !asked.regex, cx),
        ];
        let words = plate(&self.field, None, clear_button(&self.field, app, cx).into_iter().chain(switches), app);
        let replacement = self.replaces.then(|| {
            // Not every result is known, so "all" would be a part.
            let known = self.outcome().is_some_and(|outcome| !outcome.stopped);
            let can = known && self.can_replace(cx);
            let label = t(cx, if known || self.outcome().is_none() { "Replace all" } else { "Narrow the search to replace all." });
            let all = switch("replace-all", Icon::new(Lucide::ReplaceAll).size(px(15.)), label, false, app);
            let all = if can { reachable(all, app).on_click(cx.listener(|this, _, window, cx| this.replace_all(window, cx))) } else { all.opacity(0.4) };
            plate(&self.replacement, None, [all.into_any_element()], app)
        });
        let files = self.chooses_files.then(|| [&self.include, &self.exclude].map(|field| plate(field, None, [], app)));
        v_flex().w_full().flex_none().gap(px(6.)).pb(px(4.)).child(words).children(replacement).children(files.into_iter().flatten())
    }

    /// How much was found, or why nothing was.
    fn state(&self, app: &AppTheme, cx: &App) -> Option<AnyElement> {
        let line =
            || h_flex().w_full().flex_none().px(px(6.)).py(px(4.)).gap(px(6.)).text_size(app.font_meta).line_height(app.line_meta).text_color(app.text_muted);
        let working = || WorkingMark::new(app.status_running).with_size(Size::XSmall);
        if self.replacing.is_some() {
            return Some(line().child(working()).child(t(cx, "Replacing…")).into_any_element());
        }
        let busy = self.due.is_some() || self.searching.is_some();
        let Some(answered) = &self.answered else {
            let nothing = self.asked(cx).is_empty();
            return match () {
                () if self.core.is_none() => Some(says(t(cx, "Not connected"), None, app).into_any_element()),
                () if nothing => Some(says(t(cx, "Search text in project files"), None, app).into_any_element()),
                () => busy.then(|| line().child(working()).child(t(cx, "Searching…")).into_any_element()),
            };
        };
        if let Some(fault) = &answered.no_pattern {
            return Some(widgets::error_notice(t(cx, "This is not a regular expression."), Some(fault.clone()), app).into_any_element());
        }
        let note = |words: SharedString| line().pt(px(0.)).child(div().min_w_0().child(words));
        match &answered.outcome {
            Err(trouble) => Some(says(trouble.words(cx), None, app).into_any_element()),
            Ok(outcome) if outcome.files.is_empty() && busy => Some(line().child(working()).child(t(cx, "Searching…")).into_any_element()),
            Ok(outcome) if outcome.files.is_empty() => {
                let where_not = t(cx, "Files that Git ignores and folders such as node_modules are not searched.");
                let none = says(t(cx, "No results found."), None, app).pb(px(4.));
                // What was left out comes first: it is about this search.
                let left_out = left_out(outcome, cx).into_iter().map(|words| note(words).text_color(app.warning));
                Some(v_flex().w_full().child(none).children(left_out).child(note(where_not)).into_any_element())
            }
            Ok(outcome) => {
                let count = widgets::facts([fact(results(outcome.count, cx)).ink(app.text_soft), fact(files(outcome.files.len(), cx))]);
                let count = line().child(count).children(busy.then(working));
                let stopped = outcome.stopped.then(|| {
                    let count = Arg::Int(outcome.count as i64);
                    t_with(cx, "Only the first {{count}} results are listed. Narrow the search to see the others.", &[("count", count)])
                });
                let notes = stopped.into_iter().chain(left_out(outcome, cx)).map(|words| note(words).text_color(app.warning));
                Some(v_flex().w_full().child(count).children(notes).into_any_element())
            }
        }
    }

    fn lines(&self, range: Range<usize>, app: &AppTheme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let replaces = self.can_replace(cx);
        let rows = range.filter_map(|at| {
            Some(match *self.rows.get(at)? {
                Row::File(file) => self.file_line(at, file, replaces, app, cx),
                Row::Hit { file, hit } => self.hit_line(at, file, hit, replaces, app, cx),
            })
        });
        rows.collect()
    }

    fn line(&self, at: usize, app: &AppTheme) -> Stateful<Div> {
        let marked = self.marked == Some(at);
        h_flex()
            .id(("result", at))
            .group("result")
            .role(Role::TreeItem)
            .aria_selected(marked)
            .w_full()
            .h(px(LINE))
            .pr(px(6.))
            .gap(px(6.))
            .rounded(app.radius_md)
            .cursor_pointer()
            .text_color(if marked { app.row_title_active } else { app.row_title })
            .when(marked, |line| line.bg(app.row_selected))
            .hover(|style| style.bg(if marked { app.row_selected } else { app.row_hover }))
    }

    /// The button at the end of a row, seen while the pointer or the mark is on it. From the marked row Tab leads to it.
    fn put(&self, at: usize, label: SharedString, app: &AppTheme) -> Stateful<Div> {
        let button = small_button(("put", at), Icon::new(Lucide::Replace), label, true, app);
        if self.marked == Some(at) {
            return reachable(button, app).track_focus(&self.put_focus);
        }
        button.invisible().group_hover("result", |style| style.visible())
    }

    fn file_line(&self, at: usize, file: usize, replaces: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let hits = &self.files()[file];
        let path = FilePath::new(&self.folder, &hits.path);
        let folded = self.folded.contains(&hits.path);
        let whole = SharedString::from(hits.path.clone());
        let dragged = DraggedFile { folder: self.folder.id(), path: path.clone() };
        let put = replaces.then(|| {
            let put = self.put(at, t(cx, "Replace in this file"), app);
            put.on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.replace_file(file, window, cx);
            }))
        });
        let count =
            div().flex_none().h(px(16.)).px(px(6.)).rounded_full().bg(app.hover).text_size(app.font_micro).line_height(px(16.)).text_color(app.text_muted);
        self.line(at, app)
            .pl(px(4.))
            .text_size(app.font_ui)
            .child(Icon::new(if folded { IconName::ChevronRight } else { IconName::ChevronDown }).size(px(14.)).flex_none().text_color(app.icon_muted))
            // The folder gives way before the name.
            .child(div().min_w(px(40.)).max_w(relative(0.8)).truncate().font_weight(fonts::LABEL).child(path.name().to_owned()))
            .child(div().min_w_0().flex_1().truncate().text_size(app.font_meta).text_color(app.text_muted).child(path.parent().to_owned()))
            .children(put)
            .child(count.child(hits.hits.len().to_string()))
            .tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx))
            .on_drag(dragged, |file, _, _, cx| cx.new(|_| file.clone()))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.list_focus.focus(window, cx);
                this.marked = Some(at);
                this.fold(file, cx);
            }))
            .into_any_element()
    }

    fn hit_line(&self, at: usize, file: usize, hit: usize, replaces: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let found = &self.files()[file].hits[hit];
        // What would come is seen before it does.
        let instead = self.rule.as_ref().filter(|_| self.is_current(cx)).and_then(|rule| rule.instead_of(found));
        let (text, washes) = marked(found, instead.as_deref(), app);
        let put = replaces.then(|| {
            let put = self.put(at, t(cx, "Replace this result"), app);
            put.on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.replace_one(file, hit, window, cx);
            }))
        });
        let number = div().flex_none().text_size(app.font_micro).text_color(app.text_time).child(found.line.to_string());
        self.line(at, app)
            .pl(px(24.))
            .child(div().min_w_0().flex_1().truncate().code_font(cx).text_size(app.font_meta).child(StyledText::new(text).with_highlights(washes)))
            .children(put)
            .child(number)
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.list_focus.focus(window, cx);
                this.marked = Some(at);
                this.open_row(at, event.click_count() > 1, window, cx);
                cx.notify();
            }))
            .into_any_element()
    }
}

/// What replacing did. It stands below the list: over it, it would push another result under the pointer that has just replaced one.
fn foot(told: &Told, app: &AppTheme) -> Div {
    let foot = div().w_full().flex_none().mt_auto().px(px(6.)).py(px(4.)).border_t_1().border_color(app.border_structure);
    let (icon, ink) = if told.about.is_empty() { (IconName::Check, app.success) } else { (IconName::TriangleAlert, app.warning) };
    let icon = div().h(app.line_meta).flex().items_center().flex_none().child(Icon::new(icon).size(px(14.)).text_color(ink));
    // The name and the reason stand one below the other: beside each other neither has room.
    let left = told.about.iter().map(|it| {
        let name = div().w_full().whitespace_nowrap().overflow_hidden().text_ellipsis_start().text_color(app.text_soft).child(it.name.clone());
        v_flex().w_full().child(name).children(it.tag.clone().map(|why| div().text_color(app.text_muted).child(why)))
    });
    let left = (!told.about.is_empty()).then(|| v_flex().id("left").w_full().max_h(px(160.)).overflow_y_scroll().gap(px(4.)).pt(px(4.)).children(left));
    let words = v_flex().flex_1().min_w_0().child(div().text_color(app.text).child(told.line.clone())).children(left);
    foot.child(h_flex().w_full().items_start().py(px(2.)).gap(px(8.)).text_size(app.font_meta).line_height(app.line_meta).child(icon).child(words))
}

impl Render for SearchView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let theme = app.clone();
        let list = (!self.rows.is_empty()).then(|| {
            let lines = uniform_list("results", self.rows.len(), cx.processor(move |this, range, _, cx| this.lines(range, &theme, cx)));
            div()
                .id("results-list")
                .role(Role::Tree)
                .aria_label(t(cx, "Search results"))
                .track_focus(&self.list_focus)
                .on_key_down(cx.listener(Self::key))
                .flex_1()
                .min_h_0()
                .w_full()
                // What is listed answers what was typed before.
                .when(!self.is_current(cx), |list| list.opacity(0.7))
                .child(lines.size_full().track_scroll(&self.list))
        });
        v_flex()
            .track_focus(&self.focus)
            .size_full()
            .child(self.head(&app, cx))
            .child(self.fields(&app, cx))
            .children(self.state(&app, cx))
            .children(list)
            .children(self.told.as_ref().map(|told| foot(told, &app)))
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use coy_theme::{Mode, TokenSet};

    use super::*;

    #[test]
    fn what_comes_stands_behind_what_goes() {
        let app = AppTheme::from_tokens(&TokenSet::build(Mode::Dark, None));
        let hit = Hit { line: 1, column: 7, end_column: 12, preview: "hello world!".into(), text: "world".into() };
        let parts = |instead| {
            let (text, washes) = marked(&hit, instead, &app);
            let parts: Vec<_> = washes.iter().map(|(range, _)| text[range.clone()].to_owned()).collect();
            (text.clone(), parts)
        };
        assert_eq!(parts(None), ("hello world!".into(), vec!["world".to_owned()]));
        assert_eq!(parts(Some("모두\n")), ("hello world모두 !".into(), vec!["world".to_owned(), "모두 ".to_owned()]));
        assert_eq!(parts(Some("")), ("hello world!".into(), vec!["world".to_owned()]), "it is only taken away");
    }
}
