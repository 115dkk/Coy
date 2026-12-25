//! The icon in the tray, by which a Coy without a window can be seen: what it says, its menu, and what the person does with it. It runs on a
//! thread of its own, so that it answers while the windows are busy.
//!
//! [`Heard::Can`] tells whether there is a tray at all, before an icon is wanted as well as after, and every time that changes. Once an icon is
//! wanted, it means that this icon is there: one that could not be put up counts as none.

mod picture;
#[cfg_attr(unix, path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod system;

/// What the person wants of the icon or its menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// A click on the icon, or the first line of its menu.
    Open,
    /// The line that says that somebody waits for an answer.
    Answer,
    NewTask,
    NewWindow,
    /// To quit now, where that had been put off until the work is done.
    QuitNow,
    /// The line at the end: to quit, or not to quit after all.
    Last,
}

/// A line of the menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    /// It only says something.
    Says(String),
    Does(Act, String),
    Rule,
}

/// What the icon shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Face {
    /// Beside the pointer. Every line stands on one of its own.
    pub tooltip: String,
    /// Somebody waits for the person.
    pub marked: bool,
    pub menu: Vec<Line>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    /// Whether there is a tray, or the icon in it.
    Can(bool),
    /// With what the desktop has given for the right to come to the front, if it did.
    Act(Act, Option<String>),
    /// Somebody asks the program to end, as the setup does that takes it away. Windows has no other way to ask one that has no window.
    Ends,
}

type Hears = Box<dyn Fn(Heard) + Send + Sync>;

/// The way to the icon. It goes with this.
pub struct Tray(system::Icon);

impl Tray {
    /// Looks for a tray from now on. `name` is the program's, which no translation changes. Whoever hears must not wait for anything.
    pub fn follow(name: &str, hears: impl Fn(Heard) + Send + Sync + 'static) -> std::io::Result<Tray> {
        system::Icon::follow(name, Box::new(hears)).map(Tray)
    }

    /// Puts the icon there, or has it say something else. `None` takes it away.
    pub fn show(&self, face: Option<Face>) {
        self.0.show(face);
    }
}
