//! How the program ends (docs/adr/0033, decision 9): all windows close together, once the documents of each can go, and nothing is lost of how
//! they stood. So Coy starts again for another version, and so it quits: then nothing of it is left, neither the core nor what works for it. Both
//! come at once when the person presses the button. Only when a task runs do they say whether to stop it or to wait for it. That is asked in the
//! window in front, or in a small one where Coy waits in the tray.

pub mod phone;

use std::sync::Arc;
use std::time::Duration;

use coy_i18n::Arg;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::*;
use mixdog_app_protocol::v2::reach::ReachState;
use mixdog_app_server_client::{CallOptions, ProtocolClient, engine::Client};
use mixdog_protocol::SectionName;
use serde_json::json;

use crate::confirm::{self, Choice};
use crate::connection::{self, Core, LinkStatus};
use crate::prefs::Prefs;
use crate::program::{Listing, Program};
use crate::shell::Shell;
use crate::small_window::{self, Asks};
use crate::strings::{t, t_with};
use crate::updates::state::Mark;
use crate::updates::{Updates, UpdatesEvent, WaitsFor, start};
use crate::widgets::Look;
use crate::{standby, windows, workbench};

/// How often it is looked whether the restart that the person wants can come.
const LOOKS: Duration = Duration::from_secs(2);
/// So often in a row nothing may be in the way before it comes: between two prompts that wait in a queue there is a moment without work.
const CALM: u32 = 2;
/// So long the core may take to say who needs Coy. Then the person is asked without it.
const ANSWERS: Duration = Duration::from_secs(1);

/// What the small window says, and the icon, while Coy waits for its tasks to quit.
pub const WHEN_DONE: &str = "Coy quits when the tasks are done";

/// Who needs a Coy that is open or waits: what it is called in the preferences, and what the person is told.
const NEEDS: [(&str, &str); 2] = [
    ("phone", "Your phone can connect to this computer only while Coy is open or waits in the tray."),
    ("automation", "Automations run only while Coy is open or waits in the tray."),
];

/// What the person is told of the tasks that run, and of the commands in the background, before Coy quits and before it starts again.
const QUITS: [&str; 2] = ["Tasks running: {{count}}. They stop if you quit now.", "Background commands running: {{count}}. They stop if you quit now."];
const RESTARTS: [&str; 2] =
    ["Tasks running: {{count}}. They stop if you restart now.", "Background commands running: {{count}}. They stop if you restart now."];

#[derive(Default)]
struct Leaving {
    /// Looks whether the restart can come, for as long as the person wants it.
    waiting: Option<Task<()>>,
    phone: phone::Restart,
    /// Looks whether a Coy that waits in the tray can become the next version.
    renews: Option<Task<()>>,
    /// Looks whether the tasks are done, with the small window that says so. The windows are closed.
    quits: Option<(Task<()>, Option<AnyWindowHandle>)>,
    /// The person is being asked.
    asks: bool,
    /// Nothing keeps the program any more.
    goes: bool,
    _hears: Vec<Subscription>,
}

impl Global for Leaving {}

/// Follows what a page asks for that is about newer versions, and what is in the way of it.
pub fn begin(cx: &mut App) {
    let (updates, program) = (Updates::of(cx), Program::of(cx));
    let hears = vec![
        cx.subscribe(&updates, |_, event: &UpdatesEvent, cx| match event {
            UpdatesEvent::Restart => restart(cx),
            UpdatesEvent::RestartLater => match in_the_way(cx).or_else(|| writes(cx)) {
                Some(in_the_way) => restart_when_done(in_the_way, cx),
                None => start_again(cx),
            },
            UpdatesEvent::Stay => stay(cx),
            UpdatesEvent::FellBack(_) => {}
        }),
        cx.observe(&updates, |_, cx| renew_unseen(cx)),
        cx.observe(&program, |_, cx| renew_unseen(cx)),
        cx.on_app_quit(|cx| {
            windows::keep_all(cx);
            std::future::ready(())
        }),
    ];
    cx.default_global::<Leaving>()._hears = hears;
}

/// Whether the person is in the middle of a sentence, in whichever window.
fn writes(cx: &App) -> Option<WaitsFor> {
    windows::all(cx).iter().any(|(_, shell)| shell.read(cx).is_written_in()).then_some(WaitsFor::Keys)
}

/// What has to end before Coy starts again by itself, or when the person wants to wait: that cuts off no turn, in whichever window or client it
/// runs, and asks no question away.
fn in_the_way(cx: &mut App) -> Option<WaitsFor> {
    let program = Program::of(cx).read(cx);
    let Some(core) = program.core().filter(|_| program.state().status == LinkStatus::Ready) else {
        // A core that has ended works on nothing. One that cannot be heard may.
        return (!program.state().status.ended()).then_some(WaitsFor::Core);
    };
    if !core.model.approvals().is_empty() || !core.model.asking().is_empty() {
        return Some(WaitsFor::Answer);
    }
    // Before the sessions are known, nobody can say whether one works.
    if program.listing() == Listing::Reading {
        return Some(WaitsFor::Core);
    }
    if program.sessions().working() || windows::all(cx).iter().any(|(_, shell)| shell.read(cx).starts_a_task()) {
        return Some(WaitsFor::Tasks);
    }
    // The core goes on for as long as one of them runs, and with it this version.
    let commands = core.section(SectionName::HostShellJobs, None);
    commands.is_some_and(|section| section["jobs"].as_array().is_some_and(|jobs| !jobs.is_empty())).then_some(WaitsFor::Commands)
}

/// Whether nobody would notice if Coy became the next version now: that is ready, and Coy waits without a window and without work.
fn can_renew(cx: &mut App) -> bool {
    let is_ready = matches!(Updates::of(cx).read(cx).seen().mark(), Some(Mark::Ready(version)) if start::can_be_tried(&version));
    is_ready
        && !cx.default_global::<Leaving>().phone.holds()
        && standby::is_unseen(cx)
        && !is_under_way(cx)
        && in_the_way(cx).is_none()
        && !start::others_are_open()
}

/// A Coy that is never closed would otherwise never change. The version that does not start is noted, so it is not ready any more after that.
pub fn renew_unseen(cx: &mut App) {
    if cx.default_global::<Leaving>().renews.is_some() || !can_renew(cx) {
        return;
    }
    let looks = cx.spawn(async move |cx| {
        let mut calm = 0;
        while calm < CALM {
            cx.background_executor().timer(LOOKS).await;
            if !cx.update(can_renew) {
                break;
            }
            calm += 1;
        }
        cx.update(|cx| {
            cx.default_global::<Leaving>().renews = None;
            if calm == CALM {
                log::info!("updates: the next version is ready, and nobody uses this one");
                start::give_way();
                shut(cx, |cx| cx.quit());
            }
        });
    });
    cx.default_global::<Leaving>().renews = Some(looks);
}

fn say(in_the_way: Option<WaitsFor>, cx: &mut App) {
    let updates = Updates::of(cx);
    if updates.read(cx).in_the_way != in_the_way {
        updates.update(cx, |updates, cx| {
            updates.in_the_way = in_the_way;
            cx.notify();
        });
    }
}

fn wait(waits: bool, cx: &mut App) {
    Updates::of(cx).update(cx, |updates, cx| {
        updates.waits = waits;
        cx.notify();
    });
}

/// The person has pressed "Restart", so Coy starts again now, however many windows it has. They are asked only when that would stop something.
fn restart(cx: &mut App) {
    let front = windows::front(cx);
    let (Some(about), Some((window, _))) = (what_stops(&RESTARTS, cx), front) else { return start_again(cx) };
    if is_under_way(cx) || std::mem::replace(&mut cx.default_global::<Leaving>().asks, true) {
        return;
    }
    let ways = [("Restart when the work is done", ButtonVariant::Primary), ("Stop and restart", ButtonVariant::Danger)];
    let ways = ways.map(|(label, look)| (t(cx, label), look)).into();
    let choice = Choice { title: t(cx, "Restart Coy"), about, more: None, ways };
    let asked = window.update(cx, |_, window, cx| {
        confirm::ask_for(choice, window, cx, |way, _, cx| {
            cx.default_global::<Leaving>().asks = false;
            match way {
                Some(0) => restart_when_done(in_the_way(cx).unwrap_or(WaitsFor::Tasks), cx),
                Some(_) => ask_all(cx, |cx| {
                    start::start_again();
                    go(cx);
                }),
                None => {}
            }
        });
    });
    if asked.is_err() {
        cx.default_global::<Leaving>().asks = false;
    }
}

/// Starts Coy again as soon as nothing is in the way any more. Until then the mark and About say what is.
fn restart_when_done(in_the_way: WaitsFor, cx: &mut App) {
    say(Some(in_the_way), cx);
    wait(true, cx);
    let waiting = cx.spawn(async move |cx| {
        let mut calm = 0;
        while calm < CALM {
            cx.background_executor().timer(LOOKS).await;
            cx.update(|cx| {
                let in_the_way = in_the_way_now(cx);
                say(in_the_way, cx);
                calm = if in_the_way.is_none() { calm + 1 } else { 0 };
                if calm >= CALM {
                    start_again(cx);
                }
            });
        }
    });
    cx.default_global::<Leaving>().waiting = Some(waiting);
}

fn in_the_way_now(cx: &mut App) -> Option<WaitsFor> {
    in_the_way(cx).or_else(|| writes(cx))
}

/// The person does not want the restart any more.
fn stay(cx: &mut App) {
    cx.default_global::<Leaving>().phone.cancel();
    cx.default_global::<Leaving>().waiting = None;
    wait(false, cx);
}

/// Closes the windows as the person would, and has Coy started once they are closed. When a file is not saved and the person thinks better of it,
/// nothing is left of this.
fn start_again(cx: &mut App) {
    wait(false, cx);
    ask_all(cx, |cx| {
        start::start_again();
        shut(cx, |cx| cx.quit());
    });
}

/// Does `then` once every document of every window can go. If the person thinks better of it at one of them, all stay as they are.
fn ask_all(cx: &mut App, then: impl FnOnce(&mut App) + 'static) {
    // Whoever has asked for it may be in the middle of something.
    cx.defer(move |cx| ask_each(windows::all(cx), cx, then));
}

fn ask_each(mut windows: Vec<(AnyWindowHandle, Entity<Shell>)>, cx: &mut App, then: impl FnOnce(&mut App) + 'static) {
    let then: Box<dyn FnOnce(&mut App)> = Box::new(then);
    let Some((window, _)) = windows.pop() else { return then(cx) };
    let _ = window.update(cx, |_, window, cx| {
        workbench::ask_to_go(window, cx, move |_, cx| cx.defer(move |cx| ask_each(windows, cx, then)));
    });
}

/// Closes all windows, whose documents were asked, and does `then` once they are gone.
fn shut(cx: &mut App, then: impl FnOnce(&mut App) + 'static) {
    cx.default_global::<Leaving>().goes = true;
    standby::refresh(cx);
    close_windows(cx, then);
}

fn close_windows(cx: &mut App, then: impl FnOnce(&mut App) + 'static) {
    windows::keep_all(cx);
    let all = windows::all(cx);
    for (window, _) in &all {
        let _ = window.update(cx, |_, window, cx| workbench::end(window, cx));
    }
    cx.spawn(async move |cx| {
        // What the documents have told the core is to get there.
        if !all.is_empty() {
            cx.background_executor().timer(workbench::LEAVE).await;
        }
        for (window, _) in all {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
        cx.update(then);
    })
    .detach();
}

/// The program ends, whatever comes.
pub fn is_going(cx: &App) -> bool {
    cx.try_global::<Leaving>().is_some_and(|leaving| leaving.goes)
}

/// It ends, or waits for its tasks to do so.
pub fn is_under_way(cx: &App) -> bool {
    is_going(cx) || waits_to_quit(cx)
}

pub fn waits_to_quit(cx: &App) -> bool {
    cx.try_global::<Leaving>().is_some_and(|leaving| leaving.quits.is_some())
}

/// The person wants to quit.
pub fn quit(cx: &mut App) {
    if is_under_way(cx) || std::mem::replace(&mut cx.default_global::<Leaving>().asks, true) {
        return;
    }
    let needs = who_needs_it(cx);
    cx.spawn(async move |cx| {
        let needs = needs.await;
        cx.update(|cx| {
            // The windows ask for their documents one at a time, each of them once.
            cx.default_global::<Leaving>().asks = false;
            ask_all(cx, |cx| {
                if !std::mem::replace(&mut cx.default_global::<Leaving>().asks, true) {
                    ask(needs, cx);
                }
            });
        });
    })
    .detach();
}

/// Somebody else has the program end, as the setup does that takes it away. Only what is not saved is asked for.
pub fn quit_unasked(cx: &mut App) {
    ask_all(cx, go);
}

/// Who needs Coy and was not named to the person yet. They are told once, and again when somebody else needs it.
fn who_needs_it(cx: &App) -> Task<Vec<usize>> {
    let told = Prefs::get(cx).told_at_quit.clone();
    let Some(program) = Program::now(cx) else { return Task::ready(Vec::new()) };
    let core = program.core().filter(|_| program.state().status == LinkStatus::Ready && NEEDS.iter().any(|(name, _)| !told.iter().any(|told| told == name)));
    // Its clock is one of the link's own threads.
    let ask = |client: Arc<Client>| async move { tokio::time::timeout(ANSWERS, Core::who_needs_it(client)).await };
    let Some(asked) = core.map(|core| core.spawn(ask(core.client.clone()))) else {
        return Task::ready(Vec::new());
    };
    cx.spawn(async move |_| {
        let needs = asked.await.and_then(Result::ok).unwrap_or_default();
        (0..NEEDS.len()).filter(|at| needs[*at] && !told.iter().any(|told| told == NEEDS[*at].0)).collect()
    })
}

impl Core {
    /// In the order of [`NEEDS`]: whether a phone may connect, and whether an automation is on.
    async fn who_needs_it(client: Arc<Client>) -> [bool; NEEDS.len()] {
        let reach = client.call_raw("reach/read", json!({}), CallOptions::default()).await;
        let reach = reach.ok().and_then(|reach| serde_json::from_value::<ReachState>(reach).ok());
        let automations = Core::automations(client).await.unwrap_or_default();
        [reach.is_some_and(|reach| reach.enabled && !reach.phones.is_empty()), automations.iter().any(|automation| automation.on)]
    }
}

/// The tasks that run or wait for the person.
fn tasks(cx: &App) -> usize {
    let (working, waiting) = standby::at_work(cx);
    working + waiting.len()
}

/// What would stop now, in the words for tasks and in those for commands in the background, which are named when no task runs.
fn what_stops(words: &[&str; 2], cx: &App) -> Option<SharedString> {
    let (words, count) = match tasks(cx) {
        0 => (words[1], commands(cx)),
        tasks => (words[0], tasks),
    };
    (count > 0).then(|| t_with(cx, words, &[("count", Arg::Int(count as i64))]))
}

fn ask(needs: Vec<usize>, cx: &mut App) {
    let tasks = tasks(cx);
    let mut about: Vec<SharedString> = what_stops(&QUITS, cx).into_iter().collect();
    about.extend(needs.iter().map(|at| t(cx, NEEDS[*at].1)));
    if about.is_empty() {
        return go(cx);
    }
    let when_done = (tasks > 0).then(|| (t(cx, "Quit when tasks are done"), ButtonVariant::Primary, Look::Primary));
    let quits = if tasks > 0 { "Stop and quit" } else { standby::QUIT };
    let quits = (t(cx, quits), ButtonVariant::Danger, Look::Danger);
    let ways: Vec<_> = when_done.into_iter().chain([quits]).collect();
    let last = ways.len() - 1;
    let act = move |at: Option<usize>, cx: &mut App| {
        cx.default_global::<Leaving>().asks = false;
        let Some(at) = at else { return };
        if !needs.is_empty() {
            Prefs::update(cx, |prefs| prefs.told_at_quit.extend(needs.iter().map(|at| NEEDS[*at].0.to_owned())));
        }
        if at == last { go(cx) } else { quit_when_done(cx) }
    };
    let title = t(cx, standby::QUIT);
    if let Some((window, _)) = windows::front(cx) {
        let _ = window.update(cx, |_, window, cx| {
            window.activate_window();
            let about = about.join("\n").into();
            let ways = ways.into_iter().map(|(label, look, _)| (label, look)).collect();
            confirm::ask_for(Choice { title, about, more: None, ways }, window, cx, move |at, _, cx| act(at, cx));
        });
    } else {
        let ways = std::iter::once((t(cx, "Cancel"), Look::Plain)).chain(ways.into_iter().map(|(label, _, look)| (label, look))).collect();
        let program = Program::of(cx);
        let asks = Asks { title, about: Box::new(move |_| about.clone()), ways };
        let opening = small_window::open(asks, &program, cx, move |at, cx| act(at.and_then(|at| at.checked_sub(1)), cx));
        cx.spawn(async move |cx| {
            // There is no display to ask on.
            if opening.await.is_none() {
                cx.update(go);
            }
        })
        .detach();
    }
}

/// The background commands that run.
fn commands(cx: &App) -> usize {
    let commands = Program::now(cx).and_then(Program::core).and_then(|core| core.section(SectionName::HostShellJobs, None));
    commands.and_then(|section| Some(section["jobs"].as_array()?.len())).unwrap_or_default()
}

/// Closes the windows, and quits once no task runs and none waits for the person. A small window says so for as long as that takes.
fn quit_when_done(cx: &mut App) {
    let looks = cx.spawn(async move |cx| {
        let mut calm = 0;
        while calm < CALM {
            cx.background_executor().timer(LOOKS).await;
            cx.update(|cx| calm = if standby::at_work(cx) == (0, Vec::new()) { calm + 1 } else { 0 });
        }
        cx.update(go);
    });
    cx.default_global::<Leaving>().quits = Some((looks, None));
    standby::refresh(cx);
    let program = Program::of(cx);
    let goes_on = |cx: &App| standby::goes_on(cx).into_iter().map(|(_, line)| line).collect();
    let ways = vec![(t(cx, "Do not quit"), Look::Plain), (t(cx, "Quit now"), Look::Danger)];
    let asks = Asks { title: t(cx, WHEN_DONE), about: Box::new(goes_on), ways };
    let opening = small_window::open(asks, &program, cx, |at, cx| if at == Some(1) { go(cx) } else { stay_open(cx) });
    cx.spawn(async move |cx| {
        let small = opening.await;
        cx.update(|cx| {
            if let Some(quits) = &mut cx.default_global::<Leaving>().quits {
                quits.1 = small;
                close_windows(cx, |_| ());
            }
        });
    })
    .detach();
}

/// The person does not want to quit any more.
pub fn stay_open(cx: &mut App) {
    if goes_on(cx) {
        windows::show(None, cx).detach();
    }
}

/// Coy is not to quit when its tasks are done: the person has said so, or has opened a window. Gives back whether it was to.
pub fn goes_on(cx: &mut App) -> bool {
    let Some((_, small)) = cx.default_global::<Leaving>().quits.take() else { return false };
    if let Some(small) = small {
        cx.defer(move |cx| {
            let _ = small.update(cx, |_, window, _| window.remove_window());
        });
    }
    standby::refresh(cx);
    true
}

/// Quits. Nobody is asked any more: the windows close, the core stops what it does and ends, and then this program does.
pub fn go(cx: &mut App) {
    if is_going(cx) {
        return;
    }
    let small = cx.default_global::<Leaving>().quits.take().and_then(|(_, small)| small);
    shut(cx, move |cx| {
        if let Some(small) = small {
            let _ = small.update(cx, |_, window, _| window.remove_window());
        }
        let ended = Program::of(cx).update(cx, |program, cx| program.end(cx));
        cx.spawn(async move |cx| {
            ended.await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}

/// The person's session on this computer ends, or somebody ends this program by a signal. Nobody can be asked, and nothing is waited for: what was
/// typed is kept, and the core hears that it is to end as well.
pub fn at_once(cx: &mut App) {
    cx.default_global::<Leaving>().goes = true;
    windows::keep_all(cx);
    connection::tell_core_to_end();
    cx.quit();
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_it_says_is_in_the_catalogs() {
        let of_restart = ["Restart when the work is done", "Stop and restart"];
        let words = super::NEEDS.map(|(_, words)| words).into_iter().chain([super::WHEN_DONE]).chain(super::QUITS).chain(super::RESTARTS).chain(of_restart);
        assert_eq!(crate::strings::tests::untranslated(words), Vec::<String>::new());
    }
}
