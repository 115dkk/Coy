//! Later starts of Coy (docs/adr/0033). Whoever starts Coy while it runs wants to see it, so its window comes to the front, and the later start
//! hears that it is not needed. Only the thread of the window says so: if that stands still, the later start gets no answer, and can tell the
//! person ([`crate::silent`]).

use coy_home::WAITS;
use coy_standby::Visit;
use gpui_kit::{AsyncApp, Task};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::project::Place;
use crate::updates::{Updates, UpdatesEvent, start};
use crate::{leaving, windows};

/// Takes over from later starts, for as long as the program runs.
pub async fn welcome(later: Option<UnboundedReceiver<Visit>>, cx: &mut AsyncApp) {
    let Some(mut later) = later else { return };
    while let Some(visit) = later.recv().await {
        // One that would have waited in the tray is not needed, and wants no window.
        let waits = visit.given.arguments.iter().any(|argument| argument == WAITS);
        let shown = match waits {
            true => cx.update(|cx| Task::ready(!leaving::is_going(cx))),
            false => cx.update(|cx| windows::show(visit.given.token.clone(), cx)),
        };
        cx.spawn(async move |cx| {
            // Without a window the program is about to end. The later start hears that, and goes on as soon as this one is gone.
            if !shown.await {
                return;
            }
            // Nobody has told the person yet that a version did not start.
            if let Some(failed) = start::fell_back_from(visit.given.arguments.iter().cloned()) {
                cx.update(|cx| Updates::of(cx).update(cx, |_, cx| cx.emit(UpdatesEvent::FellBack(failed))));
            }
            // Whoever starts Coy in the folder of a project, as from a terminal, wants to begin there.
            if let Some(folder) = visit.given.folder.as_ref().filter(|_| !waits).and_then(|folder| folder.to_str()) {
                let place = Place::Folder(folder.to_owned());
                cx.update(|cx| windows::begin_a_task_in(place, cx));
            }
            visit.taken();
        })
        .detach();
    }
}
