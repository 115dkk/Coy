//! The person's own desk: its monitors, where the pointer was, how each monitor looked before the first window of this program,
//! and the way back. GPUI knows an X screen as one display whatever hangs on it, and on Windows the program may stand on a desktop
//! of its own, so both are asked directly. On Wayland a program is told nothing of all this: the windows then go where the
//! compositor's own protocol puts them, over a calm surface.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{RenderImage, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use super::backdrop::Picture;

#[cfg(windows)]
#[path = "desk/windows.rs"]
mod system;
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
#[path = "desk/x11.rs"]
mod system;
#[cfg(not(any(windows, target_os = "linux", target_os = "freebsd")))]
#[path = "desk/none.rs"]
mod system;

#[cfg(windows)]
pub use system::no_input_method;
pub use system::{Desk, WayBack, look_around};

/// A monitor in physical pixels of the whole desk.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monitor {
    pub id: u64,
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    /// `None` where the system has one scale for all of them, which GPUI knows.
    pub scale: Option<f32>,
}

impl Monitor {
    fn holds(&self, (x, y): (i32, i32)) -> bool {
        let (right, bottom) = (self.left + self.width as i32, self.top + self.height as i32);
        (self.left..right).contains(&x) && (self.top..bottom).contains(&y)
    }
}

/// The monitor the card belongs on: where the pointer is, else the first.
pub fn chosen(monitors: &[Monitor], pointer: Option<(i32, i32)>) -> Option<u64> {
    let under = pointer.and_then(|pointer| monitors.iter().find(|monitor| monitor.holds(pointer)));
    under.or(monitors.first()).map(|monitor| monitor.id)
}

/// What a monitor showed.
pub struct View {
    pub monitor: Monitor,
    /// As it was, until the soft copy has taken its place.
    pub sharp: Option<Arc<RenderImage>>,
    pub soft: Arc<RenderImage>,
}

/// The desk as it was when the program started.
#[derive(Default)]
pub struct Seen {
    pub pointer: Option<(i32, i32)>,
    pub views: Vec<View>,
}

impl Seen {
    fn of(pointer: Option<(i32, i32)>, monitors: Vec<Monitor>, scale: impl Fn(&Monitor) -> f32, picture: impl Fn(&Monitor) -> Option<Picture>) -> Seen {
        let views = monitors.into_iter().filter_map(|monitor| {
            let start = std::time::Instant::now();
            let picture = picture(&monitor)?;
            let taken = start.elapsed();
            let soft = picture.softened(scale(&monitor));
            log::info!("{}×{}: the picture took {taken:?}, the soft copy {:?}", monitor.width, monitor.height, start.elapsed() - taken);
            Some(View { monitor, soft: soft.into_image()?, sharp: picture.into_image() })
        });
        Seen { pointer, views: views.collect() }
    }
}

/// A window by the system's own name for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handle(pub u64);

pub fn handle(window: &Window) -> Option<Handle> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Xcb(window) => Some(Handle(window.window.get().into())),
        RawWindowHandle::Win32(window) => Some(Handle(window.hwnd.get() as u64)),
        _ => None,
    }
}

/// Ends the program after `limit` whatever its windows are doing, and gives the person their desktop back before that.
#[allow(clippy::disallowed_methods, reason = "a thread of its own waits, whatever the windows do")]
pub fn end_within(limit: Duration, way_back: Option<Arc<WayBack>>) {
    let wait = move || {
        std::thread::sleep(limit);
        if let Some(way_back) = way_back {
            way_back.take();
        }
        std::process::exit(0);
    };
    if std::thread::Builder::new().name("pairing-end".into()).spawn(wait).is_err() {
        std::process::exit(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_is_where_the_pointer_was() {
        let monitor = |id, left, top, width, height| Monitor { id, left, top, width, height, scale: None };
        // A large monitor, a small one at its right that hangs lower, and one at its left with coordinates below zero.
        let desk = [monitor(1, 0, 0, 3840, 2160), monitor(2, 3840, 600, 1366, 768), monitor(3, -1080, 0, 1080, 1920)];
        assert_eq!(chosen(&desk, Some((100, 100))), Some(1));
        assert_eq!(chosen(&desk, Some((3839, 2159))), Some(1));
        assert_eq!(chosen(&desk, Some((3840, 700))), Some(2));
        assert_eq!(chosen(&desk, Some((-1, 1919))), Some(3));
        assert_eq!(chosen(&desk, Some((4000, 10))), Some(1), "nowhere: the first");
        assert_eq!(chosen(&desk, None), Some(1));
        assert_eq!(chosen(&[], Some((0, 0))), None);
    }
}
