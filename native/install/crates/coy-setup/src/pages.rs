//! The pages of the setup as a state: what each one says, what its buttons do, and what comes after it. It knows no window. The dialog of Windows
//! shows it, and the tests press its buttons.
use crate::install::Found;
use crate::remove::Left;
use crate::words::{Words, fill};
use crate::{Failure, Step};
use coy_home::Version;
use coy_release::{Error, Progress};
use std::path::PathBuf;

/// An unpacked version has 700 MB, and with the version before it, which stays for a day, and an update on its way there are three. This is what
/// one takes; what has to be free for a moment is said when it is not.
pub const ROOM: u64 = 700_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Install,
    Start,
    Repair,
    Remove,
    Retry,
    OpenPage,
    /// Leaves without doing it, or stops what is going on.
    Cancel,
    Close,
}

/// Work that takes a while. Whoever shows the pages does it on a thread of its own and says what comes of it ([`Heard`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    Install { on_desktop: bool },
    Repair { end_work: bool },
    Remove { with_data: bool, end_work: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    Step(Step),
    Installed,
    Removed(Left),
    Failed(Failure),
}

/// What is to be done after a button was pressed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    Nothing,
    /// The page has changed, too.
    Begin(Job),
    /// Find out whether Coy runs, and then [`Pages::ask`]. That takes a moment, in which the page stays as it is.
    Look {
        repair: bool,
    },
    /// Starts Coy, and the setup ends.
    Start,
    OpenPage,
    /// The setup ends, and stops what is going on.
    End(Ending),
}

/// How a setup ends that nothing went wrong with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    Done,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Page {
    Welcome,
    There(Version),
    Asking { repair: bool, open: Option<usize> },
    Working { job: Job, step: Option<Step> },
    Installed,
    Removed(Left),
    Failed { failure: Failure, job: Job },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Warning,
    Grave,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bar {
    Moving,
    /// In thousandths of the whole work.
    At(u16),
}

/// All that a page shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub title: String,
    pub tone: Tone,
    pub heading: String,
    pub text: String,
    /// In small letters below everything.
    pub note: Option<String>,
    pub bar: Option<Bar>,
    /// A box to tick, and whether it is ticked.
    pub check: Option<(String, bool)>,
    /// The first one is what somebody most likely wants, except where that cannot be undone.
    pub buttons: Vec<(Button, String)>,
    pub default: Button,
    /// Whether the window can be closed, which means `Cancel` or `Close`.
    pub leaves: bool,
}

/// What somebody has said already when the setup was started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    Any,
    Repair,
    Remove,
}

/// Which page is shown, and what the person has chosen so far.
pub struct Pages {
    words: &'static Words,
    folder: PathBuf,
    data: Option<PathBuf>,
    page: Page,
    checked: bool,
}

impl Pages {
    /// The first page. Somebody who comes to remove Coy is asked about that at once.
    pub fn new(words: &'static Words, folder: PathBuf, data: Option<PathBuf>, found: &Found, wish: Wish) -> (Self, Act) {
        let mut pages = Self { words, folder, data, page: Page::Welcome, checked: true };
        let act = match found {
            _ if wish == Wish::Remove => Act::Look { repair: false },
            Found::SomebodyElses => {
                let failure = Failure::NotOurs(pages.folder.clone());
                pages.page = Page::Failed { failure, job: Job::Install { on_desktop: true } };
                Act::Nothing
            }
            Found::There(version) => {
                pages.page = Page::There(version.clone());
                if wish == Wish::Repair { Act::Look { repair: true } } else { Act::Nothing }
            }
            Found::Nothing | Found::Unfinished => Act::Nothing,
        };
        (pages, act)
    }

    /// The question before Coy is removed, or closed for a repair. `open` is on how many tasks Coy works, or `None` if it does not run.
    pub fn ask(&mut self, repair: bool, open: Option<usize>) -> Act {
        if repair && open.is_none() {
            return self.begin(Job::Repair { end_work: false });
        }
        self.page = Page::Asking { repair, open };
        self.checked = false;
        Act::Nothing
    }

    fn begin(&mut self, job: Job) -> Act {
        self.page = Page::Working { job: job.clone(), step: None };
        Act::Begin(job)
    }

    pub fn check(&mut self, checked: bool) {
        self.checked = checked;
    }

    pub fn press(&mut self, button: Button) -> Act {
        // One that belongs to the page before, pressed twice in a hurry.
        if !self.view().buttons.iter().any(|(there, _)| *there == button) {
            return Act::Nothing;
        }
        match (button, self.page.clone()) {
            (Button::Install, _) => self.begin(Job::Install { on_desktop: self.checked }),
            (Button::Repair, Page::Asking { open, .. }) => self.begin(Job::Repair { end_work: open.is_some_and(|working| working > 0) }),
            (Button::Repair, _) => Act::Look { repair: true },
            (Button::Remove, Page::Asking { open, .. }) => {
                self.begin(Job::Remove { with_data: self.checked && self.data.is_some(), end_work: open.is_some_and(|working| working > 0) })
            }
            (Button::Remove, _) => Act::Look { repair: false },
            // Whether Coy runs may be another matter by now.
            (Button::Retry, Page::Failed { job: Job::Remove { .. }, .. }) => Act::Look { repair: false },
            (Button::Retry, Page::Failed { job: Job::Repair { .. }, failure: Failure::StillOpen }) => Act::Look { repair: true },
            (Button::Retry, Page::Failed { job, .. }) => self.begin(job),
            (Button::Start, _) => Act::Start,
            (Button::OpenPage, _) => Act::OpenPage,
            (Button::Cancel | Button::Close | Button::Retry, _) => self.leave(),
        }
    }

    /// The window is closed, by a button or as every window can be. While something goes on that must come to its end, it cannot.
    pub fn leave(&mut self) -> Act {
        if !self.view().leaves {
            return Act::Nothing;
        }
        let is_open = matches!(self.page, Page::Welcome | Page::Asking { .. } | Page::Working { .. });
        Act::End(if is_open { Ending::Cancelled } else { Ending::Done })
    }

    /// `None` if the page is the same as before, and only its bar, its text and whether it can be left have changed.
    pub fn hear(&mut self, heard: Heard) -> Option<Act> {
        match (heard, &mut self.page) {
            (Heard::Step(now), Page::Working { step, .. }) => {
                *step = Some(now);
                None
            }
            (Heard::Installed, _) => {
                self.page = Page::Installed;
                Some(Act::Nothing)
            }
            (Heard::Removed(left), _) => {
                self.page = Page::Removed(left);
                Some(Act::Nothing)
            }
            // A task has begun since the person was asked.
            (Heard::Failed(Failure::Working(working)), Page::Working { job, .. }) => {
                self.page = Page::Asking { repair: matches!(job, Job::Repair { .. }), open: Some(working) };
                Some(Act::Nothing)
            }
            (Heard::Failed(failure), Page::Working { job, .. }) => {
                self.page = Page::Failed { failure, job: job.clone() };
                Some(Act::Nothing)
            }
            _ => None,
        }
    }

    /// Coy was to be started, and the system did not do it.
    pub fn not_started(&mut self) -> Act {
        self.page = Page::Failed { failure: Failure::NotStarted, job: Job::Install { on_desktop: false } };
        Act::Nothing
    }

    /// What went wrong, if the page is about that.
    pub fn failure(&self) -> Option<&Failure> {
        if let Page::Failed { failure, .. } = &self.page { Some(failure) } else { None }
    }

    pub fn view(&self) -> View {
        let words = self.words;
        let folder = self.folder.display().to_string();
        let data = self.data.as_ref().map(|data| data.display().to_string()).unwrap_or_default();
        let say = |text: &str| fill(text, &[("folder", &folder), ("data", &data), ("size", &words.size(ROOM))]);
        let button = |button| (button, words.button(button).to_owned());
        let is_about_removing = match &self.page {
            Page::Asking { repair, .. } => !repair,
            Page::Working { job, .. } | Page::Failed { job, .. } => matches!(job, Job::Remove { .. }),
            Page::Removed(_) => true,
            Page::Welcome | Page::There(_) | Page::Installed => false,
        };
        let view = |heading: &str, text: String, buttons: &[Button]| View {
            title: if is_about_removing { words.remove_title } else { words.install_title }.into(),
            tone: Tone::Plain,
            heading: heading.into(),
            text,
            note: None,
            bar: None,
            check: None,
            buttons: buttons.iter().copied().map(button).collect(),
            default: buttons[0],
            leaves: true,
        };
        match &self.page {
            Page::Welcome => View {
                note: cfg!(windows).then(|| words.unsigned.into()),
                check: Some((words.shortcut_box.into(), self.checked)),
                ..view(words.install_title, format!("{}\n\n{}\n{}", say(words.welcome), say(words.folder), say(words.room)), &[Button::Install, Button::Cancel])
            },
            Page::There(version) => {
                let version = fill(words.version, &[("version", &version.to_string())]);
                let text = format!("{version}\n{}\n\n{}", say(words.folder), words.repair_means);
                view(words.there, text, &[Button::Start, Button::Repair, Button::Remove])
            }
            Page::Asking { repair, open } => {
                let mut lines = Vec::new();
                if !repair {
                    lines.push(words.remove_means.to_owned());
                }
                lines.extend(open.map(|_| words.closes.to_owned()));
                lines.extend(open.filter(|working| *working > 0).map(|working| fill(words.work_ends, &[("count", &working.to_string())])));
                if !repair && self.data.is_some() {
                    lines.push(say(words.data_stays));
                }
                let (heading, button) = if *repair { (words.repair_ask, Button::Repair) } else { (words.remove_ask, Button::Remove) };
                View {
                    check: self.data.as_ref().filter(|_| !repair).map(|_| (say(words.data_box), self.checked)),
                    tone: if open.is_some_and(|working| working > 0) { Tone::Warning } else { Tone::Plain },
                    // Return alone removes nothing.
                    default: Button::Cancel,
                    ..view(heading, lines.join("\n"), &[button, Button::Cancel])
                }
            }
            Page::Working { job, step } => {
                let heading = match job {
                    Job::Remove { .. } => words.removing,
                    Job::Repair { .. } => words.repairing,
                    Job::Install { .. } => words.installing,
                };
                let (text, bar) = self.progress(job, *step);
                let stops = !matches!(job, Job::Remove { .. }) && *step != Some(Step::Finishing);
                View { bar: Some(bar), leaves: stops, ..view(heading, text, &[Button::Cancel]) }
            }
            Page::Installed => view(words.installed, if cfg!(windows) { words.in_menu } else { words.in_list }.into(), &[Button::Start, Button::Close]),
            Page::Removed(left) => view(words.removed, left.say(words).join("\n"), &[Button::Close]),
            Page::Failed { failure, .. } => {
                let [heading, text] = failure.say(words);
                let buttons: &[_] = match failure {
                    failure if failure.needs_page() => &[Button::OpenPage, Button::Close],
                    Failure::NotStarted => &[Button::Close],
                    _ => &[Button::Retry, Button::Close],
                };
                let tone = if failure.is_grave() { Tone::Grave } else { Tone::Warning };
                View { tone, ..view(&heading, text, buttons) }
            }
        }
    }

    fn progress(&self, job: &Job, step: Option<Step>) -> (String, Bar) {
        let words = self.words;
        let starts = if matches!(job, Job::Remove { .. }) { Step::Closing } else { Step::Asking };
        match step.unwrap_or(starts) {
            Step::Asking => (words.asking.into(), Bar::Moving),
            Step::Closing => (words.closing.into(), Bar::Moving),
            Step::Deleting => (words.deleting.into(), Bar::Moving),
            Step::Finishing => (words.finishing.into(), Bar::At(1000)),
            Step::Bringing(progress) => (say(progress, words), Bar::At(thousandths(progress))),
        }
    }
}

/// What goes on now, in one line.
pub fn say(progress: Progress, words: &Words) -> String {
    match progress {
        Progress::Downloading { done, of } => fill(words.downloading, &[("done", &words.size(done)), ("of", &words.size(of))]),
        Progress::Checking { .. } => words.checking.into(),
        Progress::Unpacking { .. } => words.unpacking.into(),
    }
}

/// How far all of the work is. On an ordinary line the download takes most of the time, and on a fast one the disk does.
pub fn thousandths(progress: Progress) -> u16 {
    let (from, to, done, of) = match progress {
        Progress::Downloading { done, of } => (0, 700, done, of),
        Progress::Checking { done, of } => (700, 750, done, of),
        Progress::Unpacking { done, of } => (750, 1000, done, of),
    };
    let part = u128::from(done.min(of)) * (to - from) / u128::from(of.max(1));
    u16::try_from(from + part).unwrap_or(1000)
}

impl Left {
    /// What a person is told about what is still there.
    pub fn say(&self, words: &Words) -> Vec<String> {
        let mut lines = Vec::new();
        lines.extend(self.data.as_ref().map(|data| fill(words.data_is, &[("data", &data.display().to_string())])));
        lines.extend(self.data_gone.then(|| words.data_gone.to_owned()));
        // Windows has them among the data.
        lines.extend((self.data_gone && cfg!(not(windows))).then(|| words.keys_stay.to_owned()));
        lines.extend(self.folder.as_ref().map(|folder| fill(words.others_files, &[("folder", &folder.display().to_string())])));
        lines
    }
}

impl Words {
    pub fn button(&self, button: Button) -> &'static str {
        match button {
            Button::Install => self.install,
            Button::Start => self.start,
            Button::Repair => self.repair,
            Button::Remove => self.remove,
            Button::Retry => self.retry,
            Button::OpenPage => self.open_page,
            Button::Cancel => self.cancel,
            Button::Close => self.close,
        }
    }
}

impl From<Error> for Heard {
    fn from(error: Error) -> Self {
        Self::Failed(error.into())
    }
}
