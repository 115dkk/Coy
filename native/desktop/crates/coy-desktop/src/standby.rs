//! Waiting in the tray (docs/adr/0033, decisions 6 to 8 and 11): what becomes of Coy when the last window is closed, the icon by which one that
//! has no window is seen, and whether Coy begins like that when the person signs in to the computer.
//!
//! It waits only where it can be seen. Where there is no tray, or the icon could not be put there, closing quits. If the tray goes away from a
//! Coy that waits, that shows its window.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use coy_home::SignIn;
use coy_i18n::Arg;
use coy_presentation::listing;
use coy_standby::tray::{Act, Face, Heard, Line, Tray};
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::unbounded_channel;

use crate::confirm::{self, Choice};
use crate::connection::LinkStatus;
use crate::prefs::Prefs;
use crate::program::Program;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::updates::start;
use crate::widgets::{self, Look};
use crate::{APP_ID, fonts, leaving, smoke, windows, workbench};

/// So long there may be no tray before a Coy without a window shows one. A panel that starts again takes a moment, and at the sign-in it may come
/// after Coy.
const WITHOUT_A_TRAY: Duration = Duration::from_secs(30);
/// So long after its last window Coy keeps what windows need: somebody may have closed it by mistake.
const RESTS_AFTER: Duration = Duration::from_secs(10);

/// What closing the last window does. The person has said so.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WhenClosed {
    Wait,
    Quit,
}

impl WhenClosed {
    /// A choice that only a later version knows is as none.
    pub fn leniently<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<Self>, D::Error> {
        Ok(serde_json::from_value(serde_json::Value::deserialize(from)?).ok())
    }
}

/// Mixdog's catalogues have these two, with its name in the place of Coy's.
const OPEN: &str = "Open Coy";
pub const QUIT: &str = "Quit Coy";

/// Each with its name and what it means.
const WAYS: [(WhenClosed, &str, &str); 2] = [
    (WhenClosed::Wait, "Wait in the tray", "Tasks, notifications and the connection to your phone go on after the window is closed."),
    (WhenClosed::Quit, QUIT, "Everything that is running ends."),
];
const TITLE: &str = "What closing the window does";
const LATER: &str = "You can change this in Settings, General.";
const NO_TRAY: &str = "This desktop shows no tray icons, so Coy quits when you close the window.";
const AT_SIGN_IN: (&str, &str) = ("Start in the tray at sign-in", "When you sign in to the computer, Coy starts without a window and waits in the tray.");

#[derive(Default)]
struct Standby {
    tray: Option<Tray>,
    can: bool,
    /// There is no window, and Coy goes on.
    waits: bool,
    /// The person is asked what closing the window does.
    asks: bool,
    shown: Option<Face>,
    /// The tray went away, and this looks whether it comes back.
    lost: Option<Task<()>>,
    /// Lets go of what only windows need, when none has opened for a moment.
    rests: Option<Task<()>>,
    /// Whether Coy starts at the sign-in, as the system has it. It is read when somebody looks at it.
    at_sign_in: bool,
    error: Option<SharedString>,
    _follows: Vec<Subscription>,
    _hears: Option<Task<()>>,
}

impl Global for Standby {}

/// Looks for a tray from now on. With `hidden` this start has no window.
pub fn begin(hidden: bool, cx: &mut App) {
    // The check of a release leaves the desktop as it is.
    if smoke::active() {
        return;
    }
    let (tell, mut told) = unbounded_channel();
    let tray = Tray::follow("Coy", move |heard| drop(tell.send(heard)));
    let tray = tray.inspect_err(|error| log::warn!("nobody looks for a tray: {error}")).ok();
    let hears = cx.spawn(async move |cx| {
        while let Some(heard) = told.recv().await {
            cx.update(|cx| hear(heard, cx));
        }
    });
    let program = Program::of(cx);
    let follows = vec![cx.observe(&program, |_, cx| refresh(cx)), cx.observe_global::<Prefs>(refresh)];
    cx.set_global(Standby { tray, waits: hidden, _follows: follows, _hears: Some(hears), ..Standby::default() });
    refresh(cx);
    look_for_the_tray(cx);
}

fn hear(heard: Heard, cx: &mut App) {
    match heard {
        Heard::Can(can) => {
            cx.global_mut::<Standby>().can = can;
            refresh(cx);
            look_for_the_tray(cx);
        }
        Heard::Ends => leaving::quit_unasked(cx),
        Heard::Act(act, token) => match act {
            Act::Open => windows::show(token, cx).detach(),
            Act::Answer => match who_waits(cx) {
                Some(thread) => windows::show_session(&thread, token, cx),
                None => windows::show(token, cx).detach(),
            },
            Act::NewTask => windows::begin_a_task(token, cx),
            Act::NewWindow if windows::front(cx).is_some() => windows::open_another(cx),
            Act::NewWindow => windows::show(token, cx).detach(),
            Act::QuitNow => leaving::go(cx),
            Act::Last if leaving::waits_to_quit(cx) => leaving::stay_open(cx),
            Act::Last => leaving::quit(cx),
        },
    }
}

/// A Coy without a window that nobody can see any more shows its window.
fn look_for_the_tray(cx: &mut App) {
    let standby = cx.global_mut::<Standby>();
    standby.lost = None;
    if standby.can || !standby.waits {
        return;
    }
    let lost = cx.spawn(async move |cx| {
        cx.background_executor().timer(WITHOUT_A_TRAY).await;
        let shown = cx.update(|cx| {
            let standby = cx.global::<Standby>();
            (standby.waits && !standby.can).then(|| {
                log::info!("there is no tray to wait in");
                windows::show(None, cx)
            })
        });
        if let Some(shown) = shown {
            shown.await;
        }
    });
    cx.global_mut::<Standby>().lost = Some(lost);
}

/// A window is there.
pub fn is_seen(cx: &mut App) {
    if let Some(standby) = cx.try_global::<Standby>()
        && standby.waits
    {
        cx.global_mut::<Standby>().waits = false;
        refresh(cx);
    }
}

/// The last window has gone. Whoever closes it is asked before, so nobody is asked here.
pub fn last_window_closed(cx: &mut App) {
    if leaving::is_under_way(cx) || windows::are_on_their_way(cx) {
        return;
    }
    if waits_when_closed(cx) || cx.try_global::<Standby>().is_some_and(|standby| standby.waits) {
        cx.global_mut::<Standby>().waits = true;
        refresh(cx);
        look_for_the_tray(cx);
        let rests = cx.spawn(async move |cx| {
            cx.background_executor().timer(RESTS_AFTER).await;
            cx.update(|cx| {
                if is_unseen(cx) {
                    windows::rest(cx);
                }
            });
        });
        cx.global_mut::<Standby>().rests = Some(rests);
        // The next version may have been ready for a while.
        leaving::renew_unseen(cx);
    } else {
        leaving::go(cx);
    }
}

/// Whether Coy waits without a window, so that nobody sees what it does.
pub fn is_unseen(cx: &App) -> bool {
    cx.try_global::<Standby>().is_some_and(|standby| standby.waits) && cx.windows().is_empty() && !windows::are_on_their_way(cx)
}

fn can_wait(cx: &App) -> bool {
    cx.try_global::<Standby>().is_some_and(|standby| standby.can)
}

fn waits_when_closed(cx: &App) -> bool {
    can_wait(cx) && Prefs::get(cx).when_closed == Some(WhenClosed::Wait)
}

/// The person closes the last window. Gives back whether it can go now, and otherwise sees to what is to be done.
pub fn close_the_last(window: &mut Window, cx: &mut App) -> bool {
    match Prefs::get(cx).when_closed {
        Some(WhenClosed::Wait) if can_wait(cx) => return true,
        None if can_wait(cx) => ask(window, cx),
        _ => leaving::quit(cx),
    }
    false
}

/// At the first close. Neither of the two is chosen beforehand, or looks as if it were.
fn ask(window: &mut Window, cx: &mut App) {
    // It stands there already.
    if std::mem::replace(&mut cx.global_mut::<Standby>().asks, true) {
        return;
    }
    let more = |cx: &mut App| {
        let app = AppTheme::global(cx).clone();
        let line = |(_, name, about): (WhenClosed, &'static str, &'static str)| {
            let name = div().font_weight(fonts::LABEL).text_color(app.text).child(t(cx, name));
            v_flex().gap(px(2.)).text_size(app.font_ui).line_height(app.line_ui).child(name).child(widgets::muted(t(cx, about), &app))
        };
        let lines = WAYS.map(line);
        v_flex().pt(px(6.)).gap(px(12.)).children(lines).child(widgets::muted(t(cx, LATER), &app)).into_any_element()
    };
    let ways = [WAYS[1], WAYS[0]];
    let buttons = ways.iter().map(|(_, name, _)| (t(cx, name), ButtonVariant::Default)).collect();
    let choice = Choice { title: t(cx, TITLE), about: SharedString::default(), more: Some(Rc::new(more)), ways: buttons };
    confirm::ask_for(choice, window, cx, move |at, window, cx| {
        cx.global_mut::<Standby>().asks = false;
        if let Some(at) = at {
            Prefs::update(cx, |prefs| prefs.when_closed = Some(ways[at].0));
            window.defer(cx, workbench::close_window);
        }
    });
}

/// How many tasks work, and which of them wait for the person. An agent's own work is part of the task that has it.
pub fn at_work(cx: &App) -> (usize, Vec<String>) {
    let Some(program) = Program::now(cx).filter(|program| program.state().status == LinkStatus::Ready) else { return (0, Vec::new()) };
    let Some(core) = program.core() else { return (0, Vec::new()) };
    let (approvals, asking) = (core.model.approvals(), core.model.asking());
    let sessions = program.sessions();
    // Those of the automations are listed as well.
    let marks = sessions
        .listed()
        .into_iter()
        .chain(sessions.archived())
        .map(|session| (session, listing::marks(session, None, &approvals).and_commands(session.id.as_str(), &asking)));
    let (mut working, mut waiting) = (0, Vec::new());
    for (session, marks) in marks {
        if marks.waiting() {
            waiting.push(session.id.0.clone());
        } else if marks.working {
            working += 1;
        }
    }
    // What nobody lists waits too, as a question of a sub-agent.
    if waiting.is_empty() {
        waiting.extend(approvals.first().map(|approval| approval.thread_id().to_owned()));
        waiting.extend(asking.first().map(|prompt| prompt.thread_id.0.clone()));
    }
    (working, waiting)
}

fn who_waits(cx: &App) -> Option<String> {
    at_work(cx).1.into_iter().next()
}

/// What goes on, a line for each: the tasks that wait for the person, and those that work.
pub fn goes_on(cx: &App) -> Vec<(bool, SharedString)> {
    let (working, waiting) = at_work(cx);
    let line = |cx: &App, words: &str, count: usize| t_with(cx, words, &[("count", Arg::Int(count as i64))]);
    let waits = (!waiting.is_empty()).then(|| (true, line(cx, "Waiting for you: {{count}}", waiting.len())));
    let works = (working > 0).then(|| (false, line(cx, "Tasks running: {{count}}", working)));
    waits.into_iter().chain(works).collect()
}

/// Has the icon show what is so now. It is there where closing the window means to wait, so that the person knows it before, and while Coy waits.
pub fn refresh(cx: &mut App) {
    let Some(standby) = cx.try_global::<Standby>() else { return };
    let wanted = !leaving::is_going(cx) && (standby.waits || Prefs::get(cx).when_closed == Some(WhenClosed::Wait));
    let face = wanted.then(|| face(cx));
    // Whoever follows this hears of what has changed, and of nothing else.
    if cx.global::<Standby>().shown != face {
        let standby = cx.global_mut::<Standby>();
        standby.shown.clone_from(&face);
        if let Some(tray) = &standby.tray {
            tray.show(face);
        }
    }
}

fn face(cx: &App) -> Face {
    let goes_on = goes_on(cx);
    let quits = leaving::waits_to_quit(cx);
    let does = |cx: &App, act: Act, words: &str| Line::Does(act, t(cx, words).to_string());
    let mut menu: Vec<Line> = Vec::new();
    menu.extend(quits.then(|| Line::Says(t(cx, leaving::WHEN_DONE).to_string())));
    menu.extend(goes_on.iter().map(|(waits, line)| if *waits { Line::Does(Act::Answer, line.to_string()) } else { Line::Says(line.to_string()) }));
    menu.extend((!menu.is_empty()).then_some(Line::Rule));
    menu.extend([does(cx, Act::Open, OPEN), does(cx, Act::NewTask, "New task"), does(cx, Act::NewWindow, "New window"), Line::Rule]);
    if quits {
        menu.extend([does(cx, Act::QuitNow, "Quit now"), does(cx, Act::Last, "Do not quit")]);
    } else {
        menu.push(does(cx, Act::Last, QUIT));
    }
    let tooltip = std::iter::once("Coy".to_owned()).chain(goes_on.iter().map(|(_, line)| line.to_string())).collect::<Vec<_>>().join("\n");
    Face { tooltip, marked: goes_on.iter().any(|(waits, _)| *waits), menu }
}

/// The program that starts at the sign-in: the starter, which finds the newest version, or this one where Coy was not installed.
fn starter() -> Option<PathBuf> {
    let home = start::here().and_then(|here| here.home.as_ref());
    home.and_then(|home| coy_standby::programs(home).into_iter().next()).or_else(|| std::env::current_exe().ok())
}

/// Reads whether Coy starts at the sign-in: the person may have changed it in the settings of their system.
pub fn read_again(cx: &mut App) {
    if cx.has_global::<Standby>() {
        let is_on = SignIn::usual("Coy", APP_ID).zip(starter()).is_some_and(|(sign_in, starter)| sign_in.is_on(&starter));
        let standby = cx.global_mut::<Standby>();
        (standby.at_sign_in, standby.error) = (is_on, None);
    }
}

fn start_at_sign_in(on: bool, cx: &mut App) {
    let Some((sign_in, starter)) = SignIn::usual("Coy", APP_ID).zip(starter()) else { return };
    let done = if on { sign_in.switch_on(&starter) } else { sign_in.switch_off(&starter) };
    read_again(cx);
    if let Err(error) = done {
        log::warn!("the start at the sign-in: {error}");
        cx.global_mut::<Standby>().error = Some(error.to_string().into());
    }
}

/// Settings, General.
pub fn group(app: &AppTheme, cx: &App) -> Option<Div> {
    let standby = cx.try_global::<Standby>()?;
    let held = Prefs::get(cx).when_closed;
    let buttons = WAYS.iter().enumerate().map(|(at, (way, name, _))| {
        let on = if standby.can { held == Some(*way) } else { *way == WhenClosed::Quit };
        let press = *way;
        widgets::button(("when-closed", at), t(cx, name), if on { Look::Primary } else { Look::Plain }, standby.can, app)
            .when(standby.can && !on, |button| button.on_click(move |_, _, cx| Prefs::update(cx, |prefs| prefs.when_closed = Some(press))))
    });
    let buttons = h_flex().flex_wrap().gap(px(6.)).children(buttons);
    let about = match held {
        _ if !standby.can => t(cx, NO_TRAY),
        Some(way) => t(cx, WAYS[usize::from(way == WhenClosed::Quit)].2),
        None => t(cx, "A question opens when you close the last window."),
    };
    let sign_in = Switch::new("at-sign-in").checked(standby.at_sign_in).disabled(!standby.can && !standby.at_sign_in);
    let sign_in = sign_in.on_click(|on: &bool, _, cx| start_at_sign_in(*on, cx));
    let rows = vec![
        widgets::wrapping_setting(t(cx, TITLE), about, buttons, false, app),
        widgets::setting(t(cx, AT_SIGN_IN.0), Some(t(cx, AT_SIGN_IN.1)), sign_in, true, app),
    ];
    let error = standby.error.clone();
    let error = error.map(|error| widgets::error_notice(t(cx, "Could not change what starts at sign-in. Try again."), Some(error), app));
    Some(v_flex().w_full().gap(px(8.)).children(error).child(widgets::group(t(cx, "Window and tray"), None, rows, app)))
}

/// Has the page follow what it shows of this.
pub fn follow<T: 'static>(cx: &mut Context<T>) -> [Subscription; 2] {
    [cx.observe_global::<Standby>(|_, cx| cx.notify()), cx.observe_global::<Prefs>(|_, cx| cx.notify())]
}

#[cfg(test)]
mod tests {
    use super::{AT_SIGN_IN, LATER, NO_TRAY, OPEN, TITLE, WAYS, WhenClosed};
    use crate::import_gate::DesktopPrefs;

    #[test]
    fn a_choice_that_this_version_does_not_know_is_as_none() {
        let read = |text: &str| serde_json::from_str::<DesktopPrefs>(text).unwrap().when_closed;
        assert_eq!(read(r#"{ "whenClosed": "wait" }"#), Some(WhenClosed::Wait));
        assert_eq!(read(r#"{ "whenClosed": "sleep", "onboardingStep": 2 }"#), None);
        assert_eq!(read("{}"), None);
    }

    #[test]
    fn what_it_says_is_in_the_catalogs() {
        let of_ways = WAYS.iter().flat_map(|(_, name, about)| [*name, *about]);
        let words = of_ways.chain([OPEN, TITLE, LATER, NO_TRAY, AT_SIGN_IN.0, AT_SIGN_IN.1]);
        assert_eq!(crate::strings::tests::untranslated(words), Vec::<String>::new());
    }
}
