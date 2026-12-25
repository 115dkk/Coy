//! The window that was closed last: which tabs it had and where it stood. The next window that opens is as that one was, as after an update has
//! started Coy again, or when the person comes back to a Coy that waits. Where several windows closed together, because the program ended, all of
//! them come back. Whoever takes it, has it: a second window beside the first one begins as a new one. It lies in `desktop.json` with the desktop's
//! other preferences, and what was typed and not sent lies with the drafts (`drafts.rs`).

use gpui_kit::{App, Bounds, Pixels, WindowBounds, point, px, size};
use serde::{Deserialize, Serialize};

use crate::prefs::Prefs;
use crate::project::Place;
use crate::smoke;

/// The smallest window that Coy makes, and the one that it makes when it knows of none.
pub const LEAST: (f32, f32) = (720., 480.);
pub const USUAL: (f32, f32) = (1280., 800.);
/// So far a new window stands from the one that it is opened beside.
pub const BESIDE: f32 = 32.;
/// So much of its title bar has to be on a monitor for a person to take hold of it.
const TO_HOLD: (f32, f32) = (120., 32.);

/// A tab: a session by its id, with the title that it had, or a task that was not begun yet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LastTab {
    Session {
        id: String,
        title: String,
    },
    NewTask {
        /// Where it was to work, if that was known: a folder, or no project.
        known: bool,
        folder: Option<String>,
    },
}

impl LastTab {
    pub fn new_task(place: Option<&Place>) -> Self {
        LastTab::NewTask { known: place.is_some(), folder: place.and_then(Place::folder).map(str::to_owned) }
    }

    /// Where a new task was to work.
    pub fn place(&self) -> Option<Place> {
        match self {
            LastTab::NewTask { known: true, folder } => Some(folder.clone().map_or(Place::NoProject, Place::Folder)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stood {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}

impl Stood {
    /// Down and to the right by `by`. One that fills the screen has nothing beside it.
    pub fn moved(self, by: f32) -> Self {
        Stood { x: self.x + by, y: self.y + by, maximized: false, ..self }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LastWindow {
    pub tabs: Vec<LastTab>,
    /// Which of them was shown.
    pub active: usize,
    pub stood: Option<Stood>,
}

impl LastWindow {
    /// What does not read is as if there had been none. The other preferences are none the worse for it.
    pub fn leniently<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<Self>, D::Error> {
        Ok(serde_json::from_value(serde_json::Value::deserialize(from)?).unwrap_or_default())
    }

    /// The same for the others that closed with it.
    pub fn all_leniently<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Vec<Self>, D::Error> {
        Ok(serde_json::from_value(serde_json::Value::deserialize(from)?).unwrap_or_default())
    }

    /// Takes what the last windows have left, the one that was in front at the end. There is always one.
    pub fn take(cx: &mut App) -> Vec<Self> {
        // The check of a release leaves everything as it is.
        if smoke::active() || Prefs::get(cx).last_window.is_none() {
            return vec![Self::default()];
        }
        let mut last = Vec::new();
        Prefs::update(cx, |prefs| {
            last = std::mem::take(&mut prefs.windows_beside);
            last.push(prefs.last_window.take().unwrap_or_default());
        });
        last
    }

    /// Keeps these, the one that is in front at the end. A version that knows of one window alone finds that one.
    pub fn keep(mut all: Vec<Self>, cx: &mut App) {
        let front = all.pop();
        if !smoke::active() && front.is_some() {
            Prefs::update(cx, |prefs| (prefs.last_window, prefs.windows_beside) = (front, all));
        }
    }

    /// Where a window opens now. The monitor on which the last one stood may be gone, or smaller.
    pub fn bounds(&self, monitors: &[Bounds<Pixels>]) -> Option<WindowBounds> {
        let Stood { x, y, width, height, maximized } = self.stood?;
        let all = [x, y, width, height].into_iter().all(f32::is_finite);
        let stood = Bounds::new(point(px(x), px(y)), size(px(width.max(LEAST.0)), px(height.max(LEAST.1))));
        let bar = Bounds::new(stood.origin, size(stood.size.width, px(TO_HOLD.1)));
        let holds = |monitor: &&Bounds<Pixels>| {
            let seen = monitor.intersect(&bar);
            seen.size.width >= px(TO_HOLD.0) && seen.size.height >= px(TO_HOLD.1)
        };
        let monitor = monitors.iter().find(holds).filter(|_| all)?;
        let fits = Bounds::new(stood.origin, size(stood.size.width.min(monitor.size.width), stood.size.height.min(monitor.size.height)));
        Some(if maximized { WindowBounds::Maximized(fits) } else { WindowBounds::Windowed(fits) })
    }
}

impl From<WindowBounds> for Stood {
    fn from(bounds: WindowBounds) -> Self {
        let maximized = !matches!(bounds, WindowBounds::Windowed(_));
        let Bounds { origin, size } = bounds.get_bounds();
        Stood { x: origin.x.into(), y: origin.y.into(), width: size.width.into(), height: size.height.into(), maximized }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import_gate::DesktopPrefs;

    fn monitor(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    fn at(x: f32, y: f32, width: f32, height: f32) -> LastWindow {
        LastWindow { stood: Some(Stood { x, y, width, height, maximized: false }), ..LastWindow::default() }
    }

    #[test]
    fn a_window_opens_where_the_last_one_stood_while_a_person_can_take_hold_of_it_there() {
        let (left, right) = (monitor(0., 0., 1920., 1080.), monitor(1920., 0., 1280., 720.));
        let opens = |last: &LastWindow, monitors: &[Bounds<Pixels>]| last.bounds(monitors).map(|bounds| bounds.get_bounds());
        assert_eq!(opens(&at(100., 80., 1400., 900.), &[left]), Some(monitor(100., 80., 1400., 900.)));
        assert_eq!(opens(&at(2000., 80., 1000., 600.), &[left, right]), Some(monitor(2000., 80., 1000., 600.)));
        assert_eq!(opens(&at(2000., 80., 1000., 600.), &[left]), None, "its monitor is gone");
        assert_eq!(opens(&at(100., -400., 1400., 900.), &[left]), None, "its title bar would be above the screen");
        assert_eq!(opens(&at(-1350., 80., 1400., 900.), &[left]), None, "hardly anything of it would be seen");
        assert_eq!(opens(&at(1950., 10., 3000., 2000.), &[left, right]), Some(monitor(1950., 10., 1280., 720.)), "the monitor is smaller now");
        assert_eq!(opens(&at(0., 0., f32::NAN, 900.), &[left]), None);
        assert_eq!(opens(&LastWindow::default(), &[left]), None);
        let maximized = LastWindow { stood: Some(Stood { maximized: true, ..at(10., 10., 800., 600.).stood.unwrap() }), ..LastWindow::default() };
        assert_eq!(maximized.bounds(&[left]), Some(WindowBounds::Maximized(monitor(10., 10., 800., 600.))));
        assert_eq!(Stood::from(maximized.bounds(&[left]).unwrap()), maximized.stood.unwrap(), "and it is written down as it was");
    }

    #[test]
    fn what_a_later_version_has_written_costs_no_other_preference() {
        let last = LastWindow {
            tabs: vec![LastTab::Session { id: "t1".into(), title: "One".into() }, LastTab::new_task(Some(&Place::NoProject)), LastTab::new_task(None)],
            active: 1,
            ..at(1., 2., 800., 600.)
        };
        let prefs = DesktopPrefs { onboarding_step: 3, last_window: Some(last.clone()), ..Default::default() };
        let mut json = serde_json::to_value(&prefs).unwrap();
        assert_eq!(serde_json::from_value::<DesktopPrefs>(json.clone()).unwrap(), prefs);
        assert_eq!([last.tabs[1].place(), last.tabs[2].place()], [Some(Place::NoProject), None]);
        json["lastWindow"]["tabs"][0] = serde_json::json!({ "canvas": {} });
        json["updates"] = serde_json::json!({ "choice": "onlyStable", "taken": 7 });
        let read = serde_json::from_value::<DesktopPrefs>(json).unwrap();
        assert_eq!((read.onboarding_step, read.last_window, read.updates), (3, None, Default::default()));
        let beside = serde_json::json!({ "onboardingStep": 3, "windowsBeside": [{ "tabs": 7 }], "lastWindow": last });
        let read = serde_json::from_value::<DesktopPrefs>(beside).unwrap();
        assert_eq!((read.onboarding_step, read.windows_beside, read.last_window), (3, vec![], Some(last)));
        assert!(!serde_json::to_string(&DesktopPrefs::default()).unwrap().contains("updates"), "what is as at first is not written");
    }
}
