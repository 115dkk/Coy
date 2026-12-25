//! The pages in a task dialog of Windows. It has one window for all of them, and is made anew for each page (`TDM_NAVIGATE_PAGE`).
//!
//! Windows calls [`called`] for everything that happens, in the one thread that has the window. The work is done in another one, which only
//! leaves word; the dialog looks for that five times a second. So no message ever comes from elsewhere, and the pages need no lock.
use super::{rights, wide};
use crate::pages::{Act, Bar, Button, Ending, Heard, Job, Pages, Tone, View};
use crate::{Failure, PAGE, Setup, log};
use coy_release::Stop;
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, S_FALSE, S_OK, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    ICON_BIG, ICON_SMALL, IDCANCEL, IMAGE_ICON, LR_SHARED, LoadImageW, MB_ICONERROR, MessageBoxW, PostMessageW, SM_CXICON, SM_CXSMICON, SW_SHOWNORMAL,
    SendMessageW, WM_SETICON,
};
use windows::core::{HRESULT, PCWSTR};

/// Coy's icon in this program (build.rs).
const ICON: PCWSTR = PCWSTR(std::ptr::without_provenance(1));
/// In the units of dialogs. All pages have one width, or the window would jump from page to page.
const WIDTH: u32 = 280;
/// How long the program waits for the work to stop after its window is closed. A connection that is silent holds it for longer, but then there is
/// nothing to put away.
const PUTS_AWAY: Duration = Duration::from_secs(5);

/// Looks at the window each time that the dialog does, and may press its buttons: the tests take pictures of it. The first is the window.
pub type Watcher<'a> = &'a mut dyn FnMut(isize, &View);

pub struct Dialog {
    setup: Arc<Setup>,
    pages: Pages,
    says: Sender<Heard>,
    hears: Receiver<Heard>,
    work: Option<(Stop, JoinHandle<()>)>,
    /// What the window shows now.
    view: View,
    ended: Option<Ending>,
    first: Option<Act>,
}

impl Dialog {
    pub fn new(setup: Arc<Setup>, pages: Pages, first: Act) -> Self {
        let (says, hears) = channel();
        Self { setup, view: pages.view(), pages, says, hears, work: None, ended: None, first: Some(first) }
    }

    /// Shows the dialog until the person is through with it. The error is what the last page was about.
    pub fn show(mut self, watcher: Option<Watcher<'_>>) -> Result<Ending, Failure> {
        // Where the work begins at once, or the question has to be found first, there is no page before it.
        if let Some(act) = self.first.take() {
            self.act(act);
        }
        self.view = self.pages.view();
        let page = Box::new(self.page());
        let window = Window { dialog: RefCell::new(self), ready: Cell::new(false), page: RefCell::default(), watcher: RefCell::new(watcher) };
        let config = window.keep(page);
        // Windows leaves the box dead if nobody wants to know in the end whether it is ticked.
        let mut checked = Default::default();
        // SAFETY: `config` and everything that it points to live in `window`, which is there until the dialog is closed.
        let shown = unsafe { TaskDialogIndirect(config, None, None, Some(&mut checked)) };
        let mut dialog = window.dialog.into_inner();
        if let Err(error) = shown {
            // Somebody has pressed a button, and is not to be left with nothing.
            let (title, text) = (wide(&dialog.view.title), wide(format!("{}\n{}\n\n{error}", dialog.view.heading, dialog.view.text)));
            // SAFETY: both texts end with a zero and live until the box is closed.
            unsafe { MessageBoxW(None, PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_ICONERROR) };
        }
        if let Some((stop, work)) = dialog.work.take() {
            stop.stop();
            let until = Instant::now() + PUTS_AWAY;
            while !work.is_finished() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        match dialog.pages.failure() {
            Some(failure) => Err(failure.clone()),
            None => Ok(dialog.ended.unwrap_or(Ending::Cancelled)),
        }
    }

    /// The page that there is now, as Windows wants it. Where something went wrong it has what was said last, for whoever wants to know more.
    fn page(&self) -> Shown {
        let details = self.pages.failure().and_then(|_| log::last());
        Shown::new(&self.view, details.map(|details| (wide(details), wide(self.setup.words.details))))
    }

    /// Does what a button, or the start of the program, has asked for.
    fn act(&mut self, act: Act) {
        match act {
            Act::Nothing => {}
            Act::Begin(job) => self.begin(job),
            Act::Look { repair } => {
                let computer = if self.pages.is_for_all() { self.setup.for_the_computer() } else { None };
                let open = computer.as_ref().unwrap_or(&self.setup).is_open();
                let next = self.pages.ask(repair, open);
                self.act(next);
            }
            Act::LookAtOwn => {
                let next = self.pages.ask_to_give_way(self.setup.is_open());
                self.act(next);
            }
            Act::OpenFolder => {
                let places = self.setup.for_all.as_ref().filter(|_| self.pages.is_for_all()).unwrap_or(&self.setup.places);
                if let Err(error) = self.setup.system.open(places.home.root()) {
                    ::log::warn!("{} cannot be shown: {error}", places.home.root().display());
                }
            }
            Act::Start => match self.setup.start(self.pages.is_for_all()) {
                Ok(()) => self.ended = Some(Ending::Done),
                Err(error) => {
                    ::log::warn!("Coy does not start: {error}");
                    self.pages.not_started();
                }
            },
            Act::OpenPage => open_page(),
            Act::End(ending) => self.ended = Some(ending),
        }
    }

    fn begin(&mut self, job: Job) {
        let (setup, says, stop) = (self.setup.clone(), self.says.clone(), Stop::new());
        let stops = stop.clone();
        // Nobody hears it any more if the window is closed meanwhile.
        let work = std::thread::spawn(move || {
            super::shell::with_com(|| {
                setup.work(&job, &stops, &mut |heard| {
                    let _ = says.send(heard);
                })
            })
        });
        self.work = Some((stop, work));
    }

    /// Something has happened. Gives back what is to be told to the window, which must not be done from here: Windows calls back at once.
    fn on(&mut self, message: TASKDIALOG_NOTIFICATIONS, wparam: usize) -> Vec<Tell> {
        // How it ends is known, and the click that closes the window means nothing else.
        if self.ended.is_some() {
            return Vec::new();
        }
        let mut is_other = false;
        match message {
            TDN_CREATED | TDN_NAVIGATED => return self.prepare(),
            TDN_VERIFICATION_CLICKED => self.pages.check(wparam != 0),
            // The page stays, and what it says of the choice is another text. Windows sends this also for the one that a page begins with.
            TDN_RADIO_BUTTON_CLICKED => self.pages.choose(wparam == FOR_ALL as usize),
            TDN_BUTTON_CLICKED => {
                let act = match button(wparam) {
                    Some(button) => self.pages.press(button),
                    // The cross of the window, and Escape.
                    None => self.pages.leave(),
                };
                self.act(act);
                is_other = true;
            }
            TDN_TIMER => {
                while let Ok(heard) = self.hears.try_recv() {
                    if let Some(act) = self.pages.hear(heard) {
                        self.act(act);
                        is_other = true;
                    }
                }
            }
            _ => return Vec::new(),
        }
        if self.ended.is_some() {
            // Only a button closes the window. Without one, as when the second program is through, this presses it.
            return if message == TDN_BUTTON_CLICKED { Vec::new() } else { vec![Tell::Close] };
        }
        let mut view = self.pages.view();
        std::mem::swap(&mut view, &mut self.view);
        let (before, now) = (view, &self.view);
        if is_other && differs(&before, now) {
            return vec![Tell::Page(Box::new(self.page()))];
        }
        let mut tells = Vec::new();
        if before.text != now.text {
            tells.push(Tell::Text(wide(&now.text)));
        }
        if before.shields != now.shields {
            tells.extend(shields(now));
        }
        if before.bar != now.bar {
            tells.extend(bar(now.bar, before.bar == Some(Bar::Moving)));
        }
        if before.leaves != now.leaves {
            tells.push(Tell::Message(TDM_ENABLE_BUTTON, IDCANCEL.0 as usize, now.leaves.into()));
        }
        tells
    }

    /// A page is there, without what cannot be said when it is made.
    fn prepare(&self) -> Vec<Tell> {
        let mut tells = vec![Tell::Icons];
        tells.extend(shields(&self.view).into_iter().filter(|_| !self.view.shields.is_empty()));
        tells.extend(bar(self.view.bar, self.view.bar.is_some_and(|bar| bar != Bar::Moving)));
        if !self.view.leaves {
            tells.push(Tell::Message(TDM_ENABLE_BUTTON, IDCANCEL.0 as usize, 0));
        }
        tells
    }
}

/// Each button gets Windows' shield or loses it.
fn shields(view: &View) -> Vec<Tell> {
    let shield =
        |(button, _): &(Button, String)| Tell::Message(TDM_SET_BUTTON_ELEVATION_REQUIRED_STATE, id(*button) as usize, view.shields.contains(button).into());
    view.buttons.iter().map(shield).collect()
}

/// Whether it is another page, and not the same one with other numbers on it.
fn differs(before: &View, now: &View) -> bool {
    let same = |view: &View| (view.heading.clone(), view.buttons.clone(), view.bar.is_some(), view.check.as_ref().map(|(text, _)| text.clone()));
    same(before) != same(now) || now.bar.is_none() && before.text != now.text
}

fn bar(bar: Option<Bar>, was_moving: bool) -> Vec<Tell> {
    match bar {
        None => Vec::new(),
        Some(Bar::Moving) => vec![Tell::Message(TDM_SET_MARQUEE_PROGRESS_BAR, 1, 0), Tell::Message(TDM_SET_PROGRESS_BAR_MARQUEE, 1, 0)],
        Some(Bar::At(at)) => {
            // From 0 in the lower half to 1000 in the upper one.
            let begins = [Tell::Message(TDM_SET_MARQUEE_PROGRESS_BAR, 0, 0), Tell::Message(TDM_SET_PROGRESS_BAR_RANGE, 0, 1000 << 16)];
            let begins = begins.into_iter().filter(|_| was_moving);
            begins.chain([Tell::Message(TDM_SET_PROGRESS_BAR_POS, at.into(), 0)]).collect()
        }
    }
}

/// What the window is told.
enum Tell {
    Page(Box<Shown>),
    Text(Vec<u16>),
    Message(TASKDIALOG_MESSAGES, usize, isize),
    Icons,
    Close,
}

/// The dialog while it is there, as Windows hands it back with each call.
struct Window<'a> {
    dialog: RefCell<Dialog>,
    /// The page is there. Between two of them the window takes no message.
    ready: Cell<bool>,
    /// The page that is shown. Nothing says that Windows is through with it once the page is there.
    page: RefCell<Option<(Box<TASKDIALOGCONFIG>, Box<Shown>)>>,
    watcher: RefCell<Option<Watcher<'a>>>,
}

impl Window<'_> {
    /// Makes a page the one that is shown. What Windows gets of it stays where it is until the next one is there.
    fn keep(&self, page: Box<Shown>) -> *const TASKDIALOGCONFIG {
        let config = Box::new(page.config(self));
        let at = &raw const *config;
        self.page.replace(Some((config, page)));
        at
    }

    fn tell(&self, window: HWND, tells: Vec<Tell>) {
        let send = |message: TASKDIALOG_MESSAGES, wparam, lparam| {
            // SAFETY: the window is the dialog's, which calls back only as long as it is there. What a message points to lives until it is through.
            unsafe { SendMessageW(window, message.0 as u32, Some(WPARAM(wparam)), Some(LPARAM(lparam))) };
        };
        for tell in tells {
            match tell {
                Tell::Message(message, wparam, lparam) => send(message, wparam, lparam),
                Tell::Text(text) => send(TDM_SET_ELEMENT_TEXT, TDE_CONTENT.0 as usize, text.as_ptr() as isize),
                Tell::Icons => icons(window),
                Tell::Close => {
                    // One that is grey hears nothing.
                    send(TDM_ENABLE_BUTTON, IDCANCEL.0 as usize, 1);
                    press(window.0.expose_provenance() as isize, Button::Close);
                }
                Tell::Page(page) => {
                    self.ready.set(false);
                    let before = self.page.take();
                    send(TDM_NAVIGATE_PAGE, 0, self.keep(page) as isize);
                    drop(before);
                }
            }
        }
    }
}

/// Windows calls this, for the dialog that `data` points to.
unsafe extern "system" fn called(window: HWND, message: u32, wparam: WPARAM, _: LPARAM, data: isize) -> HRESULT {
    // SAFETY: it is the `Window` of `Dialog::show`, which is there until the dialog is closed. Nothing changes it but through its cells.
    let this = unsafe { &*(data as *const Window<'_>) };
    let message = TASKDIALOG_NOTIFICATIONS(message as i32);
    if message == TDN_CREATED || message == TDN_NAVIGATED {
        this.ready.set(true);
        rights::WINDOW.store(window.0.expose_provenance() as isize, Ordering::Relaxed);
    }
    // A click that came while the pages changed belonged to the one before.
    if !this.ready.get() {
        return if message == TDN_BUTTON_CLICKED { S_FALSE } else { S_OK };
    }
    // Nobody has it now: whoever sends messages has let go of it before. Were that wrong, the window would miss one tick.
    let Ok(mut dialog) = this.dialog.try_borrow_mut() else { return if message == TDN_BUTTON_CLICKED { S_FALSE } else { S_OK } };
    let tells = dialog.on(message, wparam.0);
    let is_over = dialog.ended.is_some();
    let view = dialog.view.clone();
    drop(dialog);
    this.tell(window, tells);
    if message == TDN_TIMER
        && this.ready.get()
        && let Some(watcher) = this.watcher.borrow_mut().as_mut()
    {
        watcher(window.0.expose_provenance() as isize, &view);
    }
    // A button closes the dialog unless somebody says no.
    if message == TDN_BUTTON_CLICKED && !is_over { S_FALSE } else { S_OK }
}

/// A page as Windows wants it. What the structure points to is in here.
struct Shown {
    title: Vec<u16>,
    heading: Vec<u16>,
    text: Vec<u16>,
    note: Option<Vec<u16>>,
    check: Option<(Vec<u16>, bool)>,
    details: Option<(Vec<u16>, Vec<u16>)>,
    /// Kept for `buttons` and `choice`, which point to them.
    _names: Vec<Vec<u16>>,
    buttons: Vec<TASKDIALOG_BUTTON>,
    default: i32,
    /// The two ways to install Coy, and the number of the one that is chosen.
    choice: Vec<TASKDIALOG_BUTTON>,
    chosen: i32,
    tone: Tone,
    bar: bool,
}

impl Shown {
    /// `details` are folded away behind a word.
    fn new(view: &View, details: Option<(Vec<u16>, Vec<u16>)>) -> Self {
        let ways = view.choice.iter().flat_map(|(names, _)| [FOR_ME, FOR_ALL].into_iter().zip(names));
        let all = view.buttons.iter().map(|(button, name)| (id(*button), name)).chain(ways);
        let (names, mut buttons): (Vec<_>, Vec<_>) = all
            .map(|(number, name)| {
                let name = wide(name);
                // What it points to stays where it is when the list of the names is moved.
                let button = TASKDIALOG_BUTTON { nButtonID: number, pszButtonText: PCWSTR(name.as_ptr()) };
                (name, button)
            })
            .unzip();
        let choice = buttons.split_off(view.buttons.len());
        Self {
            title: wide(&view.title),
            heading: wide(&view.heading),
            text: wide(&view.text),
            note: view.note.as_ref().map(wide),
            check: view.check.as_ref().map(|(text, checked)| (wide(text), *checked)),
            details,
            buttons,
            _names: names,
            default: id(view.default),
            choice,
            chosen: if view.choice.as_ref().is_some_and(|(_, for_all)| *for_all) { FOR_ALL } else { FOR_ME },
            tone: view.tone,
            bar: view.bar.is_some(),
        }
    }

    fn config(&self, window: &Window<'_>) -> TASKDIALOGCONFIG {
        let text = |text: &Vec<u16>| PCWSTR(text.as_ptr());
        let maybe = |given: Option<&Vec<u16>>| given.map_or(PCWSTR::null(), text);
        let mut flags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_CALLBACK_TIMER | TDF_CAN_BE_MINIMIZED;
        if self.bar {
            flags |= TDF_SHOW_PROGRESS_BAR;
        }
        if self.check.as_ref().is_some_and(|(_, checked)| *checked) {
            flags |= TDF_VERIFICATION_FLAG_CHECKED;
        }
        let (icon, module) = match self.tone {
            Tone::Plain => (ICON, this_module()),
            // The system's own icons lie in no program.
            Tone::Warning => (TD_WARNING_ICON, HINSTANCE::default()),
            Tone::Grave => (TD_ERROR_ICON, HINSTANCE::default()),
        };
        let details = self.details.as_ref();
        TASKDIALOGCONFIG {
            cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
            hInstance: module,
            dwFlags: flags,
            pszWindowTitle: text(&self.title),
            Anonymous1: TASKDIALOGCONFIG_0 { pszMainIcon: icon },
            pszMainInstruction: text(&self.heading),
            pszContent: text(&self.text),
            cButtons: self.buttons.len() as u32,
            pButtons: self.buttons.as_ptr(),
            nDefaultButton: self.default,
            cRadioButtons: self.choice.len() as u32,
            pRadioButtons: self.choice.as_ptr(),
            nDefaultRadioButton: self.chosen,
            pszVerificationText: maybe(self.check.as_ref().map(|(text, _)| text)),
            pszExpandedInformation: maybe(details.map(|(details, _)| details)),
            pszExpandedControlText: maybe(details.map(|(_, more)| more)),
            pszCollapsedControlText: maybe(details.map(|(_, more)| more)),
            pszFooter: maybe(self.note.as_ref()),
            pfCallback: Some(called),
            lpCallbackData: std::ptr::from_ref(window) as isize,
            cxWidth: WIDTH,
            ..Default::default()
        }
    }
}

/// Presses a button of the dialog, for a [`Watcher`].
pub fn press(window: isize, button: Button) {
    let window = HWND(std::ptr::with_exposed_provenance_mut(window as usize));
    // SAFETY: the message carries a number and no pointer.
    let _ = unsafe { PostMessageW(Some(window), TDM_CLICK_BUTTON.0 as u32, WPARAM(id(button) as usize), LPARAM(0)) };
}

/// Chooses one of the two ways to install Coy, for a [`Watcher`].
pub fn choose(window: isize, for_all: bool) {
    let window = HWND(std::ptr::with_exposed_provenance_mut(window as usize));
    let number = if for_all { FOR_ALL } else { FOR_ME };
    // SAFETY: the message carries a number and no pointer.
    let _ = unsafe { PostMessageW(Some(window), TDM_CLICK_RADIO_BUTTON.0 as u32, WPARAM(number as usize), LPARAM(0)) };
}

/// The numbers of the two ways to install Coy.
const FOR_ME: i32 = 201;
const FOR_ALL: i32 = 202;

/// The number of a button. Whatever leaves the page is Windows' own number for that, so that Escape and the cross do the same.
fn id(button: Button) -> i32 {
    match button {
        Button::Cancel | Button::Close => IDCANCEL.0,
        Button::Install => 101,
        Button::Start => 102,
        Button::Repair => 103,
        Button::Remove => 104,
        Button::Retry => 105,
        Button::OpenPage => 106,
        Button::OpenFolder => 107,
        Button::ForAll => 108,
        Button::GiveWay => 109,
    }
}

fn button(number: usize) -> Option<Button> {
    use Button::*;
    let all = [Install, Start, Repair, Remove, Retry, OpenPage, OpenFolder, ForAll, GiveWay];
    all.into_iter().find(|button| id(*button) as usize == number)
}

fn this_module() -> HINSTANCE {
    // SAFETY: without a name it is this program, which is there as long as it runs.
    unsafe { GetModuleHandleW(None) }.map(Into::into).unwrap_or_default()
}

/// The icons of the window itself, in the taskbar and beside its title.
fn icons(window: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics;
    for (kind, metric) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
        // SAFETY: the icon is this program's, and Windows keeps it as long as the program runs (`LR_SHARED`).
        unsafe {
            let side = GetSystemMetrics(metric);
            if let Ok(icon) = LoadImageW(Some(this_module()), ICON, IMAGE_ICON, side, side, LR_SHARED) {
                SendMessageW(window, WM_SETICON, Some(WPARAM(kind as usize)), Some(LPARAM(icon.0 as isize)));
            }
        }
    }
}

fn open_page() {
    let (verb, page) = (wide("open"), wide(PAGE));
    // SAFETY: both texts end with a zero. The address is always the same, and no part of it comes from elsewhere.
    unsafe { ShellExecuteW(None, PCWSTR(verb.as_ptr()), PCWSTR(page.as_ptr()), None, None, SW_SHOWNORMAL) };
}
