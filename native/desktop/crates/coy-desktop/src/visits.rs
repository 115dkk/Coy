//! Later starts of Coy (docs/adr/0033). Whoever starts Coy while it runs wants to see it, so its window comes to the front, and the later start
//! hears that it is not needed. Only the thread of the window says so: if that stands still, the later start gets no answer, and can tell the
//! person ([`crate::silent`]).

use coy_standby::Visit;
use gpui_kit::{App, AsyncApp};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::updates::{Updates, UpdatesEvent, start};

/// Takes over from later starts, for as long as the program runs.
pub async fn welcome(later: Option<UnboundedReceiver<Visit>>, cx: &mut AsyncApp) {
    let Some(mut later) = later else { return };
    while let Some(visit) = later.recv().await {
        cx.update(|cx| take(visit, cx));
    }
}

fn take(visit: Visit, cx: &mut App) {
    let last = || cx.window_stack()?.into_iter().next();
    // Without a window the program is about to end. The later start hears that, and goes on as soon as this one is gone.
    let Some(window) = cx.active_window().or_else(last).or_else(|| cx.windows().into_iter().next()) else { return };
    let shown = window.update(cx, |_, window, _| {
        if let Some(token) = &visit.given.token {
            window.activate_window_by(token);
        }
        // Also with a token, which can be an old one: a terminal inherits that of the program that it was started from.
        window.activate_window();
    });
    if let Err(error) = shown {
        return log::info!("the window could not be shown to a later start: {error}");
    }
    // Nobody has told the person yet that a version did not start.
    if let Some(failed) = start::fell_back_from(visit.given.arguments.iter().cloned()) {
        Updates::of(cx).update(cx, |_, cx| cx.emit(UpdatesEvent::FellBack(failed)));
    }
    visit.taken();
}
