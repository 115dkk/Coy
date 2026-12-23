//! The desk of an X server. The windows are ones the window manager leaves alone, as a menu's are: it neither moves them nor
//! gives them a frame, and it does not give them the keyboard either, so that is asked of the server.

use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::{ConfigureWindowAux, ConnectionExt as _, ImageFormat, ImageOrder, InputFocus, StackMode};
use x11rb::rust_connection::RustConnection;

use super::{Handle, Monitor, Seen};
use crate::pairing_screen::backdrop::Picture;

type Answer<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub struct Desk {
    server: RustConnection,
    root: u32,
}

impl Desk {
    /// `None` in a Wayland session: GPUI's windows are Wayland's there, and an X server beside it knows only its own.
    pub fn open() -> Option<Desk> {
        if std::env::var_os("WAYLAND_DISPLAY").is_some_and(|display| !display.is_empty()) {
            return None;
        }
        let (server, screen) = x11rb::connect(None).inspect_err(|error| log::info!("no X server: {error}")).ok()?;
        let root = server.setup().roots.get(screen)?.root;
        Some(Desk { server, root })
    }

    /// The monitors the server names, or the whole screen as one.
    pub fn monitors(&self) -> Vec<Monitor> {
        let named = self.named_monitors().inspect_err(|error| log::info!("the X server names no monitors: {error}")).unwrap_or_default();
        if named.is_empty() { self.whole().into_iter().collect() } else { named }
    }

    fn named_monitors(&self) -> Answer<Vec<Monitor>> {
        let monitors = self.server.randr_get_monitors(self.root, true)?.reply()?.monitors;
        let mut found: Vec<Monitor> = Vec::new();
        for monitor in monitors.iter().filter(|monitor| monitor.width > 0 && monitor.height > 0) {
            let (left, top) = (i32::from(monitor.x), i32::from(monitor.y));
            let monitor = Monitor { id: monitor.name.into(), left, top, width: monitor.width.into(), height: monitor.height.into(), scale: None };
            // Two that show the same are one.
            if !found.iter().any(|other| Monitor { id: monitor.id, ..*other } == monitor) {
                found.push(monitor);
            }
        }
        Ok(found)
    }

    fn whole(&self) -> Option<Monitor> {
        let screen = self.server.get_geometry(self.root).ok()?.reply().ok()?;
        Some(Monitor { id: 0, left: 0, top: 0, width: screen.width.into(), height: screen.height.into(), scale: None })
    }

    fn pointer(&self) -> Option<(i32, i32)> {
        let pointer = self.server.query_pointer(self.root).ok()?.reply().ok()?;
        pointer.same_screen.then(|| (pointer.root_x.into(), pointer.root_y.into()))
    }

    /// What `monitor` shows now. `None` on Xwayland, which has nothing but its own windows, and for a screen that does not keep
    /// its colours as nearly every one does.
    fn picture(&self, monitor: &Monitor) -> Option<Picture> {
        if self.server.extension_information("XWAYLAND").ok()?.is_some() {
            return None;
        }
        let setup = self.server.setup();
        let screen = setup.roots.iter().find(|screen| screen.root == self.root)?;
        let visual = screen.allowed_depths.iter().flat_map(|depth| &depth.visuals).find(|visual| visual.visual_id == screen.root_visual)?;
        let whole = setup.pixmap_formats.iter().any(|format| format.depth == screen.root_depth && format.bits_per_pixel == 32);
        let plain = (visual.red_mask, visual.green_mask, visual.blue_mask) == (0xff_0000, 0xff00, 0xff) && setup.image_byte_order == ImageOrder::LSB_FIRST;
        if !whole || !plain {
            return None;
        }
        let (left, top) = (i16::try_from(monitor.left).ok()?, i16::try_from(monitor.top).ok()?);
        let (width, height) = (u16::try_from(monitor.width).ok()?, u16::try_from(monitor.height).ok()?);
        let asked = self.server.get_image(ImageFormat::Z_PIXMAP, self.root, left, top, width, height, !0).ok()?;
        let image = asked.reply().inspect_err(|error| log::info!("no picture of the desktop: {error}")).ok()?;
        Picture::opaque(width.into(), height.into(), image.data)
    }

    /// The place of `monitor` in GPUI's logical pixels, all of one scale: the width GPUI gives the whole screen tells it. GPUI
    /// opens a window two pixels to the right of where it is told, and the desktop in it would be seen to jump back.
    pub fn logical(&self, monitor: &Monitor, whole: f32) -> [f32; 4] {
        let own = self.server.setup().roots.iter().find(|screen| screen.root == self.root).map_or(0., |screen| f32::from(screen.width_in_pixels));
        let scale = if own > 0. && whole > 0. { own / whole } else { 1. };
        [monitor.left as f32 - 2., monitor.top as f32, monitor.width as f32, monitor.height as f32].map(|value| value / scale)
    }

    /// The program shares the person's desktop: its windows are seen as soon as they are there.
    pub fn is_before_the_person(&self) -> bool {
        true
    }

    /// Puts each window over the whole of its monitor, and all of them above everything else.
    pub fn place(&self, windows: &[(Handle, Monitor)]) {
        if let Err(error) = self.try_place(windows) {
            log::warn!("a window could not be placed: {error}");
        }
    }

    /// Asks the server for a change only where there is one to make: it tells the windows of each, and they are drawn anew.
    fn try_place(&self, windows: &[(Handle, Monitor)]) -> Answer<()> {
        // From the lowest to the highest.
        let stack = self.server.query_tree(self.root)?.reply()?.children;
        let highest = &stack[stack.len().saturating_sub(windows.len())..];
        let on_top = windows.iter().all(|(window, _)| highest.contains(&(window.0 as u32)));
        for (window, monitor) in windows {
            let window = window.0 as u32;
            let is = self.server.get_geometry(window)?.reply()?;
            let there = (i32::from(is.x), i32::from(is.y), u32::from(is.width), u32::from(is.height));
            if there != (monitor.left, monitor.top, monitor.width, monitor.height) {
                let place = ConfigureWindowAux::new().x(monitor.left).y(monitor.top).width(monitor.width).height(monitor.height);
                self.server.configure_window(window, &place)?.check()?;
            }
            if !on_top {
                self.server.configure_window(window, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE))?.check()?;
            }
        }
        Ok(())
    }

    /// Gives a window the keyboard.
    pub fn focus(&self, window: Handle) {
        let asked = self.server.set_input_focus(InputFocus::POINTER_ROOT, window.0 as u32, x11rb::CURRENT_TIME);
        if let Err(error) = asked.map_err(x11rb::errors::ReplyError::from).and_then(|asked| asked.check()) {
            log::warn!("the keyboard could not be had: {error}");
        }
    }
}

pub fn look_around() -> Seen {
    let Some(desk) = Desk::open() else { return Seen::default() };
    // The server has one scale for all monitors, in the setting GPUI reads it from too. It decides here how soft the picture gets.
    let named = std::env::var("GPUI_X11_SCALE_FACTOR").ok().and_then(|scale| scale.parse::<f32>().ok());
    let dots = || x11rb::resource_manager::new_from_default(&desk.server).ok()?.get_value::<f32>("Xft.dpi", "Xft.dpi").ok()?;
    let scale = named.or_else(|| dots().map(|dots| dots / 96.)).filter(|scale| scale.is_normal() && *scale > 0.);
    // Without that setting GPUI goes by the size of the monitor in millimetres. A guess by its lines is near enough for this.
    let guess = |monitor: &Monitor| (monitor.width.min(monitor.height) as f32 / 1080.).clamp(1., 3.);
    Seen::of(desk.pointer(), desk.monitors(), |monitor| scale.unwrap_or_else(|| guess(monitor)), |monitor| desk.picture(monitor))
}

/// There is none to take: the person never left.
pub struct WayBack;

impl WayBack {
    pub fn remember() -> Option<WayBack> {
        None
    }

    pub fn take(&self) {}
}
