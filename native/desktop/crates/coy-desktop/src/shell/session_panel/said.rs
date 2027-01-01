//! What was said in the sessions: the button that asks for it, and under it the passages that were found, each with its session and who
//! said it. A click goes to the message. Here too is what the quick opening needs of the window.

use super::*;
use crate::commands::{self, Command};
use crate::import_talks;
use crate::session_search::Said;
use crate::strings::local_time;
use crate::transcript::Goal;
use crate::widgets::{self, Fact, Look, button, fact};

/// `text` with what matches in the accent's ink, as the list over the message field shows it.
pub(super) fn marked(text: SharedString, needles: &[Needle], app: &AppTheme) -> AnyElement {
    let marks = if needles.is_empty() { Vec::new() } else { found::marks(&text, needles) };
    if marks.is_empty() {
        return text.into_any_element();
    }
    let ink = HighlightStyle { color: Some(app.accent_ink), font_weight: Some(fonts::TITLE), ..HighlightStyle::default() };
    StyledText::new(text).with_highlights(marks.into_iter().map(|range| (range, ink))).into_any_element()
}

/// The line `by` further than `marked` among `count` of them; `None` is the field above them.
fn moved(marked: Option<usize>, by: isize, count: usize) -> Option<usize> {
    let from = marked.map_or(-1, |at| at as isize);
    usize::try_from((from + by).min(count as isize - 1)).ok()
}

impl Shell {
    /// The shell of a window. Not while the shell itself is busy.
    pub(crate) fn of(window: &Window, cx: &App) -> Option<Entity<Shell>> {
        window.root::<gpui_kit::base::Root>()??.read(cx).view().clone().downcast::<Shell>().ok()
    }

    pub(crate) fn core(&self) -> Option<Core> {
        self.core.clone()
    }

    /// Asks the core for what is typed over the sessions.
    pub(crate) fn search_said(&mut self, cx: &mut Context<Self>) {
        if let Some(core) = &self.core {
            SessionSearch::of(cx).update(cx, |search, cx| search.ask(core, cx));
        }
    }

    /// Whether a passage is shown: a session that is in no list is a sub-agent's, or gone.
    fn lists(&self, hit: &Said, search: &SessionSearch) -> bool {
        let listed = self.sessions.get(&hit.thread).is_some_and(|session| session.agent_session != Some(true) && session.parent_thread_id.is_none());
        let archived = self.sessions.is_archived(&hit.thread);
        listed && if self.in_archive { archived } else { search.with_archived() || !archived }
    }

    /// The sessions of the panel and, once it was asked for, what was said, in the order in which they stand.
    fn found(&self, cx: &mut Context<Self>) -> (Vec<String>, Vec<Said>) {
        let titles = self.panel_sessions(cx).into_iter().map(|session| session.id.0.clone()).collect();
        let search = SessionSearch::of(cx);
        let search = search.read(cx);
        let hits = search.answered().and_then(|answered| answered.hits.as_ref());
        (titles, hits.into_iter().flatten().filter(|hit| self.lists(hit, search)).cloned().collect())
    }

    /// The arrows go over the titles and on into what was said. Above the first line is the field.
    pub(crate) fn mark_session(&mut self, by: isize, cx: &mut Context<Self>) {
        let (titles, hits) = self.found(cx);
        SessionSearch::of(cx).update(cx, |search, cx| {
            search.marked = moved(search.marked, by, titles.len() + hits.len());
            match search.marked {
                Some(at) if at < titles.len() => search.titles.scroll_to_item(at, ScrollStrategy::Nearest),
                Some(at) => search.passages.scroll_to_item(at - titles.len()),
                None => {}
            }
            cx.notify();
        });
    }

    pub(crate) fn open_marked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = SessionSearch::of(cx).read(cx).marked else { return };
        let (titles, hits) = self.found(cx);
        if let Some(thread) = titles.get(at) {
            return self.open_session(thread.clone(), window, cx);
        }
        if let Some(hit) = hits.get(at - titles.len()) {
            let words = SessionSearch::of(cx).read(cx).needles().to_vec();
            self.go_to_said(hit, self.title_of(&hit.thread, cx), words, window, cx);
        }
    }

    /// The part of the panel under the `titles` while something is looked for.
    pub(super) fn said(&self, search: &Entity<SessionSearch>, titles: usize, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let search = search.read(cx);
        let line =
            |words: SharedString| div().px(px(12.)).py(px(8.)).text_size(app.font_meta).line_height(app.line_meta).text_color(app.text_muted).child(words);
        let needles = search.needles().to_vec();
        let Some(answered) = search.answered() else {
            if search.is_asking() {
                let mark = WorkingMark::new(app.status_running).with_size(gpui_kit::component::Size::XSmall);
                return h_flex().flex_none().child(div().pl(px(12.)).child(mark)).child(line(t(cx, "Searching…"))).into_any_element();
            }
            let label = t(cx, "Search in what was said");
            let ask = button("search-said", label, Look::Plain, self.core.is_some(), app).w_full();
            let ask = ask.when(self.core.is_some(), |ask| ask.on_click(cx.listener(|this, _, _, cx| this.search_said(cx))));
            return div().w_full().flex_none().p(px(4.)).pt(px(8.)).child(ask).into_any_element();
        };
        let Some(hits) = &answered.hits else {
            return line(t(cx, "The conversations cannot be searched at the moment.")).into_any_element();
        };
        let hits: Vec<Said> = hits.iter().filter(|hit| self.lists(hit, search)).cloned().collect();
        let heading =
            div().px(px(12.)).pt(px(10.)).pb(px(4.)).flex_none().text_size(app.font_meta).text_color(app.text_muted).child(t(cx, "In the conversations"));
        if hits.is_empty() {
            let none = t(cx, answered.nothing());
            return v_flex().w_full().flex_1().min_h_0().child(heading).child(line(none)).into_any_element();
        }
        let (marked, scroll) = (search.marked.and_then(|marked| marked.checked_sub(titles)), search.passages.clone());
        let hits = hits.into_iter().enumerate();
        let hits: Vec<_> = hits.map(|(at, hit)| self.said_line(at, hit, marked == Some(at), &needles, app, cx).into_any_element()).collect();
        let list = v_flex().id("said").flex_1().min_h_0().w_full().overflow_y_scroll().track_scroll(&scroll).pb(px(8.)).children(hits);
        v_flex().w_full().flex_1().min_h_0().child(heading).child(list).into_any_element()
    }

    fn said_line(&self, at: usize, hit: Said, chosen: bool, needles: &[Needle], app: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self.title_of(&hit.thread, cx);
        // The message knows better: another agent can write in the person's place.
        let own = hit.message.as_ref().map(|message| message.own).or(hit.own);
        let who = own.map(|own| t(cx, if own { "You" } else { "Agent" }));
        let when = hit.message.as_ref().and_then(|message| local_time(&cx.global::<I18n>().0, message.at?)).map(|time| time.full);
        let archived = self.sessions.is_archived(&hit.thread).then(|| t(cx, "Archived"));
        let about: Vec<Fact> = who.into_iter().chain(when.map(SharedString::from)).chain(archived).map(fact).collect();
        let shown = title.clone();
        let words = needles.to_vec();
        v_flex()
            .id(("said", at))
            .w_full()
            .flex_none()
            .px(px(12.))
            .py(px(6.))
            .gap(px(1.))
            .rounded(app.radius_lg)
            .cursor_pointer()
            .when(chosen, |line| line.bg(app.row_selected))
            .hover(|style| style.bg(if chosen { app.row_selected } else { app.row_hover }))
            .child(div().w_full().truncate().text_size(app.font_ui).line_height(app.line_ui).text_color(app.row_title).child(title))
            .when(!about.is_empty(), |line| {
                line.child(widgets::facts(about).w_full().text_size(app.font_micro).line_height(app.line_meta).text_color(app.text_muted))
            })
            .child(div().w_full().line_clamp(3).text_ellipsis().text_size(app.font_meta).line_height(app.line_meta).text_color(app.text_soft).child(marked(
                hit.snippet.clone().into(),
                needles,
                app,
            )))
            .on_click(cx.listener(move |this, _, window, cx| this.go_to_said(&hit, shown.clone(), words.clone(), window, cx)))
    }

    /// Shows the session at the message in which it was said.
    fn go_to_said(&mut self, hit: &Said, title: SharedString, words: Vec<Needle>, window: &mut Window, cx: &mut Context<Self>) {
        let goal = Goal { item: hit.item.clone(), words, message: hit.message.clone(), title, window: window.window_handle() };
        TranscriptView::expect(&hit.thread, goal, cx);
        self.show_session(hit.thread.clone(), window, cx);
        // One that is open already hears of it now, another once it is loaded.
        let open = self.tabs.iter().find(|tab| tab.thread_id.as_ref() == Some(&hit.thread)).and_then(|tab| tab.transcript.clone());
        if let Some(transcript) = open {
            transcript.update(cx, |transcript, cx| transcript.go_to_goal(cx));
        }
    }

    /// The sessions for the quick opening, each with its title and its project.
    pub(crate) fn sessions_to_open(&self, cx: &App) -> Vec<(String, SharedString, Option<String>)> {
        let lanes = self.core.as_ref().map(|core| core.model.lanes()).unwrap_or_default();
        let listed = self.sessions.listed();
        let named = project::differ(listed.iter().copied());
        let place = |summary: &ThreadSummary| listing::folder_of(summary).filter(|_| named).map(project::name);
        listed.into_iter().map(|summary| (summary.id.0.clone(), title_in(summary, &lanes, cx), place(summary))).collect()
    }

    pub(crate) fn open_session(&mut self, thread: String, window: &mut Window, cx: &mut Context<Self>) {
        self.show_page(Page::Sessions, cx);
        self.show_session(thread, window, cx);
        self.focus_message(window, cx);
    }

    pub(crate) fn focus_message(&self, window: &mut Window, cx: &mut App) {
        let Some(tab) = self.tabs.get(self.active) else { return };
        // Who comes to a conversation whose command waits for an answer comes to give it.
        let asked = tab.thread_id.as_deref().filter(|_| !self.is_written_in()).and_then(|thread| self.command_card(thread));
        match asked.filter(|card| card.read(cx).takes_keys()).cloned() {
            Some(card) => card.update(cx, |card, cx| card.take_keys(window, cx)),
            None => tab.composer.update(cx, |composer, cx| composer.focus(window, cx)),
        }
    }

    /// The commands that can be given now, as the message field offers them.
    pub(crate) fn commands_now(&self, cx: &App) -> Vec<&'static commands::Entry> {
        let Some(tab) = self.tabs.get(self.active) else { return Vec::new() };
        let ready = self.state.status == LinkStatus::Ready;
        let begun = tab.thread_id.as_ref();
        let can = |command: Command| match command {
            Command::NewTask | Command::Archived | Command::Automations | Command::Settings | Command::Page(_) | Command::Hooks => true,
            Command::ImportTalks => true,
            Command::Project => ready && begun.is_none(),
            Command::Compact => ready && begun.is_some(),
            Command::Context => begun.is_some_and(|thread| self.core.as_ref().is_some_and(|core| core.model.context(thread).is_some())),
            Command::Model | Command::Effort | Command::Goal => ready,
            Command::Daybreak => ready && tab.composer.read(cx).picker().read(cx).offers_daybreak(),
            Command::Ultracode => ready && self.ultracode_of(tab).is_some(),
            // It stands among the shortcuts, with its keys.
            Command::SideChat | Command::Dictation => false,
            // It is typed, and nothing else gives it.
            Command::Clear => false,
        };
        commands::ALL.iter().filter(|entry| can(entry.command)).collect()
    }

    /// Gives a command from elsewhere than the message field, whose text stays.
    pub(crate) fn run_command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        let Some(composer) = self.tabs.get(self.active).map(|tab| tab.composer.clone()) else { return };
        match command {
            Command::NewTask => return self.new_task(window, cx),
            Command::Settings => return self.show_page(Page::Settings, cx),
            Command::Automations => return self.show_automations(None, window, cx),
            Command::Page(category) => return self.show_settings(category, cx),
            Command::Hooks => return self.show_hooks(window, cx),
            Command::ImportTalks => return import_talks::open(window, cx),
            _ => self.show_page(Page::Sessions, cx),
        }
        // The list of the projects belongs to an empty field.
        if command == Command::Project && !composer.read(cx).text(cx).is_empty() {
            return self.pick_folder(composer, window, cx);
        }
        composer.update(cx, |composer, cx| {
            composer.focus(window, cx);
            composer.give(command, false, window, cx);
        });
        if command == Command::Archived {
            self.bench.update(cx, |bench, cx| {
                if bench.side() != Some(Side::Sessions) {
                    bench.press(Side::Sessions, window, cx);
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::moved;

    #[test]
    fn the_arrows_begin_at_the_field_and_come_back_to_it() {
        assert_eq!(moved(None, 1, 3), Some(0));
        assert_eq!(moved(Some(0), 1, 3), Some(1));
        assert_eq!(moved(Some(2), 1, 3), Some(2), "there is nothing below the last");
        assert_eq!(moved(Some(0), -1, 3), None);
        assert_eq!(moved(None, -1, 3), None);
        assert_eq!(moved(None, 1, 0), None);
        assert_eq!(moved(Some(7), 1, 3), Some(2), "the list has become shorter");
    }
}
