//! A terminal as a document. The program runs in the core and goes on there while its tab is hidden, the session is another or the
//! connection is gone; this document has the grid that its output makes.
//!
//! - `session.rs` begins the program and carries what it writes and what is typed; `hub.rs` has the connection that all terminals share and
//!   what the core says of them; `jobs.rs` follows a command of the agent, which can only be looked at.
//! - `element.rs` draws the grid, `input.rs` takes the keys, the input method, the mouse and the clipboard, `find.rs` is the bar that finds.
//! - The grid itself, and every byte that goes back, is the crate `coy-terminal`.
//!
//! **A hidden terminal goes on reading.** Other documents end their watches when they are not shown. This one would lose what it is for: the
//! core keeps the last 200 000 characters of a program and the grid 10 000 lines. It draws nothing and has no timer meanwhile.

mod colors;
mod element;
mod find;
mod hub;
mod input;
mod jobs;
mod session;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use coy_i18n::Arg;
use coy_terminal::find::Query;
use coy_terminal::{Fair, Mode, Palette, Screen, Size, Span, View};
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::input as input_field;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarHandle};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::document::{AnyDocument, Closing, Document, DocumentEvent, DocumentKey, Mark, Open};
use super::folder::{Folder, FolderId};
use super::fs::Trouble;
use super::keys::Find;
use super::page;
use crate::confirm::Question;
use crate::connection::Core;
use crate::strings::{self, I18n, listed, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};
use element::{Cells, Drawn, Grid};
use find::Search;
use hub::{Activity, Board, Profile, board};
use input::Pointer;
use jobs::{Job, Jobs};
use session::{Ask, Begin, End, News, Session};

actions!(
    terminal,
    [
        /// Copies what is selected in the terminal that has the keys.
        Copy,
        /// Types what is on the clipboard into it.
        Paste
    ]
);

/// What a document of this kind shows.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Source {
    /// A shell of the core's list, by its name there; the usual one without a name.
    Shell {
        profile: String,
    },
    /// A terminal that the core has already.
    Known,
    Job(Job),
}

/// What is to be in a terminal, from when it is asked for until its document is made: a key has nothing but an id.
#[derive(Default)]
struct Asked(HashMap<SharedString, Source>);

impl Global for Asked {}

/// The terminals that are open, to tell two of one shell apart.
#[derive(Default)]
struct Opened(Rc<RefCell<Vec<Named>>>);

struct Named {
    serial: u64,
    folder: FolderId,
    shell: SharedString,
}

impl Global for Opened {}

pub fn open(folder: &Folder, id: SharedString, core: Option<Core>, window: &mut Window, cx: &mut App) -> AnyDocument {
    let source = cx.default_global::<Asked>().0.remove(&id);
    let source = source.unwrap_or_else(|| Job::read(&id).map_or(Source::Known, Source::Job));
    AnyDocument::new(cx.new(|cx| TerminalDocument::new(folder.clone(), id, source, core, window, cx)))
}

/// Opens a new terminal in `folder`.
pub fn new(folder: &Folder, window: &mut Window, cx: &mut App) {
    start(folder, Source::Shell { profile: String::new() }, window, cx);
}

fn start(folder: &Folder, source: Source, window: &mut Window, cx: &mut App) {
    static MADE: AtomicU64 = AtomicU64::new(1);
    let id = match &source {
        Source::Job(job) => job.id(),
        // The core may outlive this program and still have its terminals, so the time is in it. It takes an id of this form only.
        _ => format!("term_coy-{:x}-{}", chrono::Utc::now().timestamp_millis(), MADE.fetch_add(1, Ordering::Relaxed)).into(),
    };
    cx.default_global::<Asked>().0.insert(id.clone(), source);
    super::open(folder, Open::keep(DocumentKey::Terminal { id }), window, cx);
}

/// Shows the output of a command that the agent of `thread` left running, by the core's name for it.
pub fn open_job(folder: &Folder, thread: &str, task: &str, command: &str, window: &mut Window, cx: &mut App) {
    let job = Job { thread: thread.to_owned().into(), task: task.to_owned().into(), command: jobs::one_line(command).into() };
    start(folder, Source::Job(job), window, cx);
}

/// The button that shows what a background command prints, for the row of the conversation that tells of it; none for an agent's work, and
/// for a command that has no name yet or that nobody knows any more.
pub fn output_button(job: &coy_presentation::Job, command: &str, app: &AppTheme, cx: &App) -> Option<AnyElement> {
    if job.agent.is_some() || job.id.is_empty() || job.state.is_none() {
        return None;
    }
    let (task, command, label) = (job.id.clone(), command.to_owned(), t(cx, "Show output"));
    let button = Button::new("show-output").ghost().with_size(px(14. / 0.75)).size(px(24.)).tooltip(label.clone()).accessibility_label(label);
    let button = button.icon(Icon::new(gpui_kit::assets::IconName::ArrowUpRight).text_color(app.icon_muted));
    let button = button.on_click(move |_, window, cx| {
        cx.stop_propagation();
        let Some(folder) = super::here(cx) else { return };
        let Some(thread) = folder.thread().map(str::to_owned) else { return };
        open_job(&folder, &thread, &task, &command, window, cx);
    });
    Some(button.into_any_element())
}

/// Shows the terminal of `folder` that was used last, or a new one (Ctrl+`).
pub fn summon(folder: &Folder, window: &mut Window, cx: &mut App) {
    let is_shell = |key: &&DocumentKey| matches!(key, DocumentKey::Terminal { id } if Job::read(id).is_none());
    match super::open_documents(cx).iter().find(is_shell).cloned() {
        Some(terminal) => super::open(folder, Open::keep(terminal), window, cx),
        None => new(folder, window, cx),
    }
}

/// What the plus at the end of the tabs offers: the usual shell, the others that the computer has, a page, the terminals of this folder that
/// have no tab, and the commands that the agent left running.
pub fn new_menu(menu: PopupMenu, folder: &Folder, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let board = board(cx);
    if let Some(core) = super::workbench(cx).and_then(|workbench| workbench.read(cx).core.clone()) {
        board.update(cx, |board, cx| board.set_core(Some(core), cx));
    }
    let thread = super::here(cx).filter(|here| here.id() == folder.id()).and_then(|here| here.thread().map(str::to_owned));
    let (profiles, jobs) =
        (board.update(cx, |board, cx| board.read_profiles(cx)), thread.zip(board.read(cx).core().cloned()).map(|(thread, core)| jobs::list(&core, &thread)));
    let known = board.read(cx).profiles();
    // The menu is there at once and gets the rest when the core has answered.
    let own = folder.clone();
    cx.spawn_in(window, async move |menu, cx| {
        let profiles = profiles.await.unwrap_or_default();
        let jobs = match jobs {
            Some(jobs) => jobs.await.unwrap_or_default(),
            None => Jobs::default(),
        };
        let _ = menu.update_in(cx, |menu, window, cx| menu.rebuild(window, cx, |menu, _, cx| offer(menu, &own, &profiles, &jobs, cx)));
    })
    .detach();
    offer(menu, folder, known.as_deref().unwrap_or_default(), &Jobs::default(), cx)
}

fn offer(mut menu: PopupMenu, folder: &Folder, profiles: &[Profile], jobs: &Jobs, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let entry = |label: SharedString, source: Source| {
        let folder = folder.clone();
        PopupMenuItem::new(label).on_click(move |_, window, cx| start(&folder, source.clone(), window, cx))
    };
    menu = menu.max_w(px(420.)).scrollable(true).item(entry(t(cx, "New terminal"), Source::Shell { profile: String::new() }));
    for profile in profiles.iter().filter(|profile| !profile.default) {
        menu = menu.item(entry(profile.label.clone().into(), Source::Shell { profile: profile.id.clone() }));
    }
    if page::is_offered(cx) {
        let folder = folder.clone();
        menu = menu.separator().item(PopupMenuItem::new(t(cx, "New page")).on_click(move |_, window, cx| page::new(&folder, window, cx)));
    }
    let open: Vec<SharedString> = super::open_documents(cx)
        .iter()
        .filter_map(|key| match key {
            DocumentKey::Terminal { id } => Some(id.clone()),
            _ => None,
        })
        .collect();
    let board = board(cx);
    let here = |cwd: &str| Folder::new(cwd.to_owned(), None).id() == folder.id();
    let running: Vec<(SharedString, SharedString)> = board
        .read(cx)
        .tabs()
        .iter()
        .filter(|tab| tab.running && tab.cwd.as_deref().is_some_and(here) && !open.iter().any(|id| *id == tab.id))
        .map(|tab| (tab.id.clone().into(), tab.shell.clone().into()))
        .collect();
    if !running.is_empty() {
        menu = menu.separator().label(t(cx, "Running terminals"));
        for (id, shell) in running {
            let folder = folder.clone();
            let key = DocumentKey::Terminal { id };
            menu = menu.item(PopupMenuItem::new(shell).on_click(move |_, window, cx| super::open(&folder, Open::keep(key.clone()), window, cx)));
        }
    }
    if !jobs.running.is_empty() {
        menu = menu.separator().label(t(cx, "Background tasks"));
        for job in &jobs.running {
            menu = menu.item(entry(shortened(&job.command, 48), Source::Job(job.clone())));
        }
    }
    if !jobs.ended.is_empty() {
        menu = menu.separator().label(t(cx, "Ended background tasks"));
        for ended in &jobs.ended {
            let (folder, source) = (folder.clone(), Source::Job(ended.job.clone()));
            let item = PopupMenuItem::element(ended_row(ended.clone())).accessibility_label(ended.job.command.clone());
            menu = menu.item(item.on_click(move |_, window, cx| start(&folder, source.clone(), window, cx)));
        }
    }
    menu
}

/// The row of a command that has ended. How it ended, and until when its output can be read, says the pointer.
fn ended_row(row: jobs::Ended) -> impl Fn(&mut Window, &mut App) -> Stateful<Div> + 'static {
    move |_, cx| {
        let app = AppTheme::global(cx).clone();
        let until =
            strings::local_time(&cx.global::<I18n>().0, row.until).map(|at| t_with(cx, "The output is kept until {{time}}.", &[("time", Arg::Str(&at.time))]));
        let words = [Some(shortened(&row.job.command, 300)), Some(ended(&row.end, cx)), until].into_iter().flatten().collect::<Vec<_>>().join("\n");
        let failed = went_wrong(&row.end).then(|| div().flex_none().size(px(7.)).rounded_full().bg(app.danger));
        let line = h_flex().id(row.job.id()).w_full().gap(px(10.)).justify_between();
        line.child(shortened(&row.job.command, 48)).children(failed).tooltip(move |window, cx| Tooltip::new(words.clone()).build(window, cx))
    }
}

fn shortened(text: &str, longest: usize) -> SharedString {
    match text.char_indices().nth(longest) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()).into(),
        None => text.to_owned().into(),
    }
}

/// How it stands with the program.
#[derive(Clone, Debug, PartialEq)]
enum State {
    /// It is not known yet.
    Waits,
    Runs,
    Ended(End),
    /// The core does not know it any more.
    Gone,
    Failed(Trouble),
}

/// Where what is typed goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Goes {
    ToTheProgram,
    /// The program is about to be there. Whoever opens a terminal types at once, so it is kept until then.
    Kept,
    Nowhere,
}

fn goes(state: &State, is_job: bool, connected: bool) -> Goes {
    match state {
        _ if is_job => Goes::Nowhere,
        State::Runs => Goes::ToTheProgram,
        State::Waits if connected => Goes::Kept,
        _ => Goes::Nowhere,
    }
}

/// How a document gets at its output.
#[derive(Debug, PartialEq, Eq)]
enum Way {
    Follow(Job),
    Start(Begin),
}

fn way(source: &Source, state: &State, folder: &str) -> Way {
    match source {
        Source::Job(job) => Way::Follow(job.clone()),
        // Of a program that began once, no second one is started behind a person's back.
        _ if *state == State::Runs => Way::Start(Begin::Found),
        Source::Known => Way::Start(Begin::Found),
        Source::Shell { profile } => Way::Start(Begin::New { cwd: folder.to_owned(), profile: profile.clone() }),
    }
}

/// Whether an end is to be told as a failure. What a person stopped is none.
fn went_wrong(end: &End) -> bool {
    end.has_failed() && end.signal.as_deref() != Some(jobs::STOPPED)
}

/// What brings the output, as long as it is held.
enum Follows {
    Shell(Session),
    Job { _following: jobs::Following },
}

pub struct TerminalDocument {
    id: SharedString,
    folder: Folder,
    source: Source,
    screen: Arc<Fair<Screen>>,
    follows: Option<Follows>,
    hears: Option<Task<()>>,
    state: State,
    /// There is a core to begin with.
    has_core: bool,
    connected: bool,
    /// What was typed before the program was there.
    ahead: Vec<Vec<u8>>,
    /// What the program calls its window.
    title: Option<SharedString>,
    mark: Option<Mark>,
    /// The code of the last command in the shell when it failed.
    failure: Option<i64>,
    shown: bool,
    serial: u64,
    focus: FocusHandle,
    palette: Palette,
    /// The size that fits into the document, and the task that takes it over once an edge is let go.
    fits: Option<Size>,
    fitting: Option<Task<()>>,
    /// There is no room for the bar that finds in one row.
    narrow: bool,
    drawn: Option<Drawn>,
    /// What the input method is composing. The program gets it when it is finished.
    composing: Option<String>,
    lit: bool,
    /// The program wants a cursor that does not blink, or none.
    steady: bool,
    blinks: Option<Task<()>>,
    pointer: Pointer,
    search: Option<Search>,
    /// What was looked for last, for the next time.
    sought: Query,
    /// Something to say for a moment.
    note: Option<(SharedString, Task<()>)>,
    history: History,
    _hears: Vec<Subscription>,
}

/// The last size, before it is known what fits.
const FIRST: Size = Size { columns: 80, lines: 24 };
/// How long an edge has to rest before the program hears of the new size, which it draws itself anew for.
const RESTS: Duration = Duration::from_millis(60);
const BLINK: Duration = Duration::from_millis(530);
/// After so many changes the cursor stands still, until something is typed: a terminal that nobody uses draws nothing.
const BLINKS: usize = 20;

impl TerminalDocument {
    fn new(folder: Folder, id: SharedString, source: Source, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) -> TerminalDocument {
        static SERIAL: AtomicU64 = AtomicU64::new(1);
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        let board = board(cx);
        let has_core = core.is_some();
        board.update(cx, |board, cx| board.set_core(core, cx));
        // The core has it already when it is one that nobody showed.
        let shell = board.read(cx).tab(&id).map(|tab| SharedString::from(tab.shell.clone())).unwrap_or_default();
        cx.default_global::<Opened>().0.borrow_mut().push(Named { serial, folder: folder.id(), shell });
        let opened = cx.global::<Opened>().0.clone();
        let palette = colors::palette(AppTheme::global(cx));
        let screen = Arc::new(Fair::new(Screen::new(FIRST, palette.clone())));
        let focus = cx.focus_handle();
        let hears = vec![
            cx.observe_in(&board, window, Self::told),
            cx.on_focus(&focus, window, |this, window, cx| this.typed_in(true, window, cx)),
            cx.on_blur(&focus, window, |this, window, cx| this.typed_in(false, window, cx)),
            cx.observe_window_activation(window, |this, window, cx| this.wake(window, cx)),
            cx.on_release(move |_, _| opened.borrow_mut().retain(|named| named.serial != serial)),
        ];
        TerminalDocument {
            history: History { screen: screen.clone(), line: Rc::new(Cell::new(px(18.))), bounds: Rc::default() },
            id,
            folder,
            source,
            screen,
            follows: None,
            hears: None,
            state: State::Waits,
            has_core,
            connected: true,
            ahead: Vec::new(),
            title: None,
            mark: None,
            failure: None,
            shown: false,
            serial,
            focus,
            palette,
            fits: None,
            fitting: None,
            narrow: false,
            drawn: None,
            composing: None,
            lit: true,
            steady: false,
            blinks: None,
            pointer: Pointer::default(),
            search: None,
            sought: Query::default(),
            note: None,
            _hears: hears,
        }
    }

    fn mode(&self) -> Mode {
        self.screen.lock().mode()
    }

    fn is_job(&self) -> bool {
        matches!(self.source, Source::Job(_))
    }

    /// Whether what is typed goes to a program.
    fn takes_keys(&self) -> bool {
        self.state == State::Runs && matches!(self.follows, Some(Follows::Shell(_)))
    }

    fn goes(&self) -> Goes {
        goes(&self.state, self.is_job(), self.has_core && self.connected)
    }

    fn write(&self, bytes: Vec<u8>) {
        // What is typed without a connection does not run some time later, when nobody thinks of it any more. The window says that there is none.
        if let Some(Follows::Shell(session)) = self.follows.as_ref().filter(|_| self.connected) {
            session.write(bytes);
        }
    }

    fn ask(&self, ask: Ask) {
        if let Some(Follows::Shell(session)) = &self.follows {
            session.ask(ask);
        }
    }

    // The program.

    /// Begins to follow it, once there is a connection and it is known how large the terminal is.
    fn begin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.follows.is_some() || self.fits.is_none() || matches!(self.state, State::Ended(_) | State::Gone) {
            return;
        }
        let board = board(cx);
        let (Some(core), Some(hub)) = (board.read(cx).core().cloned(), board.read(cx).hub().cloned()) else { return };
        let begin = match way(&self.source, &self.state, self.folder.path()) {
            Way::Start(begin) => begin,
            Way::Follow(job) => {
                let (following, news) = jobs::Following::begin(&core, &job, self.screen.clone(), cx);
                self.follows = Some(Follows::Job { _following: following });
                return self.follow(news, window, cx);
            }
        };
        let (session, news) = Session::begin(&hub, self.id.to_string(), begin, self.screen.clone(), cx);
        session.ask(Ask::Shown(self.shown));
        self.follows = Some(Follows::Shell(session));
        self.follow(news, window, cx);
    }

    fn follow(&mut self, mut news: tokio::sync::mpsc::UnboundedReceiver<News>, window: &mut Window, cx: &mut Context<Self>) {
        self.hears = Some(cx.spawn_in(window, async move |this, cx| {
            while let Some(news) = news.recv().await {
                if this.update_in(cx, |this, window, cx| this.hear(news, window, cx)).is_err() {
                    return;
                }
            }
        }));
    }

    fn hear(&mut self, news: News, window: &mut Window, cx: &mut Context<Self>) {
        match news {
            News::Drawn => self.has_drawn(cx),
            // The program may have another size than there is room for here: it was open in a window of another size.
            News::Anew => {
                self.settle_size(window, cx);
                self.has_drawn(cx);
            }
            News::Title(title) => {
                self.title = title.map(SharedString::from);
                cx.emit(DocumentEvent::Changed);
            }
            News::Bell => self.happened(Mark::News, cx),
            News::Copy(text) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
            News::Begun => {
                self.stands(State::Runs, cx);
                for bytes in std::mem::take(&mut self.ahead) {
                    self.write(bytes);
                }
                self.wake(window, cx);
            }
            News::Ended(end) => {
                let (well, wrong, typed_in) = (end.is_well(), went_wrong(&end), self.is_typed_in(window));
                self.composing = None;
                self.stands(State::Ended(end), cx);
                self.happened(if wrong { Mark::Failed } else { Mark::News }, cx);
                // Whoever says `exit` wants to have done with it.
                if well && typed_in && !self.is_job() {
                    cx.emit(DocumentEvent::Close);
                }
            }
            News::Gone => {
                self.stands(State::Gone, cx);
                self.happened(Mark::Failed, cx);
            }
            News::Failed(trouble) => self.stands(State::Failed(trouble), cx),
            News::Connected(connected) => {
                self.connected = connected;
                if !connected {
                    self.ahead.clear();
                }
                cx.notify();
            }
        }
    }

    fn has_drawn(&mut self, cx: &mut Context<Self>) {
        if self.shown {
            self.look_again(cx);
            self.link_again(cx);
            cx.notify();
        }
    }

    fn stands(&mut self, state: State, cx: &mut Context<Self>) {
        self.state = state;
        if self.goes() == Goes::Nowhere {
            self.ahead.clear();
        }
        cx.emit(DocumentEvent::Changed);
        cx.notify();
    }

    /// Marks the tab when nobody saw it.
    fn happened(&mut self, mark: Mark, cx: &mut Context<Self>) {
        // That something failed is not covered by something else that came after it.
        if !self.shown && self.mark != Some(Mark::Failed) && self.mark != Some(mark) {
            self.mark = Some(mark);
            cx.emit(DocumentEvent::Changed);
        }
    }

    /// The core says something else of its terminals.
    fn told(&mut self, board: Entity<Board>, window: &mut Window, cx: &mut Context<Self>) {
        let board = board.read(cx);
        let finished = board.activity(&self.id) == Some(Activity::Finished);
        let failure = board.tab(&self.id).and_then(|tab| tab.failure());
        let shell = board.tab(&self.id).map(|tab| SharedString::from(tab.shell.clone())).unwrap_or_default();
        if !shell.is_empty() {
            let opened = cx.global::<Opened>().0.clone();
            let mut opened = opened.borrow_mut();
            if let Some(named) = opened.iter_mut().find(|named| named.serial == self.serial && named.shell != shell) {
                named.shell = shell;
                cx.emit(DocumentEvent::Changed);
            }
        }
        if std::mem::replace(&mut self.failure, failure) != failure {
            cx.emit(DocumentEvent::Changed);
        }
        if finished {
            self.happened(Mark::News, cx);
        }
        self.settle_size(window, cx);
    }

    /// The program is started once more in the same terminal.
    fn start_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let profile = match &self.source {
            // It is not on this computer any more, and the button says that it starts the usual one.
            Source::Shell { .. } if self.state == State::Failed(Trouble::NoShell) => String::new(),
            Source::Shell { profile } => profile.clone(),
            Source::Known => String::new(),
            Source::Job(_) => return,
        };
        self.source = Source::Shell { profile: profile.clone() };
        let size = self.screen.lock().size();
        (self.title, self.mark) = (None, None);
        self.stands(State::Waits, cx);
        match &self.follows {
            Some(Follows::Shell(session)) => session.ask(Ask::New { cwd: self.folder.path().to_owned(), profile, size }),
            _ => self.begin(window, cx),
        }
    }

    // Its size.

    /// The room is another now. The first one begins the program, the others wait until the edge rests.
    fn fit(&mut self, fits: Size, cells: &Cells, window: &mut Window, cx: &mut Context<Self>) {
        let narrow = cells.width * (fits.columns as f32) < find::ROW;
        if std::mem::replace(&mut self.narrow, narrow) != narrow {
            // Nothing that is said while the window draws makes it draw once more.
            cx.defer_in(window, |this, _, cx| {
                if let Some(search) = &this.search {
                    search.bar.update(cx, |bar, cx| bar.set_narrow(this.narrow, cx));
                }
                cx.notify();
            });
        }
        if self.drawn.as_ref().is_none_or(|drawn| drawn.cells != *cells) {
            let (width, height) = cells.pixels();
            self.screen.lock().set_cell(width, height);
            self.history.line.set(cells.height);
        }
        if self.fits == Some(fits) {
            return;
        }
        if self.fits.replace(fits).is_none() {
            self.screen.lock().resize(fits);
            return cx.defer_in(window, Self::begin);
        }
        self.fitting = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(RESTS).await;
            let _ = this.update_in(cx, Self::settle_size);
        }));
    }

    fn settle_size(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let Some(fits) = self.fits else { return };
        // A phone that shows the terminal has it in its own size, and both see the same.
        let theirs = board(cx).read(cx).tab(&self.id).and_then(|tab| tab.size_owner).filter(|owner| owner.cols > 1 && owner.rows > 1);
        let size = theirs.map_or(fits, |owner| Size { columns: owner.cols, lines: owner.rows });
        let mut screen = self.screen.lock();
        if screen.size() == size {
            return;
        }
        screen.resize(size);
        drop(screen);
        if theirs.is_none() {
            self.ask(Ask::Resize(size));
        }
        cx.notify();
    }

    // The cursor.

    fn is_typed_in(&self, window: &Window) -> bool {
        self.focus.is_focused(window) && window.is_window_active()
    }

    fn is_lit(&self) -> bool {
        self.lit
    }

    fn typed_in(&mut self, typed_in: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode().contains(Mode::FOCUS_IN_OUT) && self.takes_keys() {
            self.write(if typed_in { b"\x1b[I".to_vec() } else { b"\x1b[O".to_vec() });
        }
        self.wake(window, cx);
    }

    /// Lights the cursor and has it blink for a while, as long as it is typed in.
    fn wake(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.lit = true;
        let blinks = self.shown && self.takes_keys() && self.is_typed_in(window);
        self.blinks = blinks.then(|| {
            cx.spawn(async move |this, cx| {
                for _ in 0..BLINKS {
                    cx.background_executor().timer(BLINK).await;
                    let blinked = this.update(cx, |this, cx| {
                        let lit = this.steady || this.composing.is_some() || !this.lit;
                        if std::mem::replace(&mut this.lit, lit) != lit {
                            cx.notify();
                        }
                    });
                    if blinked.is_err() {
                        return;
                    }
                }
                let _ = this.update(cx, |this, cx| {
                    this.lit = true;
                    cx.notify();
                });
            })
        });
        cx.notify();
    }

    // What is drawn.

    fn look(&mut self, cx: &App) -> View {
        let screen = self.screen.lock();
        let found = self.search.as_ref().map(|search| search.in_view(&screen)).unwrap_or_default();
        let app = AppTheme::global(cx);
        let marks: Vec<_> = found.into_iter().map(|(span, current)| (span, colors::found(app, current))).collect();
        let mut view = screen.marked(&marks);
        // Nothing can be typed there.
        view.cursor = view.cursor.filter(|_| self.takes_keys());
        self.steady = view.cursor.as_ref().is_none_or(|cursor| cursor.blinks == Some(false));
        view
    }

    fn link(&self) -> &[Span] {
        self.pointer.link()
    }

    fn drawn(&mut self, drawn: Drawn, window: &mut Window) {
        let moved = self.drawn.as_ref().is_none_or(|before| before.caret != drawn.caret);
        self.history.bounds.set(drawn.bounds);
        self.drawn = Some(drawn);
        if moved && self.focus.is_focused(window) {
            // The window of the input method goes along.
            window.invalidate_character_coordinates();
        }
    }

    fn composing(&self) -> Option<&str> {
        self.composing.as_deref()
    }

    fn say(&mut self, words: SharedString, cx: &mut Context<Self>) {
        let ends = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(5)).await;
            let _ = this.update(cx, |this, cx| {
                this.note = None;
                cx.notify();
            });
        });
        self.note = Some((words, ends));
        cx.notify();
    }

    /// What stands below the grid: why nothing more comes, and what can be done about it.
    fn foot(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let is_job = self.is_job();
        let again = |label: &str, this: &Self, cx: &mut Context<Self>| {
            (!this.is_job()).then(|| {
                let button = widgets::button("start-again", t(cx, label), Look::Plain, true, app);
                button.on_click(cx.listener(|this, _, window, cx| {
                    this.focus.focus(window, cx);
                    this.start_again(window, cx);
                }))
            })
        };
        let (words, ink, button) = match &self.state {
            State::Ended(end) => {
                let ink = if went_wrong(end) { app.danger } else { app.text_muted };
                (ended(end, cx), ink, again("Restart", self, cx))
            }
            State::Gone if is_job => (t(cx, "Output is no longer available."), app.text_muted, None),
            State::Gone => (t(cx, "Coy was restarted, and what ran here has ended."), app.text_muted, again("Restart", self, cx)),
            State::Failed(trouble) => {
                let words = match trouble {
                    Trouble::Missing if !is_job => t(cx, "The folder is not there any more, so no terminal can start in it."),
                    Trouble::Refused | Trouble::System(_) if !is_job => t(cx, "The terminal could not be started."),
                    _ => trouble.words(cx),
                };
                let way = if *trouble == Trouble::NoShell { "Start the default shell" } else { "Try again" };
                (words, app.danger, again(way, self, cx))
            }
            State::Runs if is_job => {
                let stop = widgets::button("stop", t(cx, "Stop"), Look::Plain, true, app).on_click(cx.listener(|this, _, window, cx| {
                    // The button goes with the command.
                    this.focus.focus(window, cx);
                    this.stop_job(cx);
                }));
                (t(cx, "Running"), app.text_muted, Some(stop))
            }
            _ => return None,
        };
        let foot = h_flex().w_full().flex_none().min_h(px(40.)).px(px(12.)).py(px(6.)).gap(px(12.)).border_t_1().border_color(app.border_muted);
        let words = div().flex_1().min_w_0().text_size(app.font_ui).line_height(app.line_ui).text_color(ink).child(words);
        Some(foot.child(words).children(button))
    }

    /// What is said over the grid, whose program is not to draw itself anew for it.
    fn said(&self, cx: &mut Context<Self>) -> Option<SharedString> {
        let waits = matches!(self.state, State::Waits | State::Runs);
        match &self.note {
            Some((words, _)) => Some(words.clone()),
            None if waits && board(cx).read(cx).core().is_none() => Some(t(cx, "Not connected")),
            None if waits && !self.connected => Some(t(cx, "Disconnected — reconnecting…")),
            None => None,
        }
    }

    fn stop_job(&mut self, cx: &mut Context<Self>) {
        let (Source::Job(job), Some(core)) = (&self.source, board(cx).read(cx).core().cloned()) else { return };
        let stopping = jobs::stop(&core, job);
        cx.spawn(async move |this, cx| {
            if let Err(trouble) = stopping.await {
                let _ = this.update(cx, |this, cx| this.say(trouble.words(cx), cx));
            }
        })
        .detach();
    }

    fn shell(&self, cx: &App) -> SharedString {
        let Some(opened) = cx.try_global::<Opened>() else { return SharedString::default() };
        numbered(&opened.0.borrow(), self.serial)
    }
}

/// The name of a shell, with a number when the folder has others of it that were opened before.
fn numbered(opened: &[Named], serial: u64) -> SharedString {
    let Some(own) = opened.iter().find(|named| named.serial == serial).filter(|named| !named.shell.is_empty()) else { return SharedString::default() };
    let before = opened.iter().filter(|named| named.folder == own.folder && named.shell == own.shell && named.serial < serial).count();
    if before == 0 { own.shell.clone() } else { format!("{} {}", own.shell, before + 1).into() }
}

fn ended(end: &End, cx: &App) -> SharedString {
    match (end.code, end.signal.as_deref()) {
        (Some(code), _) => t_with(cx, "Ended with code {{code}}", &[("code", Arg::Int(code.into()))]),
        (None, Some(jobs::STOPPED)) => t(cx, "Stopped"),
        (None, Some(signal)) => t_with(cx, "Ended by {{signal}}", &[("signal", Arg::Str(signal))]),
        (None, None) => t(cx, "Island: Exited"),
    }
}

impl EventEmitter<DocumentEvent> for TerminalDocument {}

impl Focusable for TerminalDocument {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Document for TerminalDocument {
    fn title(&self, cx: &App) -> SharedString {
        if let Source::Job(job) = &self.source {
            return if job.command.is_empty() { t(cx, "Background task") } else { job.command.clone() };
        }
        let shell = self.shell(cx);
        self.title.clone().or((!shell.is_empty()).then_some(shell)).unwrap_or_else(|| t(cx, "Terminal"))
    }

    fn icon(&self, _: &App) -> Icon {
        Icon::new(IconName::SquareTerminal)
    }

    fn tooltip(&self, cx: &App) -> Option<SharedString> {
        let code = self.failure?.to_string();
        Some(format!("{}\n{}", self.title(cx), t_with(cx, "The last command ended with code {{code}}.", &[("code", Arg::Str(&code))])).into())
    }

    fn mark(&self, _: &App) -> Option<Mark> {
        if self.failure.is_some() { Some(Mark::Failed) } else { self.mark }
    }

    fn menu(&mut self, menu: PopupMenu, _: &mut Window, cx: &mut Context<Self>) -> PopupMenu {
        if !self.can_clear() {
            return menu;
        }
        let this = cx.weak_entity();
        menu.item(PopupMenuItem::new(t(cx, "Clear")).on_click(move |_, _, cx| {
            let _ = this.update(cx, Self::clear);
        }))
    }

    fn closing(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Closing {
        if !self.takes_keys() {
            return Closing::Now;
        }
        // A shell that does not say what it does may have a program that fills the screen.
        let busy = match board(cx).read(cx).activity(&self.id) {
            Some(activity) => activity == Activity::Running,
            None => self.mode().contains(Mode::ALT_SCREEN),
        };
        if !busy {
            return Closing::Now;
        }
        // The question may come while another folder is shown.
        let folder = [Some(self.folder.name(cx).to_string()), self.folder.branch().map(str::to_owned)];
        let (name, folder) = (self.title(cx), listed(&cx.global::<I18n>().0, folder.into_iter().flatten()));
        let args = [("name", Arg::Str(&name)), ("folder", Arg::Str(&folder))];
        Closing::ask(Question {
            title: t(cx, "Close this terminal?"),
            about: t_with(cx, "A program is still running in {{name}} ({{folder}}). Closing the terminal ends it.", &args),
            confirm: t(cx, "Close"),
            look: ButtonVariant::Danger,
        })
    }

    fn closed(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.ask(Ask::Close);
        self.follows = None;
    }

    fn shown(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = shown;
        self.ask(Ask::Shown(shown));
        if shown {
            self.mark = None;
            self.look_again(cx);
            cx.emit(DocumentEvent::Changed);
        }
        self.wake(window, cx);
    }

    fn set_core(&mut self, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) {
        let before = board(cx).read(cx).core().map(|core| Arc::as_ptr(&core.client));
        board(cx).update(cx, |board, cx| board.set_core(core, cx));
        let now = board(cx).read(cx).core().map(|core| Arc::as_ptr(&core.client));
        // Every terminal hears of it, and the first one has told the board.
        if before != now || self.follows.is_none() || now.is_none() {
            (self.follows, self.hears) = (None, None);
        }
        (self.has_core, self.connected) = (now.is_some(), true);
        if !self.has_core {
            self.ahead.clear();
        }
        self.begin(window, cx);
        cx.notify();
    }
}

impl Render for TerminalDocument {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let palette = colors::palette(&app);
        if self.palette != palette {
            self.screen.lock().set_palette(palette.clone());
            self.palette = palette;
        }
        let (foot, said) = (self.foot(&app, cx), self.said(cx));
        let (this, bar) = (cx.weak_entity(), self.search.as_ref().map(|search| search.bar.clone()));
        let grid = div()
            .id("grid")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(Grid(cx.entity()))
            .child(div().absolute().top_0().right_0().bottom_0().w(px(12.)).child(Scrollbar::vertical(&self.history)))
            .children(said.map(|words| {
                let plate = div().max_w_full().px(px(10.)).py(px(6.)).rounded(app.radius_md).bg(app.popup_bg).border_1().border_color(app.border).shadow_md();
                let plate = plate.text_size(app.font_ui).line_height(app.line_ui).text_color(app.text_soft).child(words);
                h_flex().absolute().left(px(12.)).right(px(18.)).bottom(px(10.)).justify_end().child(plate)
            }))
            .context_menu(move |menu, window, cx| match this.upgrade() {
                Some(this) => this.update(cx, |this, cx| this.offer(menu, window, cx)),
                None => menu,
            });
        v_flex()
            .id("terminal")
            .size_full()
            .relative()
            .bg(app.sheet)
            .track_focus(&self.focus)
            .when(self.pointer.is_on_link(), |view| view.cursor_pointer())
            .when(!self.pointer.is_on_link() && !self.pointer.is_theirs(), |view| view.cursor(CursorStyle::IBeam))
            .on_action(cx.listener(|this, _: &Find, window, cx| this.find(window, cx)))
            .on_action(cx.listener(|this, _: &Copy, window, cx| {
                if this.is_finding(window, cx) {
                    return window.dispatch_action(Box::new(input_field::Copy), cx);
                }
                this.copy(cx);
            }))
            .on_action(cx.listener(|this, _: &Paste, window, cx| {
                if this.is_finding(window, cx) {
                    return window.dispatch_action(Box::new(input_field::Paste), cx);
                }
                this.paste(window, cx);
            }))
            .on_key_down(cx.listener(Self::key_down))
            .on_key_up(cx.listener(Self::key_up))
            .on_modifiers_changed(cx.listener(|this, event: &ModifiersChangedEvent, window, cx| this.modifiers(event.modifiers, window, cx)))
            .on_drop(cx.listener(|this, files: &ExternalPaths, window, cx| this.take_paths(files.paths(), window, cx)))
            .on_drop(cx.listener(|this, file: &super::DraggedFile, window, cx| {
                if file.folder == this.folder.id() {
                    this.take_paths(&[file.path.on_disk(&this.folder).into()], window, cx);
                }
            }))
            .child(grid)
            .children(foot)
            .children(bar.map(|bar| div().absolute().top(px(8.)).right(px(18.)).when(self.narrow, |place| place.left(px(12.))).child(bar)))
    }
}

/// The lines above the screen, for the scroll bar.
#[derive(Clone)]
struct History {
    screen: Arc<Fair<Screen>>,
    line: Rc<Cell<Pixels>>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl History {
    fn lines(&self) -> (usize, usize, usize) {
        let screen = self.screen.lock();
        (screen.history(), screen.offset(), screen.size().lines)
    }
}

impl ScrollbarHandle for History {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        let (_, _, lines) = self.lines();
        let bounds = self.bounds.get();
        Bounds::new(bounds.origin, size(bounds.size.width, self.line.get() * lines as f32))
    }

    fn offset(&self) -> Point<Pixels> {
        let (history, offset, _) = self.lines();
        point(px(0.), -self.line.get() * (history - offset) as f32)
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        let mut screen = self.screen.lock();
        let above = (-offset.y / self.line.get()).round().max(0.) as usize;
        let offset = screen.history().saturating_sub(above);
        screen.set_offset(offset);
    }

    fn content_size(&self) -> gpui_kit::Size<Pixels> {
        let (history, _, lines) = self.lines();
        size(self.bounds.get().size.width, self.line.get() * (history + lines) as f32)
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn shells_of_one_name_are_numbered_in_their_folder() {
        let folder = |path: &str| Folder::new(path.to_owned(), None).id();
        let named = |serial, path: &str, shell: &str| Named { serial, folder: folder(path), shell: shell.to_owned().into() };
        let open = [named(1, "/a", "bash"), named(2, "/a", "bash"), named(3, "/b", "bash"), named(4, "/a", "fish"), named(5, "/a", "bash"), named(6, "/a", "")];
        let names: Vec<_> = (1..=7).map(|serial| numbered(&open, serial)).collect();
        assert_eq!(names, ["bash", "bash 2", "bash", "fish", "bash 3", "", ""]);
    }

    #[test]
    fn what_is_typed_while_the_program_begins_is_kept_for_it() {
        assert_eq!(goes(&State::Waits, false, true), Goes::Kept);
        assert_eq!(goes(&State::Waits, false, false), Goes::Nowhere, "it would run some time later, when nobody thinks of it");
        assert_eq!(goes(&State::Runs, false, true), Goes::ToTheProgram);
        assert_eq!((goes(&State::Waits, true, true), goes(&State::Runs, true, true)), (Goes::Nowhere, Goes::Nowhere));
        for ended in [State::Gone, State::Ended(End::default()), State::Failed(Trouble::Missing)] {
            assert_eq!(goes(&ended, false, true), Goes::Nowhere);
        }
    }

    #[test]
    fn a_new_connection_follows_what_ran_and_starts_nothing_twice() {
        let job = Job { thread: "s".into(), task: "t".into(), command: "npm run dev".into() };
        let shell = Source::Shell { profile: "zsh".into() };
        for state in [State::Waits, State::Runs] {
            assert_eq!(way(&Source::Job(job.clone()), &state, "/w"), Way::Follow(job.clone()), "{state:?}");
        }
        assert_eq!(way(&shell, &State::Waits, "/w"), Way::Start(Begin::New { cwd: "/w".into(), profile: "zsh".into() }));
        assert_eq!(way(&shell, &State::Runs, "/w"), Way::Start(Begin::Found));
        assert_eq!(way(&Source::Known, &State::Waits, "/w"), Way::Start(Begin::Found));
    }

    #[test]
    fn only_a_failure_is_told_as_one() {
        let end = |code, signal: Option<&str>| End { code, signal: signal.map(str::to_owned) };
        assert!(went_wrong(&end(Some(3), None)) && went_wrong(&end(None, Some("SIGKILL"))));
        assert!(!went_wrong(&end(Some(0), None)) && !went_wrong(&end(None, Some(jobs::STOPPED))));
        assert!(!went_wrong(&End::default()), "it ended while nobody listened, and nobody knows how");
    }

    #[test]
    fn a_long_command_is_cut_between_characters() {
        assert_eq!(shortened("값없이 닭볶음탕", 4), "값없이…");
        assert_eq!(shortened("ls", 4), "ls");
    }
}
