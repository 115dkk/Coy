//! The runs of ultracode that go on, over the message field: a line each, with how far it is, its time and a button that stops it. A
//! run outlives the turn that started it, and then nothing else in the conversation moves. In the session of an agent that a run
//! started, the line says which run that is. A click on a line goes to the run's card, and so does Enter on it.

use std::collections::HashSet;
use std::sync::Arc;

use coy_i18n::Arg;
use coy_presentation::{Progress, Run};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{Icon, Sizable, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::run_words;
use crate::strings::{I18n, t, t_with};
use crate::theme::AppTheme;
use crate::transcript::stop_button;
use crate::widgets::{self, fact};
use crate::working_mark::WorkingMark;

/// The height of a line, and how many are seen at once. More of them scroll.
const LINE: f32 = 30.;
const LINES: f32 = 4.;
/// The room that a line leaves round its button for the ring that says the keys are on it: what scrolls is cut off at its edges.
const RING: f32 = 3.;
/// Less wide than this, a line leaves out what its picture says as well.
const NARROW: Pixels = px(480.);

pub enum StripEvent {
    /// Goes to the card of a run, in the session that conducts it when that is another than this one.
    Show {
        thread: Option<String>,
        run: String,
    },
    Stop(String),
}

/// A run that goes on, and whether its card is among the loaded rows.
#[derive(Clone, PartialEq)]
pub struct GoesOn {
    pub run: Arc<Run>,
    pub shown: bool,
}

/// The run that the session's agent works for.
#[derive(Clone, PartialEq, Eq)]
pub struct WorksFor {
    pub thread: String,
    pub run: String,
    pub name: String,
}

#[derive(Default)]
pub struct RunStrip {
    runs: Vec<GoesOn>,
    stopping: HashSet<String>,
    works_for: Option<WorksFor>,
    narrow: bool,
}

impl EventEmitter<StripEvent> for RunStrip {}

impl RunStrip {
    pub fn set(&mut self, runs: Vec<GoesOn>, stopping: &HashSet<String>, works_for: Option<WorksFor>, cx: &mut Context<Self>) {
        if self.runs != runs || self.stopping != *stopping || self.works_for != works_for {
            (self.runs, self.works_for) = (runs, works_for);
            self.stopping.clone_from(stopping);
            cx.notify();
        }
    }

    /// What a line says, without its button. It fills the line, for a click on any of it goes to the run.
    fn words(&self, id: impl Into<ElementId>, app: &AppTheme) -> Stateful<Div> {
        let words = h_flex().id(id).flex_1().min_w_0().h_full().gap(px(8.)).px(px(7.)).rounded(app.radius_md).border_1().border_color(transparent_black());
        words.text_size(app.font_meta).text_color(app.text_muted)
    }

    /// The words lead to the run, by a click and by the keys.
    fn leads(words: Stateful<Div>, name: SharedString, app: &AppTheme, go: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div> {
        let ring = app.border_strong;
        let words = words.role(Role::Button).aria_label(name).tab_index(0).focus_visible(move |style| style.border_color(ring));
        words.cursor_pointer().hover(|style| style.bg(app.hover)).on_click(go)
    }

    fn run(&self, at: usize, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let GoesOn { run, shown } = &self.runs[at];
        let strings = cx.global::<I18n>().0;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as i64;
        let stopping = self.stopping.contains(&run.id);
        let (id, go) = (run.id.clone(), run.id.clone());
        let failed = run_words::failed(&strings, Progress::of_run(run));
        let words = self
            .words(("run", at), app)
            .child(WorkingMark::new(app.status_running).with_size(Size::XSmall))
            .children((!self.narrow).then(|| div().flex_none().child(t(cx, "Ultracode"))))
            .child(div().min_w_0().flex_1().truncate().text_color(app.text_soft).child(run.name.clone()))
            .children(failed.map(|failed| div().flex_none().pr(widgets::BETWEEN - px(8.)).text_color(app.danger).child(failed)))
            // The mark's steps draw the time anew.
            .child(widgets::facts_at_end(run_words::outcome(&strings, run, stopping, now).into_iter().map(fact)).flex_none())
            .when(*shown, |words| {
                let go = cx.listener(move |_, _: &ClickEvent, _, cx| cx.emit(StripEvent::Show { thread: None, run: go.clone() }));
                Self::leads(words, run.name.clone().into(), app, go)
            });
        let stop = stop_button(("stop", at), stopping, app, cx).on_click(cx.listener(move |_, _, _, cx| cx.emit(StripEvent::Stop(id.clone()))));
        h_flex().w_full().h(px(LINE)).flex_none().gap(px(RING)).pr(px(RING)).child(words).child(stop)
    }
}

impl Render for RunStrip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let works_for = self.works_for.clone().map(|WorksFor { thread, run, name }| {
            let (whose, there) = (t_with(cx, "An agent of the run “{{name}}”", &[("name", Arg::Str(&name))]), t(cx, "Go to the run"));
            let words = self
                .words("works-for", &app)
                .child(Icon::new(Lucide::Network).size(px(14.)).flex_none().text_color(app.icon_muted))
                .child(div().min_w_0().flex_1().truncate().child(whose))
                .child(div().flex_none().child(there.clone()));
            let go = cx.listener(move |_, _: &ClickEvent, _, cx| cx.emit(StripEvent::Show { thread: Some(thread.clone()), run: run.clone() }));
            h_flex().w_full().h(px(LINE)).flex_none().child(Self::leads(words, there, &app, go))
        });
        let lines: Vec<_> = (0..self.runs.len()).map(|at| self.run(at, &app, cx)).collect();
        let strip = cx.entity().downgrade();
        let measure = move |bounds: Bounds<Pixels>, _: &mut Window, cx: &mut App| {
            let _ = strip.update(cx, |strip, cx| {
                let narrow = bounds.size.width < NARROW;
                if strip.narrow != narrow {
                    strip.narrow = narrow;
                    cx.notify();
                }
            });
        };
        let measured = canvas(measure, |_, _, _, _| {}).absolute().size_full();
        v_flex().id("runs").relative().w_full().max_h(px(LINE * LINES)).overflow_y_scroll().child(measured).children(works_for).children(lines)
    }
}
