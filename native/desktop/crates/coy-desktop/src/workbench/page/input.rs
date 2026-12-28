//! What a person does in a page: the pointer, keys, text from the input method and the paste.
//!
//! **Text has one way in.** A key that types something goes to the page as that key with its text, because a page listens to keys as well,
//! and then it goes no further here: else the system would hand its text over once more as if the input method had written it. What the
//! input method writes has no key and arrives at [`EntityInputHandler`]. A paste is neither.

use std::ops::Range;

use coy_frame_channel::InputEvent as Wire;
use coy_page_link::ToEngine;
use gpui_kit::*;

use super::PageDocument;
use super::link::Order;

/// The bits of the channel's `modifiers` (`coy-engine-host`, `keys.rs`), with the names of the keys that hold them.
const HELD: [(u8, &str); 4] = [(1, "control"), (2, "alt"), (4, "shift"), (8, "platform")];

/// What one record of the channel holds of a text.
const LONGEST: usize = 200;

fn held(modifiers: Modifiers) -> u8 {
    let Modifiers { control, alt, shift, platform, .. } = modifiers;
    u8::from(control) | u8::from(alt) << 1 | u8::from(shift) << 2 | u8::from(platform) << 3
}

/// The keys that put in what is on the clipboard.
fn pastes(keystroke: &Keystroke) -> bool {
    let Modifiers { control, alt, shift, platform, .. } = keystroke.modifiers;
    match keystroke.key.as_str() {
        "v" => control && !alt && !platform,
        "insert" => shift && !control && !alt && !platform,
        _ => false,
    }
}

fn down(keystroke: &Keystroke) -> Wire {
    let types = !(keystroke.modifiers.control || keystroke.modifiers.platform);
    Wire::KeyDown { key: keystroke.key.clone(), text: keystroke.key_char.clone().filter(|_| types), modifiers: held(keystroke.modifiers) }
}

/// The keys that went down or up when `before` became `now`: the system tells of them as of no other key.
fn turned(before: Modifiers, now: Modifiers) -> Vec<Wire> {
    let (before, now) = (held(before), held(now));
    let turned = HELD.into_iter().filter(|(bit, _)| (before ^ now) & bit != 0);
    let event = |(bit, key): (u8, &str)| {
        if now & bit != 0 { Wire::KeyDown { key: key.into(), text: None, modifiers: now } } else { Wire::KeyUp { key: key.into(), modifiers: now } }
    };
    turned.map(event).collect()
}

/// The text in pieces that a record holds, cut between letters.
fn pieces(mut text: &str) -> Vec<String> {
    let mut pieces = Vec::new();
    while !text.is_empty() {
        let (piece, rest) = text.split_at(text.floor_char_boundary(LONGEST));
        pieces.push(piece.to_owned());
        text = rest;
    }
    pieces
}

/// The place in bytes of one that the system counts in UTF-16.
fn byte_at(text: &str, units: usize) -> u32 {
    let mut before = 0;
    let found = text.char_indices().find(|(_, letter)| {
        let there = before >= units;
        before += letter.len_utf16();
        there
    });
    found.map_or(text.len(), |(at, _)| at) as u32
}

/// The number that a page knows a button by.
fn button(button: MouseButton) -> Option<u8> {
    match button {
        MouseButton::Left => Some(0),
        MouseButton::Middle => Some(1),
        MouseButton::Right => Some(2),
        MouseButton::Navigate(_) => None,
    }
}

/// The pointer's shape by the name that CSS has for it. There is no shape for a pointer that is to be hidden.
pub(super) fn cursor(kind: &str) -> CursorStyle {
    use CursorStyle::*;
    match kind {
        "pointer" => PointingHand,
        "text" => IBeam,
        "vertical-text" => IBeamCursorForVerticalLayout,
        "crosshair" | "cell" => Crosshair,
        "grab" | "move" | "all-scroll" => OpenHand,
        "grabbing" => ClosedHand,
        "not-allowed" | "no-drop" => OperationNotAllowed,
        "alias" => DragLink,
        "copy" => DragCopy,
        "context-menu" => ContextualMenu,
        "e-resize" => ResizeRight,
        "w-resize" => ResizeLeft,
        "ew-resize" => ResizeLeftRight,
        "n-resize" => ResizeUp,
        "s-resize" => ResizeDown,
        "ns-resize" => ResizeUpDown,
        "ne-resize" | "sw-resize" | "nesw-resize" => ResizeUpLeftDownRight,
        "nw-resize" | "se-resize" | "nwse-resize" => ResizeUpRightDownLeft,
        "col-resize" => ResizeColumn,
        "row-resize" => ResizeRow,
        _ => Arrow,
    }
}

impl PageDocument {
    pub(super) fn put(&self, event: Wire) {
        if let Some(link) = &self.link {
            link.pipe.order(Order::Put(event));
        }
    }

    // Keys.

    pub(super) fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(window) {
            return;
        }
        if !self.is_there() {
            // There is one thing to do, and it is on the button.
            if event.keystroke.key == "enter" && !event.keystroke.modifiers.modified() && self.can_try_again() {
                cx.stop_propagation();
                self.load(window, cx);
            }
            return;
        }
        // The page hears of no key while a list is open over it.
        if self.list.is_some() && !event.prefer_character_input {
            cx.stop_propagation();
            self.eaten = Some(event.keystroke.key.clone());
            return self.list_key(event, cx);
        }
        // The system makes a letter of it, which comes as text.
        if event.prefer_character_input {
            return;
        }
        cx.stop_propagation();
        if !event.is_held {
            self.hand.acts();
        }
        if pastes(&event.keystroke) { self.paste_in(cx.read_from_clipboard()) } else { self.put(down(&event.keystroke)) }
    }

    pub(super) fn key_up(&mut self, event: &KeyUpEvent, window: &mut Window, _: &mut Context<Self>) {
        if self.eaten.take_if(|eaten| *eaten == event.keystroke.key).is_some() || self.list.is_some() {
            return;
        }
        if self.focus.is_focused(window) && self.is_there() && !pastes(&event.keystroke) {
            self.put(Wire::KeyUp { key: event.keystroke.key.clone(), modifiers: held(event.keystroke.modifiers) });
        }
    }

    pub(super) fn modifiers_changed(&mut self, now: Modifiers, window: &mut Window) {
        let before = std::mem::replace(&mut self.modifiers, now);
        if self.focus.is_focused(window) && self.is_there() {
            turned(before, now).into_iter().for_each(|event| self.put(event));
        }
    }

    pub(super) fn paste_in(&self, item: Option<ClipboardItem>) {
        let text = item.and_then(|item| item.text()).filter(|text| !text.is_empty());
        if let (Some(text), Some(link)) = (text, &self.link) {
            link.pipe.say(ToEngine::Paste { text });
        }
    }

    // The pointer.

    /// Hears the pointer for as long as this frame is shown.
    pub(super) fn hear_the_pointer(&self, hitbox: &Hitbox, window: &mut Window, cx: &mut Context<Self>) {
        let (this, over) = (cx.weak_entity(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase.bubble() && over.is_hovered(window) {
                let _ = this.update(cx, |this, cx| this.pressed(event, window, cx));
            }
        });
        let (this, over) = (cx.weak_entity(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase.bubble() {
                let hovered = over.is_hovered(window);
                let _ = this.update(cx, |this, _| this.moved(event, hovered));
            }
        });
        let this = cx.weak_entity();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase.bubble() {
                let _ = this.update(cx, |this, _| this.released(event));
            }
        });
        let (this, over) = (cx.weak_entity(), hitbox.clone());
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if phase.bubble() && over.should_handle_scroll(window) {
                let _ = this.update(cx, |this, cx| this.scrolled(event, window, cx));
            }
        });
    }

    pub(super) fn scrolled(&mut self, event: &ScrollEvent, window: &Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if event.modifiers.control {
            return self.wheel_zooms(event.delta, cx);
        }
        let ((x, y), delta) = (self.on_page(event.position), event.delta.pixel_delta(window.line_height()));
        self.put(Wire::Scroll { x, y, dx: delta.x.into(), dy: delta.y.into() });
    }

    /// A place in the window as the page counts: from its corner on, in the window's own pixels, whatever the scale of the screen.
    fn on_page(&self, at: Point<Pixels>) -> (f32, f32) {
        let from = at - self.origin;
        (from.x.into(), from.y.into())
    }

    pub(super) fn pressed(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        // The page hears of it before the press. After it the engine would take back the list that the press has opened. A window that was
        // pressed has the keys a moment later at the most.
        self.has_the_keys(true, window, cx);
        if let MouseButton::Navigate(way) = event.button {
            return self.travel(way == NavigationDirection::Back, window, cx);
        }
        let Some(button) = button(event.button) else { return };
        self.hand.acts();
        self.held |= 1 << button;
        let (x, y) = self.on_page(event.position);
        self.put(Wire::PointerDown { x, y, button, clicks: event.click_count.min(255) as u8 });
    }

    fn moved(&mut self, event: &MouseMoveEvent, hovered: bool) {
        // It was let go of outside of the window, where nobody heard it.
        if self.held != 0 && event.pressed_button.is_none() {
            let ((x, y), held) = (self.on_page(event.position), std::mem::take(&mut self.held));
            (0..3).filter(|button| held & 1 << button != 0).for_each(|button| self.put(Wire::PointerUp { x, y, button }));
        }
        let was_over = std::mem::replace(&mut self.hovered, hovered);
        if hovered || self.held != 0 {
            let (x, y) = self.on_page(event.position);
            self.put(Wire::PointerMove { x, y });
        } else if was_over {
            // Nothing lies there, so nothing stays lit as if the pointer were on it.
            self.put(Wire::PointerMove { x: -1., y: -1. });
        }
    }

    fn released(&mut self, event: &MouseUpEvent) {
        let Some(button) = button(event.button).filter(|button| self.held & 1 << button != 0) else { return };
        self.held &= !(1 << button);
        // A link is followed when the button comes up, however long it was held.
        self.hand.goes_on();
        let (x, y) = self.on_page(event.position);
        self.put(Wire::PointerUp { x, y, button });
    }

    /// The page has lost the keys, or the window has. What was being composed stays as it stands: the person has written it.
    pub(super) fn let_go(&mut self) {
        turned(std::mem::take(&mut self.modifiers), Modifiers::none()).into_iter().for_each(|event| self.put(event));
        self.left = self.composing.take();
        if let Some(text) = &self.left {
            self.commit(text);
        }
    }

    fn commit(&self, text: &str) {
        pieces(text).into_iter().for_each(|text| self.put(Wire::ImeCommit { text }));
    }
}

/// The input method sees a field that has what it is composing and nothing else.
impl EntityInputHandler for PageDocument {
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
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.composing.take() {
            if self.list.is_some() { self.type_in_list(&text, false, cx) } else { self.commit(&text) }
        }
    }

    fn paste(&mut self, item: ClipboardItem, _: &mut Window, _: &mut Context<Self>) {
        if self.list.is_none() {
            self.paste_in(Some(item));
        }
    }

    fn replace_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        let composed = self.composing.take().is_some();
        if self.list.is_some() {
            return self.type_in_list(text, false, cx);
        }
        if text.is_empty() && composed {
            return self.put(Wire::ImeDismissed);
        }
        // Some systems end a composition themselves when the window goes, and that is later than the page was told.
        if !self.has_keys && self.left.take().is_some_and(|left| left == text) {
            return;
        }
        self.hand.acts();
        self.commit(text);
    }

    fn replace_and_mark_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, at: Option<Range<usize>>, _: &mut Window, cx: &mut Context<Self>) {
        let composing = (!text.is_empty()).then(|| text.to_owned());
        if self.list.is_some() {
            self.composing = composing;
            return self.type_in_list(text, true, cx);
        }
        match (self.composing.is_some(), &composing) {
            // What was composed is written, and the input method clears what it showed of it.
            (false, None) => return,
            (true, None) => self.put(Wire::ImeDismissed),
            (_, Some(_)) => {
                let selection = at.map(|at| (byte_at(text, at.start), byte_at(text, at.end)));
                self.put(Wire::ImeUpdate { text: text.to_owned(), selection });
            }
        }
        self.composing = composing;
    }

    fn bounds_for_range(&mut self, _: Range<usize>, bounds: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let caret = self.list_field().or(self.caret);
        Some(caret.map_or(Bounds::new(bounds.origin, size(px(0.), px(18.))), |caret| Bounds::new(self.origin + caret.origin, caret.size)))
    }

    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        None
    }

    /// Where the page takes no text, a key is a key also while the input method writes Korean, as in a game. In a list an option is found by what
    /// is typed.
    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        self.caret.is_some() || self.composing.is_some() || self.list.is_some()
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    fn press(keys: &'static str) -> Keystroke {
        Keystroke::parse(keys).unwrap()
    }

    #[test]
    fn a_key_that_types_goes_with_its_text_and_a_shortcut_without() {
        let key = |key: &str, text: Option<&str>, modifiers| Wire::KeyDown { key: key.into(), text: text.map(str::to_owned), modifiers };
        assert_eq!(down(&press("shift-a->A")), key("a", Some("A"), 4));
        assert_eq!(down(&press("ctrl-a->a")), key("a", None, 1));
        assert_eq!(down(&press("alt-left")), key("left", None, 2));
        assert_eq!(down(&press("enter")), key("enter", None, 0));
    }

    #[test]
    fn the_keys_that_paste_are_no_keys_for_the_page() {
        assert!(["ctrl-v", "ctrl-shift-v", "shift-insert"].map(press).iter().all(pastes));
        assert!(!["v", "alt-v", "ctrl-c", "insert", "ctrl-insert"].map(press).iter().any(pastes));
    }

    #[test]
    fn a_page_hears_of_shift_and_its_like() {
        let (shift, both) = (Modifiers::shift(), Modifiers { control: true, shift: true, ..Modifiers::none() });
        assert_eq!(turned(Modifiers::none(), shift), [Wire::KeyDown { key: "shift".into(), text: None, modifiers: 4 }]);
        assert_eq!(turned(both, shift), [Wire::KeyUp { key: "control".into(), modifiers: 4 }]);
        assert_eq!(turned(shift, shift), []);
    }

    #[test]
    fn a_long_text_gets_there_whole() {
        let text = "가나다".repeat(60);
        let pieces = pieces(&text);
        assert!(pieces.iter().all(|piece| piece.len() <= LONGEST) && pieces.len() == 3);
        assert_eq!(pieces.concat(), text);
    }

    #[test]
    fn a_place_in_a_text_is_counted_in_bytes() {
        assert_eq!([0, 1, 2, 3, 9].map(|units| byte_at("가a나", units)), [0, 3, 4, 7, 7]);
        assert_eq!(byte_at("😀a", 2), 4);
    }

    #[test]
    fn a_shape_of_the_pointer_that_nobody_knows_is_the_arrow() {
        use CursorStyle::*;
        assert_eq!(["pointer", "text", "none", "later"].map(cursor), [PointingHand, IBeam, Arrow, Arrow]);
    }
}
