//! A paired phone can ask for a restart, but cannot answer for a document on this computer.

use std::time::{Duration, Instant};

use coy_presentation::computer_update::{Act, ComputerUpdate, Stand, WaitsFor};
use gpui_kit::{App, Task};
use mixdog_app_protocol::v2::host::{HostUpdateCommandParams, UpdaterAction};
use mixdog_app_server_client::{ProtocolClient, ReplyAddress, ServerRequestAnswer};
use serde_json::json;

use super::{Leaving, commands, go, in_the_way, is_under_way, shut, stay, tasks, wait, writes};
use crate::connection::Core;
use crate::updates::{self, Updates};
use crate::workbench::Loses;
use crate::{standby, windows, workbench};

/// How often it looks how it stands: while a phone waits for something, and else.
const SOON: Duration = Duration::from_millis(250);
const LATER: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(super) struct Restart {
    version: Option<String>,
    confirmed: bool,
    answering: usize,
    calm_since: Option<Instant>,
    /// Otherwise the tray would start the very version the phone has just stopped.
    stopped: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Do {
    Look,
    Take,
    Wait,
    Stop,
}

impl Restart {
    pub(super) fn holds(&self) -> bool {
        self.version.is_some() || self.answering != 0 || self.stopped.is_some()
    }

    pub(super) fn cancel(&mut self) {
        self.stopped = self.version.take();
        self.calm_since = None;
        self.confirmed = false;
    }

    /// Work can be stopped from afar. What somebody has written cannot be thrown away from there.
    fn blocker(&self, unsaved: bool, work: Option<WaitsFor>, typing: bool) -> Option<WaitsFor> {
        let work = work.filter(|why| !self.confirmed || !matches!(why, WaitsFor::Tasks | WaitsFor::Commands | WaitsFor::Answer));
        unsaved.then_some(WaitsFor::Files).or(work).or(typing.then_some(WaitsFor::Keys))
    }

    fn ask(&mut self, state: &ComputerUpdate, command: HostUpdateCommandParams) -> Result<Do, &'static str> {
        let confirmed = command.confirmed == Some(true);
        match command.action {
            UpdaterAction::Check if state.acts().contains(&Act::Check) => Ok(Do::Look),
            UpdaterAction::Stop if state.acts().contains(&Act::Stop) => {
                self.cancel();
                self.stopped.clone_from(&state.version);
                Ok(Do::Stop)
            }
            UpdaterAction::Install if state.version.is_some() => {
                let action = match state.stand {
                    Stand::Offered if !confirmed => Do::Take,
                    Stand::Ready if !state.restarts || confirmed => Do::Wait,
                    _ => return Err("nothing"),
                };
                self.stopped = None;
                self.version.clone_from(&state.version);
                self.confirmed = confirmed;
                self.calm_since = None;
                Ok(action)
            }
            _ => Err("nothing"),
        }
    }

    /// A direct press on Restart need not wait. After work, leave the same moment between prompts as a press at the computer does.
    fn ready(&mut self, state: &ComputerUpdate, now: Instant) -> bool {
        if self.stopped != state.version {
            self.stopped = None;
        }
        if self.version.is_none() || self.answering != 0 {
            return false;
        }
        if self.version != state.version || !matches!(state.stand, Stand::Downloading | Stand::Installing | Stand::Ready) {
            self.cancel();
            return false;
        }
        if state.stand != Stand::Ready {
            return false;
        }
        if state.waits_for.is_some() {
            self.calm_since = Some(now);
            return false;
        }
        self.calm_since.is_none_or(|since| now.duration_since(since) >= super::LOOKS)
    }
}

fn state(cx: &mut App) -> ComputerUpdate {
    let updates = Updates::of(cx).read(cx);
    let mut state = updates::report(updates.seen());
    let local = updates.waits;
    let restart = &cx.default_global::<Leaving>().phone;
    state.restarts = local || restart.version.is_some();
    state.tasks = tasks(cx).try_into().unwrap_or(u32::MAX);
    let mut lost = Vec::new();
    if matches!(state.stand, Stand::Ready | Stand::Offered) {
        for (window, _) in windows::all(cx) {
            lost.extend(window.update(cx, |_, window, cx| workbench::loses(window, cx)).unwrap_or_default());
        }
    }
    let programs = lost.iter().filter(|what| **what == Loses::Program).count();
    state.commands = (commands(cx) + programs).try_into().unwrap_or(u32::MAX);
    if state.stand == Stand::Ready {
        use updates::WaitsFor as Local;
        let work = in_the_way(cx).map(|why| match why {
            Local::Core => WaitsFor::Core,
            Local::Answer => WaitsFor::Answer,
            Local::Tasks => WaitsFor::Tasks,
            Local::Commands => WaitsFor::Commands,
            Local::Keys => WaitsFor::Keys,
        });
        let work = work.or((programs > 0).then_some(WaitsFor::Commands));
        let typing = writes(cx).is_some();
        state.waits_for = cx.default_global::<Leaving>().phone.blocker(lost.contains(&Loses::Words), work, typing);
    }
    state
}

pub fn command(core: Core, params: HostUpdateCommandParams, address: ReplyAddress, cx: &mut App) {
    let current = state(cx);
    let leaving = cx.default_global::<Leaving>();
    // A question that stands open on the computer holds nothing back: whoever asks from afar may have left it there.
    let action = if leaving.goes || leaving.quits.is_some() || crate::smoke::active() { Err("nothing") } else { leaving.phone.ask(&current, params) };
    let updates = Updates::of(cx);
    match action {
        Ok(Do::Look) => updates.update(cx, Updates::look),
        Ok(Do::Stop) => {
            cx.default_global::<Leaving>().waiting = None;
            wait(false, cx);
            updates.update(cx, Updates::stop);
        }
        Ok(do_it) => {
            let leaving = cx.default_global::<Leaving>();
            leaving.waiting = None;
            leaving.phone.answering += 1;
            if do_it == Do::Take {
                updates.update(cx, Updates::take);
            }
        }
        Err(_) => {}
    }
    let result = match action {
        Ok(_) => json!({"ok":true}),
        Err(why) => json!({"ok":false,"why":why}),
    };
    let client = core.client.clone();
    let reply = core.spawn(async move { client.respond(address, ServerRequestAnswer::Result(result)).await });
    cx.spawn(async move |cx| {
        let sent = matches!(reply.await, Some(Ok(())));
        if matches!(action, Ok(Do::Take | Do::Wait)) {
            cx.update(|cx| {
                cx.default_global::<Leaving>().phone.answering -= 1;
                if !sent {
                    stay(cx);
                }
            });
        }
    })
    .detach();
}

enum Tick {
    Stands(ComputerUpdate),
    /// Nothing is in the way any more. The phone is to hear that the program goes on purpose, and it can say so no more afterwards.
    Goes(ComputerUpdate),
    Ends,
}

/// A keystroke can stop being recent without any event from a window. Sample that and the download together, once per report at most.
pub fn reports(core: Core, cx: &App) -> Task<()> {
    cx.spawn(async move |cx| {
        let mut last = None;
        loop {
            let (current, goes) = match cx.update(tick) {
                Tick::Stands(current) => (current, false),
                Tick::Goes(current) => (current, true),
                Tick::Ends => return,
            };
            if last.as_ref() != Some(&current) {
                let client = core.client.clone();
                let params = json!({"state":current});
                let sent = core.spawn(async move { client.notify("host/update/report", params).await }).await;
                last = matches!(sent, Some(Ok(()))).then(|| current.clone());
            }
            // Somebody may have begun something while the word was on its way.
            if goes && cx.update(leave) {
                return;
            }
            let moves = current.restarts || matches!(current.stand, Stand::Looking | Stand::Downloading | Stand::Installing);
            cx.background_executor().timer(if moves { SOON } else { LATER }).await;
        }
    })
}

fn can_leave(current: &ComputerUpdate, cx: &mut App) -> bool {
    let ready = cx.default_global::<Leaving>().phone.ready(current, Instant::now());
    ready && !is_under_way(cx) && !windows::are_on_their_way(cx)
}

fn leave(cx: &mut App) -> bool {
    let current = state(cx);
    if !can_leave(&current, cx) {
        return false;
    }
    if standby::is_unseen(cx) {
        updates::start::give_way();
    } else {
        updates::start::start_again();
    }
    if cx.default_global::<Leaving>().phone.confirmed {
        go(cx);
    } else {
        shut(cx, |cx| cx.quit());
    }
    true
}

fn tick(cx: &mut App) -> Tick {
    if super::is_going(cx) {
        return Tick::Ends;
    }
    let mut current = state(cx);
    let asked = cx.default_global::<Leaving>().phone.version.is_some();
    if can_leave(&current, cx) {
        current.restarts = true;
        return Tick::Goes(current);
    }
    let pending = cx.default_global::<Leaving>().phone.version.is_some();
    let waiting = pending && current.stand == Stand::Ready;
    if asked && Updates::of(cx).read(cx).waits != waiting {
        wait(waiting, cx);
    }
    current.restarts = pending || Updates::of(cx).read(cx).waits;
    Tick::Stands(current)
}

#[cfg(test)]
mod tests {
    use super::*;
    use UpdaterAction::*;
    use updates::state::{Choice, Kind, Seen};

    fn scene(value: serde_json::Value) -> ComputerUpdate {
        let base = Seen::new(Kind::Installed, coy_release::Version::new(1, 0, 0), Choice::Tell);
        updates::report(&updates::scene::read(&base, &value))
    }

    fn request(action: UpdaterAction) -> HostUpdateCommandParams {
        HostUpdateCommandParams { action, confirmed: None }
    }

    fn now() -> HostUpdateCommandParams {
        HostUpdateCommandParams { action: Install, confirmed: Some(true) }
    }

    #[test]
    fn it_downloads_and_starts_once_the_work_is_done() {
        let mut restart = Restart::default();
        let offered = scene(json!({"newer":"1.1.0"}));
        assert_eq!(restart.ask(&offered, request(Check)), Ok(Do::Look));
        assert_eq!(restart.ask(&offered, request(Install)), Ok(Do::Take));
        let at = Instant::now();
        assert!(!restart.ready(&scene(json!({"newer":"1.1.0","percent":34})), at));
        assert!(!restart.ready(&scene(json!({"newer":"1.1.0","doing":"installing"})), at));
        let mut state = scene(json!({"ready":"1.1.0"}));
        state.waits_for = Some(WaitsFor::Tasks);
        assert!(!restart.ready(&state, at));
        state.waits_for = None;
        assert!(!restart.ready(&state, at));
        assert!(restart.ready(&state, at + super::super::LOOKS));
    }

    #[test]
    fn the_answer_goes_first_and_only_work_can_be_overruled() {
        let mut restart = Restart::default();
        let mut state = scene(json!({"ready":"1.1.0"}));
        assert_eq!(restart.ask(&state, request(Install)), Ok(Do::Wait));
        restart.answering = 1;
        assert!(!restart.ready(&state, Instant::now()));
        restart.answering = 0;
        assert!(restart.ready(&state, Instant::now()));
        state.restarts = true;
        assert_eq!(restart.ask(&state, now()), Ok(Do::Wait));
        for work in [WaitsFor::Tasks, WaitsFor::Answer, WaitsFor::Commands] {
            assert_eq!(restart.blocker(false, Some(work), false), None);
            assert_eq!(restart.blocker(false, Some(work), true), Some(WaitsFor::Keys));
            assert_eq!(restart.blocker(true, Some(work), false), Some(WaitsFor::Files));
        }
        assert_eq!(restart.blocker(false, Some(WaitsFor::Core), false), Some(WaitsFor::Core));
        // Until it is saved there, or the person takes the press back.
        state.waits_for = Some(WaitsFor::Files);
        assert_eq!(restart.ask(&state, now()), Ok(Do::Wait));
        assert!(!restart.ready(&state, Instant::now()));
        restart.confirmed = false;
        assert_eq!(restart.blocker(false, Some(WaitsFor::Commands), false), Some(WaitsFor::Commands));
    }

    #[test]
    fn stop_applies_to_the_download_and_to_the_wait_and_never_restarts_later() {
        let offered = scene(json!({"newer":"1.1.0"}));
        let ready = scene(json!({"ready":"1.1.0"}));
        for stand in [Stand::Downloading, Stand::Installing, Stand::Ready] {
            let mut restart = Restart::default();
            assert_eq!(restart.ask(&offered, request(Stop)), Err("nothing"));
            restart.ask(&offered, request(Install)).unwrap();
            let state = ComputerUpdate { stand, restarts: true, ..ready.clone() };
            assert_eq!(restart.ask(&state, request(Stop)), Ok(Do::Stop));
            assert!(!restart.ready(&ready, Instant::now()));
            assert!(restart.holds());
            restart.ask(&ready, request(Install)).unwrap();
            assert!(restart.ready(&ready, Instant::now()));
        }
    }
}
