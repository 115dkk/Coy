//! Going to something by a few of its letters (CommandSurface.tsx, the quick access of Mixdog's workbench): one field over the window. The
//! files of the folder come as the "@" list of the message field ranks them, the open ones first; after ">" the commands and the
//! shortcuts, after "#" the sessions, after ":" a line of the file that is shown. Enter goes there, Ctrl+Enter opens a file beside and keeps
//! the field, and Escape gives the keys back to what had them.

use std::ops::Range;

use coy_i18n::Arg;
use coy_presentation::search;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::component::{Icon, IconName, Sizable, Size, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::commands::{self, Command};
use crate::fonts;
use crate::found;
use crate::mentions::{Kind, Mentions, Token};
use crate::palette::Pick;
use crate::search_field::{FieldEvent, SearchField};
use crate::shell::Shell;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::workbench::keys::{self, Holds};
use crate::workbench::{self, DocumentKey, FilePath, Folder, Open, Spot, side_chat};
use crate::working_mark::WorkingMark;

/// The most lines there are. Whoever does not see what they mean types another letter.
const MOST: usize = 100;
/// How many of the open files stand over the others.
const OPEN: usize = 8;
const LINE: f32 = 32.;
const HEADING: f32 = 28.;
/// How many lines are seen at once.
const SEEN: f32 = 12.;

/// What is typed.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Asked {
    /// A file, and the place in it when the name goes on with `:12` or `:12:5`, as a compiler writes it.
    File {
        query: String,
        at: Option<Spot>,
    },
    Command(String),
    Session(String),
    /// A line of the file that is shown; `None` before there is a number.
    Line(Option<Spot>),
}

fn asked(text: &str) -> Asked {
    let text = text.trim_start();
    if let Some(command) = text.strip_prefix('>') {
        return Asked::Command(command.trim().to_owned());
    }
    if let Some(session) = text.strip_prefix('#') {
        return Asked::Session(session.trim().to_owned());
    }
    if let Some(place) = text.strip_prefix(':') {
        return Asked::Line(spot(place));
    }
    let text = text.trim_end();
    // The shortest name with a place behind it: `a.rs:3:7` is line 3 of `a.rs`.
    let placed = text.match_indices(':').find_map(|(at, _)| Some((&text[..at], spot(&text[at + 1..])?)));
    match placed.filter(|(name, _)| !name.is_empty()) {
        Some((name, at)) => Asked::File { query: name.to_owned(), at: Some(at) },
        // The colon of a place that is still being typed is no part of the name.
        None => Asked::File { query: text.trim_end_matches(':').to_owned(), at: None },
    }
}

/// `12` or `12:5`.
fn spot(text: &str) -> Option<Spot> {
    let (line, column) = text.trim().split_once(':').unwrap_or((text.trim(), ""));
    let line = line.parse().ok().filter(|line| *line > 0)?;
    let column = if column.is_empty() { 1 } else { column.parse().ok()? };
    Some(Spot { column: std::cmp::max(column, 1), ..Spot::line(line) })
}

/// What a line leads to.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Choice {
    File(String),
    Command(Command),
    /// By its place in the table.
    Shortcut(usize),
    Session(String),
    Line(Spot),
}

struct Line {
    choice: Choice,
    /// What this line and those after it have in common, written over it.
    heading: Option<&'static str>,
    icon: Option<Icon>,
    name: SharedString,
    /// The bytes of the name that say less than the rest: the folder before a file.
    faint: Range<usize>,
    marks: Vec<Range<usize>>,
    /// At the end of the line: its keys, its project, why it is here.
    end: Option<SharedString>,
}

/// What stands in place of the lines.
struct Note {
    words: SharedString,
    working: bool,
}

/// The open files that a query means, in the order in which they are offered: the one that is looked at is the last, so that Enter alone
/// goes back to the one before it.
fn open_files<'a>(open: &'a [FilePath], shown: Option<&FilePath>, query: &str) -> Vec<(&'a str, Range<usize>)> {
    let matching = open.iter().filter_map(|path| Some((path, search::matched(path.as_str(), query)?)));
    let mut files: Vec<_> = matching.collect();
    if query.trim().is_empty() {
        files.sort_by_key(|(path, _)| Some(*path) == shown);
    } else {
        files.sort_by(|one, other| search::compare((one.0.as_str(), &one.1), (other.0.as_str(), &other.1)));
    }
    files.into_iter().take(OPEN).map(|(path, found)| (path.as_str(), found.range)).collect()
}

/// Where the mark goes: around the ends.
fn stepped(at: usize, by: isize, count: usize) -> usize {
    match (by, count) {
        (_, 0) => 0,
        // A page stops at the end once, before it goes around.
        (2.., _) if at + 1 < count => (at + by as usize).min(count - 1),
        (..=-2, _) if at > 0 => at.saturating_sub(by.unsigned_abs()),
        _ => (at as isize + by.signum()).rem_euclid(count as isize) as usize,
    }
}

/// Ctrl+P.
pub fn open(window: &mut Window, cx: &mut App) {
    show("", window, cx);
}

/// The same, at the commands.
pub fn open_commands(window: &mut Window, cx: &mut App) {
    show(">", window, cx);
}

fn show(start: &'static str, window: &mut Window, cx: &mut App) {
    let Some(shell) = Shell::of(window, cx) else { return };
    let view = cx.new(|cx| QuickOpen::new(&shell, window, cx));
    let shown = view.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        // It stands high, where the eye is, and does not move while the list under it grows.
        let dialog = dialog.w(px(640.)).p_0().margin_top(px(64.)).close_button(false).entrance(DialogEntrance::None);
        dialog.on_ok(|_, _, _| false).child(shown.clone())
    });
    view.update(cx, |view, cx| {
        let field = view.field.clone();
        field.update(cx, |field, cx| {
            field.set_text(start, window, cx);
            field.take_keys_at_end(window, cx);
        });
        view.refresh(window, cx);
    });
}

pub struct QuickOpen {
    shell: WeakEntity<Shell>,
    folder: Option<Folder>,
    field: Entity<SearchField>,
    /// The files, by the rules of the "@" list, and what it was asked last.
    files: Entity<Mentions>,
    queried: Option<String>,
    sessions: Vec<(String, SharedString, Option<String>)>,
    commands: Vec<&'static commands::Entry>,
    lines: Vec<Line>,
    note: Option<Note>,
    /// The lines answer what was typed before.
    waits: bool,
    /// Why there is no connection. The window says it as well, but under this dialog.
    away: Option<SharedString>,
    marked: usize,
    /// The person has moved the mark: it stays on its line when others come.
    moved: bool,
    /// Enter was pressed while the lines still answered what was typed before; `true` with Ctrl.
    owed: Option<bool>,
    scroll: ScrollHandle,
    _subscriptions: [Subscription; 3],
}

impl QuickOpen {
    fn new(shell: &Entity<Shell>, window: &mut Window, cx: &mut Context<Self>) -> QuickOpen {
        let folder = workbench::here(cx);
        let placeholder = t(cx, "Go to a file, or type > for commands, # for sessions, : for a line");
        let field = cx.new(|cx| SearchField::new(placeholder, window, cx));
        let files = cx.new(|_| Mentions::default());
        let (core, sessions, commands) = {
            let shell = shell.read(cx);
            (shell.core(), shell.sessions_to_open(cx), shell.commands_now(cx))
        };
        if let Some(folder) = &folder {
            let thread = folder.thread().map(str::to_owned);
            files.update(cx, |files, _| files.set_work(core.as_ref(), thread.as_ref(), Some(folder.path())));
        }
        let typing = cx.subscribe_in(&field, window, |this, _, event: &FieldEvent, window, cx| match event {
            FieldEvent::Typed => {
                (this.marked, this.moved, this.owed) = (0, false, None);
                this.scroll.scroll_to_top_of_item(0);
                this.refresh(window, cx);
            }
            FieldEvent::Enter { secondary, .. } => this.enter(*secondary, window, cx),
            FieldEvent::Escape => window.close_dialog(cx),
            FieldEvent::Move(by) => {
                (this.marked, this.moved, this.owed) = (stepped(this.marked, *by, this.lines.len()), true, None);
                this.see_marked();
                cx.notify();
            }
        });
        let found = cx.observe_in(&files, window, |this, _, window, cx| this.refresh(window, cx));
        let link = cx.observe_in(shell, window, |this, shell, window, cx| {
            let away = shell.read(cx).blocked_reason(cx);
            if this.away != away {
                this.away = away;
                // The connection may be another one, and the sessions others.
                let (core, sessions) = (shell.read(cx).core(), shell.read(cx).sessions_to_open(cx));
                this.sessions = sessions;
                if let Some(folder) = this.folder.clone() {
                    let thread = folder.thread().map(str::to_owned);
                    if this.files.update(cx, |files, _| files.set_work(core.as_ref(), thread.as_ref(), Some(folder.path()))) {
                        this.queried = None;
                    }
                }
                this.refresh(window, cx);
            }
        });
        let away = shell.read(cx).blocked_reason(cx);
        QuickOpen {
            shell: shell.downgrade(),
            folder,
            field,
            files,
            queried: None,
            sessions,
            commands,
            lines: Vec::new(),
            note: None,
            waits: false,
            away,
            marked: 0,
            moved: false,
            owed: None,
            scroll: ScrollHandle::new(),
            _subscriptions: [typing, found, link],
        }
    }

    /// Lists anew what is asked for.
    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asked = asked(self.field.read(cx).text());
        let token = match &asked {
            Asked::File { query, .. } if self.folder.is_some() => Some(Token { kind: Kind::File, range: 0..0, query: query.clone() }),
            _ => None,
        };
        // The list says each time that it was asked that it has changed, and this is what is done when it has.
        let query = token.as_ref().map(|token| token.query.clone());
        if self.queried != query {
            self.queried = query;
            self.files.update(cx, |files, cx| files.follow(token.as_ref(), cx));
        }
        let before = self.lines.get(self.marked).map(|line| line.choice.clone()).filter(|_| self.moved);
        (self.waits, self.note) = (false, None);
        self.lines = match &asked {
            Asked::File { query, .. } => self.file_lines(query, token.as_ref(), cx),
            Asked::Command(query) => self.command_lines(query, cx),
            Asked::Session(query) => self.session_lines(query, cx),
            Asked::Line(spot) => self.place_lines(spot.clone(), cx),
        };
        self.marked = before.and_then(|choice| self.lines.iter().position(|line| line.choice == choice)).unwrap_or(0);
        if let Some(secondary) = self.owed.filter(|_| !self.waits) {
            self.owed = None;
            // Not once it was put away: it is there for a moment more while it goes.
            if self.field.read(cx).has_keys(window, cx) {
                self.enter(secondary, window, cx);
            }
        }
        cx.notify();
    }

    fn file_lines(&mut self, query: &str, token: Option<&Token>, cx: &App) -> Vec<Line> {
        let (Some(folder), Some(token)) = (&self.folder, token) else {
            self.note = Some(Note { words: t(cx, "Choose a folder to use this. This task works in none."), working: false });
            return Vec::new();
        };
        let file = |path: &str, matched: Range<usize>| Line {
            choice: Choice::File(path.to_owned()),
            heading: None,
            icon: Some(Icon::from(IconName::File)),
            faint: 0..path.rfind('/').map_or(0, |at| at + 1),
            marks: Some(matched).filter(|matched| !matched.is_empty()).into_iter().collect(),
            name: path.to_owned().into(),
            end: None,
        };
        let of = |key: &DocumentKey| if let DocumentKey::File { path } = key { Some(path.clone()) } else { None };
        // The documents are those of the folder that is looked at; none has come between since this was opened.
        let open: Vec<FilePath> = workbench::here(cx)
            .filter(|here| here.id() == folder.id())
            .map(|_| workbench::open_documents(cx).iter().filter_map(of).collect())
            .unwrap_or_default();
        let shown = workbench::shown_document(cx).as_ref().and_then(of);
        let mut lines: Vec<Line> = open_files(&open, shown.as_ref(), query).into_iter().map(|(path, matched)| file(path, matched)).collect();
        if let Some(first) = lines.first_mut() {
            first.heading = Some("Already open");
        }
        let listing = self.files.read(cx).listing(token, cx);
        let opened = lines.len();
        let mut heading = None;
        for found in listing.lines {
            heading = found.heading.or(heading);
            let Pick::File(path) = found.pick else { continue };
            // A folder is nothing to open.
            if path.ends_with('/') || lines[..opened].iter().any(|line| line.choice == Choice::File(path.clone())) {
                continue;
            }
            // Under the open ones the rest needs a heading of its own, also where the "@" list has none.
            let first = lines.len() == opened && opened > 0;
            lines.push(Line { heading: heading.take().or(first.then_some("Project")), end: found.chip.map(|chip| t(cx, chip)), ..file(&path, found.matched) });
        }
        lines.truncate(MOST);
        self.waits = listing.waits;
        if lines.is_empty() {
            let note = listing.note.map(|note| Note { words: t(cx, note.words), working: note.working });
            self.note = note.or_else(|| Some(Note { words: t(cx, "No matching files."), working: false }));
        }
        lines
    }

    fn command_lines(&mut self, query: &str, cx: &App) -> Vec<Line> {
        let needles = found::words(query);
        let mut lines = Vec::new();
        let mut add = |heading: &'static str, choice: Choice, key: &str, name: &str, icon: Option<Icon>, end: String| {
            let label = t(cx, key);
            // Whoever knows a command by its English name, or by what is typed after the "/", finds it too.
            if !found::has_all(&format!("{label} {name} {key}"), &needles) {
                return;
            }
            let first = lines.iter().all(|line: &Line| line.heading != Some(heading));
            let marks = found::marks(&label, &needles);
            lines.push(Line { choice, heading: first.then_some(heading), icon, name: label, faint: 0..0, marks, end: Some(end.into()) });
        };
        for entry in &self.commands {
            let names = [&[entry.name], entry.aliases].concat().join(" ");
            add("Commands", Choice::Command(entry.command), entry.about, &names, None, format!("/{}", entry.name));
        }
        for (at, shortcut) in keys::TABLE.iter().enumerate() {
            // Those of a terminal are doubles, those of a page are for whoever is in one, and this one is here already.
            if matches!(shortcut.holds, Holds::InTerminal | Holds::InPage) || shortcut.label == COMMANDS {
                continue;
            }
            let beside = shortcut.label == side_chat::OPEN;
            // There is nothing to ask about before the conversation has begun.
            if beside && self.folder.as_ref().and_then(Folder::thread).is_none() {
                continue;
            }
            add("Shortcuts", Choice::Shortcut(at), shortcut.label, if beside { "btw side" } else { "" }, None, shortcut.shown());
        }
        self.none(&lines, "No matching command.", cx);
        lines
    }

    fn session_lines(&mut self, query: &str, cx: &App) -> Vec<Line> {
        let needles = found::words(query);
        let matching = self.sessions.iter().filter(|(_, title, _)| found::has_all(title, &needles)).take(MOST);
        let line = |(id, title, project): &(String, SharedString, Option<String>)| Line {
            choice: Choice::Session(id.clone()),
            heading: None,
            icon: Some(Icon::from(Lucide::MessageSquare)),
            marks: found::marks(title, &needles),
            name: title.clone(),
            faint: 0..0,
            end: project.clone().map(SharedString::from),
        };
        let lines: Vec<_> = matching.map(line).collect();
        self.none(&lines, "No matching sessions", cx);
        lines
    }

    fn place_lines(&mut self, spot: Option<Spot>, cx: &App) -> Vec<Line> {
        let shown = workbench::shown_document(cx);
        let words = match (&shown, &spot) {
            (Some(DocumentKey::File { .. }), Some(_)) => None,
            (Some(DocumentKey::File { .. }), None) => Some("Type the number of a line."),
            _ => Some("Open a file first to go to one of its lines."),
        };
        self.note = words.map(|words| Note { words: t(cx, words), working: false });
        let (Some(DocumentKey::File { path }), Some(spot)) = (shown, spot) else { return Vec::new() };
        let name = t_with(cx, "To line {{line}}", &[("line", Arg::Str(&spot.line.to_string()))]);
        let icon = Some(Icon::from(IconName::File));
        vec![Line { choice: Choice::Line(spot), heading: None, icon, name, faint: 0..0, marks: Vec::new(), end: Some(path.name().to_owned().into()) }]
    }

    fn none(&mut self, lines: &[Line], words: &'static str, cx: &App) {
        if lines.is_empty() {
            self.note = Some(Note { words: t(cx, words), working: false });
        }
    }

    fn see_marked(&self) {
        let headings = |lines: &[Line]| lines.iter().filter(|line| line.heading.is_some()).count();
        let Some(line) = self.lines.get(self.marked) else { return };
        // The heading over the marked line is seen with it.
        self.scroll.scroll_to_item(self.marked + headings(&self.lines[..=self.marked]) - usize::from(line.heading.is_some()));
    }

    fn enter(&mut self, secondary: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.waits {
            self.owed = Some(secondary);
            return cx.notify();
        }
        if let Some(line) = self.lines.get(self.marked) {
            self.take(line.choice.clone(), secondary, window, cx);
        }
    }

    fn take(&mut self, choice: Choice, secondary: bool, window: &mut Window, cx: &mut Context<Self>) {
        let at = if let Asked::File { at, .. } = asked(self.field.read(cx).text()) { at } else { None };
        if let (Choice::File(path), Some(folder), true) = (&choice, &self.folder, secondary) {
            let key = DocumentKey::file(FilePath::new(folder, path));
            workbench::open(folder, Open::keep(key).at(at).beside().focus(false), window, cx);
            // In a narrow window the document has taken the keys.
            let field = self.field.clone();
            return window.defer(cx, move |window, cx| field.update(cx, |field, cx| field.take_keys(window, cx)));
        }
        // What had the keys has them again, and a shortcut means that.
        window.close_dialog(cx);
        let shell = self.shell.clone();
        match choice {
            Choice::File(path) => {
                if let Some(folder) = &self.folder {
                    workbench::open(folder, Open::keep(DocumentKey::file(FilePath::new(folder, &path))).at(at), window, cx);
                }
            }
            Choice::Line(spot) => {
                if let (Some(folder), Some(key)) = (workbench::here(cx), workbench::shown_document(cx)) {
                    workbench::open(&folder, Open::keep(key).at(spot), window, cx);
                }
            }
            Choice::Session(thread) => window.defer(cx, move |window, cx| {
                let _ = shell.update(cx, |shell, cx| shell.open_session(thread, window, cx));
            }),
            Choice::Command(command) => window.defer(cx, move |window, cx| {
                let _ = shell.update(cx, |shell, cx| shell.run_command(command, window, cx));
            }),
            Choice::Shortcut(at) => window.defer(cx, move |window, cx| keys::TABLE[at].run(window, cx)),
        }
    }

    fn line(&self, at: usize, line: &Line, app: &AppTheme, cx: &mut Context<Self>) -> Stateful<Div> {
        let marked = at == self.marked;
        let ink = HighlightStyle { color: Some(app.accent_ink), font_weight: Some(fonts::TITLE), ..HighlightStyle::default() };
        let part = |part: Range<usize>| {
            let within = |mark: &Range<usize>| mark.start.max(part.start)..mark.end.min(part.end);
            let marks: Vec<_> =
                line.marks.iter().map(within).filter(|mark| mark.start < mark.end).map(|mark| (mark.start - part.start..mark.end - part.start, ink)).collect();
            div().whitespace_nowrap().overflow_hidden().child(StyledText::new(line.name[part.clone()].to_owned()).with_highlights(marks))
        };
        // Where there is no room for both, the folder gives way before the name, and at its beginning.
        let name = h_flex()
            .min_w_0()
            .flex_1()
            .child(part(line.faint.clone()).min_w_0().text_ellipsis_start().text_color(app.text_muted))
            .child(part(line.faint.end..line.name.len()).flex_shrink_0().max_w_full().text_ellipsis().text_color(app.text));
        let choice = line.choice.clone();
        h_flex()
            .id(("quick-line", at))
            .role(Role::ListBoxOption)
            .aria_selected(marked)
            .aria_label(line.name.clone())
            .w_full()
            .h(px(LINE))
            .flex_none()
            .px(px(10.))
            .gap(px(8.))
            .rounded(app.radius_md)
            .cursor_pointer()
            .text_size(app.font_ui)
            .line_height(app.line_ui)
            .when(marked, |row| row.bg(app.pressed))
            .children(match &line.icon {
                Some(_) if marked && self.owed.is_some() => Some(WorkingMark::new(app.status_running).with_size(px(14.)).into_any_element()),
                icon => icon.clone().map(|icon| icon.size(px(14.)).flex_none().text_color(app.icon_muted).into_any_element()),
            })
            .child(name)
            .children(
                line.end.clone().map(|end| div().max_w(relative(0.4)).flex_none().truncate().text_size(app.font_meta).text_color(app.text_muted).child(end)),
            )
            // The field keeps the keys.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            // Not when the lines move under a pointer that rests.
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.marked != at {
                    (this.marked, this.moved, this.owed) = (at, true, None);
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| this.take(choice.clone(), event.modifiers().secondary(cx), window, cx)))
    }
}

/// The shortcut that opens this at the commands, by its label.
pub const COMMANDS: &str = "Command palette";

impl Render for QuickOpen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let mut rows: Vec<AnyElement> = Vec::new();
        for (at, line) in self.lines.iter().enumerate() {
            let heading = |words| h_flex().h(px(HEADING)).flex_none().px(px(10.)).text_size(app.font_meta).text_color(app.text_muted).child(t(cx, words));
            rows.extend(line.heading.map(|words| heading(words).into_any_element()));
            rows.push(self.line(at, line, &app, cx).into_any_element());
        }
        rows.extend(self.note.as_ref().map(|note| {
            let mark = note.working.then(|| WorkingMark::new(app.status_running).with_size(Size::XSmall));
            let line = h_flex().min_h(px(LINE)).flex_none().px(px(10.)).py(px(6.)).gap(px(8.)).text_size(app.font_ui).line_height(app.line_ui);
            line.text_color(app.text_muted).children(mark).child(div().min_w_0().child(note.words.clone())).into_any_element()
        }));
        // The dialog begins 64 px below the top, and something is to be seen of the window under it.
        let room = window.viewport_size().height.as_f32() - 64. - 44. - 32. - 40.;
        let list =
            v_flex().id("quick-list").role(Role::ListBox).aria_label(t(cx, "Search results")).w_full().p(px(4.)).max_h(px(room.clamp(3. * LINE, SEEN * LINE)));
        let hint = t(cx, "Enter opens, Ctrl+Enter opens beside and keeps this list.");
        let away = self.away.clone().map(|words| {
            let mark = Icon::new(IconName::TriangleAlert).size(px(14.)).flex_none().text_color(app.warning);
            let line = h_flex().w_full().flex_none().gap(px(8.)).px(px(14.)).py(px(7.)).bg(app.warning_wash).text_size(app.font_meta);
            line.line_height(app.line_meta).text_color(app.text).child(mark).child(div().min_w_0().child(words))
        });
        let files = matches!(asked(self.field.read(cx).text()), Asked::File { .. }) && !self.lines.is_empty();
        v_flex()
            .w_full()
            .child(
                h_flex()
                    .w_full()
                    .h(px(44.))
                    .flex_none()
                    .px(px(14.))
                    .gap(px(8.))
                    .border_b_1()
                    .border_color(app.border_muted)
                    .child(Icon::new(IconName::Search).size(px(16.)).flex_none().text_color(app.icon_muted))
                    .child(self.field.clone()),
            )
            .children(away)
            .child(list.overflow_y_scroll().track_scroll(&self.scroll).children(rows))
            .children(files.then(|| {
                let foot = div().px(px(14.)).py(px(7.)).flex_none().border_t_1().border_color(app.border_muted);
                foot.text_size(app.font_micro).line_height(app.line_meta).text_color(app.text_muted).child(hint)
            }))
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn a_sign_at_the_front_says_what_is_looked_for() {
        assert_eq!(asked("> 설정 열기"), Asked::Command("설정 열기".into()));
        assert_eq!(asked(" #배포"), Asked::Session("배포".into()));
        assert_eq!([asked(":"), asked(":12"), asked(":0"), asked(":x")], [None, Some(Spot::line(12)), None, None].map(Asked::Line));
        assert_eq!(asked("src/main"), Asked::File { query: "src/main".into(), at: None });
        assert_eq!(asked(""), Asked::File { query: String::new(), at: None });
    }

    #[test]
    fn a_name_may_go_on_with_a_place_as_a_compiler_writes_it() {
        let file = |query: &str, at| Asked::File { query: query.into(), at };
        assert_eq!(asked("src/main.rs:12"), file("src/main.rs", Some(Spot::line(12))));
        assert_eq!(asked("src/main.rs:12:5 "), file("src/main.rs", Some(Spot { column: 5, ..Spot::line(12) })));
        assert_eq!(asked("main.rs:"), file("main.rs", None), "the number is still to come");
        assert_eq!(asked("main.rs:12:"), file("main.rs", Some(Spot::line(12))));
        assert_eq!(asked("a:b.rs"), file("a:b.rs", None));
    }

    #[test]
    fn the_open_files_stand_first_and_the_one_that_is_shown_last_among_them() {
        let folder = Folder::new("/w", None);
        let open: Vec<_> = ["src/now.rs", "src/before.rs", "README.md"].map(|path| FilePath::new(&folder, path)).to_vec();
        let names = |query: &str| open_files(&open, Some(&open[0]), query).into_iter().map(|(path, _)| path).collect::<Vec<_>>();
        assert_eq!(names(""), ["src/before.rs", "README.md", "src/now.rs"], "Enter alone goes back and forth");
        assert_eq!(names("now"), ["src/now.rs"]);
        assert_eq!(names("e"), ["README.md", "src/before.rs"], "as the list ranks them");
        assert!(names("x").is_empty());
    }

    #[test]
    fn the_mark_goes_around_the_ends_and_a_page_stops_there_first() {
        assert_eq!([stepped(0, -1, 5), stepped(4, 1, 5), stepped(1, 1, 5)], [4, 0, 2]);
        assert_eq!([stepped(1, 10, 5), stepped(4, 10, 5), stepped(3, -10, 5), stepped(0, -10, 5)], [4, 0, 0, 4]);
        assert_eq!(stepped(3, 1, 0), 0);
    }
}
