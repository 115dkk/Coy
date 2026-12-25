//! What the page of the command permissions shows: the two lists with the rule that is being written, their marks, and what the agent reads.

use coy_i18n::Arg;
use gpui_kit::component::input::{Escape, IndentInline, OutdentInline, Paste, Textarea, TextareaState};
use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_protocol::command_rules::{CommandList, RuleFault};

use super::lists::{Entry, LISTS, Mark, Preview, preview};
use super::{CommandRulesPanel, Editor, Spot, UNSAVED, Undo, number};
use crate::fonts::{self, CodeText};
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look, Weight};
use crate::workbench::side::small_button;

pub(super) const ALLOWED: &str = "Allowed commands";
pub(super) const FORBIDDEN: &str = "Forbidden commands";

/// What stands around a list: its title, what it does, an example for an empty one, and what a person has to know of it.
struct Words {
    title: &'static str,
    about: &'static str,
    example: &'static str,
    know: &'static str,
}

fn words(list: CommandList) -> Words {
    match list {
        CommandList::Allow => Words {
            title: ALLOWED,
            about: "They run without an approval and without auto mode. If a line has several commands, all of them have to be on the list.",
            example: "For example: npm test. It also allows npm test -- --watch.",
            know: "Coy still blocks a few commands that would destroy the system, such as one that wipes a disk. A line that cannot be taken apart \
                into its commands goes the usual way.",
        },
        CommandList::Deny => Words {
            title: FORBIDDEN,
            about: "They are blocked without an approval and without auto mode. If one of several commands in a line is on the list, none runs.",
            example: "For example: git push --force. It also blocks git push origin main --force.",
            know: "A script or npm run can run anything, and the line does not show it. Neither list sees what runs that way.",
        },
    }
}

/// What a mark says, and whether the rule does something else than one would think.
fn mark_words(mark: &Mark, list: CommandList) -> (&'static str, bool) {
    match (mark, list) {
        (Mark::Fault(RuleFault::Shape), _) => ("This entry of the settings file is no command, so it has no effect.", true),
        (Mark::Fault(RuleFault::OpenQuote), _) => ("A quote in it is not closed, so the rule has no effect.", true),
        (Mark::Fault(RuleFault::NotOneCommand), _) => ("A rule is a single command. With &&, |, > or brackets in it, it has no effect.", true),
        (Mark::Fault(RuleFault::NoProgram), _) => ("A rule begins with the name of a program. With a variable or an option there, it has no effect.", true),
        (Mark::Everything, CommandList::Allow) => ("This allows every command: nearly everything runs without an approval and without auto mode.", true),
        (Mark::Everything, CommandList::Deny) => ("This blocks every command: the agent can run nothing in the shell.", true),
        (Mark::Double, _) => ("This command is already on the list.", false),
        (Mark::Overruled(_), _) => ("{{rule}} on the forbidden list covers this, and forbidden wins. The rule has no effect.", true),
        (Mark::AlsoAllowed, _) => ("This command is on the allowed list, too. Forbidden wins.", true),
    }
}

/// The plate that something is typed on.
fn plate(focused: bool, app: &AppTheme) -> Div {
    let edge = if focused { app.border_strong } else { app.border };
    div().w_full().min_w_0().px(px(10.)).rounded(app.radius_md).bg(app.bg_base).border_1().border_color(edge)
}

/// A field of several lines. Tab goes on to what comes after it, for otherwise nobody could leave it by keyboard.
pub(super) fn text_field(id: &'static str, state: &Entity<TextareaState>, label: SharedString, window: &Window, app: &AppTheme, cx: &App) -> Stateful<Div> {
    let field = Textarea::new(state).aria_label(label).appearance(false).bordered(false).text_size(app.font_ui).line_height(app.line_ui);
    let focused = state.focus_handle(cx).is_focused(window);
    let state = state.clone();
    // The Kit's field keeps a distance of its own to its edge.
    plate(focused, app)
        .px(px(0.))
        .id(id)
        .cursor_text()
        .capture_action(|_: &IndentInline, window, cx| {
            cx.stop_propagation();
            window.focus_next(cx);
        })
        .capture_action(|_: &OutdentInline, window, cx| {
            cx.stop_propagation();
            window.focus_prev(cx);
        })
        .on_click(move |_, window, cx| state.update(cx, |state, cx| state.focus(window, cx)))
        .child(field)
}

/// The whole text that the agent reads. The person's words stand out from Coy's.
pub(super) fn whole_text(shown: Preview, app: &AppTheme, cx: &App) -> Div {
    let own = HighlightStyle { color: Some(app.text), background_color: Some(app.accent_ink.opacity(0.16)), ..HighlightStyle::default() };
    let marked: Vec<_> = shown.own.into_iter().map(|place| (place, own)).collect();
    let swatch = div().size(px(10.)).flex_none().rounded(px(2.)).bg(app.accent_ink.opacity(0.3));
    let legend = h_flex().flex_none().gap(px(6.)).child(swatch).child(widgets::muted(t(cx, "Your words"), app));
    let stands = widgets::muted(t(cx, "After “Forbidden:” comes the command that was blocked."), app).min_w_0();
    v_flex()
        .w_full()
        .gap(px(6.))
        .child(
            div()
                .w_full()
                .min_w_0()
                .pl(px(12.))
                .border_l_2()
                .border_color(app.border_strong)
                .text_size(app.font_ui)
                .line_height(app.line_ui)
                .text_color(app.text_muted)
                .child(StyledText::new(shown.text).with_highlights(marked)),
        )
        .child(h_flex().w_full().flex_wrap().gap_x(px(14.)).gap_y(px(2.)).child(legend).child(stands))
}

/// The switch that folds out what the agent reads.
pub(super) fn text_switch(id: impl Into<ElementId>, open: bool, stop: bool, app: &AppTheme, cx: &App) -> Stateful<Div> {
    let (ring, icon) = (app.border_strong, if open { IconName::ChevronDown } else { IconName::ChevronRight });
    h_flex()
        .id(id)
        .flex_none()
        .h(px(24.))
        .px(px(4.))
        .gap(px(4.))
        .rounded(app.radius_md)
        .border_1()
        .border_color(transparent_black())
        .when(stop, |switch| switch.tab_index(0))
        .focus_visible(move |style| style.border_color(ring))
        .cursor_pointer()
        .text_size(app.font_meta)
        .line_height(app.line_meta)
        .text_color(app.text_muted)
        .hover(|style| style.text_color(app.text))
        .child(Icon::new(icon).size(px(12.)))
        .child(t(cx, "What the agent reads"))
}

/// Code of any length, which goes on in the next line.
pub(super) fn code(text: SharedString, app: &AppTheme, cx: &App) -> Div {
    div().min_w_0().text_size(app.font_code).line_height(app.line_ui).text_color(app.text).code_font(cx).child(text)
}

impl CommandRulesPanel {
    /// Moves the page so that the element is seen in which this is drawn.
    fn shows_itself(&self) -> impl IntoElement + use<> {
        let scroll = self.scroll.clone();
        let look = move |place: Bounds<Pixels>, window: &mut Window, _: &mut App| {
            let (page, around, mut offset) = (scroll.bounds(), px(24.), scroll.offset());
            let (above, below) = (page.top() + around - place.top(), place.bottom() + around - page.bottom());
            if above > px(0.) {
                offset.y += above;
            } else if below > px(0.) {
                // Of something higher than the page its beginning is seen.
                offset.y -= below.min(-above);
            }
            let least = (-scroll.max_offset().y.abs()).min(px(0.));
            offset.y = offset.y.max(least).min(px(0.));
            if offset != scroll.offset() {
                scroll.set_offset(offset);
                window.refresh();
            }
        };
        canvas(look, |_, _, _, _| {}).absolute().size_full()
    }

    fn mark(&self, mark: &Mark, list: CommandList, app: &AppTheme, cx: &App) -> Div {
        let (says, warns) = mark_words(mark, list);
        let says = match mark {
            Mark::Overruled(rule) => t_with(cx, says, &[("rule", Arg::Str(rule))]),
            _ => t(cx, says),
        };
        let (icon, ink) = if warns { (IconName::TriangleAlert, app.warning) } else { (IconName::Info, app.icon_muted) };
        h_flex()
            .w_full()
            .items_start()
            .gap(px(6.))
            .child(div().h(app.line_meta).flex().items_center().flex_none().child(Icon::new(icon).size(px(13.)).text_color(ink)))
            .child(widgets::muted(says, app).min_w_0().flex_1().when(warns, |line| line.text_color(app.text_soft)))
    }

    /// The command that the line in the field above was blocked for, if it was this rule that did it.
    fn tried_part(&self, rule: &str) -> Option<String> {
        let line = self.judged.line.as_ref()?;
        super::trial::hit(line).filter(|(_, by)| *by == rule).map(|(part, _)| part.to_owned())
    }

    /// The rule in the line `row` of a list.
    fn row(&self, (list, row): (CommandList, usize), entry: Entry, mark: Option<&Mark>, reveal: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let has_keys = self.row[number(list)] == row;
        let readable = entry.command.is_some();
        let command: SharedString = entry.command.clone().unwrap_or_else(|| entry.stored.to_string()).into();
        let id = (
            match list {
                CommandList::Allow => "allowed",
                CommandList::Deny => "forbidden",
            },
            entry.at,
        );
        let forbidden = readable && list == CommandList::Deny;
        let open = forbidden && self.unfolded.iter().any(|command| Some(command) == entry.command.as_ref());
        let switch = forbidden.then(|| {
            let command = command.to_string();
            text_switch("agent-reads", open, has_keys, app, cx).on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                match this.unfolded.iter().position(|open| *open == command) {
                    Some(at) => drop(this.unfolded.remove(at)),
                    None => this.unfolded.push(command.clone()),
                }
                cx.notify();
            }))
        });
        let (gone, ring) = (entry.clone(), app.border_strong);
        let remove = small_button("remove", IconName::Close, t(cx, "Remove"), true, app)
            .border_1()
            .border_color(transparent_black())
            .focus_visible(move |style| style.border_color(ring))
            .when(has_keys, |button| button.tab_index(0))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.remove(list, &gone, window, cx);
            }));
        let words = code(command, app, cx).flex_1().min_w(px(160.)).py(px(2.)).when(!readable, |words| words.text_color(app.text_muted));
        let message = Some(entry.message.clone()).filter(|message| !message.is_empty() && !open);
        let shown = open.then(|| {
            let rule = entry.command.as_deref().unwrap_or_default();
            // A press in it is no press on the row: its words may be marked and copied.
            let text = whole_text(preview(self.tried_part(rule).as_deref(), rule, &entry.message), app, cx);
            div().id("whole-text").w_full().pt(px(4.)).pb(px(4.)).cursor_default().on_click(|_, _, cx| cx.stop_propagation()).child(text)
        });
        let tinted = self.tinted.as_ref().is_some_and(|(of, at, _)| (*of, *at) == (list, entry.at));
        let (opened, dropped) = (entry.clone(), entry);
        v_flex()
            .id(id)
            .relative()
            .w_full()
            .px(px(12.))
            .py(px(3.))
            .gap(px(2.))
            .rounded(app.radius_md)
            .border_1()
            .border_color(transparent_black())
            .when(tinted, |line| line.bg(app.accent_ink.opacity(0.14)))
            .when(!tinted, |line| line.hover(|style| style.bg(app.hover)))
            .when(has_keys, |line| line.track_focus(&self.keys[number(list)]).focus_visible(move |style| style.border_color(ring)))
            .when(readable, |line| line.cursor_text().on_click(cx.listener(move |this, _, window, cx| this.open(list, &opened, window, cx))))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if !this.keys[number(list)].is_focused(window) || event.keystroke.modifiers.modified() {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "delete" | "backspace" => this.remove(list, &dropped, window, cx),
                    "up" => this.step(list, false, cx),
                    "down" => this.step(list, true, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(
                h_flex().w_full().flex_wrap().items_start().gap_x(px(8.)).child(words).child(h_flex().flex_none().gap(px(4.)).children(switch).child(remove)),
            )
            .children(message.map(|message| widgets::muted(message, app).w_full().min_w_0().line_clamp(3).text_ellipsis()))
            .children(mark.map(|mark| self.mark(mark, list, app, cx)))
            .children(shown)
            .children(reveal.then(|| self.shows_itself()))
            .into_any_element()
    }

    /// The rule that is being written, in the place of its row.
    fn editor(&self, editor: &Editor, mark: Option<&Mark>, reveal: bool, window: &Window, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let field = editor.command.clone();
        let focused = field.read(cx).has_keys(window, cx);
        let command = plate(focused, app).h(px(32.)).flex().items_center().code_font(cx).text_size(app.font_code).child(field).capture_action(cx.listener(
            |this, _: &Paste, window, cx| {
                let pasted = cx.read_from_clipboard().and_then(|clipboard| clipboard.text());
                if pasted.is_some_and(|pasted| this.paste(&pasted, window, cx)) {
                    cx.stop_propagation();
                }
            },
        ));
        let rule = editor.command.read(cx).text().trim().to_owned();
        let title = |words: &str| div().text_size(app.font_meta).line_height(app.line_meta).font_weight(fonts::LABEL).text_color(app.text).child(t(cx, words));
        let told = editor.message.as_ref().map(|message| {
            let shown = preview(self.tried_part(&rule).as_deref(), &rule, &message.read(cx).value());
            let state = message.clone();
            let field = text_field("message", message, t(cx, "Message for the agent"), window, app, cx).capture_action(cx.listener(
                move |this, _: &Escape, window, cx| {
                    // The first one gives up a syllable that is being composed, not the rule.
                    if !state.read(cx).is_composing() {
                        cx.stop_propagation();
                        this.give_up(window, cx);
                    }
                },
            ));
            v_flex()
                .w_full()
                .gap(px(10.))
                .child(v_flex().w_full().gap(px(4.)).child(title("Message for the agent")).child(field))
                .child(v_flex().w_full().gap(px(4.)).child(title("What the agent reads")).child(whole_text(shown, app, cx)))
        });
        let ready = !rule.is_empty() && !matches!(mark, Some(Mark::Double));
        let cancel = widgets::button("give-up", t(cx, "Cancel"), Look::Plain, true, app).on_click(cx.listener(|this, _, window, cx| this.give_up(window, cx)));
        let save = widgets::button("keep", t(cx, "Save"), Look::Primary, ready, app)
            .when(ready, |button| button.on_click(cx.listener(|this, _, window, cx| this.done(window, cx))));
        let hint = widgets::muted(t(cx, "Enter saves and begins the next one. Esc cancels."), app).flex_1().min_w(px(180.));
        v_flex()
            .id("editor")
            // A press beside a field leaves the keys where they are.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .relative()
            .w_full()
            .my(px(4.))
            .px(px(12.))
            .py(px(12.))
            .gap(px(10.))
            .rounded(app.radius_md)
            .bg(app.hover)
            .child(v_flex().w_full().gap(px(6.)).child(command).children(mark.map(|mark| self.mark(mark, editor.list, app, cx))))
            .children(told)
            .child(h_flex().w_full().flex_wrap().gap(px(8.)).child(hint).child(h_flex().flex_none().gap(px(8.)).child(cancel).child(save)))
            .children(reveal.then(|| self.shows_itself()))
            .into_any_element()
    }

    /// Says what was removed or pasted, where it stood, and brings it back.
    fn undo_line(&self, undo: &Undo, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let says = match &undo.gone {
            Some(_) => t(cx, "Taken off the list"),
            None => t_with(cx, "Commands added: {{total}}", &[("total", Arg::Int(undo.back.out.len() as i64))]),
        };
        let command = undo.gone.clone().map(|command| code(command.into(), app, cx).flex_1().truncate().text_color(app.text_muted).line_through());
        h_flex()
            .w_full()
            .min_h(px(32.))
            .px(px(12.))
            .gap(px(8.))
            .child(widgets::muted(says, app).flex_none())
            .child(h_flex().flex_1().min_w_0().children(command))
            .child(widgets::button("take-back", t(cx, "Undo"), Look::Plain, true, app).on_click(cx.listener(|this, _, window, cx| this.take_back(window, cx))))
            .into_any_element()
    }

    /// Says that the last change to this list is not saved, right behind it: the top of the page may be far away.
    fn failure(&self, list: CommandList, app: &AppTheme, cx: &mut Context<Self>) -> Option<(usize, AnyElement)> {
        let (what, detail) = self.error.clone().filter(|(what, _)| *what == UNSAVED)?;
        let change = self.waiting.last().filter(|change| change.list == list)?;
        let ready = self.core.is_some();
        let again = widgets::button("save-again", t(cx, "Try again"), Look::Plain, ready, app)
            .when(ready, |button| button.on_click(cx.listener(|this, _, _, cx| this.save(cx))));
        let discard = widgets::button("discard-changes", t(cx, "Discard"), Look::Plain, true, app).on_click(cx.listener(|this, _, _, cx| this.discard(cx)));
        let says = div().flex_1().min_w(px(200.)).child(widgets::error_notice(t(cx, what), Some(detail), app).px(px(0.)).py(px(0.)).bg(transparent_black()));
        let line = h_flex().w_full().flex_wrap().my(px(4.)).px(px(12.)).py(px(8.)).gap(px(8.)).rounded(app.radius_md).bg(app.danger_wash);
        let line = line.child(says).child(h_flex().flex_none().gap(px(8.)).child(again).child(discard));
        Some((change.at + change.into.len(), line.into_any_element()))
    }

    /// The last line of a list, which begins a new rule.
    fn adder(&self, list: CommandList, rows: usize, reveal: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let has_keys = self.row[number(list)] >= rows;
        let ring = app.border_strong;
        h_flex()
            .id("add")
            .relative()
            .w_full()
            .min_h(px(32.))
            .px(px(12.))
            .gap(px(8.))
            .rounded(app.radius_md)
            .border_1()
            .border_color(transparent_black())
            .cursor_pointer()
            .text_size(app.font_ui)
            .line_height(app.line_ui)
            .text_color(app.text_muted)
            .hover(|style| style.bg(app.hover).text_color(app.text))
            .when(has_keys, |line| line.track_focus(&self.keys[number(list)]).focus_visible(move |style| style.border_color(ring)))
            .child(Icon::new(IconName::Plus).size(px(14.)))
            .child(t(cx, "Add a command"))
            .on_click(cx.listener(move |this, _, window, cx| this.add(list, window, cx)))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "up" {
                    cx.stop_propagation();
                    this.step(list, false, cx);
                }
            }))
            .children(reveal.then(|| self.shows_itself()))
            .into_any_element()
    }

    pub(super) fn list(&self, list: CommandList, reveal: Option<Spot>, window: &Window, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let words = words(list);
        let entries = self.page.entries(list);
        let count = entries.len();
        let marks = &self.marks[number(list)];
        // A new rule that is being written moves the ones behind it by one place in what the core was asked about.
        let written = self.written.filter(|(of, _)| *of == list).map(|(_, at)| at);
        let is_new = self.editor.as_ref().is_some_and(|editor| editor.was.is_none());
        let mark_at = |place: usize| marks.iter().find(|(at, _)| *at == place).map(|(_, mark)| mark);
        let editor = self.editor.as_ref().filter(|editor| editor.list == list);
        let edited =
            |mark: Option<&Mark>, cx: &mut Context<Self>| editor.map(|editor| self.editor(editor, mark, reveal == Some(Spot::Editor), window, app, cx));
        let undo = self.undo.last().filter(|undo| undo.back.list == list);
        let mut undo_line = undo.map(|undo| (undo.back.at + undo.back.out.len(), self.undo_line(undo, app, cx)));
        let mut failure = self.failure(list, app, cx);
        let mut new = is_new.then_some(written).flatten();
        let mut rows = Vec::new();
        for (row, entry) in entries.into_iter().enumerate() {
            rows.extend(undo_line.take_if(|(at, _)| entry.at >= *at).map(|(_, line)| line));
            rows.extend(failure.take_if(|(at, _)| entry.at >= *at).map(|(_, line)| line));
            if let Some(at) = new.take_if(|at| entry.at >= *at) {
                rows.extend(edited(mark_at(at), cx));
            }
            let is_moved = is_new && written.is_some_and(|at| entry.at >= at);
            let mark = mark_at(entry.at + usize::from(is_moved));
            if !is_new && written == Some(entry.at) {
                rows.extend(edited(mark, cx));
                continue;
            }
            let reveal = reveal == Some(Spot::Row(list)) && self.row[number(list)] == row;
            rows.push(self.row((list, row), entry, mark, reveal, app, cx));
        }
        rows.extend(undo_line.into_iter().chain(failure).map(|(_, line)| line));
        if let Some(at) = new {
            rows.extend(edited(mark_at(at), cx));
        }
        if rows.is_empty() {
            rows.push(widgets::muted(t(cx, words.example), app).px(px(12.)).py(px(8.)).into_any_element());
        }
        // While one is written at the end of the list, the line would stand there twice.
        let writes_last = is_new && written.is_some_and(|at| at >= self.page.long(list));
        if !writes_last {
            let reveal = reveal == Some(Spot::Row(list)) && self.row[number(list)] >= count;
            rows.push(self.adder(list, count, reveal, app, cx));
        }
        let broken = self.page.is_broken(list).then(|| {
            let says = t(cx, "What the settings file has here is no list, so it has no effect. The first command that you add takes its place.");
            widgets::warning_notice(says, app)
        });
        let total = (count > 0).then(|| widgets::muted(count.to_string(), app).text_size(app.font_ui).line_height(app.line_ui));
        let title = div().text_size(app.font_body).line_height(app.line_ui).font_weight(fonts::TITLE).text_color(app.text).child(t(cx, words.title));
        let id = match list {
            CommandList::Allow => "allowed-commands",
            CommandList::Deny => "forbidden-commands",
        };
        v_flex()
            .w_full()
            .pt(px(8.))
            .gap(px(10.))
            .child(v_flex().w_full().gap(px(4.)).child(h_flex().gap(px(8.)).child(title).children(total)).child(widgets::muted(t(cx, words.about), app)))
            .children(broken)
            .child(widgets::card(Vec::new(), app).px(px(7.)).py(px(7.)).child(v_flex().id(id).w_full().gap(px(1.)).children(rows)))
            .child(widgets::muted(t(cx, words.know), app).px(px(4.)))
    }
}

impl Render for CommandRulesPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let page = v_flex().w_full().gap(px(20.));
        // What could not be saved is told in the list where it was changed.
        let error = self.error.clone().filter(|(what, _)| *what != UNSAVED);
        let error = error.map(|(what, detail)| widgets::error_notice(t(cx, what), Some(detail), &app));
        let about = widgets::muted(t(cx, "Both lists always apply, whether auto mode is on or off."), &app);
        let page = page.child(v_flex().w_full().gap(px(12.)).child(about).children(error));
        if self.held.is_none() {
            let waits = t(cx, if self.core.is_some() { "Loading…" } else { "Not connected" });
            let waits = self.error.is_none().then(|| widgets::card(vec![div().py(px(20.)).child(widgets::muted(waits, &app)).into_any_element()], &app));
            return page.children(waits);
        }
        let missing = self.missing.clone().map(|rule| {
            let says = t(cx, "This rule is not on the list any more.");
            let rule = code(rule.into(), &app, cx).text_color(app.text_soft).into_any_element();
            widgets::notice("missing-rule", Weight::Quiet, says, [rule], &app)
        });
        let reveal = self.reveal.take();
        if let Some(list) = self.led.take() {
            let keys = self.keys[number(list)].clone();
            // The page has just been given the keys itself, when one comes to it from elsewhere.
            window.defer(cx, move |window, cx| keys.focus(window, cx));
        }
        let trial = self.trial(window, &app, cx);
        let lists = LISTS.map(|list| self.list(list, reveal, window, &app, cx));
        page.children(missing).child(trial).children(lists)
    }
}

#[cfg(test)]
mod tests {
    use mixdog_protocol::command_rules::RuleFault;

    use super::{LISTS, Mark, mark_words, words};
    use crate::command_rules::{UNREAD, UNSAVED};
    use crate::strings::tests::untranslated;

    #[test]
    fn the_words_kept_in_tables_are_in_the_catalogs() {
        let faults = [RuleFault::Shape, RuleFault::OpenQuote, RuleFault::NotOneCommand, RuleFault::NoProgram].map(Mark::Fault);
        let marks: Vec<Mark> = faults.into_iter().chain([Mark::Everything, Mark::Double, Mark::Overruled("x".into()), Mark::AlsoAllowed]).collect();
        let marks = LISTS.iter().flat_map(|list| marks.iter().map(|mark| mark_words(mark, *list).0));
        let around = LISTS.iter().map(|list| words(*list)).flat_map(|words| [words.title, words.about, words.example, words.know]);
        let missing = untranslated(marks.chain(around).chain([UNREAD, UNSAVED]));
        assert!(missing.is_empty(), "{missing:?}");
    }
}
