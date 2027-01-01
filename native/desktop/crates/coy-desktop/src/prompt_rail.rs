//! The message rail (prompt-nav.tsx, prompt-nav-model.ts, prompt-nav.css): the person's own messages as dots left of the
//! conversation, and their list beside it while the pointer or the keyboard is on the dots. A message picked there, or
//! stepped to with Alt+Up and Alt+Down, comes to the top of the view and is tinted for a moment. A dot stands for each message
//! up to seven; with more, seven stand for the whole conversation, first to last.
//!
//! The rail lists the messages among the rows that are here. Coy holds the last ones of a conversation and reads those before them in when
//! the person comes near them, so the list grows then. And every row leaves more room at its left than the rail is wide ([`TEXT_INSET`]), so
//! there is no form of it for a narrower gutter as in Mixdog.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use coy_i18n::{Arg, Strings};
use coy_presentation::Row;
use gpui_kit::component::input::AnyInputState;
use gpui_kit::component::message_scroller::MessageScrollerState;
use gpui_kit::component::{ActiveTheme, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_protocol::item::{MessageSource, UserRowDetails};

use crate::attachments;
use crate::prefs::Prefs;
use crate::rows::{self, Shape};
use crate::strings::{I18n, t, t_with};
use crate::theme::AppTheme;
use crate::transcript::{KEY_CONTEXT, TEXT_INSET};

/// The setting's title and what it does (Settings, Appearance).
pub const SETTING: (&str, &str) = ("Message list", "Shows where your messages are as dots beside the chat.");

/// The most dots there are.
const DOTS: usize = 7;
/// A dot's size, and the step from one to the next: a multiple of four, so that it is whole pixels at 125, 150 and 175% too.
const DOT: f32 = 5.0;
const STEP: f32 = 12.0;
const WIDTH: f32 = 36.0;
/// How far the place to point at reaches past the first and the last dot.
const REACH: f32 = 8.0;
/// The lines that the list shows at once, and their height.
const LINES: usize = 7;
const LINE: f32 = 30.0;
/// With fewer messages than this there is nowhere to go.
const FEWEST: usize = 2;
/// How far under the view's top a message lands, when the room above it reaches that far.
const LANDING: f32 = 20.0;
/// How far from there it may be drawn and still count as put there.
const SLACK: f32 = 2.0;
/// The last message that begins above this line, counted from the view's top, is the one that is read.
const READING_LINE: f32 = 64.0;
/// What the list shows of a message: more than a line of it holds, and never a whole log that was pasted.
const LABEL: usize = 200;

const _: () = assert!(TEXT_INSET > WIDTH, "the rail lies on the text");

/// One of the person's messages.
#[derive(Clone, Debug, PartialEq)]
pub struct Prompt {
    id: String,
    /// Where its row is among the transcript's rows.
    row: usize,
    /// It on one line.
    label: SharedString,
    /// The room between the top of its row and the message.
    room: f32,
}

impl Prompt {
    /// How far under the view's top it lands.
    fn landing(&self) -> f32 {
        self.room.min(LANDING)
    }

    /// Where the list stands when it has landed.
    fn place(&self) -> ListOffset {
        ListOffset { item_ix: self.row, offset_in_item: px(self.room - self.landing()) }
    }
}

/// Whether the person wrote it. A routine, another agent and Coy itself also speak to the model by such rows.
pub fn is_own(details: &UserRowDetails) -> bool {
    details.from_agent.is_none()
        && details.from_session.is_none()
        && details.routine_trigger.is_none()
        && matches!(details.source, None | Some(MessageSource::Import | MessageSource::Steering))
}

/// The person's messages among `rows`, first to last. One that only attached something goes by the names of that.
pub fn prompts(rows: &[Arc<Row>], strings: &Strings) -> Vec<Prompt> {
    let prompt = |(at, row): (usize, &Arc<Row>)| {
        let Row::UserMessage { text, details, .. } = row.as_ref() else { return None };
        if !is_own(details) {
            return None;
        }
        let attached = &details.attachments;
        let mut label = if attached.is_empty() { one_line(text) } else { one_line(&attachments::shown(text)) };
        if label.is_empty() {
            label = attached.iter().map(|it| attachments::label(&it.name, strings).to_string()).collect::<Vec<_>>().join(", ");
        }
        let before = at.checked_sub(1).map(|before| rows::shape(&rows[before]));
        (!label.is_empty()).then(|| Prompt { id: row.id().to_owned(), row: at, label: label.into(), room: rows::gap_before(before, Shape::User) })
    };
    rows.iter().enumerate().filter_map(prompt).collect()
}

/// Whether the last of the messages `now` is a new one.
fn sent(before: &[Prompt], now: &[Prompt]) -> bool {
    now.last().is_some_and(|last| before.iter().all(|prompt| prompt.id != last.id))
}

fn one_line(text: &str) -> String {
    let mut line = String::new();
    for word in text.split_whitespace() {
        if line.chars().count() >= LABEL {
            break;
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.extend(word.chars().take(LABEL));
    }
    line
}

fn dots(count: usize) -> usize {
    count.min(DOTS)
}

fn rail_height(dots: usize) -> f32 {
    dots.saturating_sub(1) as f32 * STEP + DOT
}

/// The dot nearest to the place of message `at` in a conversation of `count`.
fn dot_of(at: usize, count: usize) -> usize {
    if count < 2 {
        return 0;
    }
    (at as f32 / (count - 1) as f32 * (dots(count) - 1) as f32).round() as usize
}

/// The message under the pointer, `y` below the top of the first dot: the first and the last are at the centres of the end dots.
fn message_at(count: usize, y: f32) -> usize {
    let along = (y - DOT / 2.) / (rail_height(dots(count)) - DOT).max(1.);
    (along.clamp(0., 1.) * count.saturating_sub(1) as f32).round() as usize
}

/// The first line of the list with message `at` in its middle.
fn first_line(at: usize, count: usize) -> usize {
    at.saturating_sub(LINES / 2).min(count.saturating_sub(LINES))
}

/// The message `by` steps from `at`, no further than the ends.
fn stepped(at: usize, by: isize, count: usize) -> usize {
    at.saturating_add_signed(by).min(count.saturating_sub(1))
}

/// Which message is read. `drawn` holds the rows of the messages in the view and how far below its top each begins, `top` is
/// the row at its top. The message jumped to stays the one that is read while it is where the jump put it, or as near as the
/// end of the conversation let it come; `false` once it is not.
fn read(prompts: &[Prompt], drawn: &[(usize, f32)], top: usize, at_end: bool, jumped: Option<usize>) -> (Option<usize>, bool) {
    let last = prompts.len().checked_sub(1);
    if let Some(at) = jumped
        && let Some(prompt) = prompts.get(at)
        && let Some((_, y)) = drawn.iter().find(|(row, _)| *row == prompt.row)
        && ((y - prompt.landing()).abs() <= SLACK || (at_end && *y > prompt.landing()))
    {
        return (jumped, true);
    }
    if at_end {
        return (last, false);
    }
    let row = drawn.iter().filter(|(_, y)| *y <= READING_LINE).map(|(row, _)| *row).chain([top]).max().unwrap_or(top);
    // Above the first message stands the end of a turn whose own message is not held.
    (last.map(|_| prompts.partition_point(|prompt| prompt.row <= row).saturating_sub(1)), false)
}

/// Alt+Up and Alt+Down, on macOS with Command: a message back or on.
fn step_of(keystroke: &Keystroke) -> Option<isize> {
    let modifiers = Modifiers { alt: true, platform: cfg!(target_os = "macos"), ..Default::default() };
    match keystroke.key.as_str() {
        _ if keystroke.modifiers != modifiers => None,
        "up" => Some(-1),
        "down" => Some(1),
        _ => None,
    }
}

/// Whether the conversation has the keys: the focus is in it (`stack` holds the key contexts around the focus) or in its message
/// field, the one text area beside a transcript. A dialog over it and any other text field keep them.
fn has_keys(dialog: bool, stack: &[KeyContext], in_text_area: bool) -> bool {
    !dialog && (in_text_area || stack.iter().any(|context| context.contains(KEY_CONTEXT)))
}

/// A message jumped to, and where the list came to rest after the last frame.
#[derive(Clone, Copy, Debug)]
struct Jump {
    at: usize,
    rested: ListOffset,
}

/// What becomes of a jump before the rows are laid out anew.
#[derive(Debug, PartialEq)]
enum Hold {
    /// The person has scrolled since: it is over.
    Over,
    /// The message is where the jump put it.
    There,
    /// The conversation ended before the message could come that far. It may be longer now, and the list, which takes its end for a
    /// wish to follow it, would carry the message off.
    PutBack,
}

fn hold(place: ListOffset, rested: ListOffset, now: ListOffset) -> Hold {
    match now {
        _ if now != rested => Hold::Over,
        _ if now == place => Hold::There,
        _ => Hold::PutBack,
    }
}

/// The wheel over the rail or its list: a message for each notch. The small steps of a touchpad add up to one.
#[derive(Default)]
struct Wheel {
    sum: f32,
    at: Option<Instant>,
}

impl Wheel {
    const NOTCH: f32 = 50.0;
    /// After a pause this long a new step begins.
    const PAUSE: Duration = Duration::from_millis(200);

    fn turned(&mut self, delta: ScrollDelta, now: Instant) -> isize {
        let (down, notch) = match delta {
            ScrollDelta::Lines(by) => (-by.y * 20., by.y.abs() >= 1.),
            ScrollDelta::Pixels(by) => (-f32::from(by.y), f32::from(by.y).abs() >= Self::NOTCH),
        };
        if down == 0. {
            return 0;
        }
        if self.at.is_none_or(|at| now.duration_since(at) > Self::PAUSE) || down.signum() != self.sum.signum() {
            self.sum = 0.;
        }
        self.at = Some(now);
        self.sum += down;
        if !notch && self.sum.abs() < Self::NOTCH {
            return 0;
        }
        self.sum = 0.;
        down.signum() as isize
    }
}

/// The rows of the person's messages that the frame at hand has drawn, and where each message begins. The transcript notes
/// them as it draws them, the rail takes them after it.
#[derive(Clone, Default)]
pub struct Drawn(Rc<RefCell<Vec<(usize, Pixels)>>>);

impl Drawn {
    pub fn note(&self, row: usize, top: Pixels) {
        self.0.borrow_mut().push((row, top));
    }

    fn take(&self) -> Vec<(usize, Pixels)> {
        self.0.take()
    }
}

pub enum RailEvent {
    /// The conversation was taken to the message of this row.
    Landed(usize),
}

impl EventEmitter<RailEvent> for PromptRail {}

/// The rail and its list. It is drawn over the transcript's left edge, after the rows.
pub struct PromptRail {
    scroller: Entity<MessageScrollerState>,
    drawn: Drawn,
    prompts: Vec<Prompt>,
    /// The message that is read.
    current: Option<usize>,
    /// The message jumped to, until the person scrolls or sends.
    jumped: Option<Jump>,
    /// The conversation was taken from its end to something else than a message, and the person has not scrolled since.
    left_end: bool,
    /// The message pointed at, by the pointer or the keys. The list is open while there is one.
    pointed: Option<usize>,
    /// The list's first line.
    from: usize,
    /// The pointer is on the rail, on the list.
    over: [bool; 2],
    /// Where the pointer was: some systems send a move while it rests, which must not undo a step of the wheel.
    pointer: Option<Point<Pixels>>,
    /// The top of the first dot.
    top: Pixels,
    wheel: Wheel,
    focus: FocusHandle,
    focused: bool,
}

const RAIL: usize = 0;
const LIST: usize = 1;

impl PromptRail {
    pub fn new(scroller: Entity<MessageScrollerState>, prompts: Vec<Prompt>, cx: &mut Context<Self>) -> Self {
        PromptRail {
            scroller,
            drawn: Drawn::default(),
            prompts,
            current: None,
            jumped: None,
            left_end: false,
            pointed: None,
            from: 0,
            over: [false; 2],
            pointer: None,
            top: px(0.),
            wheel: Wheel::default(),
            focus: cx.focus_handle().tab_stop(true),
            focused: false,
        }
    }

    pub fn drawn(&self) -> Drawn {
        self.drawn.clone()
    }

    pub fn set_prompts(&mut self, prompts: Vec<Prompt>, cx: &mut Context<Self>) {
        if self.prompts == prompts {
            return;
        }
        // Whoever sends a message goes on at the end of the conversation, also from a message or a card jumped to.
        if sent(&self.prompts, &prompts) && (self.jumped.take().is_some() | std::mem::take(&mut self.left_end)) {
            self.scroller.update(cx, |scroller, cx| scroller.scroll_to_end(cx));
        }
        self.jumped = self.jumped.and_then(|jump| {
            let id = &self.prompts.get(jump.at)?.id;
            Some(Jump { at: prompts.iter().position(|prompt| prompt.id == *id)?, ..jump })
        });
        self.current = self.current.filter(|at| *at < prompts.len());
        self.pointed = self.pointed.filter(|at| *at < prompts.len());
        self.from = self.from.min(prompts.len().saturating_sub(LINES));
        self.prompts = prompts;
        cx.notify();
    }

    /// Opens the list at a message, in its middle when the pointer is not in the list itself, or closes it.
    fn point(&mut self, at: Option<usize>, centre: bool, cx: &mut Context<Self>) {
        if let Some(at) = at.filter(|_| centre) {
            self.from = first_line(at, self.prompts.len());
        }
        if at.is_none() {
            self.over[LIST] = false;
        }
        if self.pointed != at {
            self.pointed = at;
            cx.notify();
        }
    }

    /// Whether the pointer has moved since it was last asked.
    fn moved(&mut self, to: Point<Pixels>) -> bool {
        self.pointer.replace(to) != Some(to)
    }

    fn hovered(&mut self, part: usize, on: bool, window: &Window, cx: &mut Context<Self>) {
        self.over[part] = on;
        if !on {
            // On its way from the rail to the list the pointer leaves the one before it reaches the other.
            cx.defer_in(window, |this, _, cx| {
                if this.over == [false; 2] {
                    this.pointer = None;
                    this.point(None, false, cx);
                }
            });
        }
    }

    fn turned(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let step = self.wheel.turned(event.delta, Instant::now());
        if step != 0 {
            let at = self.pointed.or(self.current).unwrap_or_default();
            self.point(Some(stepped(at, step, self.prompts.len())), true, cx);
        }
    }

    fn key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let (at, last) = (self.pointed.or(self.current).unwrap_or_default(), self.prompts.len().saturating_sub(1));
        let to = match event.keystroke.key.as_str() {
            "up" => Some(at.saturating_sub(1)),
            "down" => Some((at + 1).min(last)),
            "home" => Some(0),
            "end" => Some(last),
            "escape" if self.pointed.is_some() => None,
            _ => return,
        };
        cx.stop_propagation();
        self.point(to, true, cx);
    }

    /// Brings message `at` to the top of the view.
    fn jump(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(prompt) = self.prompts.get(at) else { return };
        let (row, place) = (prompt.row, prompt.place());
        self.scroller.update(cx, |scroller, cx| scroller.scroll_to_offset(place, cx));
        cx.emit(RailEvent::Landed(row));
        (self.jumped, self.current) = (Some(Jump { at, rested: place }), Some(at));
        self.point(None, false, cx);
        cx.notify();
    }

    /// Holds a jump while a reply comes in. For the time before the rows are laid out.
    pub fn hold(&mut self, cx: &mut Context<Self>) {
        let Some(jump) = self.jumped else { return };
        let Some(place) = self.prompts.get(jump.at).map(Prompt::place) else { return self.let_go() };
        match hold(place, jump.rested, self.scroller.read(cx).logical_scroll_top()) {
            Hold::Over => self.let_go(),
            Hold::There => {}
            Hold::PutBack => {
                self.scroller.update(cx, |scroller, cx| scroller.scroll_to_offset(place, cx));
                self.rested(cx);
            }
        }
    }

    /// The list is where it is by its own doing and not the person's.
    pub fn rested(&mut self, cx: &App) {
        if let Some(jump) = &mut self.jumped {
            jump.rested = self.scroller.read(cx).logical_scroll_top();
        }
    }

    fn let_go(&mut self) {
        self.jumped = None;
    }

    /// The person scrolls, so the view is theirs again.
    pub fn scrolled(&mut self) {
        self.let_go();
        self.left_end = false;
    }

    /// The view goes to something else than a message, or stays there although the conversation grows.
    pub fn leave_end(&mut self) {
        self.let_go();
        self.left_end = true;
    }

    /// Jumps to a message before or after the one that is read; `false` when there is nowhere to go.
    fn step(&mut self, by: isize, cx: &mut Context<Self>) -> bool {
        if self.prompts.len() < FEWEST {
            return false;
        }
        self.jump(stepped(self.current.unwrap_or_default(), by, self.prompts.len()), cx);
        true
    }

    /// Reads off the frame at hand, whose rows are laid out by now, which message is read.
    fn settle(&mut self, view: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let drawn: Vec<_> = self.drawn.take().into_iter().map(|(row, top)| (row, f32::from(top - view.top()))).collect();
        let scroller = self.scroller.read(cx);
        let (current, stands) = read(&self.prompts, &drawn, scroller.logical_scroll_top().item_ix, !scroller.is_scrolled_up(), self.jumped.map(|jump| jump.at));
        if stands {
            self.rested(cx);
        } else {
            self.let_go();
        }
        if self.current != current {
            self.current = current;
            // The list was drawn before the rows had their place.
            if self.pointed.is_some() {
                window.request_animation_frame();
            }
        }
    }

    /// The colours of the dots: the one of the message that is read, the one pointed at, the others.
    fn dot_inks(&self, app: &AppTheme) -> Vec<Hsla> {
        let count = self.prompts.len();
        let of = |at: Option<usize>| at.map(|at| dot_of(at, count));
        let (current, pointed) = (of(self.current), of(self.pointed));
        let ink = |dot| match dot {
            _ if current == Some(dot) => app.text,
            _ if pointed == Some(dot) => app.text_muted,
            _ => app.border_strong,
        };
        (0..dots(count)).map(ink).collect()
    }

    fn rail(&self, app: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.prompts.len();
        let named = self.pointed.or(self.current).and_then(|at| self.prompts.get(at)).map(|prompt| prompt.label.clone());
        let label = t_with(cx, "Jump to message: {{text}}", &[("text", Arg::Str(named.as_deref().unwrap_or_default()))]);
        let (rail, theme) = (cx.entity(), app.clone());
        let marks = canvas(
            move |bounds, _, cx| {
                rail.update(cx, |rail, _| {
                    rail.top = (bounds.top() + px(REACH)).floor();
                    (rail.top, rail.dot_inks(&theme))
                })
            },
            |bounds, (top, inks), window, _| {
                let left = bounds.left() + px(((WIDTH - DOT) / 2.).ceil());
                for (dot, ink) in inks.into_iter().enumerate() {
                    let place = Bounds::new(point(left, top + px(dot as f32 * STEP)), size(px(DOT), px(DOT)));
                    window.paint_quad(fill(place, ink).corner_radii(px(DOT / 2.)));
                }
            },
        );
        div()
            .id("messages")
            .role(Role::Button)
            .aria_label(label)
            .aria_expanded(self.pointed.is_some())
            .track_focus(&self.focus)
            .relative()
            .w(px(WIDTH))
            .h(px(rail_height(dots(count)) + 2. * REACH))
            .rounded(app.radius_md)
            .cursor_pointer()
            .occlude()
            .child(marks.absolute().size_full())
            // Its frame lies over the dots, so that it takes no room from them.
            .when(self.focused, |rail| rail.child(div().absolute().inset_0().mx(px(4.)).rounded(app.radius_md).border_2().border_color(cx.theme().ring)))
            // The keys stay where they are, most often in the message field.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                this.over[RAIL] = true;
                if this.moved(event.position) {
                    this.point(Some(message_at(count, f32::from(event.position.y - this.top))), true, cx);
                }
            }))
            .on_hover(cx.listener(|this, on: &bool, window, cx| this.hovered(RAIL, *on, window, cx)))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| this.turned(event, cx)))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| this.key(event, cx)))
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                let at = match event {
                    ClickEvent::Keyboard(_) => this.pointed.or(this.current).unwrap_or_default(),
                    _ => message_at(count, f32::from(event.position().y - this.top)),
                };
                this.jump(at, cx);
            }))
    }

    /// The messages around the one pointed at, each on a line.
    fn list(&self, app: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let numbers = px(if self.prompts.len() > 99 { 26. } else { 18. });
        let lines = self.prompts.iter().enumerate().skip(self.from).take(LINES).map(|(at, prompt)| {
            let (read, pointed) = (self.current == Some(at), self.pointed == Some(at));
            h_flex()
                .id(("message", at))
                .w_full()
                .h(px(LINE))
                .px(px(8.))
                .gap(px(10.))
                .rounded(app.radius_md)
                .cursor_pointer()
                .text_color(if read || pointed { app.text } else { app.text_muted })
                .when(pointed, |line| line.bg(app.hover))
                .when(read, |line| line.bg(app.pressed))
                .child(div().flex_none().min_w(numbers).text_right().text_size(app.font_micro).text_color(app.text_muted).child((at + 1).to_string()))
                .child(div().min_w_0().flex_1().truncate().child(prompt.label.clone()))
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                    this.over[LIST] = true;
                    if this.moved(event.position) {
                        this.point(Some(at), false, cx);
                    }
                }))
                .on_click(cx.listener(move |this, _, _, cx| this.jump(at, cx)))
        });
        let plate = v_flex()
            .w_full()
            .p(px(4.))
            .rounded(app.radius_lg)
            .border_1()
            .border_color(app.border_muted)
            .bg(app.popup_bg)
            .shadow(vec![BoxShadow { color: hsla(0., 0., 0., 0.24), offset: point(px(0.), px(8.)), blur_radius: px(20.), spread_radius: px(0.), inset: false }])
            .text_size(app.font_ui)
            .line_height(app.line_ui)
            .children(lines);
        // It begins where the rail ends, so that the pointer is on one of the two all the way over.
        let list = div()
            .id("message-list")
            .role(Role::List)
            .aria_label(t(cx, "My messages"))
            .occlude()
            .w_full()
            .max_w(px(328.))
            .pl(px(8.))
            .child(plate)
            .on_hover(cx.listener(|this, on: &bool, window, cx| this.hovered(LIST, *on, window, cx)))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| this.turned(event, cx)));
        // Over the message field, where the view is not as tall as the list.
        deferred(div().absolute().top_0().bottom_0().left(px(WIDTH)).right(px(8.)).flex().items_center().child(list))
    }
}

impl Render for PromptRail {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        // The message field is no part of the transcript, so the keys are caught for the whole window, for as long as the
        // conversation is on the screen: the state of an element that is no longer drawn is dropped, and the subscription with it.
        let this = cx.weak_entity();
        window.use_keyed_state("message-keys", cx, |_, cx| {
            cx.intercept_keystrokes(move |event, window, cx| {
                if let Some(by) = step_of(&event.keystroke)
                    && has_keys(window.has_active_dialog(cx), &event.context_stack, matches!(window.focused_input(cx), Some(AnyInputState::Textarea(_))))
                    && this.update(cx, |rail, cx| rail.step(by, cx)).unwrap_or_default()
                {
                    cx.stop_propagation();
                }
            })
        });
        let shown = self.prompts.len() >= FEWEST && !Prefs::get(cx).hide_message_rail;
        let focused = shown && self.focus.is_focused(window);
        if focused != self.focused {
            self.focused = focused;
            let at = self.pointed.or(self.current).unwrap_or_default();
            if focused {
                self.point(Some(at), true, cx);
            } else if self.over == [false; 2] {
                self.point(None, false, cx);
            }
        }
        let rail = cx.entity();
        let settle = canvas(move |bounds, window, cx| rail.update(cx, |rail, cx| rail.settle(bounds, window, cx)), |_, _, _, _| {});
        div()
            .absolute()
            .inset_0()
            .child(settle.absolute().size_full())
            .when(shown, |view| view.child(div().absolute().top_0().bottom_0().left_0().flex().items_center().child(self.rail(&app, cx))))
            .when(shown && self.pointed.is_some(), |view| view.child(self.list(&app, cx)))
    }
}

/// The messages of `rows` in the interface language.
pub fn of(rows: &[Arc<Row>], cx: &App) -> Vec<Prompt> {
    prompts(rows, &cx.global::<I18n>().0)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use coy_i18n::{Locale, Strings};
    use coy_presentation::{Row, RowMeta};
    use gpui_kit::{KeyContext, Keystroke, ListOffset, ScrollDelta, point, px};
    use mixdog_protocol::item::{MessageSource, UserRowDetails};

    use super::{
        DOT, Hold, KEY_CONTEXT, LABEL, Prompt, REACH, SETTING, STEP, Wheel, dot_of, dots, first_line, has_keys, hold, is_own, message_at, one_line, prompts,
        rail_height, read, sent, step_of, stepped,
    };

    fn meta(id: &str) -> RowMeta {
        RowMeta { id: id.into(), turn_id: None, status: None, label: None, detail: None, at: None }
    }
    fn user(id: &str, text: &str) -> Arc<Row> {
        Arc::new(Row::UserMessage { meta: meta(id), text: text.into(), details: Default::default(), position: None, sent_as: Vec::new(), skills: Vec::new() })
    }
    fn agent(id: &str) -> Arc<Row> {
        Arc::new(Row::AgentMessage { meta: meta(id), text: "Done.".into(), position: None })
    }
    /// `count` messages, each with a reply.
    fn turns(count: usize) -> Vec<Prompt> {
        let rows: Vec<_> = (0..count).flat_map(|at| [user(&format!("u{at}"), &format!("Message {at}")), agent(&format!("a{at}"))]).collect();
        prompts(&rows, &Strings::new(Locale::En))
    }

    #[test]
    fn the_messages_are_named_on_one_line() {
        let rows =
            [agent("a"), user("u1", "In the dark theme\n  the icons are hard to see."), agent("b"), user("u2", " \n "), user("u3", &"long ".repeat(9_000))];
        let found = prompts(&rows, &Strings::new(Locale::En));
        assert_eq!(found.iter().map(|prompt| (prompt.id.as_str(), prompt.row)).collect::<Vec<_>>(), [("u1", 1), ("u3", 4)], "an empty one draws nothing");
        assert_eq!(found[0].label, "In the dark theme the icons are hard to see.");
        assert!(found[1].label.chars().count() < LABEL + 10);
        assert!(one_line(&"x".repeat(9_000)).chars().count() <= LABEL);
    }

    #[test]
    fn what_a_routine_or_another_agent_sent_is_not_the_persons() {
        let sent = |change: fn(&mut UserRowDetails)| {
            let mut details = UserRowDetails::default();
            change(&mut details);
            is_own(&details)
        };
        assert!(sent(|_| {}));
        assert!(sent(|details| details.source = Some(MessageSource::Steering)));
        assert!(!sent(|details| details.source = Some(MessageSource::RoutineTrigger)));
        assert!(!sent(|details| details.from_session = Some("sess_other".into())));
        assert!(!sent(|details| details.from_agent = Some("reviewer".into())));
    }

    #[test]
    fn a_dot_for_each_message_up_to_seven_and_the_ends_are_the_first_and_the_last() {
        for (count, expected) in [(2, 2), (3, 3), (7, 7), (8, 7), (18, 7), (100, 7)] {
            assert_eq!(dots(count), expected, "{count} messages");
            assert_eq!(rail_height(dots(count)), 12. * (expected - 1) as f32 + 5.);
            assert_eq!((dot_of(0, count), dot_of(count - 1, count)), (0, expected - 1));
        }
        assert_eq!(dot_of(8, 18), 3, "the middle of the conversation is the middle of the rail");
        assert_eq!((dot_of(0, 1), dot_of(0, 0)), (0, 0));
    }

    #[test]
    fn pointing_at_a_dot_of_a_short_conversation_names_its_message_from_edge_to_edge() {
        for dot in 0..7 {
            let top = dot as f32 * STEP;
            assert_eq!([message_at(7, top), message_at(7, top + DOT)], [dot, dot]);
        }
        assert_eq!([message_at(100, -REACH), message_at(100, rail_height(7) + REACH)], [0, 99]);
        assert_eq!(message_at(0, 4.), 0);
    }

    #[test]
    fn the_list_is_centred_on_the_message_pointed_at_and_stops_at_the_ends() {
        assert_eq!([first_line(0, 7), first_line(6, 7)], [0, 0]);
        assert_eq!([first_line(1, 20), first_line(10, 20), first_line(19, 20)], [0, 7, 13]);
        assert_eq!([stepped(0, -1, 5), stepped(4, 1, 5), stepped(2, 1, 5)], [0, 4, 3]);
    }

    #[test]
    fn the_message_read_is_the_last_that_begins_near_the_top() {
        let all = turns(5);
        let at = |drawn: &[(usize, f32)], top| read(&all, drawn, top, false, None).0;
        assert_eq!(at(&[], 3), Some(1), "in the middle of a long reply");
        assert_eq!(at(&[(4, 300.)], 3), Some(1), "the next one is further down");
        assert_eq!(at(&[(4, 60.)], 3), Some(2), "the next one has come up");
        assert_eq!(read(&all, &[(6, 40.), (8, 300.)], 6, true, None).0, Some(4), "at the end it is the last");
        assert_eq!(read(&[], &[], 0, true, None), (None, false));
        let rows = [agent("a"), user("u", "Hello")];
        assert_eq!(read(&prompts(&rows, &Strings::new(Locale::En)), &[], 0, false, None).0, Some(0), "above the first one held");
    }

    #[test]
    fn a_jump_holds_until_the_view_moves_on() {
        let all = turns(5);
        let landing = all[3].landing();
        assert_eq!(read(&all, &[(6, landing)], 6, false, Some(3)), (Some(3), true));
        assert_eq!(read(&all, &[(6, landing - 40.)], 6, false, Some(3)), (Some(3), false), "read by its place from now on");
        // The last messages cannot come to the top: the conversation ends first.
        assert_eq!(read(&all, &[(6, 200.), (8, 400.)], 5, true, Some(3)), (Some(3), true));
        assert_eq!(read(&all, &[(8, 400.)], 7, true, Some(3)), (Some(4), false), "it has left the view");
    }

    #[test]
    fn a_jump_holds_while_the_reply_grows_until_the_person_scrolls() {
        let at = |item_ix, offset| ListOffset { item_ix, offset_in_item: px(offset) };
        let place = turns(5)[4].place();
        assert_eq!(place, at(8, 0.));
        // The reply is still short: the conversation ends before the message is at the top.
        let short = at(5, 120.);
        assert_eq!(hold(place, short, short), Hold::PutBack);
        assert_eq!(hold(place, place, place), Hold::There);
        for (rested, now) in [(short, at(5, 80.)), (short, at(10, 0.)), (place, at(8, 90.))] {
            assert_eq!(hold(place, rested, now), Hold::Over, "{now:?}");
        }
    }

    #[test]
    fn a_message_is_sent_when_the_last_one_is_new() {
        let (all, less) = (turns(3), turns(2));
        assert!(sent(&less, &all) && sent(&[], &all));
        assert!(!sent(&all, &all) && !sent(&all, &less), "one was taken back");
        assert!(!sent(&all, &all[1..]) && !sent(&all, &[]), "the first is no longer held");
    }

    #[test]
    fn the_keys_belong_to_the_conversation_and_its_message_field() {
        let stack = |names: &[&str]| names.iter().map(|name| KeyContext::parse(name).unwrap()).collect::<Vec<_>>();
        let (reply, name) = (stack(&["Root", KEY_CONTEXT, "TextView"]), stack(&["Root", "Dialog", "Input"]));
        assert!(has_keys(false, &reply, false));
        assert!(has_keys(false, &stack(&["Root", "Input"]), true), "the message field");
        assert!(!has_keys(false, &stack(&["Root", "Popover", "Input"]), false), "the search in the list of models");
        assert!(!has_keys(false, &stack(&["Root"]), false), "nothing has the focus");
        assert!(!has_keys(true, &name, false) && !has_keys(true, &name, true) && !has_keys(true, &reply, false), "a dialog is open");
    }

    #[test]
    fn a_message_lands_under_the_top_as_far_as_the_room_above_it_reaches() {
        let rows = [user("u1", "First"), user("u2", "Second"), agent("a"), user("u3", "While it worked")];
        let landings: Vec<_> = prompts(&rows, &Strings::new(Locale::En)).iter().map(|prompt| (prompt.room, prompt.landing())).collect();
        assert_eq!(landings, [(24., 20.), (20., 20.), (8., 8.)]);
    }

    #[test]
    fn a_notch_of_the_wheel_is_a_message_and_the_steps_of_a_touchpad_add_up_to_one() {
        let start = Instant::now();
        let mut wheel = Wheel::default();
        let mut pixels = |y: f32, ms| wheel.turned(ScrollDelta::Pixels(point(px(0.), px(y))), start + Duration::from_millis(ms));
        assert_eq!([pixels(-20., 0), pixels(-20., 10), pixels(-20., 20)], [0, 0, 1]);
        assert_eq!([pixels(-40., 30), pixels(-40., 500)], [0, 0], "a pause starts over");
        assert_eq!([pixels(40., 510), pixels(10., 520)], [0, -1], "so does a turn");
        assert_eq!([pixels(-120., 530), pixels(0., 540)], [1, 0]);
        let mut wheel = Wheel::default();
        let mut lines = |y: f32, ms| wheel.turned(ScrollDelta::Lines(point(0., y)), start + Duration::from_millis(ms));
        assert_eq!([lines(-3., 0), lines(3., 1), lines(-0.5, 2)], [1, -1, 0]);
    }

    #[test]
    fn the_keys_are_alt_and_an_arrow() {
        let mac = cfg!(target_os = "macos");
        let of = |keys: &'static str| step_of(&Keystroke::parse(keys).unwrap());
        assert_eq!((of("alt-up"), of("alt-down")), if mac { (None, None) } else { (Some(-1), Some(1)) });
        assert_eq!((of("cmd-alt-up"), of("cmd-alt-down")), if mac { (Some(-1), Some(1)) } else { (None, None) });
        assert_eq!([of("up"), of("ctrl-alt-up"), of("alt-shift-up"), of("alt-left")], [None; 4]);
    }

    #[test]
    fn its_words_are_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        for text in [SETTING.0, SETTING.1, "My messages", "Jump to message: {{text}}"] {
            assert_ne!(ko.t(text), text);
        }
    }
}
