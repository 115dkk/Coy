//! The Coy that runs does not answer (docs/adr/0033, decision 2). A start that finds it so is no second Coy: it is this small window, which says
//! what is the matter and can end the other one. If nobody knows which program has the lock, it says how the person can end that. It goes by itself
//! when the other one answers after all, or is gone.

#![allow(clippy::disallowed_methods, reason = "nothing else is done by this program, and what waits has a thread of its own")]

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use coy_i18n::Arg;
use coy_standby::{Look, Silent};
use gpui_kit::component::{TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::assets::CoyAssets;
use crate::prefs::Prefs;
use crate::strings::{self, t, t_with};
use crate::theme::{self, AppTheme};
use crate::widgets::{self, Look as Shape};
use crate::{APP_ID, fonts};

/// How often it is looked whether the other one answers after all.
const LOOKS: Duration = Duration::from_millis(200);
/// So long the other one may take to be gone. The system does that at once, unless the program waits for a disk or a driver.
const TO_BE_GONE: Duration = Duration::from_secs(5);
/// So long this window may take to come up. As long as this program runs, no other start asks the person.
const STUCK: Duration = Duration::from_secs(60);

/// What comes after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// The person leaves it as it is, or the other one has shown its window by now.
    Leave,
    /// The other one is gone, and Coy is to be started again.
    Again,
}

/// Asks the person, and comes back when the window is closed.
pub fn ask(other: Silent) -> Choice {
    let choice = Rc::new(Cell::new(Choice::Leave));
    let (chosen, there) = (choice.clone(), Arc::new(AtomicBool::new(false)));
    end_when_stuck(there.clone());
    gpui_kit::application().with_assets(CoyAssets).run(move |cx: &mut App| {
        if cx.graphical_environment().is_none() {
            eprintln!("coy-desktop: the Coy that runs does not answer");
            std::process::exit(1);
        }
        gpui_kit::init(cx);
        strings::install(strings::system_locale(), cx);
        cx.set_app_identity(APP_ID, "Coy");
        cx.set_global(Prefs::load());
        fonts::install(cx);
        theme::apply(theme::mode_for(Prefs::get(cx).appearance, cx.window_appearance()), cx);
        // By the size of the letters, which the person can change.
        let letter = AppTheme::global(cx).font_ui;
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(letter * 33., letter * 14.5), cx))),
            titlebar: Some(TitlebarOptions { title: Some("Coy".into()), ..TitleBar::title_bar_options() }),
            window_decorations: Some(WindowDecorations::Client),
            // A window manager puts it into the middle then.
            kind: WindowKind::Dialog,
            is_resizable: false,
            is_minimizable: false,
            app_id: Some(APP_ID.into()),
            ..TitleBar::window_options()
        };
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let opening = gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Question::new(other, chosen, window, cx)));
        cx.spawn(async move |cx| match opening.await {
            Ok(_) => there.store(true, Ordering::Release),
            Err(error) => {
                log::error!("the window did not open: {error:#}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.activate(true);
    });
    choice.get()
}

fn end_when_stuck(there: Arc<AtomicBool>) {
    let watch = move || {
        std::thread::sleep(STUCK);
        if !there.load(Ordering::Acquire) {
            eprintln!("coy-desktop: the Coy that runs does not answer, and there is no window to say so");
            std::process::exit(1);
        }
    };
    if let Err(error) = std::thread::Builder::new().name("coy-silent".into()).spawn(watch) {
        log::warn!("nothing ends this program if it hangs: {error}");
    }
}

struct Question {
    other: Silent,
    choice: Rc<Cell<Choice>>,
    /// Since when the other one is being ended.
    ends: Option<Instant>,
    /// Why that could not be done, in the system's words.
    error: Option<SharedString>,
    cancel: FocusHandle,
    _looks: Task<()>,
}

impl Question {
    fn new(other: Silent, choice: Rc<Cell<Choice>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Enter takes nothing away from anybody.
        let cancel = cx.focus_handle().tab_stop(true);
        window.focus(&cancel, cx);
        let looks = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(LOOKS).await;
                if this.update_in(cx, |question, window, cx| question.looks(window, cx)).is_err() {
                    break;
                }
            }
        });
        Self { other, choice, ends: None, error: None, cancel, _looks: looks }
    }

    fn looks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.other.look() {
            Look::Taken => self.goes(Choice::Leave, window),
            Look::Gone => self.goes(Choice::Again, window),
            Look::Silent if self.ends.is_some_and(|since| since.elapsed() > TO_BE_GONE) => self.stays(std::io::ErrorKind::TimedOut.into(), cx),
            Look::Silent => {}
        }
    }

    fn goes(&self, choice: Choice, window: &mut Window) {
        self.choice.set(choice);
        window.remove_window();
    }

    fn end(&mut self, cx: &mut Context<Self>) {
        (self.ends, self.error) = (Some(Instant::now()), None);
        if let Err(error) = self.other.end() {
            self.stays(error, cx);
        }
        cx.notify();
    }

    fn stays(&mut self, error: std::io::Error, cx: &mut Context<Self>) {
        (self.ends, self.error) = (None, Some(error.to_string().into()));
        cx.notify();
    }
}

impl Render for Question {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let known = self.other.can_be_ended();
        let title = if known { t(cx, "Coy is not responding") } else { t(cx, "Coy is already running") };
        let head = div().text_size(app.font_body).font_weight(fonts::TITLE).child(title);
        let about = if known {
            t(cx, "You can end it and start Coy again. Running tasks go on, but changes to files that you have not saved are lost.")
        } else {
            let program = [("program", Arg::Str(coy_release::PROGRAM))];
            t_with(cx, "It cannot be reached. End the process {{program}} in the task manager of your system, and Coy starts again.", &program)
        };
        let about = match &self.error {
            None => div().text_color(app.text_soft).child(about),
            Some(error) => widgets::error_notice(t(cx, "Coy could not be ended."), Some(error.clone()), &app),
        };
        let leave = if known { t(cx, "Cancel") } else { t(cx, "Close") };
        let leave = widgets::button("leave", leave, Shape::Plain, true, &app).track_focus(&self.cancel);
        let leave = leave.on_click(cx.listener(|this, _, window, _| this.goes(Choice::Leave, window)));
        let end = widgets::button("end", t(cx, "End and restart"), Shape::Primary, self.ends.is_none(), &app);
        let end = end.when(self.ends.is_none(), |end| end.on_click(cx.listener(|this, _, _, cx| this.end(cx))));
        v_flex()
            .size_full()
            .bg(app.window_band)
            .text_color(app.text)
            .text_size(app.font_ui)
            .line_height(app.line_ui)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, _| {
                if event.keystroke.key == "escape" {
                    this.goes(Choice::Leave, window);
                }
            }))
            .child(TitleBar::new().h(app.titlebar_height).bg(app.window_band).border_color(app.border_structure))
            .child(
                v_flex()
                    .flex_1()
                    .w_full()
                    .px(px(20.))
                    .pt(px(16.))
                    .pb(px(16.))
                    .gap(px(6.))
                    .child(head)
                    .child(about)
                    .child(div().flex_1())
                    .child(h_flex().w_full().gap(px(8.)).justify_end().child(leave).children(known.then_some(end))),
            )
    }
}
