//! The windows of the program (docs/adr/0033): each is a [`Shell`] with tabs, a side panel and a work pane of its own, and all of them share
//! what the program has once ([`crate::program`]). A second one is asked for by name. A session is open in one window at a time: whoever goes to
//! it from another one gets that window, so nobody writes to it in two fields.
//!
//! What belongs to a window and is asked for without one, as the folder that a link in a document is opened in, is that of the window that is
//! being updated or drawn, or else of the one that was in front last ([`in_hand`]).

use gpui_kit::component::TitleBar;
use gpui_kit::*;
use tokio::sync::oneshot;

use crate::APP_ID;
use crate::last_window::{BESIDE, LEAST, LastWindow, Stood, USUAL};
use crate::shell::Shell;

struct Open {
    window: AnyWindowHandle,
    shell: WeakEntity<Shell>,
}

#[derive(Default)]
struct Windows {
    /// The one that was in front last is the last.
    open: Vec<Open>,
    /// How they stand is written down already, because all of them close together.
    kept: bool,
    /// Those who wait for the first window, which is on its way.
    wait: Option<Vec<oneshot::Sender<()>>>,
}

impl Global for Windows {}

/// Every window that opens says so first.
pub fn opened(window: &Window, shell: WeakEntity<Shell>, cx: &mut App) {
    cx.default_global::<Windows>().open.push(Open { window: window.window_handle(), shell });
}

/// The person works in this window now.
pub fn is_in_front(window: WindowId, cx: &mut App) {
    let open = &mut cx.default_global::<Windows>().open;
    if let Some(at) = open.iter().position(|open| open.window.window_id() == window) {
        let front = open.remove(at);
        open.push(front);
    }
}

/// The window has gone. `was` is how the next one begins when this was the last one.
pub fn closed(window: WindowId, was: LastWindow, cx: &mut App) {
    let windows = cx.default_global::<Windows>();
    windows.open.retain(|open| open.window.window_id() != window);
    if windows.open.is_empty() && !windows.kept {
        LastWindow::keep(vec![was], cx);
    }
}

/// All windows, the one that was in front last at the end.
pub fn all(cx: &App) -> Vec<(AnyWindowHandle, Entity<Shell>)> {
    let open = cx.try_global::<Windows>().map(|windows| windows.open.as_slice()).unwrap_or_default();
    open.iter().filter_map(|open| Some((open.window, open.shell.upgrade()?))).collect()
}

/// The one that was in front last.
pub fn front(cx: &App) -> Option<(AnyWindowHandle, Entity<Shell>)> {
    all(cx).pop()
}

/// The window that something is asked for which belongs to one.
pub fn in_hand(cx: &App) -> Option<WindowId> {
    let open = cx.try_global::<Windows>().map(|windows| windows.open.as_slice()).unwrap_or_default();
    cx.window_in_hand().filter(|id| open.iter().any(|open| open.window.window_id() == *id)).or_else(|| Some(open.last()?.window.window_id()))
}

/// The view of the window that is in hand.
pub fn shell(cx: &App) -> Option<Entity<Shell>> {
    let window = in_hand(cx)?;
    all(cx).into_iter().find(|(open, _)| open.window_id() == window).map(|(_, shell)| shell)
}

/// Another window that has this session in a tab. Not for a shell that is being updated: `but` is that one.
pub fn with_session(thread: &str, but: Option<EntityId>, cx: &App) -> Option<(AnyWindowHandle, Entity<Shell>)> {
    all(cx).into_iter().find(|(_, shell)| Some(shell.entity_id()) != but && shell.read(cx).has_session(thread))
}

/// Opens a window that is as `last` was. The answer comes once it is there.
pub fn open(last: LastWindow, cx: &mut App) -> Task<Option<AnyWindowHandle>> {
    let monitors: Vec<_> = cx.displays().iter().map(|monitor| monitor.bounds()).collect();
    let usual = || WindowBounds::Windowed(Bounds::centered(None, size(px(USUAL.0), px(USUAL.1)), cx));
    let options = WindowOptions {
        window_bounds: Some(last.bounds(&monitors).unwrap_or_else(usual)),
        titlebar: Some(TitlebarOptions { title: Some("Coy".into()), ..TitleBar::title_bar_options() }),
        window_decorations: Some(WindowDecorations::Client),
        window_min_size: Some(size(px(LEAST.0), px(LEAST.1))),
        // By this Linux knows the entry in the menu that the window belongs to, with its icon (`coy-setup` makes it).
        app_id: Some(APP_ID.into()),
        ..TitleBar::window_options()
    };
    let opening = gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Shell::new(last, window, cx)));
    cx.spawn(async move |_| match opening.await {
        Ok((window, _)) => Some(window),
        Err(error) => {
            log::error!("the window did not open: {error:#}");
            None
        }
    })
}

/// The windows as they were when the last of them closed, or one that is empty. The answer is the one in front, once all of them are there.
pub fn open_as_they_were(cx: &mut App) -> Task<Option<AnyWindowHandle>> {
    let windows = cx.default_global::<Windows>();
    windows.kept = false;
    // Two clicks on the icon are the same windows.
    if let Some(wait) = &mut windows.wait {
        let (there, are_there) = oneshot::channel();
        wait.push(there);
        return cx.spawn(async move |cx| {
            let _ = are_there.await;
            cx.update(|cx| front(cx).map(|(window, _)| window))
        });
    }
    windows.wait = Some(Vec::new());
    let opening: Vec<_> = LastWindow::take(cx).into_iter().map(|last| open(last, cx)).collect();
    cx.spawn(async move |cx| {
        for opening in opening {
            opening.await;
        }
        cx.update(|cx| {
            cx.default_global::<Windows>().wait = None;
            front(cx).map(|(window, _)| window)
        })
    })
}

/// A new window beside the one in front, with a new task.
pub fn open_another(cx: &mut App) {
    // Whoever asks for it may be that window.
    cx.defer(|cx| {
        let front = front(cx).and_then(|(window, _)| window.update(cx, |_, window, _| Stood::from(window.inner_window_bounds())).ok());
        let opening = open(LastWindow { stood: front.map(|stood| stood.moved(BESIDE)), ..LastWindow::default() }, cx);
        cx.spawn(async move |cx| {
            if let Some(window) = opening.await {
                let _ = window.update(cx, |_, window, _| window.activate_window());
            }
        })
        .detach();
    });
}

/// Brings the program before the person: the window that was in front last, or those that there were when there is none. `token` is what their
/// desktop gave whoever asks for it.
pub fn show(token: Option<String>, cx: &mut App) -> Task<bool> {
    let there = front(cx).map(|(window, _)| window);
    let opening = there.is_none().then(|| open_as_they_were(cx));
    cx.spawn(async move |cx| {
        let window = match opening {
            Some(opening) => opening.await,
            None => there,
        };
        let shown = window.map(|window| {
            window.update(cx, |_, window, _| {
                if let Some(token) = &token {
                    window.activate_window_by(token);
                }
                // Also with a token, which can be an old one: a terminal inherits that of the program that it was started from.
                window.activate_window();
            })
        });
        shown.is_some_and(|shown| shown.inspect_err(|error| log::info!("the window could not be shown: {error}")).is_ok())
    })
}

/// Brings a session before the person, in the window that has it, or the one that was in front last. That one gets it once the sessions are known.
pub fn show_session(thread: &str, cx: &mut App) {
    let has_it = with_session(thread, None, cx).map(|(window, _)| window);
    if let Some(window) = has_it {
        is_in_front(window.window_id(), cx);
    }
    let (shown, thread) = (show(None, cx), thread.to_owned());
    cx.spawn(async move |cx| {
        if shown.await {
            cx.update(|cx| {
                if let Some((window, shell)) = front(cx) {
                    let _ = window.update(cx, |_, window, cx| shell.update(cx, |shell, cx| shell.come_to(thread, window, cx)));
                }
            });
        }
    })
    .detach();
}

/// Writes down how all windows stand, for the next start. After that no single one does so when it goes.
pub fn keep_all(cx: &mut App) {
    if std::mem::replace(&mut cx.default_global::<Windows>().kept, true) {
        return;
    }
    let were: Vec<_> = all(cx).into_iter().map(|(_, shell)| shell.read(cx).as_it_is()).collect();
    if !were.is_empty() {
        LastWindow::keep(were, cx);
    }
}

/// Some window did not close after all.
pub fn go_on(cx: &mut App) {
    cx.default_global::<Windows>().kept = false;
}
