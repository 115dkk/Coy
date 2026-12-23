//! A system this screen knows nothing about: GPUI's own windows, over a calm surface.

use super::{Handle, Monitor, Seen};

pub struct Desk;

impl Desk {
    pub fn open() -> Option<Desk> {
        None
    }

    pub fn monitors(&self) -> Vec<Monitor> {
        Vec::new()
    }

    /// GPUI knows each monitor itself. This is for one it does not know yet.
    pub fn logical(&self, monitor: &Monitor, _: f32) -> [f32; 4] {
        let scale = monitor.scale.unwrap_or(1.);
        [monitor.left as f32, monitor.top as f32, monitor.width as f32, monitor.height as f32].map(|value| value / scale)
    }

    pub fn is_before_the_person(&self) -> bool {
        true
    }

    pub fn place(&self, _: &[(Handle, Monitor)]) {}

    pub fn focus(&self, _: Handle) {}
}

pub fn look_around() -> Seen {
    Seen::default()
}

pub struct WayBack;

impl WayBack {
    pub fn remember() -> Option<WayBack> {
        None
    }

    pub fn take(&self) {}
}
