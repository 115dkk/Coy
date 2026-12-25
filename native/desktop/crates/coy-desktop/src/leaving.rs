//! How the program ends (docs/adr/0033): all windows close together, once the documents of each can go, and nothing is lost of how they stood.
//! So Coy starts again for another version, as soon as nothing is in the way of that in any window.

use std::time::Duration;

use gpui_kit::*;
use mixdog_protocol::SectionName;

use crate::connection::LinkStatus;
use crate::program::{Listing, Program};
use crate::shell::Shell;
use crate::updates::state::Mark;
use crate::updates::{Updates, UpdatesEvent, WaitsFor, start};
use crate::{windows, workbench};

/// How often it is looked whether the restart that the person wants can come.
const LOOKS: Duration = Duration::from_secs(2);
/// So often in a row nothing may be in the way before it comes: between two prompts that wait in a queue there is a moment without work.
const CALM: u32 = 2;

#[derive(Default)]
struct Leaving {
    /// Looks whether the restart can come, for as long as the person wants it.
    waiting: Option<Task<()>>,
    _hears: Vec<Subscription>,
}

impl Global for Leaving {}

/// Follows what a page asks for that is about newer versions, and what is in the way of it.
pub fn begin(cx: &mut App) {
    let (updates, program) = (Updates::of(cx), Program::of(cx));
    let hears = vec![
        cx.subscribe(&updates, |_, event: &UpdatesEvent, cx| match event {
            UpdatesEvent::Restart => restart(None, cx),
            UpdatesEvent::RestartLater => restart(writes(cx), cx),
            UpdatesEvent::Stay => stay(cx),
            UpdatesEvent::FellBack(_) => {}
        }),
        cx.observe(&updates, |_, cx| note_what_is_in_the_way(cx)),
        cx.observe(&program, |_, cx| note_what_is_in_the_way(cx)),
    ];
    cx.default_global::<Leaving>()._hears = hears;
}

/// Whether the person is in the middle of a sentence, in whichever window.
fn writes(cx: &App) -> Option<WaitsFor> {
    windows::all(cx).iter().any(|(_, shell)| shell.read(cx).is_written_in()).then_some(WaitsFor::Keys)
}

/// What has to end before Coy starts again. A restart never cuts off a turn, in whichever window or client it runs, and asks no question away.
fn in_the_way(cx: &mut App) -> Option<WaitsFor> {
    let program = Program::of(cx).read(cx);
    let Some(core) = program.core().filter(|_| program.state().status == LinkStatus::Ready) else {
        // A core that has ended works on nothing. One that cannot be heard may.
        return (!program.state().status.ended()).then_some(WaitsFor::Core);
    };
    if !core.model.approvals().is_empty() {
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
    if commands.is_some_and(|section| section["jobs"].as_array().is_some_and(|jobs| !jobs.is_empty())) {
        return Some(WaitsFor::Commands);
    }
    start::others_are_open().then_some(WaitsFor::Windows)
}

/// Tells the mark and About what a restart would wait for, if one can be asked for: into a version that is ready, or back to the one before.
pub fn note_what_is_in_the_way(cx: &mut App) {
    let updates = Updates::of(cx);
    let seen = updates.read(cx).seen();
    if matches!(seen.mark(), Some(Mark::Ready(_))) || seen.previous.is_some() {
        let in_the_way = in_the_way(cx);
        say(in_the_way, cx);
    }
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

/// Starts Coy again, at once or as soon as nothing is in the way. `also` is something else that is.
fn restart(also: Option<WaitsFor>, cx: &mut App) {
    let in_the_way = in_the_way(cx).or(also);
    if in_the_way.is_none() {
        return start_again(cx);
    }
    say(in_the_way, cx);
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
    cx.default_global::<Leaving>().waiting = None;
    wait(false, cx);
}

/// Closes the windows as the person would, and has Coy started once they are closed. When a file is not saved and the person thinks better of it,
/// nothing is left of this.
fn start_again(cx: &mut App) {
    wait(false, cx);
    close_all(cx, |cx| {
        start::start_again();
        cx.quit();
    });
}

/// Closes all windows, and does `then` before they are gone. Each document of each window is asked first, and if one stays, all of them do.
pub fn close_all(cx: &mut App, then: impl FnOnce(&mut App) + 'static) {
    let all = windows::all(cx);
    // Whoever has asked for it may be in the middle of something.
    cx.defer(move |cx| {
        ask_each(all.clone(), cx, move |cx| {
            windows::keep_all(cx);
            for (window, _) in all {
                let _ = window.update(cx, |_, window, cx| workbench::end(window, cx));
            }
            // What the documents have told the core is to get there.
            cx.spawn(async move |cx| {
                cx.background_executor().timer(workbench::LEAVE).await;
                cx.update(then);
            })
            .detach();
        });
    });
}

fn ask_each(mut windows: Vec<(AnyWindowHandle, Entity<Shell>)>, cx: &mut App, then: impl FnOnce(&mut App) + 'static) {
    let then: Box<dyn FnOnce(&mut App)> = Box::new(then);
    let Some((window, _)) = windows.pop() else { return then(cx) };
    let _ = window.update(cx, |_, window, cx| {
        workbench::ask_to_go(window, cx, move |_, cx| cx.defer(move |cx| ask_each(windows, cx, then)));
    });
}
