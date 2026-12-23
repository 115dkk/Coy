//! The runs of ultracode that go on, over the message field: a line each, with how far it is, its time and a button that stops it. A
//! run outlives the turn that started it, and then nothing else in the conversation moves. In the session of an agent that a run
//! started, the line says which run that is. A click on a line goes to the run's card.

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
use crate::working_mark::WorkingMark;

/// The height of a line, and how many are seen at once. More of them scroll.
const LINE: f32 = 28.;
const LINES: f32 = 4.;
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

    fn line(&self, id: impl Into<ElementId>, app: &AppTheme) -> Stateful<Div> {
        h_flex().id(id).w_full().h(px(LINE)).flex_none().gap(px(8.)).pl(px(8.)).rounded(app.radius_md).text_size(app.font_meta).text_color(app.text_muted)
    }

    fn run(&self, at: usize, app: &AppTheme, cx: &mut Context<Self>) -> Stateful<Div> {
        let GoesOn { run, shown } = &self.runs[at];
        let strings = cx.global::<I18n>().0;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as i64;
        let stopping = self.stopping.contains(&run.id);
        let (id, go) = (run.id.clone(), run.id.clone());
        let failed = run_words::failed(&strings, Progress::of_run(run));
        self.line(("run", at), app)
            .child(WorkingMark::new(app.status_running).with_size(Size::XSmall))
            .children((!self.narrow).then(|| div().flex_none().child(t(cx, "Ultracode"))))
            .child(div().min_w_0().flex_1().truncate().text_color(app.text_soft).child(run.name.clone()))
            .children(failed.map(|failed| div().flex_none().text_color(app.danger).child(failed)))
            // The mark's steps draw the time anew.
            .child(div().flex_none().child(run_words::outcome(&strings, run, stopping, now)))
            .child(stop_button("stop", stopping, app, cx).on_click(cx.listener(move |_, _, _, cx| {
                cx.stop_propagation();
                cx.emit(StripEvent::Stop(id.clone()));
            })))
            .when(*shown, |line| {
                line.cursor_pointer()
                    .hover(|style| style.bg(app.hover))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(StripEvent::Show { thread: None, run: go.clone() })))
            })
    }
}

impl Render for RunStrip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let works_for = self.works_for.clone().map(|WorksFor { thread, run, name }| {
            let words = t_with(cx, "An agent of the run “{{name}}”", &[("name", Arg::Str(&name))]);
            self.line("works-for", &app)
                .pr(px(8.))
                .cursor_pointer()
                .hover(|style| style.bg(app.hover))
                .child(Icon::new(Lucide::Network).size(px(14.)).flex_none().text_color(app.icon_muted))
                .child(div().min_w_0().flex_1().truncate().child(words))
                .child(div().flex_none().child(t(cx, "Go to the run")))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(StripEvent::Show { thread: Some(thread.clone()), run: run.clone() })))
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
