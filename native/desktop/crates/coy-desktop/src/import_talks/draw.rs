//! How the dialog looks: the list to choose from, the import that goes on, and what has come of it; and the keys in the list. The list keeps its
//! height whatever is found, so that nothing moves under the pointer while somebody looks for a conversation.

use std::ops::Range;

use coy_i18n::{Arg, Strings};
use gpui_kit::accesskit::Toggled;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::select::Select;
use gpui_kit::component::tab::{Tab as Segment, TabBar};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, Sizable, Size, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::job::{Said, State, words};
use super::listing::{Row, Share};
use super::{ImportTalks, Job, UNREAD};
use crate::extensions::title;
use crate::fonts;
use crate::phone_settings::ago;
use crate::project;
use crate::provider_model::Tone;
use crate::search_field::{clear_button, plate};
use crate::strings::{I18n, listed, local_time, now_ms, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Fact, Look, fact};
use crate::working_mark::WorkingMark;

/// The part of the window's height that the dialog takes at most.
const MOST: f32 = 0.7;
/// What the dialog has over and under its content, in letters of the usual size: its name, the buttons, and the space around them.
const FRAME: f32 = 128.;
/// Above the first row and below the last.
const AROUND: Pixels = px(4.);
/// So many names stand below a reason.
const NAMES: usize = 20;
/// After so many days a date says more than a number of days.
const DAYS: i64 = 31;

/// A title, and a line of facts below it.
fn row_height(app: &AppTheme) -> Pixels {
    app.line_ui + app.line_meta + px(18.)
}

/// The line over the rows.
fn head_height(app: &AppTheme) -> Pixels {
    app.line_ui + px(20.)
}

/// How high the part with the list is, whatever stands beside it: the line with the apps, and three rows at least. In a lower window the dialog
/// scrolls.
fn height(window: &Window, app: &AppTheme) -> Pixels {
    let larger = (app.line_ui - px(20.)).max(px(0.)) * 2.;
    let least = widgets::grown(32., app) + px(18.) + head_height(app) + row_height(app) * 3. + AROUND * 2.;
    (window.viewport_size().height * MOST - px(FRAME) - larger).max(least)
}

/// When a conversation was last used: how long ago, or the day when that is long.
fn used(at: f64, now: i64, strings: &Strings) -> Option<String> {
    let at = at as i64;
    if now.saturating_sub(at) > DAYS * 86_400_000 {
        return Some(local_time(strings, at)?.full.get(..10)?.to_owned());
    }
    let time = ago(at.max(0).unsigned_abs(), now.max(0).unsigned_abs(), strings);
    Some(time.map_or_else(|| strings.t("Now").into_owned(), |time| strings.t_with("{{time}} ago", &[("time", Arg::Str(&time))])))
}

fn name(row: &Row, strings: &Strings) -> SharedString {
    // A title of several lines is one line here.
    let title = row.title.as_deref().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    if title.is_empty() { strings.t("Untitled session").into_owned().into() } else { title.into() }
}

/// What stands below the title. Of one that cannot be read, why.
fn about(row: &Row, now: i64, strings: &Strings) -> Vec<(String, bool)> {
    let used = used(row.modified_at, now, strings);
    if let Some(code) = row.unread() {
        return [(strings.t(words(code)).into_owned(), true)].into_iter().chain(used.map(|used| (used, false))).collect();
    }
    let folder = row.cwd.as_deref().map(|cwd| (project::name(cwd), false));
    let gone = row.lost_its_folder().then(|| (strings.t("Folder missing").into_owned(), true));
    let count = row.message_count.map(|count| strings.t_with("{{count}} messages", &[("count", Arg::Int(count as i64))]));
    folder.into_iter().chain(gone).chain(used.into_iter().chain(count).map(|fact| (fact, false))).collect()
}

/// The title in full, the whole path, and what will be left out, for the pointer that rests on a row.
fn whole(row: &Row, strings: &Strings) -> String {
    let left_out = row.warnings.iter().filter(|code| code.starts_with("history") || *code == "imageOmitted");
    let lines = [Some(name(row, strings).to_string()), row.cwd.clone()].into_iter().flatten();
    lines.chain(left_out.map(|code| strings.t(words(code)).into_owned())).collect::<Vec<_>>().join("\n")
}

impl Render for ImportTalks {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.refocus) {
            let focus = self.focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
        let app = AppTheme::global(cx).clone();
        let away = self.away.clone().map(|words| {
            let mark = Icon::new(IconName::TriangleAlert).size(px(14.)).flex_none().text_color(app.warning);
            widgets::warning_plate(&app).flex_none().child(h_flex().gap(px(8.)).child(mark).child(widgets::muted(words, &app).text_color(app.text)))
        });
        let body = match self.shown(cx) {
            None => self.chooser(&app, window, cx),
            Some(job) if job.goes_on() => Self::at_work(&job, &app, cx),
            Some(job) => {
                self.end_was_seen = true;
                Self::ended(&job, &app, cx)
            }
        };
        let trouble = self.trouble.clone().map(|(what, detail)| widgets::error_notice(what, detail, &app).flex_none().id("import-trouble").role(Role::Alert));
        let page = v_flex().track_focus(&self.focus).w_full().pt(px(6.)).gap(px(12.)).font_features(fonts::figures());
        // What goes wrong takes its room from the list, and the buttons stay where they are.
        let page = page.when(self.shown(cx).is_none(), |page| page.h(height(window, &app)));
        page.children(away).child(body).children(trouble)
    }
}

impl ImportTalks {
    /// The import that is shown in the place of the lists. One that only takes a moment is not.
    pub(super) fn shown(&self, cx: &App) -> Option<Job> {
        let is_short = self.goes_on_with.is_some() && !self.is_long;
        self.imports.read(cx).job().filter(|job| !(is_short && job.goes_on())).cloned()
    }

    // ── the lists ──

    fn chooser(&mut self, app: &AppTheme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let apps = TabBar::new("import-from").segmented().selected_index(self.open).on_click(cx.listener(|this, at: &usize, _, cx| this.turn(*at, cx)));
        let apps = apps.children(self.tabs.iter().map(|tab| Segment::new().label(tab.listing.source.label())));
        let field = plate(&self.field, Some(IconName::Search), clear_button(&self.field, app, cx), app);
        let projects = self.projects(window, cx).map(|list| {
            let select = Select::new(&list).id("import-project").accessibility_label(t(cx, "Project"));
            div().w(px(180.)).flex_none().child(select)
        });
        // Where there is no room for all three, the field goes below the apps.
        let controls = h_flex()
            .w_full()
            .flex_none()
            .flex_wrap()
            .gap(px(12.))
            .child(div().id("import-apps").role(Role::Group).aria_label(t(cx, "App to import from")).flex_none().child(apps))
            .child(h_flex().flex_1().min_w(px(300.)).gap(px(8.)).child(div().flex_1().min_w_0().child(field)).children(projects));
        v_flex().w_full().flex_1().min_h_0().gap(px(12.)).child(controls).child(self.list(app, window, cx)).into_any_element()
    }

    /// The card with the list of the app that is open, or with what there is to say in its place.
    fn list(&mut self, app: &AppTheme, window: &Window, cx: &mut Context<Self>) -> Div {
        let card = v_flex().w_full().flex_1().min_h_0().overflow_hidden();
        let card = card.rounded(app.radius_lg).bg(app.bg_layer_1).border_1().border_color(app.border_muted);
        let tab = self.tab();
        let failed = tab.failed.clone().map(|why| {
            let again = widgets::button("read-again", t(cx, "Try again"), Look::Plain, self.core.is_some(), app).role(Role::Button);
            let again = again.on_click(cx.listener(|this, _, _, cx| this.try_again(cx)));
            h_flex().w_full().flex_none().items_start().gap(px(12.)).child(widgets::error_notice(t(cx, UNREAD), Some(why), app).flex_1()).child(again)
        });
        // Without an answer the rows of what was looked for before say nothing.
        if !tab.listing.rows().is_empty() && !(tab.waits && failed.is_some()) {
            let failed = failed.map(|failed| failed.p(px(12.)).border_b_1().border_color(app.border_muted));
            let all = tab.listing.has_listed().then(|| self.all(app, cx));
            return card.children(all).children(failed).child(self.rows(app, window, cx));
        }
        if let Some(failed) = failed {
            return card.p(px(16.)).child(failed);
        }
        let quiet = |words: SharedString| div().text_size(app.font_ui).line_height(app.line_ui).text_color(app.text_muted).text_center().child(words);
        let middle = v_flex().id("import-nothing").role(Role::Status).size_full().items_center().justify_center().gap(px(6.)).px(px(24.));
        let middle = match tab.listing.page().filter(|page| page.complete && !tab.waits && self.is_settled) {
            // Without the core nothing is on its way, and why that is stands above.
            None if self.core.is_none() => middle,
            None => {
                let mark = WorkingMark::new(app.status_running).with_size(Size::XSmall);
                middle.child(h_flex().gap(px(10.)).child(mark).child(quiet(t(cx, "Loading…"))))
            }
            Some(_) if tab.listing.is_filtered() => middle.child(quiet(t(cx, "No conversations match your filters."))),
            Some(page) => {
                let place = widgets::muted(page.searched_root.clone(), app).max_w_full().truncate();
                middle.child(quiet(t(cx, tab.listing.source.nothing())).text_color(app.text_soft)).child(place)
            }
        };
        card.child(middle)
    }

    /// The line over the rows: the choice of all of them, and how many there are.
    fn all(&self, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let tab = self.tab();
        let (share, label) = (tab.listing.share(), t(cx, "Select all conversations"));
        let free = self.is_free() && !tab.waits && tab.listing.can_choose_all();
        let chosen = match share {
            Share::None => Toggled::False,
            Share::Some => Toggled::Mixed,
            Share::All => Toggled::True,
        };
        let ring = app.border_strong;
        let all = h_flex()
            .id("choose-all-talks")
            .role(Role::CheckBox)
            .aria_label(label.clone())
            .aria_toggled(chosen)
            .ml(px(-5.))
            .px(px(4.))
            .py(px(3.))
            .gap(px(12.))
            .rounded(app.radius_md)
            .border_1()
            .border_color(transparent_black())
            .child(widgets::tick(chosen, app))
            .child(title(label, app));
        let all = match free {
            true => all.cursor_pointer().tab_index(0).focus_visible(move |style| style.border_color(ring)).on_click(cx.listener(move |this, _, _, cx| {
                let at = this.open;
                this.tabs[at].listing.choose_all(share != Share::All);
                cx.notify();
            })),
            false => all.opacity(0.5),
        };
        let page = tab.listing.page();
        let count = page.map(|page| fact(t_with(cx, "{{count}} conversations", &[("count", Arg::Int(page.selectable_count as i64))])));
        let looks = (tab.waits || page.is_some_and(|page| !page.complete)).then(|| fact(t(cx, "Loading…")));
        let line = h_flex().w_full().flex_none().h(head_height(app)).px(px(17.)).gap(px(16.)).border_b_1().border_color(app.border_muted);
        let says = widgets::quiet(widgets::facts_at_end(looks.into_iter().chain(count)), app).flex_1().min_w_0().justify_end();
        line.child(div().flex_none().child(all)).child(says)
    }

    fn rows(&self, app: &AppTheme, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (theme, label) = (app.clone(), t(cx, "Conversations"));
        // The mark of the row is for whoever goes by the keys.
        let by_keys = self.rows_focus.is_focused(window) && window.last_input_was_keyboard();
        let tab = self.tab();
        let make = cx.processor(move |this: &mut Self, range: Range<usize>, _, cx| {
            this.drawn(range.end, cx);
            let now = now_ms();
            range.filter_map(|at| this.row(at, by_keys, now, &theme, cx)).collect()
        });
        let rows = uniform_list("talks", tab.listing.rows().len(), make).track_scroll(&tab.scroll).size_full().py(AROUND);
        div()
            .id("import-rows")
            .role(Role::ListBox)
            .aria_label(label)
            .track_focus(&self.rows_focus)
            .on_key_down(cx.listener(Self::key))
            // A row that came under the pointer by scrolling forgets to look whether that has left, and stays bright.
            .on_hover(cx.listener(|_, _: &bool, _, cx| cx.notify()))
            .relative()
            .w_full()
            .flex_1()
            .min_h_0()
            .when(tab.waits, |rows| rows.opacity(0.5))
            .child(rows)
            .vertical_scrollbar(&tab.scroll)
            .into_any_element()
    }

    fn row(&self, at: usize, by_keys: bool, now: i64, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let listing = &self.tab().listing;
        let row = listing.rows().get(at)?;
        let strings = cx.global::<I18n>().0;
        let (chosen, marked) = (listing.is_chosen(row), by_keys && listing.at == at);
        let free = listing.is_open(row) && self.is_free() && !self.tab().waits;
        let (name, facts) = (name(row, &strings), about(row, now, &strings));
        let says = listed(&strings, std::iter::once(name.to_string()).chain(facts.iter().map(|(fact, _)| fact.clone())));
        let whole = SharedString::from(whole(row, &strings));
        let facts = facts.into_iter().map(|(words, is_trouble)| if is_trouble { fact(words).ink(app.warning) } else { fact(words) });
        let ink = if row.can_come() { app.text } else { app.text_muted };
        let words = v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(2.))
            .child(div().w_full().truncate().text_color(ink).child(name))
            .child(widgets::quiet(widgets::facts(facts), app));
        let here = row.imported_session_id.clone().map(|session| {
            let open = widgets::button(SharedString::from(format!("open-talk-{session}")), t(cx, "Open chat"), Look::Plain, true, app).role(Role::Button);
            let open = open.on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.go_to(session.clone(), window, cx);
            }));
            h_flex().flex_none().gap(px(12.)).child(widgets::pill(t(cx, "Imported"), Tone::Positive, app)).child(open)
        });
        let tick = widgets::tick(if chosen { Toggled::True } else { Toggled::False }, app);
        let line = h_flex()
            .id(SharedString::from(format!("talk-{}", row.id)))
            .role(Role::ListBoxOption)
            .aria_label(says)
            .aria_selected(chosen)
            .aria_position_in_set(at + 1)
            .w_full()
            .h(row_height(app))
            .px(px(16.))
            .gap(px(12.))
            .text_size(app.font_ui)
            .line_height(app.line_ui)
            .border_1()
            .border_color(if marked { app.border_strong } else { transparent_black() })
            .when(marked, |line| line.bg(app.hover).aria_active_descendant())
            .child(tick.when(!free, |tick| tick.opacity(0.4)))
            .child(words)
            .children(here)
            .tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx));
        // One that cannot come takes the keys too: the arrows go on from there.
        let line = line.on_click(cx.listener(move |this, event: &ClickEvent, window, cx| this.press(at, event.modifiers().shift, window, cx)));
        Some(line.when(free, |line| line.cursor_pointer().hover(|style| style.bg(app.hover))).into_any_element())
    }

    /// The rows up to `end` are on the screen. The next ones are asked for once this is drawn.
    fn drawn(&mut self, end: usize, cx: &mut Context<Self>) {
        let at = self.open;
        self.tabs[at].drawn_to = end;
        if self.tabs[at].reading.is_none() && self.tabs[at].listing.wants(end).is_some() {
            let this = cx.weak_entity();
            cx.defer(move |cx| drop(this.update(cx, |this, cx| this.read_on(at, cx))));
        }
    }

    /// A click on a row. With Shift it chooses all from the row before on.
    fn press(&mut self, at: usize, to_here: bool, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.rows_focus, cx);
        let (free, open) = (self.is_free() && !self.tab().waits, self.open);
        let listing = &mut self.tabs[open].listing;
        let from = std::mem::replace(&mut listing.at, at);
        match free {
            true if to_here => listing.choose(from.min(at)..=from.max(at)),
            true => listing.toggle(at),
            false => {}
        }
        cx.notify();
    }

    /// A key while the list has them: the arrows go from row to row, Space and Enter choose one, and Ctrl+A all. Enter opens one that is here.
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // A button in a row has keys of its own.
        if !self.rows_focus.is_focused(window) {
            return;
        }
        let (key, modifiers) = (event.keystroke.key.as_str(), event.keystroke.modifiers);
        let (free, at, height) = (self.is_free() && !self.tab().waits, self.open, row_height(AppTheme::global(cx)));
        let tab = &mut self.tabs[at];
        let (marked, page) = (tab.listing.at, (tab.scroll.0.borrow().base_handle.bounds().size.height / height).max(1.) as usize);
        if key == "a" && modifiers.secondary(cx) && !modifiers.shift && !modifiers.alt {
            if free {
                tab.listing.choose_all(true);
            }
        } else if modifiers.modified() {
            return;
        } else if key == "up" && marked == 0 {
            // Above the first row is the field.
            self.field.clone().update(cx, |field, cx| field.take_keys_at_end(window, cx));
        } else if let Some(to) = tab.listing.step(key, page) {
            tab.listing.at = to;
            tab.scroll.scroll_to_item(to, ScrollStrategy::Nearest);
        } else if key == "enter" || key == "space" {
            let here = tab.listing.rows().get(marked).and_then(|row| row.imported_session_id.clone());
            match here {
                Some(session) => self.go_to(session, window, cx),
                None if free => tab.listing.toggle(marked),
                None => {}
            }
        } else {
            return;
        }
        cx.stop_propagation();
        cx.notify();
    }

    // ── the import ──

    /// How far it is, and the conversation that it is at.
    fn at_work(job: &Job, app: &AppTheme, cx: &App) -> AnyElement {
        let says = t(cx, if job.state == State::Stopping { "Stopping…" } else { "Importing…" });
        let far = widgets::quiet(widgets::facts([fact(format!("{} / {}", job.processed, job.total))]), app).text_color(app.text_soft);
        let mark = WorkingMark::new(app.status_running).with_size(Size::XSmall);
        let head = h_flex().w_full().gap(px(10.)).child(mark).child(title(says.clone(), app).flex_1()).child(far);
        let bar = widgets::bar(job.percent(), px(6.), app.accent_bg, app.pressed).id("import-progress").role(Role::ProgressIndicator).aria_label(says);
        let bar = bar.aria_min_numeric_value(0.).aria_max_numeric_value(100.).aria_numeric_value(job.percent().round());
        let current = job.current.as_ref().and_then(|current| current.title.as_deref()).unwrap_or_default();
        let current = current.split_whitespace().collect::<Vec<_>>().join(" ");
        // Its line stays while it is between two of them.
        let current = widgets::muted(current, app).w_full().h(app.line_meta).truncate();
        v_flex().w_full().py(px(4.)).gap(px(12.)).child(head).child(bar).child(current).into_any_element()
    }

    /// How many came, how many were here, and those that did not come with the reason.
    fn ended(job: &Job, app: &AppTheme, cx: &App) -> AnyElement {
        let count = |words: &str, count: u64| t_with(cx, words, &[("count", Arg::Int(count as i64))]);
        let came = count("Imported {{count}} conversations", job.imported);
        let (sign, ink, says, more) = match job.state {
            State::Stopped => (IconName::Info, app.icon_muted, t(cx, "Import stopped"), Some(came)),
            State::Failed => (IconName::TriangleAlert, app.danger, t(cx, "Import failed"), (job.imported > 0).then_some(came)),
            _ if job.imported == 0 && job.failed > 0 => (IconName::TriangleAlert, app.danger, t(cx, "Import failed"), None),
            _ => (IconName::Check, app.success, came, None),
        };
        let here = (job.skipped_already_imported > 0).then(|| count("Skipped {{count}} already imported", job.skipped_already_imported));
        let left = job.total.saturating_sub(job.processed);
        let left = (left > 0).then(|| count("{{count}} items left", left));
        let sign = div().h(app.line_ui).flex().items_center().flex_none().child(Icon::new(sign).size(px(16.)).text_color(ink));
        let why = job.error_code.as_deref().map(|code| t(cx, words(code)));
        let failed = (job.failed > 0).then(|| fact(count("{{count}} could not be imported", job.failed)).ink(app.warning));
        let facts: Vec<Fact> = more.into_iter().map(fact).chain(failed).chain(here.into_iter().chain(left).map(fact)).collect();
        let facts = (!facts.is_empty()).then(|| widgets::quiet(widgets::facts_in_lines(facts), app));
        let said = v_flex().flex_1().min_w_0().gap(px(4.)).child(title(says, app)).children(why.map(|why| widgets::muted(why, app).text_color(app.text_soft)));
        let head = h_flex().id("import-ended").role(Role::Status).w_full().items_start().gap(px(10.)).child(sign).child(said.children(facts));
        let failures = job.failures();
        let reasons = failures.iter().enumerate().map(|(at, said)| Self::reason(said, at + 1 == failures.len(), app, cx)).collect::<Vec<_>>();
        let card = (!reasons.is_empty()).then(|| {
            let card = div().id("import-said").w_full().max_h(px(320.)).overflow_y_scroll().rounded(app.radius_lg).bg(app.bg_layer_1);
            card.border_1().border_color(app.border_muted).child(v_flex().w_full().px(px(16.)).children(reasons))
        });
        // What is to be known of some that came stands below the words about them.
        let remarks = job.remarks().into_iter().map(|Said { words, count, .. }| {
            let words = div().min_w_0().child(t(cx, words));
            let count = div().flex_none().child(t_with(cx, "{{count}} conversations", &[("count", Arg::Int(count as i64))]));
            widgets::quiet(h_flex().w_full().items_start().gap(widgets::BETWEEN), app).child(words.text_color(app.text_soft)).child(count)
        });
        let remarks: Vec<Div> = remarks.collect();
        let remarks = (!remarks.is_empty()).then(|| v_flex().w_full().pl(px(26.)).gap(px(4.)).children(remarks));
        v_flex().w_full().py(px(4.)).gap(px(14.)).child(head).children(remarks).children(card).into_any_element()
    }

    /// A reason, with the conversations that did not come for it.
    fn reason(said: &Said, last: bool, app: &AppTheme, cx: &App) -> AnyElement {
        let count = widgets::muted(t_with(cx, "{{count}} conversations", &[("count", Arg::Int(said.count as i64))]), app).flex_none();
        let words = title(t(cx, said.words), app).flex_1().min_w_0();
        let head = h_flex().w_full().items_start().gap(px(16.)).child(words).child(count.line_height(app.line_ui));
        let names = said.names.iter().take(NAMES).map(|name| {
            let name = name.clone().map_or_else(|| t(cx, "Untitled session"), SharedString::from);
            widgets::muted(name, app).w_full().truncate()
        });
        let more = said.count.saturating_sub(NAMES);
        let more = (more > 0).then(|| widgets::muted(t_with(cx, "{{count}} more items", &[("count", Arg::Int(more as i64))]), app));
        let part = v_flex().w_full().py(px(12.)).gap(px(4.)).when(!last, |part| part.border_b_1().border_color(app.border_muted));
        part.child(head).children(names).children(more).into_any_element()
    }

    // ── the buttons ──

    pub(super) fn foot(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let app = AppTheme::global(cx).clone();
        let button = |id: &'static str, label: SharedString, look: Look, enabled: bool| widgets::button(id, label, look, enabled, &app).role(Role::Button);
        let close = |label: &str, cx: &App| button("import-close", t(cx, label), Look::Plain, true).on_click(|_, window, cx| window.close_dialog(cx));
        let (left, right): (Option<AnyElement>, Vec<AnyElement>) = match self.shown(cx) {
            None => {
                let can = self.is_free() && self.filing.is_none();
                let file = button("import-file", t(cx, if self.filing.is_some() { "Loading…" } else { "Choose file…" }), Look::Plain, can);
                let file = file.when(can, |file| file.on_click(cx.listener(|this, _, window, cx| this.pick_file(window, cx))));
                let (count, single) = (self.tab().listing.count(), self.tab().listing.single().is_some());
                let busy = self.core.is_some() && !self.is_free();
                let label = match count {
                    _ if busy => t(cx, "Importing…"),
                    0 => t(cx, "Import"),
                    _ if single => t(cx, "Import and continue"),
                    _ => t_with(cx, "Import {{count}}", &[("count", Arg::Int(count as i64))]),
                };
                let can = self.is_free() && !self.tab().waits && count > 0;
                let import = button("import-chosen", label, Look::Primary, can).font_features(fonts::figures());
                let import = import.when(can, |import| import.on_click(cx.listener(|this, _, window, cx| this.import(window, cx))));
                (Some(file.into_any_element()), vec![close("Cancel", cx).into_any_element(), import.into_any_element()])
            }
            Some(job) if job.goes_on() => {
                let can = job.state == State::Running && self.core.is_some();
                let stop = button("import-stop", t(cx, "Stop"), Look::Plain, can)
                    .when(can, |stop| stop.on_click(cx.listener(|this, _, _, cx| this.imports.update(cx, |imports, cx| imports.stop(cx)))));
                let says = widgets::muted(t(cx, "Keeps running in the background if you close this"), &app);
                (Some(says.into_any_element()), vec![stop.into_any_element(), close("Close", cx).into_any_element()])
            }
            Some(job) => {
                let leads = if job.lacks_a_model() {
                    let providers = button("import-providers", t(cx, "Providers"), Look::Primary, true);
                    Some(providers.on_click(cx.listener(|this, _, window, cx| this.show_providers(window, cx))))
                } else {
                    let view = button("import-view", t(cx, "View chats"), Look::Primary, true);
                    (job.imported > 0).then(|| view.on_click(cx.listener(|this, _, window, cx| this.show_sessions(window, cx))))
                };
                (None, [close("Close", cx).into_any_element()].into_iter().chain(leads.map(IntoElement::into_any_element)).collect())
            }
        };
        let left = div().flex_1().min_w_0().children(left.map(|left| h_flex().child(left)));
        h_flex().w_full().gap(px(16.)).child(left).child(h_flex().flex_none().gap(px(8.)).children(right)).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use serde_json::json;

    use super::{Row, about, name, used, whole};
    use crate::strings::tests::untranslated;

    const DAY: i64 = 86_400_000;

    fn row(more: serde_json::Value) -> Row {
        let mut row = json!({ "id": "a", "title": "간격을\n맞춰 주세요", "cwd": "/home/kim/demo", "modifiedAt": (37 * DAY) as f64, "messageCount": 12 });
        row.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        serde_json::from_value(row).unwrap()
    }

    #[test]
    fn a_row_says_where_when_and_how_many() {
        let ko = Strings::new(Locale::Ko);
        let said = |more| about(&row(more), 40 * DAY, &ko).into_iter().map(|(words, _)| words).collect::<Vec<_>>().join(" | ");
        assert_eq!(said(json!({})), "demo | 3일 전 | 메시지 12개");
        assert_eq!(said(json!({ "warnings": ["cwdMissing"], "messageCount": null })), "demo | 폴더 없음 | 3일 전");
        assert_eq!(said(json!({ "warnings": ["malformed"], "messageCount": null, "title": null })), "파일이 손상되었습니다. | 3일 전");
        assert_eq!(said(json!({ "cwd": null, "warnings": ["cwdMissing"] })), "3일 전 | 메시지 12개", "one that never had a folder has lost none");
        assert_eq!(name(&row(json!({})), &ko), "간격을 맞춰 주세요");
        assert_eq!(whole(&row(json!({ "title": null, "warnings": ["cwdMissing", "historyPartial"] })), &ko).lines().count(), 3);
    }

    #[test]
    fn after_a_month_the_day_is_said() {
        let en = Strings::new(Locale::En);
        assert_eq!(used(0., 59_000, &en).as_deref(), Some("Now"));
        assert_eq!(used(0., 31 * DAY, &en).as_deref(), Some("31d ago"));
        assert!(used(0., 32 * DAY, &en).is_some_and(|day| day.len() == 10 && day.starts_with("19")), "1970-01-01, or the day before it");
    }

    #[test]
    fn the_words_that_are_chosen_are_in_the_catalogs() {
        let buttons = ["Loading…", "Choose file…", "Import", "Importing…", "Import and continue", "Stopping…", "Cancel", "Close", "Import stopped"];
        assert_eq!(untranslated(buttons), [""; 0]);
    }
}
