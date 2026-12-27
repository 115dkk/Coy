//! What the window does for the page of the automations: the cell on the rail, what the sessions of their agents do, the way from an automation to
//! its runs, and back from such a session to the automation.

use super::*;
use crate::automations::row::Now;
use crate::automations::{AutomationsEvent, AutomationsView, Offers};

impl Shell {
    pub(super) fn follow_automations(window: &mut Window, cx: &mut Context<Self>) -> (Entity<AutomationsView>, [Subscription; 3]) {
        let view = cx.new(AutomationsView::new);
        let asked = cx.subscribe_in(&view, window, |this, _, event: &AutomationsEvent, window, cx| match event {
            AutomationsEvent::Open(session) => {
                // One whose runs nobody has opened yet may not be listed.
                if this.sessions.get(session).is_some() {
                    this.show_session(session.clone(), window, cx);
                } else {
                    this.show_agents_session(session.clone(), window, cx);
                }
                this.show_page(Page::Sessions, cx);
                this.focus_message(window, cx);
            }
            AutomationsEvent::ReadModels => this.read_models(cx),
            AutomationsEvent::Providers => this.show_settings(Category::Providers, cx),
        });
        // Whether one is in trouble shows on the rail, and in a session of runs its name.
        let changed = cx.observe(&view, |_, _, cx| cx.notify());
        (view, [asked, changed, cx.observe_self(Self::tell_automations)])
    }

    /// Hands the page what the sessions of agents do.
    fn tell_automations(&mut self, cx: &mut Context<Self>) {
        let approvals = self.core.as_ref().map(|core| core.model.approvals()).unwrap_or_default();
        let asking = self.core.as_ref().map(|core| core.model.asking()).unwrap_or_default();
        let lanes = self.core.as_ref().map(|core| core.model.lanes()).unwrap_or_default();
        let homes = self.sessions.of_agents().map(|session| {
            let lane = lanes.iter().find(|lane| lane.thread_id == session.id.as_str());
            let marks = listing::marks(session, lane, &approvals).and_commands(session.id.as_str(), &asking);
            let does = marks.waiting() || marks.working;
            does.then(|| (session.id.0.clone(), if marks.waiting() { Now::Asks } else { Now::Runs }))
        });
        let sessions: HashMap<String, Now> = homes.flatten().collect();
        let view = self.automations.clone();
        cx.defer(move |cx| view.update(cx, |view, cx| view.set_sessions(sessions, cx)));
    }

    /// Hands the form what a new task is offered, while the page is seen.
    pub(super) fn offer_automations(&self, cx: &mut Context<Self>) {
        if self.page == Page::Automations {
            let offers = Offers {
                models: self.models.clone(),
                names: self.provider_names.clone(),
                route: self.default_route.clone(),
                place: self.place.clone(),
                recent: Rc::new(project::recent(self.sessions.listed(), &self.folders)),
            };
            self.automations.update(cx, |view, cx| view.offer(offers, cx));
        }
    }

    /// Shows the page, and on it the automation `name` when one is meant.
    pub(super) fn show_automations(&mut self, name: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        self.show_page(Page::Automations, cx);
        self.offer_automations(cx);
        self.automations.update(cx, |view, cx| {
            view.entered(window, cx);
            if name.is_some() {
                view.edit(name, window, cx);
            }
        });
    }

    /// The automation whose runs a session has, by its name.
    pub(super) fn automation_of(&self, session: &ThreadSummary, cx: &App) -> Option<String> {
        self.automations.read(cx).of_agent(session.agent_home.as_deref()?).map(|row| row.name.clone())
    }

    /// Where a session works. The core names no folder for one that has the runs of an automation, and each run is told the automation's.
    pub(super) fn place_of(&self, session: &ThreadSummary, cx: &App) -> Place {
        let automation = session.agent_home.as_deref().and_then(|agent| self.automations.read(cx).of_agent(agent));
        automation.map_or_else(|| Place::of(session), |row| row.folder.clone().map_or(Place::NoProject, Place::Folder))
    }

    pub(super) fn show_automation_of(&mut self, thread: String, _: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.sessions.get(&thread).and_then(|session| self.automation_of(session, cx));
        self.show_automations(name.as_deref(), window, cx);
    }

    /// Over the field of a session with runs: whose they are, and the way there.
    pub(super) fn automation_line(&self, thread: &str, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let name = self.automation_of(self.sessions.get(thread)?, cx)?;
        let (words, ring) = (t_with(cx, "The runs of the automation “{{name}}”", &[("name", Arg::Str(&name))]), app.border_strong);
        let line = h_flex().id("automation-of").w_full().h(px(30.)).mt(px(8.)).gap(px(8.)).px(px(7.)).rounded(app.radius_md);
        let line = line.border_1().border_color(transparent_black()).tab_index(0).focus_visible(move |style| style.border_color(ring));
        let line = line.role(Role::Button).aria_label(words.clone()).cursor_pointer().hover(|style| style.bg(app.hover));
        let line = line
            .text_size(app.font_meta)
            .text_color(app.text_muted)
            .child(Icon::new(gpui_kit::assets::IconName::CalendarClock).size(px(14.)).flex_none().text_color(app.icon_muted));
        let line = line.child(div().min_w_0().flex_1().truncate().child(words)).child(div().flex_none().child(t(cx, "Go to the automation")));
        Some(line.on_click(cx.listener(move |this, _, window, cx| this.show_automations(Some(&name), window, cx))).into_any_element())
    }
}
