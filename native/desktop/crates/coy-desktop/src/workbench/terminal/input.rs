//! What a person does in a terminal: keys, text from the input method, the mouse, the clipboard, and what of it the program hears.
//!
//! **Text has one way in.** A key that types something is left alone here ([`keys::bytes`] says which); the system gives its text to the
//! input method, and what comes out of that arrives at [`EntityInputHandler`]. So a syllable goes to the program when it is finished and not
//! before, and nothing goes twice. All other keys are sent from [`TerminalDocument::key_down`].

use std::ops::Range;
use std::path::PathBuf;
use std::time::Duration;

use coy_terminal::keys::{Key, Press};
use coy_terminal::links::Target;
use coy_terminal::mouse::{Button, Deed, Mouse};
use coy_terminal::{Kind, Mode, Scroll, Side, Span, keys, mouse, paste};
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;

use super::super::document::{DocumentKey, Open, Spot};
use super::super::folder::FilePath;
use super::super::fs::Disk;
use super::super::keys::Find;
use super::super::page;
use super::hub::board;
use super::{Copy, Goes, Paste, State, TerminalDocument};
use crate::confirm::{self, Choice};
use crate::fonts::CodeText;
use crate::strings::t;
use crate::theme::AppTheme;

/// How often the view goes on while the pointer is held above or below it.
const DRAGS: Duration = Duration::from_millis(50);

/// The most lines of a paste that the question shows.
const SHOWN: usize = 8;

/// What the pointer does.
#[derive(Default)]
pub struct Pointer {
    /// It selects, and goes on to select outside of the terminal.
    selects: bool,
    /// The button that the program has been told of and not yet that it is up.
    holds: Option<Button>,
    /// The cell that the program was told of last.
    told: Option<(usize, usize)>,
    /// What is left of a turn of the wheel that is less than a line.
    turned: f32,
    at: Point<Pixels>,
    /// The link under the pointer while Ctrl is held.
    link: Option<(Target, Vec<Span>)>,
    /// What was under the pointer when the menu was asked for.
    menu_link: Option<Target>,
    /// The program has the mouse.
    theirs: bool,
    drags: Option<Task<()>>,
}

impl Pointer {
    pub fn is_on_link(&self) -> bool {
        self.link.is_some()
    }

    pub fn is_theirs(&self) -> bool {
        self.theirs
    }

    pub fn link(&self) -> &[Span] {
        self.link.as_ref().map(|(_, spans)| spans.as_slice()).unwrap_or_default()
    }
}

fn key(keystroke: &Keystroke, press: Press) -> Key<'_> {
    let Modifiers { control, alt, shift, platform, .. } = keystroke.modifiers;
    Key { name: &keystroke.key, text: keystroke.key_char.as_deref(), shift, alt, control, logo: platform, press }
}

/// What a key does to the history and the clipboard, before the program hears of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Own {
    Scroll(Scroll),
    Copy,
    Paste,
}

fn own(keystroke: &Keystroke, mode: Mode) -> Option<Own> {
    let Modifiers { control, alt, shift, platform, .. } = keystroke.modifiers;
    if alt || platform {
        return None;
    }
    match (control, shift, keystroke.key.as_str()) {
        (false, true, "insert") => Some(Own::Paste),
        (true, false, "insert") => Some(Own::Copy),
        // A program that fills the screen has no history, and may do something with them.
        (false, true, name) if !mode.contains(Mode::ALT_SCREEN) => Some(Own::Scroll(match name {
            "pageup" => Scroll::PageUp,
            "pagedown" => Scroll::PageDown,
            "home" => Scroll::Top,
            "end" => Scroll::Bottom,
            _ => return None,
        })),
        _ => None,
    }
}

/// A path as a shell takes it for one word.
fn quoted(path: &str, windows: bool) -> String {
    let plain = |c: char| c.is_alphanumeric() || "/._-+:@%,\\".contains(c);
    if !path.is_empty() && path.chars().all(|c| plain(c) && (windows || c != '\\')) {
        return path.to_owned();
    }
    if windows { format!("\"{path}\"") } else { format!("'{}'", path.replace('\'', r"'\''")) }
}

impl TerminalDocument {
    /// Something was typed: the program gets it, and the view goes to where it shows.
    fn typed(&mut self, bytes: Vec<u8>, window: &mut Window, cx: &mut Context<Self>) {
        if bytes.is_empty() {
            return;
        }
        match self.goes() {
            Goes::ToTheProgram => {}
            Goes::Kept => return self.ahead.push(bytes),
            Goes::Nowhere => return,
        }
        {
            let mut screen = self.screen.lock();
            screen.deselect();
            screen.scroll(Scroll::Bottom);
        }
        self.write(bytes);
        self.wake(window, cx);
    }

    pub(super) fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Keystroke { key: name, modifiers, .. } = &event.keystroke;
        let typed_in = self.focus.is_focused(window);
        // Tab goes on to what can be pressed here, where no program wants it.
        if name == "tab" && !(modifiers.control || modifiers.alt || modifiers.platform) && !(typed_in && self.goes() != Goes::Nowhere) {
            cx.stop_propagation();
            return if modifiers.shift { window.focus_prev(cx) } else { window.focus_next(cx) };
        }
        // The field that finds has keys of its own.
        if !typed_in {
            if name == "escape" && !modifiers.modified() {
                cx.stop_propagation();
                self.search = None;
                self.focus.focus(window, cx);
                cx.notify();
            }
            return;
        }
        if event.prefer_character_input {
            return;
        }
        let mode = self.mode();
        if let Some(own) = own(&event.keystroke, mode) {
            cx.stop_propagation();
            return match own {
                Own::Scroll(scroll) => {
                    self.screen.lock().scroll(scroll);
                    cx.notify();
                }
                Own::Copy => self.copy(cx),
                Own::Paste => self.paste(window, cx),
            };
        }
        if self.goes() == Goes::Nowhere {
            // There is one thing to do, and it is on the button below.
            let again = matches!(self.state, State::Ended(_) | State::Gone | State::Failed(_));
            if again && event.keystroke.key == "enter" && !event.keystroke.modifiers.modified() {
                cx.stop_propagation();
                self.start_again(window, cx);
            }
            return;
        }
        let press = if event.is_held { Press::Again } else { Press::Down };
        if let Some(bytes) = keys::bytes(&key(&event.keystroke, press), mode) {
            cx.stop_propagation();
            self.typed(bytes, window, cx);
        }
    }

    pub(super) fn key_up(&mut self, event: &KeyUpEvent, window: &mut Window, _: &mut Context<Self>) {
        if self.focus.is_focused(window) && self.takes_keys() && self.mode().contains(Mode::REPORT_EVENT_TYPES) {
            self.write(keys::bytes(&key(&event.keystroke, Press::Up), self.mode()).unwrap_or_default());
        }
    }

    // The clipboard.

    /// What is typed goes into the field that finds, and so does what is pasted.
    pub(super) fn is_finding(&self, window: &Window, cx: &App) -> bool {
        self.search.as_ref().is_some_and(|search| search.bar.read(cx).has_keys(window, cx))
    }

    pub(super) fn copy(&mut self, cx: &mut Context<Self>) {
        let selected = self.screen.lock().selected();
        if let Some(text) = selected {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    pub(super) fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else { return };
        self.take(item, window, cx);
    }

    fn take(&mut self, item: ClipboardItem, window: &mut Window, cx: &mut Context<Self>) {
        let paths = item.entries().iter().find_map(|entry| if let ClipboardEntry::ExternalPaths(paths) = entry { Some(paths.paths().to_vec()) } else { None });
        match paths {
            Some(paths) => self.take_paths(&paths, window, cx),
            None => self.take_text(item.text().unwrap_or_default(), window, cx),
        }
    }

    /// The files as words for the shell, with a space behind them.
    pub(super) fn take_paths(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let words: String = paths.iter().map(|path| quoted(&path.to_string_lossy(), cfg!(windows)) + " ").collect();
        self.focus.focus(window, cx);
        self.take_text(words, window, cx);
    }

    fn take_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        if text.is_empty() || self.goes() == Goes::Nowhere {
            return;
        }
        let mode = self.mode();
        if !paste::runs_lines(&text, mode) {
            return self.typed(paste::bytes(&text, mode), window, cx);
        }
        let shown: Vec<SharedString> = text.lines().take(SHOWN).map(|line| line.to_owned().into()).collect();
        let more = text.lines().count() > SHOWN;
        let choice = Choice {
            title: t(cx, "Paste several lines?"),
            about: t(cx, "The program here runs each line as soon as it arrives."),
            more: Some(std::rc::Rc::new(move |cx| {
                let app = AppTheme::global(cx).clone();
                let lines = shown.iter().cloned().chain(more.then(|| SharedString::from("…")));
                div()
                    .mt(px(4.))
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(app.radius_md)
                    .bg(app.code_surface)
                    .text_size(app.font_code)
                    .text_color(app.code_ink)
                    .code_font(cx)
                    .children(lines.map(|line| div().h(px(20.)).truncate().child(line)))
                    .into_any_element()
            })),
            ways: vec![(t(cx, "Paste"), ButtonVariant::Primary)],
        };
        let this = cx.weak_entity();
        confirm::ask_which(choice, window, cx, move |_, window, cx| {
            let _ = this.update(cx, |this, cx| {
                let bytes = paste::bytes(&text, this.mode());
                this.focus.focus(window, cx);
                this.typed(bytes, window, cx);
            });
        });
    }

    /// A program that fills the screen draws all of it, and what a background command printed is there to be read.
    pub(super) fn can_clear(&self) -> bool {
        !self.is_job() && !self.mode().contains(Mode::ALT_SCREEN)
    }

    pub(super) fn clear(&mut self, cx: &mut Context<Self>) {
        self.screen.lock().clear();
        self.look_again(cx);
        cx.notify();
    }

    // The mouse.

    /// Hears the pointer for as long as this frame is shown.
    pub(super) fn hear_the_pointer(&mut self, hitbox: &Hitbox, window: &mut Window, cx: &mut Context<Self>) {
        self.pointer.theirs = self.takes_keys() && mouse::is_wanted(self.mode());
        let this = cx.weak_entity();
        let over = hitbox.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase.bubble() && over.is_hovered(window) {
                let _ = this.update(cx, |this, cx| this.pressed(event, window, cx));
            }
        });
        let (this, over) = (cx.weak_entity(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase.bubble() {
                let hovered = over.is_hovered(window);
                let _ = this.update(cx, |this, cx| this.moved(event, hovered, window, cx));
            }
        });
        let this = cx.weak_entity();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase.bubble() {
                let _ = this.update(cx, |this, cx| this.released(event, cx));
            }
        });
        let (this, over) = (cx.weak_entity(), hitbox.clone());
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if phase.bubble() && over.should_handle_scroll(window) {
                let _ = this.update(cx, |this, cx| this.wheel(event, cx));
            }
        });
    }

    /// The cell of the screen under a point, held within it, for the program.
    fn cell_of(&self, at: Point<Pixels>) -> Option<(usize, usize)> {
        let (row, column, _) = self.drawn.as_ref()?.cell(at);
        let size = self.screen.lock().size();
        Some((column.clamp(0, size.columns as i32 - 1) as usize, row.clamp(0, size.lines as i32 - 1) as usize))
    }

    fn tell(&mut self, button: Option<Button>, deed: Deed, at: Point<Pixels>, modifiers: Modifiers) {
        let Some((column, line)) = self.cell_of(at) else { return };
        if deed == Deed::Move && self.pointer.told == Some((column, line)) {
            return;
        }
        self.pointer.told = Some((column, line));
        let Modifiers { shift, alt, control, .. } = modifiers;
        let told = mouse::bytes(Mouse { button, deed, column, line, shift, alt, control }, self.mode());
        self.write(told.unwrap_or_default());
    }

    fn pressed(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        self.pointer.at = event.position;
        if self.pointer.theirs && !event.modifiers.shift {
            let button = match event.button {
                MouseButton::Left => Button::Left,
                MouseButton::Middle => Button::Middle,
                MouseButton::Right => Button::Right,
                MouseButton::Navigate(_) => return,
            };
            // The menu does not come either.
            cx.stop_propagation();
            self.pointer.holds = Some(button);
            return self.tell(Some(button), Deed::Press, event.position, event.modifiers);
        }
        let Some((row, column, right)) = self.drawn.as_ref().map(|drawn| drawn.cell(event.position)) else { return };
        match event.button {
            MouseButton::Left => {
                if let Some((target, _)) = self.pointer.link.clone().filter(|_| event.modifiers.control) {
                    return self.go(target, event.modifiers.shift, window, cx);
                }
                let side = if right { Side::Right } else { Side::Left };
                let mut screen = self.screen.lock();
                let at = screen.cell(row, column.max(0) as usize);
                if event.modifiers.shift && screen.selected().is_some() {
                    screen.extend(at, side);
                } else {
                    let kind = match event.click_count {
                        1 if event.modifiers.alt => Kind::Block,
                        1 => Kind::Cells,
                        2 => Kind::Words,
                        _ => Kind::Lines,
                    };
                    screen.select(kind, at, side);
                }
                drop(screen);
                self.pointer.selects = true;
                cx.notify();
            }
            MouseButton::Middle =>
            {
                #[cfg(any(target_os = "linux", target_os = "freebsd"))]
                if let Some(item) = cx.read_from_primary() {
                    self.take(item, window, cx);
                }
            }
            MouseButton::Right => {
                let screen = self.screen.lock();
                self.pointer.menu_link = screen.link(screen.cell(row, column.max(0) as usize)).map(|(target, _)| target);
            }
            MouseButton::Navigate(_) => {}
        }
    }

    fn moved(&mut self, event: &MouseMoveEvent, hovered: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.pointer.at = event.position;
        if self.pointer.selects {
            // Let go of outside of the window, where nobody heard it.
            if event.pressed_button != Some(MouseButton::Left) {
                return self.done_selecting(cx);
            }
            self.select_to(event.position, cx);
            return self.drag_on(window, cx);
        }
        if self.pointer.holds.is_some() || hovered && self.pointer.theirs && !event.modifiers.shift {
            return self.tell(self.pointer.holds, Deed::Move, event.position, event.modifiers);
        }
        self.look_for_link(hovered && event.modifiers.control, cx);
    }

    pub(super) fn modifiers(&mut self, modifiers: Modifiers, _: &mut Window, cx: &mut Context<Self>) {
        let over = self.drawn.as_ref().is_some_and(|drawn| drawn.bounds.contains(&self.pointer.at));
        self.look_for_link(over && modifiers.control && !self.pointer.selects, cx);
    }

    fn look_for_link(&mut self, wanted: bool, cx: &mut Context<Self>) {
        let link = wanted.then(|| self.drawn.as_ref().map(|drawn| drawn.cell(self.pointer.at))).flatten().and_then(|(row, column, _)| {
            let screen = self.screen.lock();
            let size = screen.size();
            let inside = (0..size.lines as i32).contains(&row) && (0..size.columns as i32).contains(&column);
            inside.then(|| screen.link(screen.cell(row, column as usize))).flatten()
        });
        if self.pointer.link != link {
            self.pointer.link = link;
            cx.notify();
        }
    }

    /// Something else may stand under the pointer now, though it did not move.
    pub(super) fn link_again(&mut self, cx: &mut Context<Self>) {
        if self.pointer.is_on_link() {
            self.look_for_link(true, cx);
        }
    }

    fn select_to(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some((row, column, right)) = self.drawn.as_ref().map(|drawn| drawn.cell(at)) else { return };
        let mut screen = self.screen.lock();
        let side = if right || column < 0 { Side::Right } else { Side::Left };
        let side = if column < 0 { Side::Left } else { side };
        let to = screen.cell(row, column.max(0) as usize);
        screen.extend(to, side);
        drop(screen);
        cx.notify();
    }

    /// Goes on up or down while the pointer is held beyond the edge.
    fn drag_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.beyond() == 0 {
            self.pointer.drags = None;
        } else if self.pointer.drags.is_none() {
            self.pointer.drags = Some(cx.spawn_in(window, async move |this, cx| {
                loop {
                    cx.background_executor().timer(DRAGS).await;
                    let goes = this.update(cx, |this, cx| {
                        let lines = this.beyond();
                        this.screen.lock().scroll(Scroll::Lines(lines));
                        this.select_to(this.pointer.at, cx);
                        lines != 0 && this.pointer.selects
                    });
                    if !goes.unwrap_or(false) {
                        return;
                    }
                }
            }));
        }
    }

    /// How many lines the pointer is above the view, or as a negative number below it.
    fn beyond(&self) -> i32 {
        let Some(drawn) = &self.drawn else { return 0 };
        let (row, ..) = drawn.cell(self.pointer.at);
        let last = self.screen.lock().size().lines as i32 - 1;
        if row < 0 { (-row).min(5) } else { (last - row).clamp(-5, 0) }
    }

    fn released(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        if let Some(button) = self.pointer.holds.take() {
            return self.tell(Some(button), Deed::Release, event.position, event.modifiers);
        }
        if event.button == MouseButton::Left && self.pointer.selects {
            self.done_selecting(cx);
        }
    }

    fn done_selecting(&mut self, cx: &mut Context<Self>) {
        (self.pointer.selects, self.pointer.drags) = (false, None);
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        if let Some(text) = self.screen.lock().selected() {
            cx.write_to_primary(ClipboardItem::new_string(text));
        }
        cx.notify();
    }

    fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let Some(line) = self.drawn.as_ref().map(|drawn| drawn.cells.height) else { return };
        cx.stop_propagation();
        self.pointer.turned += event.delta.pixel_delta(line).y / line;
        let lines = self.pointer.turned.trunc();
        self.pointer.turned -= lines;
        let lines = lines as i32;
        if lines == 0 {
            return;
        }
        let mode = self.mode();
        if self.pointer.theirs && !event.modifiers.shift {
            let button = if lines > 0 { Button::WheelUp } else { Button::WheelDown };
            for _ in 0..lines.unsigned_abs() {
                self.tell(Some(button), Deed::Press, event.position, event.modifiers);
            }
        } else if let Some(bytes) = mouse::wheel_as_keys(lines, mode).filter(|_| self.takes_keys()) {
            self.write(bytes);
        } else {
            self.screen.lock().scroll(Scroll::Lines(lines));
            self.link_again(cx);
            cx.notify();
        }
    }

    // Links.

    /// A page of this computer opens beside the terminal, or in the person's browser if it is to go `elsewhere`.
    fn go(&mut self, target: Target, elsewhere: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.pointer.link = None;
        let (path, line, column) = match target {
            Target::Web(address) => return page::follow(&address, elsewhere, window, cx),
            Target::File { path, line, column } => (FilePath::new(&self.folder, &path), line, column),
        };
        let Some(core) = board(cx).read(cx).core().cloned() else { return };
        // The program may have gone into another folder, which nobody tells: what is not there is not opened.
        let facts = Disk::new(core, self.folder.clone()).facts(&path);
        cx.spawn_in(window, async move |this, cx| {
            let facts = facts.await;
            let _ = this.update_in(cx, |this, window, cx| match facts {
                Ok(facts) if !facts.is_folder => {
                    let at = line.map(|line| Spot { column: column.unwrap_or(1).max(1), ..Spot::line(line) });
                    super::super::open(&this.folder, Open::glance(DocumentKey::file(path)).at(at), window, cx);
                }
                Ok(_) => this.say(t(cx, "This is not a file."), cx),
                Err(trouble) => {
                    let words = format!("{}: {}", path.as_str(), trouble.words(cx));
                    this.say(words.into(), cx);
                }
            });
        })
        .detach();
    }

    /// The menu of a right click.
    pub(super) fn offer(&mut self, mut menu: PopupMenu, _: &mut Window, cx: &mut Context<Self>) -> PopupMenu {
        let this = cx.weak_entity();
        if let Some(target) = self.pointer.menu_link.take() {
            let (open, copy, text) = match &target {
                Target::Web(address) => ("Open link", "Copy link", address.clone()),
                Target::File { path, .. } => ("Open file", "Copy path", path.clone()),
            };
            let go = |label: &str, elsewhere: bool| {
                let (this, target) = (this.clone(), target.clone());
                PopupMenuItem::new(t(cx, label)).on_click(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| this.go(target.clone(), elsewhere, window, cx));
                })
            };
            menu = menu.item(go(open, false));
            if matches!(&target, Target::Web(address) if page::shows(address, cx).is_some()) {
                menu = menu.item(go("Open in browser", true));
            }
            if let Target::Web(address) = &target
                && let Some(url) = page::shows_web(address, cx)
            {
                menu = menu.item(PopupMenuItem::new(t(cx, "Open in a tab")).on_click(move |_, window, cx| page::open_tab(url.clone(), window, cx)));
            }
            menu =
                menu.item(PopupMenuItem::new(t(cx, copy)).on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())))).separator();
        }
        let selected = self.screen.lock().selected().is_some();
        let this = cx.weak_entity();
        menu = menu.item(PopupMenuItem::new(t(cx, "Copy")).action(Box::new(Copy)).disabled(!selected));
        if self.takes_keys() {
            menu = menu.item(PopupMenuItem::new(t(cx, "Paste")).action(Box::new(Paste)));
        }
        menu = menu
            .item(PopupMenuItem::new(t(cx, "Select all")).on_click(move |_, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.screen.lock().select_all();
                    cx.notify();
                });
            }))
            .separator()
            .item(PopupMenuItem::new(t(cx, "Find")).action(Box::new(Find)));
        if self.can_clear() {
            let this = cx.weak_entity();
            menu = menu.item(PopupMenuItem::new(t(cx, "Clear")).on_click(move |_, _, cx| {
                let _ = this.update(cx, Self::clear);
            }));
        }
        menu
    }
}

/// The input method sees a field that has what it is composing and nothing else.
impl EntityInputHandler for TerminalDocument {
    fn text_for_range(&mut self, range: Range<usize>, actual: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let units: Vec<u16> = self.composing.as_deref().unwrap_or_default().encode_utf16().collect();
        let range = range.start.min(units.len())..range.end.min(units.len());
        actual.replace(range.clone());
        Some(String::from_utf16_lossy(&units[range]))
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let end = self.composing.as_deref().unwrap_or_default().encode_utf16().count();
        Some(UTF16Selection { range: end..end, reversed: false })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.composing.as_deref().map(|text| 0..text.encode_utf16().count())
    }

    /// The composing ends as it stands, as by a click elsewhere: that is what the person wrote.
    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.composing.take() {
            self.typed(keys::text(&text, self.mode()), window, cx);
            cx.notify();
        }
    }

    fn paste(&mut self, item: ClipboardItem, window: &mut Window, cx: &mut Context<Self>) {
        self.take(item, window, cx);
    }

    fn replace_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.composing = None;
        self.typed(keys::text(text, self.mode()), window, cx);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, _: Option<Range<usize>>, window: &mut Window, cx: &mut Context<Self>) {
        if self.goes() == Goes::Nowhere {
            return;
        }
        if self.composing.is_none() {
            self.screen.lock().scroll(Scroll::Bottom);
        }
        self.composing = (!text.is_empty()).then(|| text.to_owned());
        self.wake(window, cx);
    }

    fn bounds_for_range(&mut self, _: Range<usize>, bounds: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        Some(self.drawn.as_ref().and_then(|drawn| drawn.caret).unwrap_or(Bounds::new(bounds.origin, size(px(0.), px(18.)))))
    }

    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn a_path_is_one_word_for_the_shell() {
        assert_eq!(quoted("/w/a-b_c.rs", false), "/w/a-b_c.rs");
        assert_eq!(quoted("/w/여행/준비물.md", false), "/w/여행/준비물.md");
        assert_eq!(quoted("/w/사진 모음/a.png", false), "'/w/사진 모음/a.png'");
        assert_eq!(quoted("/w/it's $HOME", false), r"'/w/it'\''s $HOME'");
        assert_eq!(quoted(r"a\b", false), r"'a\b'");
        assert_eq!(quoted(r"C:\w\a b.txt", true), "\"C:\\w\\a b.txt\"");
        assert_eq!(quoted(r"C:\w\a.txt", true), r"C:\w\a.txt");
    }

    #[test]
    fn shift_scrolls_the_history_and_leaves_a_full_screen_alone() {
        let press = |keys| Keystroke::parse(keys).unwrap();
        assert_eq!(own(&press("shift-pageup"), Mode::NONE), Some(Own::Scroll(Scroll::PageUp)));
        assert_eq!(own(&press("shift-pageup"), Mode::ALT_SCREEN), None);
        assert_eq!(own(&press("pageup"), Mode::NONE), None);
        assert_eq!(own(&press("shift-insert"), Mode::ALT_SCREEN), Some(Own::Paste));
        assert_eq!(own(&press("ctrl-insert"), Mode::NONE), Some(Own::Copy));
        assert_eq!(own(&press("ctrl-shift-home"), Mode::NONE), None);
    }
}
