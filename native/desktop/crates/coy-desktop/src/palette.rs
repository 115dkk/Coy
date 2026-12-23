//! The list over the message field (ComposerPalette.tsx): the commands after "/", the files after "@", the skills after "$" and the
//! projects of a new task. They look alike and take the same keys: the arrows move the mark, Enter and Tab take the marked line,
//! Escape puts the list away. What stands in it comes from `commands.rs`, `mentions.rs` and `project.rs`; `composer.rs` does what is
//! taken.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::component::{Icon, Sizable, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::commands::Command;
use crate::composer::Composer;
use crate::fonts;
use crate::mentions::Token;
use crate::project::Place;
use crate::strings::t;
use crate::theme::AppTheme;
use crate::working_mark::WorkingMark;

/// What a line stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    Command(Command),
    /// A path in the project, a folder with a slash at its end.
    File(String),
    Skill(String),
    /// Where the new task works.
    Place(Place),
    /// The system's dialog asks for a folder.
    Folder,
    /// The folder of the session becomes a project of the core's, so that its files can be searched.
    AddProject,
}

pub struct Line {
    pub pick: Pick,
    /// What this line and those after it have in common, written over it.
    pub heading: Option<&'static str>,
    pub icon: Option<Icon>,
    pub name: SharedString,
    /// The bytes of the name that say less than the rest: the folder before a file.
    pub faint: Range<usize>,
    /// The bytes that match what was typed.
    pub matched: Range<usize>,
    pub about: Option<SharedString>,
    /// Why it is here, at the end of the line.
    pub chip: Option<&'static str>,
}

/// What stands below the lines, or in place of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Note {
    pub words: &'static str,
    /// It is still being looked for.
    pub working: bool,
}

#[derive(Default)]
pub struct Listing {
    /// What it is a list of, for a screen reader.
    pub label: &'static str,
    pub lines: Vec<Line>,
    pub note: Option<Note>,
    /// The lines answer what was typed before: none may be taken yet, and a key that takes one is owed it ([`Palette::owe`]).
    pub waits: bool,
}

/// Tells an Enter that ends a composition from one that takes a line. The input method hands the key on after it has written what
/// it composed, so by then nothing says any more that there was a composition.
#[derive(Default)]
struct Hands {
    /// A key was pressed that no input method has taken, and nothing was written since.
    key: bool,
    composing: bool,
    /// When an input method last ended what it composed.
    ended: Option<Instant>,
}

/// The input method's writing and the key that caused it come at once. No hand is that fast.
const AT_ONCE: Duration = Duration::from_millis(100);

impl Hands {
    fn pressed(&mut self) {
        (self.key, self.ended) = (true, None);
    }

    /// The field has been drawn anew: whether its text is another one, and whether a syllable is being composed in it. Some input
    /// methods compose in a window of their own, and the field sees only what they write in the end.
    fn wrote(&mut self, changed: bool, composing: bool, now: Instant) {
        if composing {
            self.ended = None;
        } else if self.composing || (changed && !self.key) {
            self.ended = Some(now);
        }
        self.composing = composing;
        self.key &= !changed;
    }

    fn end_a_composition(&self, now: Instant) -> bool {
        self.composing || self.ended.is_some_and(|ended| now.duration_since(ended) < AT_ONCE)
    }
}

/// How many lines are seen at once, and never fewer than this in a low window.
const SEEN: f32 = 8.;
const FEWEST: f32 = 3.;
const LINE: f32 = 32.;
const HEADING: f32 = 28.;
/// What a line says of its name begins at one place in all of them.
const NAME: f32 = 156.;
/// Between the list and its border, the window's title and tabs, and the field.
const PADDING: f32 = 4.;
const GAP: f32 = 8.;
const TABS: f32 = 44.;

/// The marked line and where in the list it last stood.
struct Mark {
    line: Pick,
    at: usize,
}

/// The state of the list, whichever it is.
#[derive(Default)]
pub struct Palette {
    text: SharedString,
    cursor: Option<usize>,
    /// The sign at the cursor.
    token: Option<Token>,
    /// The person put the list away: it stays away until something else is typed.
    away: bool,
    /// The projects are asked for by a command: no sign stands in the field.
    projects: bool,
    /// The field has the keys.
    focused: bool,
    /// Without one, and when its line has gone, the first line is the marked one. Lines that come later do not move the mark to
    /// another once it was drawn ([`Palette::drawn`]).
    marked: Option<Mark>,
    /// Enter or Tab was pressed while the lines still answered what was typed before: it takes its line when they answer this.
    owed: bool,
    scroll: ScrollHandle,
    hands: Hands,
    /// Where the card with the field begins, as it was last drawn.
    top: Rc<Cell<Pixels>>,
}

impl Palette {
    pub fn pressed(&mut self) {
        self.hands.pressed();
        self.owed = false;
    }

    /// The field has the keys, or has them no longer.
    pub fn focus(&mut self, focused: bool) {
        (self.focused, self.owed) = (focused, false);
    }

    /// Follows the field: its text, the cursor (`None` while text is selected) and whether a syllable is being composed. True when
    /// another list may belong to it than before.
    pub fn follow(&mut self, text: SharedString, cursor: Option<usize>, composing: bool, find: impl FnOnce(&str, usize) -> Option<Token>) -> bool {
        self.hands.wrote(text != self.text, composing, Instant::now());
        if self.text == text && self.cursor == cursor {
            return false;
        }
        self.projects &= text.is_empty();
        self.token = cursor.and_then(|cursor| find(&text, cursor));
        (self.text, self.cursor, self.away) = (text, cursor, false);
        self.unmark();
        true
    }

    /// The sign whose list is to be seen.
    pub fn token(&self) -> Option<&Token> {
        self.token.as_ref().filter(|_| self.focused && !self.away)
    }

    pub fn has_projects(&self) -> bool {
        self.projects && self.focused
    }

    pub fn show_projects(&mut self) {
        self.projects = true;
        self.unmark();
    }

    pub fn put_away(&mut self) {
        (self.away, self.projects, self.owed) = (true, false, false);
    }

    /// The Enter that is pressed now belongs to the input method.
    pub fn ends_a_composition(&self) -> bool {
        self.hands.end_a_composition(Instant::now())
    }

    /// The list begins anew, at its top.
    pub fn unmark(&mut self) {
        self.scroll.scroll_to_top_of_item(0);
        (self.marked, self.owed) = (None, false);
    }

    /// The pointer moved over a line; true when another was marked.
    pub fn point(&mut self, line: &Pick, at: usize) -> bool {
        let other = self.marked.as_ref().is_none_or(|mark| mark.line != *line);
        if other {
            (self.marked, self.owed) = (Some(Mark { line: line.clone(), at }), false);
        }
        other
    }

    fn marked_at(&self, lines: &[Line]) -> Option<usize> {
        let there = self.marked.as_ref().and_then(|mark| lines.iter().position(|line| line.pick == mark.line));
        // An Enter that sends a message with a mere "@" at its end must not make a project of the folder: the person steps to that line.
        there.or_else(|| lines.iter().position(|line| line.pick != Pick::AddProject))
    }

    pub fn marked<'a>(&self, lines: &'a [Line]) -> Option<&'a Line> {
        lines.get(self.marked_at(lines)?)
    }

    /// Moves the mark, around the ends of the list, and has it seen.
    pub fn step(&mut self, by: isize, lines: &[Line]) {
        if lines.is_empty() {
            return;
        }
        let from = self.marked_at(lines).map_or(if by > 0 { -1 } else { 0 }, |at| at as isize);
        let at = (from + by).rem_euclid(lines.len() as isize) as usize;
        (self.marked, self.owed) = (Some(Mark { line: lines[at].pick.clone(), at }), false);
        // The heading over the marked line is seen with it: on the way down it is already, for it is smaller than the line.
        self.see(at, lines, by < 0 || at == 0);
    }

    /// Scrolls to a line. The headings lie among the lines.
    fn see(&self, at: usize, lines: &[Line], with_heading: bool) {
        let headings = lines[..=at].iter().filter(|line| line.heading.is_some()).count();
        self.scroll.scroll_to_item(at + headings - usize::from(with_heading && lines[at].heading.is_some()));
    }

    /// The person is about to see this list. An Enter may be on its way to the marked line from now on, so it keeps the mark, and is
    /// seen, when lines come that stand above it.
    pub fn drawn(&mut self, listing: &Listing) {
        let Some(at) = self.marked_at(&listing.lines).filter(|_| !listing.waits) else { return };
        let line = &listing.lines[at].pick;
        if self.marked.as_ref().is_some_and(|mark| mark.line == *line && mark.at != at) {
            self.see(at, &listing.lines, false);
        }
        self.marked = Some(Mark { line: line.clone(), at });
    }

    /// Enter or Tab was pressed, and the lines do not answer yet what was typed. The next key, or another line, makes it forgotten.
    pub fn owe(&mut self) {
        self.owed = true;
    }

    /// The line that an owed key takes, once the lines may be taken. None when the one that the person had stepped to is not among
    /// them any more, and when there is none: the key was not meant to send the message.
    pub fn settle(&mut self, listing: Option<&Listing>) -> Option<Pick> {
        let Some(listing) = listing else {
            self.owed = false;
            return None;
        };
        if listing.waits || !std::mem::take(&mut self.owed) {
            return None;
        }
        let line = self.marked(&listing.lines)?;
        self.marked.as_ref().is_none_or(|mark| mark.line == line.pick).then(|| line.pick.clone())
    }

    /// Notes where the card begins that this is a child of.
    pub fn measure(&self) -> impl IntoElement + use<> {
        let top = self.top.clone();
        canvas(move |bounds, _, _| top.set(bounds.top()), |_, _, _, _| {}).absolute().size_full()
    }

    /// The list, over the element that this is a child of.
    pub fn draw(&self, listing: &Listing, app: &AppTheme, cx: &mut Context<Composer>) -> AnyElement {
        let room = self.top.get() - app.titlebar_height - px(TABS + (GAP + PADDING) * 2.);
        let height = seen(&listing.lines, room.as_f32().clamp(FEWEST * LINE, SEEN * LINE));
        let marked = self.marked_at(&listing.lines);
        let mut rows: Vec<AnyElement> = Vec::new();
        for (at, line) in listing.lines.iter().enumerate() {
            rows.extend(line.heading.map(|words| heading(words, app, cx).into_any_element()));
            rows.push(self.line(at, line, marked == Some(at), app, cx).into_any_element());
        }
        rows.extend(listing.note.map(|note| note_line(note, app, cx).into_any_element()));
        // The border and the padding stay in their place while the lines move.
        let list = v_flex()
            .id("palette")
            .role(Role::ListBox)
            .aria_label(t(cx, listing.label))
            .w_full()
            .max_h(px(height))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(rows);
        let plate = div()
            .occlude()
            .w_full()
            .p(px(PADDING))
            .rounded(app.radius_lg)
            .border_1()
            .border_color(app.border_muted)
            .bg(app.popup_bg)
            .shadow(vec![BoxShadow { color: hsla(0., 0., 0., 0.24), offset: point(px(0.), px(8.)), blur_radius: px(20.), spread_radius: px(0.), inset: false }])
            .child(list);
        deferred(div().absolute().left_0().right_0().bottom(relative(1.)).pb(px(GAP)).child(plate)).into_any_element()
    }

    fn line(&self, at: usize, line: &Line, marked: bool, app: &AppTheme, cx: &mut Context<Composer>) -> Stateful<Div> {
        let matched = HighlightStyle { color: Some(app.accent_ink), font_weight: Some(fonts::TITLE), ..HighlightStyle::default() };
        let part = |part: Range<usize>| {
            let of_it = line.matched.start.max(part.start)..line.matched.end.min(part.end);
            let highlight = (!of_it.is_empty()).then(|| (of_it.start - part.start..of_it.end - part.start, matched));
            div().whitespace_nowrap().overflow_hidden().child(StyledText::new(line.name[part].to_owned()).with_highlights(highlight))
        };
        // Where there is no room for both, the folder gives way before the name, and at its beginning.
        let name = h_flex()
            .min_w_0()
            .child(part(line.faint.clone()).min_w_0().text_ellipsis_start().text_color(app.text_muted))
            .child(part(line.faint.end..line.name.len()).flex_shrink_0().max_w_full().text_ellipsis().text_color(app.text));
        let (pick, pointed) = (line.pick.clone(), line.pick.clone());
        h_flex()
            .id(("palette-line", at))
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
                Some(_) if marked && self.owed => Some(WorkingMark::new(app.status_running).with_size(px(14.)).into_any_element()),
                icon => icon.clone().map(|icon| icon.size(px(14.)).flex_none().text_color(app.icon_muted).into_any_element()),
            })
            .child(if line.about.is_some() { name.w(px(NAME)).flex_none().font_weight(fonts::LABEL) } else { name.flex_1() })
            .children(line.about.clone().map(|about| div().min_w_0().flex_1().truncate().text_color(app.text_muted).child(about)))
            .children(line.chip.map(|chip| div().flex_none().text_size(app.font_micro).text_color(app.text_muted).child(t(cx, chip))))
            // The field keeps the keys.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            // Not when the lines move under a pointer that rests.
            .on_mouse_move(cx.listener(move |this, _, _, cx| this.point(&pointed, at, cx)))
            .on_click(cx.listener(move |this, _, window, cx| this.take(pick.clone(), window, cx)))
    }
}

/// How much of a list is seen in `room`: all of it, or as many lines as fit and half of the next, which says that there are more.
fn seen(lines: &[Line], room: f32) -> f32 {
    let (mut end, mut cut) = (0., 0.);
    for line in lines {
        end += if line.heading.is_some() { HEADING } else { 0. };
        if end + LINE / 2. <= room {
            cut = end + LINE / 2.;
        }
        end += LINE;
    }
    if end <= room || lines.is_empty() { room } else { cut }
}

fn heading(words: &'static str, app: &AppTheme, cx: &App) -> Div {
    h_flex().h(px(HEADING)).flex_none().px(px(10.)).text_size(app.font_meta).text_color(app.text_muted).child(t(cx, words))
}

fn note_line(note: Note, app: &AppTheme, cx: &App) -> Div {
    h_flex()
        .min_h(px(LINE))
        .flex_none()
        .px(px(10.))
        .py(px(6.))
        .gap(px(8.))
        .text_size(app.font_ui)
        .line_height(app.line_ui)
        .text_color(app.text_muted)
        .when(note.working, |line| line.child(WorkingMark::new(app.status_running).with_size(Size::XSmall)))
        .child(div().min_w_0().child(t(cx, note.words)))
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use gpui_kit::SharedString;

    use super::{HEADING, Hands, LINE, Line, Listing, Palette, Pick, seen};
    use crate::mentions::token_at;

    fn lines(names: &[&str]) -> Vec<Line> {
        let line = |name: &&str| Line {
            pick: Pick::File((*name).to_owned()),
            heading: None,
            icon: None,
            name: SharedString::from((*name).to_owned()),
            faint: 0..0,
            matched: 0..0,
            about: None,
            chip: None,
        };
        names.iter().map(line).collect()
    }

    fn marked<'a>(palette: &Palette, lines: &'a [Line]) -> &'a str {
        &palette.marked(lines).unwrap().name
    }

    #[test]
    fn the_mark_goes_around_the_ends_and_stays_on_its_line() {
        let mut palette = Palette::default();
        let mut shown = lines(&["b", "c"]);
        assert_eq!(marked(&palette, &shown), "b");
        palette.step(-1, &shown);
        assert_eq!(marked(&palette, &shown), "c");
        shown.splice(0..0, lines(&["a"]));
        assert_eq!(marked(&palette, &shown), "c", "a line that comes later moves no mark");
        palette.step(1, &shown);
        assert_eq!(marked(&palette, &shown), "a");
        assert!(palette.point(&Pick::File("b".into()), 1) && !palette.point(&Pick::File("b".into()), 1));
        assert_eq!(marked(&palette, &lines(&["x", "y"])), "x", "the marked line has gone");
        assert!(palette.marked(&[]).is_none());
        palette.step(1, &[]);
    }

    fn listing(names: &[&str], waits: bool) -> Listing {
        Listing { lines: lines(names), waits, ..Listing::default() }
    }

    #[test]
    fn the_line_that_was_seen_as_marked_stays_marked() {
        let mut palette = Palette::default();
        palette.drawn(&listing(&["old"], true));
        palette.drawn(&listing(&["src/main.rs", "src/domain.rs"], false));
        let later = listing(&["docs/manual.md", "src/main.rs", "src/domain.rs"], false);
        assert_eq!(marked(&palette, &later.lines), "src/main.rs", "the Enter that is on its way was meant for it");
        palette.drawn(&later);
        assert_eq!(palette.marked.as_ref().unwrap().at, 1);
        palette.unmark();
        assert_eq!(marked(&palette, &later.lines), "docs/manual.md", "the next letter begins anew");
    }

    #[test]
    fn a_key_that_was_pressed_too_early_takes_its_line_when_the_answer_comes() {
        let file = |name: &str| Some(Pick::File(name.into()));
        let (old, new) = (listing(&["old"], true), listing(&["a", "b"], false));
        let mut palette = Palette::default();
        assert_eq!(palette.settle(Some(&new)), None, "nothing was pressed");
        palette.owe();
        palette.drawn(&old);
        assert_eq!(palette.settle(Some(&old)), None);
        assert_eq!((palette.settle(Some(&new)), palette.settle(Some(&new))), (file("a"), None), "once");

        palette.owe();
        assert_eq!(palette.settle(Some(&listing(&[], false))), None);
        assert_eq!(palette.settle(Some(&new)), None, "nothing was found, and what comes later is no answer to that Enter");
        for forget in [Palette::pressed, Palette::put_away, Palette::unmark, |palette: &mut Palette| palette.focus(false)] {
            palette.owe();
            forget(&mut palette);
            assert_eq!(palette.settle(Some(&new)), None);
        }
        palette.owe();
        assert_eq!((palette.settle(None), palette.settle(Some(&new))), (None, None), "the list has gone");

        for (line, taken) in [("b", file("b")), ("old", None)] {
            palette.point(&Pick::File(line.into()), 0);
            palette.owe();
            assert_eq!(palette.settle(Some(&new)), taken, "what was stepped to, or nothing");
        }
    }

    #[test]
    fn a_folder_becomes_a_project_only_when_the_person_steps_to_that_line() {
        let add = || Line { pick: Pick::AddProject, ..lines(&["add"]).remove(0) };
        let mut palette = Palette::default();
        let alone = Listing { lines: vec![add()], ..Listing::default() };
        palette.drawn(&alone);
        assert!(palette.marked(&alone.lines).is_none(), "an Enter is the field's");
        palette.owe();
        assert_eq!(palette.settle(Some(&alone)), None);
        for by in [1, -1] {
            palette.unmark();
            palette.step(by, &alone.lines);
            assert_eq!(palette.marked(&alone.lines).unwrap().pick, Pick::AddProject);
        }
        palette.unmark();
        let mut both = lines(&["a"]);
        both.push(add());
        assert_eq!(marked(&palette, &both), "a");
    }

    #[test]
    fn a_longer_list_ends_in_the_middle_of_a_line() {
        let room = 8. * LINE;
        assert_eq!(seen(&lines(&["a"; 8]), room), room);
        assert_eq!(seen(&lines(&["a"; 9]), room), 7.5 * LINE);
        let mut parted = lines(&["a"; 9]);
        (parted[0].heading, parted[3].heading) = (Some("Recent work"), Some("Project"));
        assert_eq!(seen(&parted, room), 2. * HEADING + 5.5 * LINE);
        assert_eq!(seen(&[], room), room);
    }

    #[test]
    fn a_list_that_was_put_away_comes_back_with_the_next_letter() {
        let mut palette = Palette { focused: true, ..Palette::default() };
        let follow = |palette: &mut Palette, text: &'static str| palette.follow(text.into(), Some(text.len()), false, token_at);
        assert!(follow(&mut palette, "see @ma"));
        assert_eq!(palette.token().unwrap().query, "ma");
        palette.put_away();
        assert!(!follow(&mut palette, "see @ma"), "the field was only drawn anew");
        assert_eq!(palette.token(), None);
        follow(&mut palette, "see @mai");
        assert_eq!(palette.token().unwrap().query, "mai");
        palette.focus(false);
        assert_eq!(palette.token(), None);
    }

    #[test]
    fn the_projects_stand_there_until_something_is_typed() {
        let mut palette = Palette { focused: true, ..Palette::default() };
        palette.show_projects();
        palette.follow("".into(), Some(0), false, token_at);
        assert!(palette.has_projects());
        palette.follow("a".into(), Some(1), false, token_at);
        assert!(!palette.has_projects());
    }

    #[test]
    fn an_enter_that_ends_a_composition_takes_no_line() {
        let start = Instant::now();
        let later = |ms| start + Duration::from_millis(ms);
        let mut hands = Hands::default();
        for (changed, composing) in [(true, true), (true, false)] {
            hands.wrote(changed, composing, start);
        }
        assert!(hands.end_a_composition(later(5)), "the input method wrote the syllable, and hands the key on");
        assert!(!hands.end_a_composition(later(400)), "a second Enter is the person's");
        // The next syllable is composed right after the last one was written.
        hands.wrote(true, true, later(500));
        assert!(hands.end_a_composition(later(900)));
        // An input method with a window of its own: the text comes without a key.
        let mut hands = Hands::default();
        hands.wrote(true, false, start);
        assert!(hands.end_a_composition(later(5)));
        // A letter comes after its key.
        hands.pressed();
        hands.wrote(true, false, later(1000));
        assert!(!hands.end_a_composition(later(1005)));
        hands.wrote(false, false, later(1010));
        assert!(!hands.end_a_composition(later(1015)), "the field was only drawn anew");
    }
}
