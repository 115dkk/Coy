//! The pages of the setup as a state: what each one says, what its buttons do, and what comes after it. It knows no window. The dialog of Windows
//! shows it, and the tests press its buttons.
use crate::for_all::Change;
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
    /// Shows where Coy lies. Windows hides the folder in which it is for one account.
    OpenFolder,
    /// From a Coy that is there for this account alone to one for all accounts.
    ForAll,
    /// Takes the one away that is there for this account alone, where another one is there for all.
    GiveWay,
    /// Leaves without doing it, or stops what is going on.
    Cancel,
    Close,
}

/// Work that takes a while. Whoever shows the pages does it on a thread of its own and says what comes of it ([`Heard`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    Install {
        on_desktop: bool,
    },
    Repair {
        end_work: bool,
    },
    Remove {
        with_data: bool,
        end_work: bool,
    },
    /// Puts in what a person's Coy has downloaded into this folder for all accounts.
    Take(PathBuf),
    /// What a person has started for all accounts. An administrator's rights are for another program (for_all.rs), and `end_work` is about the tasks
    /// of this person's Coy.
    ForAll {
        change: Change,
        end_work: bool,
    },
}

impl Job {
    fn is_removing(&self) -> bool {
        matches!(self, Self::Remove { .. } | Self::ForAll { change: Change::Remove { .. }, .. })
    }

    fn is_repairing(&self) -> bool {
        matches!(self, Self::Repair { .. } | Self::ForAll { change: Change::Repair, .. })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    Step(Step),
    Installed,
    Removed(Left),
    Failed(Failure),
    /// The second program did not do it, because somebody has said no or because of something that it has told them itself. `code` is the number that
    /// it ended with. This is what is there now, for this account and for all.
    Back {
        code: u8,
        own: Found,
        all: Found,
    },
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
    /// The same for the Coy that is there for this account alone, before it gives way to the one for all: [`Pages::ask_to_give_way`].
    LookAtOwn,
    /// Starts Coy, and the setup ends.
    Start,
    OpenPage,
    OpenFolder,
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
    Asking { about: Question, open: Option<usize> },
    Working { job: Job, step: Option<Step> },
    Installed,
    Removed(Left),
    Failed { failure: Failure, job: Job },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Question {
    Repair,
    Remove,
    GiveWay,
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
    /// The two ways to install Coy, and whether the second is chosen, which is for all accounts.
    pub choice: Option<([String; 2], bool)>,
    /// A box to tick, and whether it is ticked.
    pub check: Option<(String, bool)>,
    /// The first one is what somebody most likely wants, except where that cannot be undone.
    pub buttons: Vec<(Button, String)>,
    pub default: Button,
    /// Windows asks for an administrator's rights after these, and they have its shield.
    pub shields: Vec<Button>,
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

/// One of the two places where Coy can be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    pub folder: PathBuf,
    pub found: Found,
}

/// Which page is shown, and what the person has chosen so far.
pub struct Pages {
    words: &'static Words,
    /// For this account alone.
    own: Known,
    /// For all accounts, where that is possible, and whether the system asks for an administrator's rights before anything is changed there.
    all: Option<(Known, bool)>,
    /// Which of the two it is about.
    for_all: bool,
    data: Option<PathBuf>,
    page: Page,
    checked: bool,
    /// Whether the person wants a shortcut on the desktop. The box says something else on another page.
    on_desktop: bool,
    /// Nobody is asked anything, and the last page is not shown if all went well: another window waits for this one.
    is_the_second: bool,
}

impl Pages {
    /// The first page where Coy can only be installed for this account. Somebody who comes to remove Coy is asked about that at once.
    pub fn new(words: &'static Words, folder: PathBuf, data: Option<PathBuf>, found: &Found, wish: Wish) -> (Self, Act) {
        Self::with_choice(words, Known { folder, found: found.clone() }, None, data, wish, false)
    }

    /// The first page where there is a choice. `for_all` is what it begins with, and what it stays with if Coy is there already.
    pub fn with_choice(words: &'static Words, own: Known, all: Option<(Known, bool)>, data: Option<PathBuf>, wish: Wish, for_all: bool) -> (Self, Act) {
        let for_all = for_all && all.is_some();
        let mut pages = Self { words, own, all, for_all, data, page: Page::Welcome, checked: true, on_desktop: true, is_the_second: false };
        let act = pages.begins(wish);
        (pages, act)
    }

    /// The window of the second program, which does the work at once.
    pub fn of_the_second(words: &'static Words, folder: PathBuf, job: Job) -> (Self, Act) {
        let (mut pages, _) = Self::new(words, folder, None, &Found::Nothing, Wish::Any);
        pages.is_the_second = true;
        let act = pages.begin(job);
        (pages, act)
    }

    fn begins(&mut self, wish: Wish) -> Act {
        (self.page, self.checked) = (Page::Welcome, self.on_desktop);
        match self.about().found.clone() {
            _ if wish == Wish::Remove => Act::Look { repair: false },
            Found::SomebodyElses => self.somebody_elses(),
            Found::There(version) => {
                self.page = Page::There(version);
                if wish == Wish::Repair { Act::Look { repair: true } } else { Act::Nothing }
            }
            Found::Nothing | Found::Unfinished => Act::Nothing,
        }
    }

    fn somebody_elses(&mut self) -> Act {
        let failure = Failure::NotOurs(self.about().folder.clone());
        self.page = Page::Failed { failure, job: self.installing() };
        Act::Nothing
    }

    fn about(&self) -> &Known {
        self.all.as_ref().filter(|_| self.for_all).map_or(&self.own, |(all, _)| all)
    }

    /// Whether this is about the Coy of all accounts, or about that of this one.
    pub fn is_for_all(&self) -> bool {
        self.for_all
    }

    /// Whether the system asks for an administrator's rights before it goes on.
    fn asks_for_rights(&self) -> bool {
        self.for_all && self.all.as_ref().is_some_and(|(_, asks)| *asks)
    }

    fn has_its_own(&self) -> bool {
        matches!(self.own.found, Found::There(_) | Found::Unfinished)
    }

    /// Whether nothing is installed by this, because Coy is there for all accounts already. The one for this account alone goes.
    fn only_gives_way(&self, job: &Job) -> bool {
        let is_there = self.all.as_ref().is_some_and(|(all, _)| matches!(all.found, Found::There(_)));
        is_there && matches!(job, Job::ForAll { change: Change::Install { .. }, .. })
    }

    fn installing(&self) -> Job {
        let on_desktop = self.on_desktop;
        if self.for_all { Job::ForAll { change: Change::Install { on_desktop }, end_work: false } } else { Job::Install { on_desktop } }
    }

    /// The question before Coy is removed, or closed for a repair. `open` is on how many tasks Coy works, or `None` if it does not run.
    pub fn ask(&mut self, repair: bool, open: Option<usize>) -> Act {
        self.asks(if repair { Question::Repair } else { Question::Remove }, open)
    }

    /// The question before the Coy that is there for this account alone is closed, and taken away for the one of all accounts.
    pub fn ask_to_give_way(&mut self, open: Option<usize>) -> Act {
        self.asks(Question::GiveWay, open)
    }

    fn asks(&mut self, about: Question, open: Option<usize>) -> Act {
        if about != Question::Remove && open.is_none() {
            return self.agreed(about, None);
        }
        self.page = Page::Asking { about, open };
        self.checked = false;
        Act::Nothing
    }

    /// The person has said yes, also to stopping so many tasks.
    fn agreed(&mut self, about: Question, open: Option<usize>) -> Act {
        let end_work = open.is_some_and(|working| working > 0);
        let with_data = self.checked && self.data.is_some();
        let change = match about {
            Question::GiveWay => Change::Install { on_desktop: self.on_desktop },
            Question::Repair => Change::Repair,
            Question::Remove => Change::Remove { with_data },
        };
        self.begin(match about {
            _ if self.for_all => Job::ForAll { change, end_work },
            Question::Remove => Job::Remove { with_data, end_work },
            _ => Job::Repair { end_work },
        })
    }

    fn begin(&mut self, job: Job) -> Act {
        self.page = Page::Working { job: job.clone(), step: None };
        Act::Begin(job)
    }

    /// Whether Coy is to be installed for all accounts.
    pub fn choose(&mut self, for_all: bool) {
        if self.page == Page::Welcome && self.all.is_some() {
            self.for_all = for_all;
        }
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
            (Button::Install, Page::Welcome) => {
                self.on_desktop = self.checked;
                match self.about().found {
                    Found::SomebodyElses => self.somebody_elses(),
                    _ if self.for_all && self.has_its_own() => Act::LookAtOwn,
                    _ => {
                        let job = self.installing();
                        self.begin(job)
                    }
                }
            }
            (Button::Install | Button::Repair | Button::Remove | Button::GiveWay, Page::Asking { about, open }) => self.agreed(about, open),
            (Button::Repair, _) => Act::Look { repair: true },
            (Button::Remove, _) => Act::Look { repair: false },
            (Button::GiveWay, _) => Act::LookAtOwn,
            (Button::ForAll, _) => {
                (self.for_all, self.page, self.checked) = (true, Page::Welcome, self.on_desktop);
                Act::Nothing
            }
            // The person has said yes in the other window.
            (Button::Retry, Page::Failed { job, .. }) if self.is_the_second => self.begin(job),
            // Whether Coy runs may be another matter by now.
            (Button::Retry, Page::Failed { job, .. }) if job.is_removing() => Act::Look { repair: false },
            (Button::Retry, Page::Failed { job, failure: Failure::StillOpen }) if job.is_repairing() => Act::Look { repair: true },
            (Button::Retry, Page::Failed { job, .. }) => self.begin(job),
            (Button::Start, _) => Act::Start,
            (Button::OpenPage, _) => Act::OpenPage,
            (Button::OpenFolder, _) => Act::OpenFolder,
            (Button::Cancel | Button::Close | Button::Retry, _) => self.leave(),
            // Of a page that has none.
            (Button::Install, _) => Act::Nothing,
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
        let was_there = matches!(&self.page, Page::Working { job, .. } if self.only_gives_way(job));
        match (heard, &mut self.page) {
            (Heard::Step(now), Page::Working { step, .. }) => {
                *step = Some(now);
                None
            }
            (Heard::Installed | Heard::Removed(_), _) if self.is_the_second => Some(Act::End(Ending::Done)),
            // The one for all accounts was there before, and is the only one now.
            (Heard::Installed, _) if was_there => {
                self.own.found = Found::Nothing;
                Some(self.begins(Wish::Any))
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
                let about = match job {
                    job if job.is_removing() => Question::Remove,
                    job if job.is_repairing() => Question::Repair,
                    _ => Question::GiveWay,
                };
                self.page = Page::Asking { about, open: Some(working) };
                Some(Act::Nothing)
            }
            (Heard::Back { own, all, .. }, _) => {
                self.own.found = own;
                self.all.iter_mut().for_each(|(there, _)| there.found = all.clone());
                Some(self.begins(Wish::Any))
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
        let folder = self.about().folder.display().to_string();
        let data = self.data.as_ref().map(|data| data.display().to_string()).unwrap_or_default();
        let say = |text: &str| fill(text, &[("folder", &folder), ("data", &data), ("size", &words.size(ROOM))]);
        let button = |button| (button, words.button(button).to_owned());
        let is_about_removing = match &self.page {
            Page::Asking { about, .. } => *about == Question::Remove,
            Page::Working { job, .. } | Page::Failed { job, .. } => job.is_removing(),
            Page::Removed(_) => true,
            Page::Welcome | Page::There(_) | Page::Installed => false,
        };
        let shields = |wanted: &[Button]| if self.asks_for_rights() { wanted.to_vec() } else { Vec::new() };
        let view = |heading: &str, text: String, buttons: &[Button]| View {
            title: if is_about_removing { words.remove_title } else { words.install_title }.into(),
            tone: Tone::Plain,
            heading: heading.into(),
            text,
            note: None,
            bar: None,
            choice: None,
            check: None,
            buttons: buttons.iter().copied().map(button).collect(),
            default: buttons[0],
            shields: Vec::new(),
            leaves: true,
        };
        match &self.page {
            Page::Welcome => {
                let mut text = format!("{}\n\n{}\n{}\n{}", say(words.welcome), say(words.folder), say(words.room), words.rights(self.for_all));
                if self.for_all && self.has_its_own() {
                    text = format!("{text}\n\n{}", words.gives_way);
                }
                View {
                    note: cfg!(windows).then(|| words.unsigned.into()),
                    choice: self.all.as_ref().map(|_| ([words.for_me.into(), words.for_all.into()], self.for_all)),
                    check: Some((words.shortcut_box.into(), self.checked)),
                    shields: shields(&[Button::Install]),
                    ..view(words.install_title, text, &[Button::Install, Button::Cancel])
                }
            }
            Page::There(version) => {
                let version = fill(words.version, &[("version", &version.to_string())]);
                let has_two = self.for_all && self.has_its_own();
                let which = if self.for_all { format!("{}\n", words.there_for_all) } else { String::new() };
                let too = if has_two { format!("\n\n{}", words.own_too) } else { String::new() };
                let text = format!("{which}{version}\n{}\n\n{}{too}", say(words.folder), words.repair_means);
                let more = if has_two { Some(Button::GiveWay) } else { self.all.as_ref().filter(|_| !self.for_all).map(|_| Button::ForAll) };
                let buttons: Vec<_> = [Button::Start, Button::Repair, Button::Remove].into_iter().chain(more).collect();
                View { shields: shields(&[Button::Repair]), ..view(words.there, text, &buttons) }
            }
            Page::Asking { about, open } => {
                let mut lines = Vec::new();
                match about {
                    Question::Remove if self.for_all => lines.push(words.remove_for_all.to_owned()),
                    Question::Remove => lines.push(words.remove_means.to_owned()),
                    Question::GiveWay => lines.push(words.gives_way.to_owned()),
                    Question::Repair => {}
                }
                lines.extend(open.map(|_| words.closes.to_owned()));
                lines.extend(open.filter(|working| *working > 0).map(|working| fill(words.work_ends, &[("count", &working.to_string())])));
                let data = self.data.as_ref().filter(|_| *about == Question::Remove);
                lines.extend(data.map(|_| say(words.data_stays)));
                let (heading, button) = match about {
                    Question::Repair => (words.repair_ask, Button::Repair),
                    Question::Remove => (words.remove_ask, Button::Remove),
                    // If Coy is there for all accounts, there is nothing left to install.
                    Question::GiveWay if matches!(self.about().found, Found::There(_)) => (words.give_way_ask, Button::GiveWay),
                    Question::GiveWay => (words.give_way_ask, Button::Install),
                };
                View {
                    check: data.map(|_| (say(words.data_box), self.checked)),
                    tone: if open.is_some_and(|working| working > 0) { Tone::Warning } else { Tone::Plain },
                    // Return alone removes nothing.
                    default: Button::Cancel,
                    shields: shields(&[Button::Install, Button::Repair, Button::Remove]),
                    ..view(heading, lines.join("\n"), &[button, Button::Cancel])
                }
            }
            Page::Working { job, step } => {
                let heading = match job {
                    job if job.is_removing() || self.only_gives_way(job) => words.removing,
                    job if job.is_repairing() => words.repairing,
                    _ => words.installing,
                };
                let (text, bar) = self.progress(job, *step);
                // What another window does is cancelled there.
                let stops = !job.is_removing() && *step != Some(Step::Finishing) && !(matches!(job, Job::ForAll { .. }) && self.asks_for_rights());
                View { bar: Some(bar), leaves: stops, ..view(heading, text, &[Button::Cancel]) }
            }
            Page::Installed => {
                let buttons = [Button::Start, Button::OpenFolder, Button::Close];
                view(words.installed, if cfg!(windows) { words.in_menu } else { words.in_list }.into(), &buttons)
            }
            Page::Removed(left) => view(words.removed, left.say(words).join("\n"), &[Button::Close]),
            Page::Failed { failure, job } => {
                let [heading, text] = failure.say(words);
                let buttons: &[_] = match failure {
                    failure if failure.needs_page() => &[Button::OpenPage, Button::Close],
                    Failure::NotStarted => &[Button::Close],
                    // Coy downloads it once more. Here it would be the same file again.
                    Failure::Getting(Error::Damaged) if matches!(job, Job::Take(_)) => &[Button::Close],
                    _ => &[Button::Retry, Button::Close],
                };
                let tone = if failure.is_grave() { Tone::Grave } else { Tone::Warning };
                // Before anything is removed, somebody is asked once more.
                let shields = if job.is_removing() { Vec::new() } else { shields(&[Button::Retry]) };
                View { tone, shields, ..view(&heading, text, buttons) }
            }
        }
    }

    fn progress(&self, job: &Job, step: Option<Step>) -> (String, Bar) {
        let words = self.words;
        let starts = match job {
            job if self.only_gives_way(job) => Step::Closing,
            Job::ForAll { .. } if self.asks_for_rights() => Step::InAnotherWindow,
            Job::Take(_) => Step::Bringing(Progress::Copying { done: 0, of: 1 }),
            job if job.is_removing() => Step::Closing,
            _ => Step::Asking,
        };
        match step.unwrap_or(starts) {
            // That one has a bar which says how far it is.
            Step::InAnotherWindow => (words.second_window.into(), Bar::Moving),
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
        Progress::Copying { .. } | Progress::Checking { .. } => words.checking.into(),
        Progress::Unpacking { .. } => words.unpacking.into(),
    }
}

/// How far all of the work is. On an ordinary line the download takes most of the time, and on a fast one the disk does.
pub fn thousandths(progress: Progress) -> u16 {
    let (from, to, done, of) = match progress {
        Progress::Downloading { done, of } | Progress::Copying { done, of } => (0, 700, done, of),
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
    pub fn rights(&self, for_all: bool) -> &'static str {
        if for_all { self.rights_needed } else { self.no_rights_needed }
    }

    pub fn button(&self, button: Button) -> &'static str {
        match button {
            Button::Install => self.install,
            Button::Start => self.start,
            Button::Repair => self.repair,
            Button::Remove => self.remove,
            Button::Retry => self.retry,
            Button::OpenPage => self.open_page,
            Button::OpenFolder => self.open_folder,
            Button::ForAll => self.install_for_all,
            Button::GiveWay => self.give_way,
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
