//! How a pull request looks. Its head stays at the top: what it is, how it stands, and the one button, with the reasons beside it where GitHub
//! would refuse. All else is a list of lines (`document.rs`).

use std::rc::Rc;

use coy_i18n::Arg;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Escape;
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::text::{TextViewState, TextViewStyle};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::super::changes_view::counts;
use super::super::page;
use super::super::side::{self, BAND, Side, band_button, reachable, says};
use super::document::{Doing, FILE, Others, Part, PullDocument, Row, elsewhere, more};
use super::gh::Looked;
use super::model::{Check, Stand, State, Tally, Way, Went, Why, identifier, one_line, stand};
use super::view::health_mark;
use super::{follow, when};
use crate::confirm::More;
use crate::fonts::{self, CodeText};
use crate::strings::{I18n, elapsed, t, t_with};
use crate::theme::AppTheme;
use crate::transcript::markdown_in;
use crate::widgets::{self, Look, Weight, fact};
use crate::working_mark::WorkingMark;

/// The room at both sides, and how wide a text gets.
const SIDES: Pixels = px(18.);
const WIDEST: Pixels = px(860.);
/// How tall the line of a check or a file is.
const LINE: Pixels = px(30.);

/// The picture for how a request stands.
pub(super) fn sign(state: State) -> Icon {
    Icon::new(match state {
        State::Open => Lucide::GitPullRequest,
        State::Draft => Lucide::GitPullRequestDraft,
        State::Merged => Lucide::GitMerge,
        State::Closed => Lucide::GitPullRequestClosed,
    })
}

fn ink(state: State, app: &AppTheme) -> Hsla {
    match state {
        State::Open => app.success,
        State::Draft => app.text_muted,
        State::Merged => app.accent_ink,
        State::Closed => app.danger,
    }
}

/// The picture for how a check went.
fn mark(went: Went, app: &AppTheme) -> AnyElement {
    let icon = |icon: Icon, ink: Hsla| icon.size(px(15.)).flex_none().text_color(ink).into_any_element();
    match went {
        Went::Running => div().size(px(15.)).flex_none().child(WorkingMark::new(app.status_running)).into_any_element(),
        Went::Waiting => icon(Lucide::Clock.into(), app.warning),
        Went::Passed => icon(IconName::CircleCheck.into(), app.success),
        Went::Skipped | Went::Cancelled | Went::Stale => icon(Lucide::CircleSlash.into(), app.icon_muted),
        Went::Asks => icon(Lucide::CircleAlert.into(), app.warning),
        _ => icon(IconName::CircleX.into(), app.danger),
    }
}

impl PullDocument {
    /// The state, the number and the time at the left, and at the right what can always be pressed.
    fn bar(&self, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let entry = self.looked.as_ref().map(|looked| &looked.detail.entry);
        let state = entry.map(|entry| {
            let state = entry.state();
            let words = div().font_weight(fonts::LABEL).child(t(cx, state.label()));
            h_flex().flex_none().gap(px(6.)).text_size(app.font_ui).text_color(ink(state, app)).child(sign(state).size(px(16.)).flex_none()).child(words)
        });
        let time = entry.and_then(|entry| when(&entry.updated_at, cx));
        let author = entry.map(|entry| one_line(&entry.author)).filter(|author| !author.is_empty());
        let facts = [fact(format!("#{}", self.number)).counts(app.text)].into_iter();
        let facts = facts.chain(author.map(|author| fact(author).gives_way())).chain(time.map(|(time, _)| fact(time)));
        let reload = band_button("reload-pull", Lucide::RefreshCw, t(cx, "Refresh"), app).when(self.is_reading(), |button| button.opacity(0.5));
        let reload = reload.on_click(cx.listener(|this, _, _, cx| this.refresh(cx)));
        let leads = self.url().map(str::to_owned).map(|url| {
            let button = band_button("pull-on-github", Lucide::ArrowUpRight, t(cx, "Open on GitHub"), app);
            button.on_click(move |event, window, cx| page::follow(&url, event.modifiers().control, window, cx))
        });
        let words = h_flex().flex_1().min_w_0().gap(px(12.)).children(state).child(widgets::quiet(widgets::facts(facts), app).flex_1());
        h_flex().w_full().h(px(BAND)).flex_none().gap(px(8.)).child(words).child(h_flex().flex_none().gap(px(2.)).child(reload).children(leads))
    }

    /// From which branch into which.
    fn branches(&self, app: &AppTheme, cx: &App) -> Option<Div> {
        let entry = &self.looked.as_ref()?.detail.entry;
        let name = |name: &str| div().min_w_0().truncate().text_color(app.text_soft).child(identifier(name));
        let icon = |icon: Icon| icon.size(px(13.)).flex_none().text_color(app.icon_muted);
        let here = self.is_here(cx).then(|| {
            let words = t(cx, "Checked out here");
            h_flex().flex_none().gap(px(4.)).text_color(app.text_muted).child(icon(IconName::Check.into())).child(words)
        });
        let way = h_flex().min_w_0().max_w_full().gap(px(6.)).child(icon(Lucide::GitBranch.into())).child(name(&entry.head));
        let way = way.child(icon(IconName::ArrowRight.into())).child(name(&entry.base));
        Some(widgets::quiet(h_flex(), app).w_full().flex_wrap().gap_x(widgets::BETWEEN).gap_y(px(2.)).child(way).children(here))
    }

    /// The button that merges, the other ways and acts behind an arrow, and beside it why it is off.
    fn action(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let (stand, base) = (self.stand()?, identifier(&self.looked.as_ref()?.detail.entry.base));
        if stand == Stand::Over {
            return None;
        }
        let ready = self.may(cx).merge;
        let label = match self.doing.as_ref().map(|(doing, ..)| *doing) {
            Some(Doing::Merging) => t(cx, "Merging…"),
            _ => t(cx, self.way(cx).does()),
        };
        let merge = widgets::button("merge", label, Look::Primary, ready, app).role(Role::Button).rounded_r(px(0.));
        let merge = merge.when(ready, |button| button.on_click(cx.listener(|this, _, window, cx| this.merge(window, cx))));
        let (this, offers) = (cx.weak_entity(), self.offers(true, cx));
        let others = Button::new("more-of-pull")
            .primary()
            .h(px(28.))
            .w(px(28.))
            .rounded_l(px(0.))
            .icon(Icon::new(IconName::ChevronDown).size(px(12.)))
            .tooltip(t(cx, "Merge method and more actions"))
            .dropdown_menu_with_anchor(Anchor::TopLeft, move |menu, _, cx| more(this.clone(), offers.clone(), menu, cx));
        let line = |icon: Option<Icon>, ink: Hsla, words: SharedString| {
            let icon = icon.map(|icon| div().h(app.line_ui).flex().items_center().flex_none().child(icon.size(px(14.)).text_color(ink)));
            let words = div().flex_1().min_w_0().line_height(app.line_ui).text_color(app.text_soft).child(words);
            h_flex().w_full().items_start().gap(px(6.)).children(icon).child(words)
        };
        let why = |why: &Why| {
            let icon = match why {
                Why::ChecksRun => Lucide::Clock,
                Why::Draft => Lucide::GitPullRequestDraft,
                _ => Lucide::CircleAlert,
            };
            line(Some(icon.into()), app.warning, t_with(cx, why.words(), &[("base", Arg::Str(&base))]))
        };
        let doing = self.doing.as_ref().and_then(|(doing, ..)| match doing {
            Doing::Closing => Some("Closing…"),
            Doing::CheckingOut => Some("Checking out the branch…"),
            Doing::Merging | Doing::Sending => None,
        });
        let reasons: Vec<Div> = match (&stand, doing) {
            (_, Some(words)) => vec![line(None, app.text_muted, t(cx, words))],
            (Stand::Not(reasons), _) => reasons.iter().map(why).collect(),
            (Stand::Unknown, _) => vec![line(Some(Lucide::Clock.into()), app.icon_muted, t(cx, "GitHub is finding out whether it can be merged."))],
            (Stand::ReadyBut(words), _) => vec![line(Some(IconName::Info.into()), app.icon_muted, t(cx, words))],
            _ => Vec::new(),
        };
        let buttons = h_flex().flex_none().gap(px(1.)).child(merge).child(others);
        let reasons = v_flex().flex_1().min_w(px(190.)).py(px(4.)).gap(px(2.)).text_size(app.font_ui).children(reasons);
        Some(h_flex().w_full().flex_wrap().items_start().gap_x(px(14.)).gap_y(px(4.)).child(buttons).child(reasons))
    }

    fn head(&self, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let title = self.looked.as_ref().map(|looked| {
            let title = SharedString::from(one_line(&looked.detail.entry.title));
            let whole = title.clone();
            let words = div().id("pull-title").w_full().text_size(app.font_panel_title).line_height(app.line_body).font_weight(fonts::TITLE);
            words.text_color(app.text).line_clamp(3).child(title).tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx))
        });
        let parts = v_flex().w_full().gap(px(4.)).children(title).children(self.branches(app, cx));
        let trouble = self.trouble.as_ref().map(|trouble| {
            let close = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| {
                this.trouble = None;
                cx.notify();
            });
            let changes = trouble.is_in_the_way.then(|| {
                let button = widgets::button("to-changes", t(cx, "Show changes"), Look::Plain, true, app).role(Role::Button);
                h_flex().py(px(4.)).child(button.on_click(|_, window, cx| super::super::show_side(Side::Changes, window, cx))).into_any_element()
            });
            side::trouble(trouble.words.clone(), trouble.detail.clone(), changes, close, app, cx)
        });
        let new = self.has_new_commit().then(|| {
            let see = widgets::button("see-files", t(cx, "Show files"), Look::Plain, true, app).role(Role::Button);
            let see = see.on_click(cx.listener(|this, _, window, cx| this.see_files(window, cx)));
            widgets::notice("new-commit", Weight::Warning, t(cx, NEW_COMMIT), [h_flex().child(see).into_any_element()], app)
        });
        // What is shown is from before.
        let stale = self.looked.as_ref().and(self.refused.as_ref()).map(|refusal| widgets::warning_notice(refusal.words(cx).0, app));
        let frame = v_flex().w_full().flex_none().px(SIDES).pb(px(12.)).gap(px(10.)).border_b_1().border_color(app.border_muted);
        frame.child(v_flex().w_full().child(self.bar(app, cx)).child(parts)).children(new).children(self.action(app, cx)).children(trouble).children(stale)
    }

    pub(super) fn row(&mut self, at: usize, app: &AppTheme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.rows.get(at).copied() else { return Empty.into_any_element() };
        let content = match row {
            Row::Heading(part) => self.heading(part, app, cx),
            Row::Failed(id) => self.failed(id, app, cx),
            Row::Going(id) | Row::Fine(id) => self.check_line(id, app, cx),
            Row::Passed => self.passed(app, cx),
            Row::Elsewhere => self.elsewhere(app, cx),
            Row::NoChecks => widgets::muted(t(cx, "This pull request has no reported checks yet."), app).into_any_element(),
            Row::Text(piece) => self.text_piece(piece, cx).map_or(Empty.into_any_element(), |text| foreign(&text, app, cx)),
            Row::Rest(piece) => self.rest(("rest-of-text", piece), app, cx),
            Row::NoText => widgets::muted(t(cx, "No description provided."), app).into_any_element(),
            Row::File(file) => self.file_line(file, app, window, cx),
            Row::MoreFiles => self.more_files(app, cx),
            Row::Said(said) => self.said_line(said, app, cx),
            Row::Write => self.write(app, cx),
        };
        div().w_full().px(SIDES).child(div().w_full().max_w(WIDEST).child(content)).into_any_element()
    }

    fn heading(&self, part: Part, app: &AppTheme, cx: &App) -> AnyElement {
        let Some(looked) = &self.looked else { return Empty.into_any_element() };
        let detail = &looked.detail;
        let (words, count) = match part {
            Part::Checks => ("Checks", detail.entry.checks.total),
            Part::Text => ("Description", 0),
            Part::Files => ("Files", detail.changed_files),
            Part::Said => ("Comments and reviews", detail.timeline.len() as u64),
        };
        let count = (count > 0).then(|| div().text_size(app.font_meta).text_color(app.text_muted).child(count.to_string()));
        let lines = (part == Part::Files).then(|| counts((detail.additions, detail.deletions), app));
        let line = h_flex().w_full().gap(px(8.)).pt(px(if part == Part::Checks { 14. } else { 24. })).pb(px(6.));
        line.child(widgets::heading(t(cx, words), app)).children(count).children(lines).into_any_element()
    }

    /// How a check went, and how long it took.
    fn facts_of(&self, check: &Check, app: &AppTheme, cx: &App) -> Div {
        let took = check.took.map(|took| elapsed(&cx.global::<I18n>().0, took)).filter(|took| !took.is_empty());
        widgets::quiet(widgets::facts([fact(t(cx, check.went.label()))].into_iter().chain(took.map(fact))), app).flex_none()
    }

    fn failed(&mut self, id: u64, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(check) = self.check(id) else { return Empty.into_any_element() };
        let line = |label: &str, words: String| {
            let label = div().flex_none().text_color(app.text_muted).child(t(cx, label));
            h_flex().w_full().items_start().gap(px(8.)).child(label).child(div().flex_1().min_w_0().text_color(app.text_soft).child(words))
        };
        let steps = check.job.map(|(_, job)| self.steps.of(job)).into_iter().flatten().map(|step| line("Step", step.clone()));
        let title = check.title.clone().map(|title| line("Message", title));
        let about: Vec<Div> = steps.chain(title).collect();
        let about = (!about.is_empty()).then(|| v_flex().w_full().gap(px(2.)).text_size(app.font_meta).line_height(app.line_ui).children(about));
        let fixing = self.fixing.as_ref().map(|(fixing, _)| *fixing);
        let label = if fixing == Some(id) { "Reading the log…" } else { "Fix with Coy" };
        let fix = widgets::button(("fix", id as usize), t(cx, label), Look::Plain, fixing.is_none(), app).role(Role::Button);
        let fix = fix.when(fixing.is_none(), |button| button.on_click(cx.listener(move |this, _, window, cx| this.fix(id, window, cx))));
        let url = Some(check.url.clone()).filter(|url| !url.is_empty());
        let page = url.map(|url| {
            let button = widgets::button(("check-page", id as usize), t(cx, "Open page"), Look::Plain, true, app).role(Role::Button);
            button.on_click(move |_, _, cx| follow(&url, cx))
        });
        let name = div().flex_1().min_w(px(120.)).line_height(app.line_ui).font_weight(fonts::LABEL).text_color(app.text).child(check.name.clone());
        let mark = div().h(app.line_ui).flex().items_center().flex_none().child(mark(check.went, app));
        let first = h_flex().w_full().items_start().gap(px(8.)).child(mark);
        let first = first.child(h_flex().flex_1().min_w_0().flex_wrap().gap_x(px(12.)).child(name).child(self.facts_of(check, app, cx)));
        let below = v_flex().pl(px(23.)).gap(px(8.)).children(about).child(h_flex().flex_wrap().gap(px(6.)).child(fix).children(page));
        let plate = v_flex().w_full().px(px(12.)).py(px(10.)).gap(px(6.)).rounded(app.radius_lg).bg(app.bg_layer_1).border_1().border_color(app.border_muted);
        div().w_full().pb(px(8.)).child(plate.text_size(app.font_ui).child(first).child(below)).into_any_element()
    }

    /// A check that has nothing to be done about it. A press opens its page.
    fn check_line(&self, id: u64, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(check) = self.check(id) else { return Empty.into_any_element() };
        let url = check.url.clone();
        let line = reachable(h_flex().id(("check", id as usize)), app).role(Role::Link).aria_label(check.name.clone());
        line.w_full()
            .h(LINE)
            .px(px(12.))
            .gap(px(8.))
            .rounded(app.radius_md)
            .cursor_pointer()
            .hover(|style| style.bg(app.hover))
            .text_size(app.font_ui)
            .child(mark(check.went, app))
            .child(div().flex_1().min_w_0().truncate().text_color(app.text_soft).child(check.name.clone()))
            .child(self.facts_of(check, app, cx))
            .on_click(move |_, _, cx| follow(&url, cx))
            .into_any_element()
    }

    /// Those that passed, in one line.
    fn passed(&self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let count = |went: fn(Went) -> bool| self.looked.iter().flat_map(|looked| &looked.checks).filter(|check| went(check.went)).count();
        let (passed, skipped) = (count(|went| went == Went::Passed), count(|went| went == Went::Skipped));
        let part = |label: &str, count: usize| {
            (count > 0).then(|| h_flex().flex_none().gap(px(6.)).child(t(cx, label)).child(div().text_color(app.text_muted).child(count.to_string())))
        };
        let fold = if self.passed_open { IconName::ChevronDown } else { IconName::ChevronRight };
        let line = reachable(h_flex().id("passed-checks"), app).role(Role::Button).aria_expanded(self.passed_open);
        line.w_full()
            .min_h(LINE)
            .px(px(12.))
            .gap(px(8.))
            .rounded(app.radius_md)
            .cursor_pointer()
            .hover(|style| style.bg(app.hover))
            .text_size(app.font_ui)
            .text_color(app.text_soft)
            .child(mark(if passed > 0 { Went::Passed } else { Went::Skipped }, app))
            .child(h_flex().flex_1().min_w_0().flex_wrap().gap_x(widgets::BETWEEN).children(part("Passed", passed)).children(part("Skipped", skipped)))
            .child(Icon::new(fold).size(px(14.)).text_color(app.icon_muted).flex_none())
            .on_click(cx.listener(|this, _, _, cx| this.turn_passed(cx)))
            .into_any_element()
    }

    /// What only GitHub's page shows, with the worst of it.
    fn elsewhere(&self, app: &AppTheme, cx: &App) -> AnyElement {
        let Some(looked) = &self.looked else { return Empty.into_any_element() };
        let failed = looked.checks.iter().filter(|check| check.went.has_failed()).count() as u64;
        let runs = looked.checks.iter().filter(|check| check.went.goes_on()).count() as u64;
        let tally = looked.listed;
        let (failing, pending) = (tally.failing.saturating_sub(failed), tally.pending.saturating_sub(runs));
        let rest = Tally { total: elsewhere(looked), passing: 0, failing, pending }.health();
        let words = t_with(cx, "Checks only on GitHub: {{count}}", &[("count", Arg::Int(elsewhere(looked) as i64))]);
        let page = format!("{}/checks", self.url().unwrap_or_default());
        let line = h_flex().w_full().min_h(LINE).px(px(12.)).gap(px(8.)).child(health_mark("health-elsewhere", rest, app, cx));
        line.child(widgets::link("checks-elsewhere", words, page, app)).into_any_element()
    }

    fn file_line(&self, at: usize, app: &AppTheme, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(file) = self.files.get(at) else { return Empty.into_any_element() };
        let path = identifier(&file.path);
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", &path));
        // The folder gives way before the name.
        let mut folder = div().min_w_0().truncate().text_size(app.font_meta).text_color(app.text_muted).child(folder.to_owned());
        folder.style().flex_shrink = Some(100.);
        let whole = SharedString::from(path.clone());
        let (ring, marked) = (app.border_strong, at == self.marked_file);
        let has_keys = marked && self.file_keys.is_focused(window) && window.last_input_was_keyboard();
        h_flex()
            .id(("pull-file", at))
            .role(Role::Link)
            .aria_label(whole.clone())
            .key_context(FILE)
            // One of them is reached with Tab, and the arrows go on from there.
            .when(marked, |line| line.track_focus(&self.file_keys))
            .border_1()
            .border_color(if has_keys { ring } else { transparent_black() })
            .w_full()
            .h(LINE)
            .px(px(12.))
            .gap(px(8.))
            .rounded(app.radius_md)
            .cursor_pointer()
            .hover(|style| style.bg(app.hover))
            .text_size(app.font_ui)
            .child(Icon::new(IconName::File).size(px(14.)).flex_none().text_color(app.icon_muted))
            .child(div().min_w_0().truncate().text_color(app.row_title).child(name.to_owned()))
            .child(folder)
            .child(div().flex_1())
            .child(counts((file.additions, file.deletions), app))
            .tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.marked_file = at;
                this.file_keys.focus(window, cx);
                this.open_file(at, event.click_count() > 1, window, cx);
            }))
            .into_any_element()
    }

    fn more_files(&self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let line = h_flex().w_full().min_h(LINE).px(px(12.)).gap(px(8.)).text_size(app.font_ui).text_color(app.text_muted);
        match self.others {
            Others::Come => return line.child(WorkingMark::new(app.status_running)).child(t(cx, "Loading…")).into_any_element(),
            Others::Failed => {
                let again = widgets::button("read-other-files", t(cx, "Try again"), Look::Plain, true, app).role(Role::Button);
                let again = again.on_click(cx.listener(|this, _, _, cx| this.read_others(cx)));
                return line.flex_wrap().child(t(cx, "The other files could not be read.")).child(again).into_any_element();
            }
            Others::OnGitHub => {}
        }
        let rest = self.looked.as_ref().map_or(0, |looked| looked.detail.changed_files.saturating_sub(self.files.len() as u64));
        let words = t_with(cx, "Files only on GitHub: {{count}}", &[("count", Arg::Int(rest as i64))]);
        line.child(widgets::link("files-elsewhere", words, format!("{}/files", self.url().unwrap_or_default()), app)).into_any_element()
    }

    fn said_line(&mut self, at: usize, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let text = self.said_text(at, cx);
        let Some(said) = self.looked.as_ref().and_then(|looked| looked.detail.timeline.get(at)) else { return Empty.into_any_element() };
        let verdict = said.verdict().map(|verdict| {
            let (icon, ink): (Icon, _) = match said.state.as_str() {
                "APPROVED" => (IconName::CircleCheck.into(), app.success),
                "CHANGES_REQUESTED" => (Lucide::CircleAlert.into(), app.warning),
                _ => (Lucide::CircleSlash.into(), app.icon_muted),
            };
            h_flex().flex_none().gap(px(4.)).child(icon.size(px(14.)).text_color(ink)).child(div().text_color(app.text_soft).child(t(cx, verdict)))
        });
        let time = when(&said.created_at, cx).map(|(time, full)| {
            let time = div().id(("said-at", at)).flex_none().text_color(app.text_muted).child(time);
            time.tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
        });
        let author = div().min_w_0().truncate().font_weight(fonts::LABEL).text_color(app.text).child(one_line(&said.author));
        let line = h_flex().w_full().flex_wrap().gap_x(widgets::BETWEEN).text_size(app.font_meta).line_height(app.line_ui);
        let line = line.child(author).children(verdict).children(time);
        let frame = v_flex().w_full().py(px(10.)).gap(px(4.)).border_t_1().border_color(app.border_muted).child(line);
        let rest = text.as_ref().filter(|(_, is_cut)| *is_cut).map(|_| self.rest(("rest-of-comment", at), app, cx));
        frame.children(text.map(|(text, _)| foreign(&text, app, cx))).children(rest).into_any_element()
    }

    /// In the place of what is too long to be laid out.
    fn rest(&self, id: impl Into<ElementId>, app: &AppTheme, cx: &App) -> AnyElement {
        let page = self.url().unwrap_or_default().to_owned();
        h_flex().w_full().min_h(LINE).child(widgets::link(id, t(cx, "The rest of this text is on GitHub"), page, app)).into_any_element()
    }

    fn write(&self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let sends = matches!(self.doing, Some((Doing::Sending, ..)));
        let ready = self.may(cx).comment;
        let label = if sends { "Sending…" } else { "Post comment" };
        let send = widgets::button("send-comment", t(cx, label), Look::Plain, ready, app).role(Role::Button);
        let send = send.when(ready, |button| button.on_click(cx.listener(|this, _, window, cx| this.send(window, cx))));
        let field = div().w_full().capture_action(cx.listener(|this, _: &Escape, window, cx| {
            cx.stop_propagation();
            this.focus.focus(window, cx);
        }));
        let field = field.child(widgets::text_plate("pull-comment", &self.comment, app));
        v_flex().w_full().pt(px(10.)).pb(px(28.)).gap(px(8.)).child(field).child(h_flex().child(send)).into_any_element()
    }

    /// What there is in place of the request while nothing of it is known.
    fn instead(&self, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        if !self.is_connected() {
            return says(t(cx, "Not connected"), None, app);
        }
        let Some(refusal) = self.refused.as_ref().filter(|_| !self.is_reading()) else {
            let line = h_flex().py(px(12.)).gap(px(8.)).text_size(app.font_ui).text_color(app.text_muted);
            return line.child(WorkingMark::new(app.status_running)).child(t(cx, "Loading pull request…"));
        };
        let (words, detail) = refusal.words(cx);
        // What is missing is set up in one place.
        let button = match refusal.is_of_setup() {
            true => widgets::button("to-list", t(cx, "Show pull requests"), Look::Primary, true, app)
                .role(Role::Button)
                .on_click(|_, window, cx| super::super::show_side(Side::Pulls, window, cx)),
            false => widgets::button("read-again", t(cx, "Try again"), Look::Primary, true, app)
                .role(Role::Button)
                .on_click(cx.listener(|this, _, _, cx| this.read(cx))),
        };
        v_flex().w_full().child(says(words, Some(button.into_any_element()), app)).children(detail.map(|detail| widgets::muted(detail, app).px(px(6.))))
    }
}

/// What is said of a commit that came after the one that the person has seen, over the button and in the question.
const NEW_COMMIT: &str = "New commits have come since you looked.";

/// What the question before a merge says: which request of which repository, which commit, from where into what, and how. `is_new` says that the person has seen
/// another commit.
pub(super) fn about_merge(looked: &Looked, way: Way, is_new: bool) -> More {
    let (sha, repo) = (looked.sha.clone(), looked.repo.name.clone());
    let entry = looked.detail.entry.clone();
    let but = if let Stand::ReadyBut(words) = stand(&looked.detail, looked.repo.may_write) { Some(words) } else { None };
    Rc::new(move |cx| {
        let app = AppTheme::global(cx).clone();
        let icon = |icon: Icon| icon.size(px(14.)).flex_none().text_color(app.icon_muted);
        let name = |name: &str| div().min_w_0().truncate().text_color(app.text).child(identifier(name));
        let title = div().w_full().line_clamp(3).font_weight(fonts::LABEL).text_color(app.text).child(one_line(&entry.title));
        let from = h_flex().min_w_0().max_w_full().gap(px(6.)).child(icon(Lucide::GitBranch.into())).child(name(&entry.head));
        let into = h_flex().min_w_0().max_w_full().gap(px(6.)).child(icon(IconName::ArrowRight.into())).child(name(&entry.base));
        let branches = h_flex().w_full().flex_wrap().gap_x(px(8.)).gap_y(px(2.)).child(from).child(into);
        let repo = h_flex().w_full().gap(px(6.)).child(icon(Lucide::FolderGit2.into())).child(name(&repo));
        let short = SharedString::from(sha.chars().take(7).collect::<String>());
        let commit = div().id("commit-to-merge").role(Role::Label).aria_label(format!("{} {short}", t(cx, "Commit"))).code_font(cx).child(short);
        let commit = h_flex().w_full().gap(px(6.)).child(icon(Lucide::GitCommitHorizontal.into())).child(commit.text_color(app.text));
        let new = is_new.then(|| widgets::warning_notice(t(cx, NEW_COMMIT), &app));
        let how = h_flex().w_full().gap(px(6.)).child(icon(Lucide::GitMerge.into())).child(div().text_color(app.text_soft).child(t(cx, way.label())));
        let but = but.map(|words| h_flex().w_full().gap(px(6.)).child(icon(IconName::Info.into())).child(div().text_color(app.text_soft).child(t(cx, words))));
        let lines = v_flex().w_full().gap(px(8.)).text_size(app.font_ui).line_height(app.line_ui);
        lines.child(title).child(repo).child(branches).child(commit).child(how).children(but).children(new).into_any_element()
    })
}

/// Text that somebody wrote on GitHub, as Markdown. Its headings are no larger than those of the document that it stands in.
fn foreign(text: &Entity<TextViewState>, app: &AppTheme, cx: &App) -> AnyElement {
    let (first, others) = (app.font_body, app.font_ui);
    let style = TextViewStyle::default().heading_font_size(move |level, _| if level == 1 { first } else { others });
    let text = markdown_in(style, text, cx).on_link_click(|url, _, _, cx| follow(url, cx));
    div().w_full().text_size(app.font_ui).line_height(app.line_body).text_color(app.text).child(text).into_any_element()
}

impl Render for PullDocument {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let frame = v_flex().size_full().bg(app.sheet);
        if self.looked.is_none() {
            let bar = div().w_full().px(SIDES).child(self.bar(&app, cx)).child(self.instead(&app, cx));
            return self.with_keys(frame.child(bar), cx);
        }
        let theme = app.clone();
        let lines = list(self.list.clone(), cx.processor(move |this: &mut Self, at: usize, window, cx| this.row(at, &theme, window, cx)));
        let bar = div().absolute().top_0().right_0().bottom_0().w(px(12.)).child(Scrollbar::vertical(&self.list));
        let body = div().relative().flex_1().min_h_0().w_full().child(lines.size_full()).child(bar);
        let head = self.head(&app, cx);
        self.with_keys(frame.child(head).child(body), cx)
    }
}
