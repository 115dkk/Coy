//! The field that every search is typed into: the files, the sessions, a conversation, the quick opening. It says what is typed at once,
//! with a syllable that is still being composed, and hands on the keys that a list under it needs. An Enter that ends a composition
//! belongs to the input method and goes no further, as in the message field.

use gpui_kit::component::input::{Enter, Escape, Input, InputState, MoveDown, MovePageDown, MovePageUp, MoveUp};
use gpui_kit::component::{Icon, IconName, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::palette::Palette;
use crate::shell::Shell;
use crate::strings::t;
use crate::theme::AppTheme;
use crate::workbench::side::band_button;

/// How many lines a page is.
const PAGE: isize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldEvent {
    /// Its text is another now.
    Typed,
    Enter {
        secondary: bool,
        shift: bool,
    },
    Escape,
    /// An arrow, or a page: by so many lines.
    Move(isize),
}

pub struct SearchField {
    input: Entity<InputState>,
    label: SharedString,
    text: SharedString,
    /// Tells which Enter is the input method's.
    hands: Palette,
    _drawn: Subscription,
    _gone: Subscription,
}

impl EventEmitter<FieldEvent> for SearchField {}

/// Gives the message field the keys. Not while the shell is busy.
pub fn focus_message(window: &mut Window, cx: &mut App) {
    if let Some(shell) = Shell::of(window, cx) {
        shell.update(cx, |shell, cx| shell.focus_message(window, cx));
    }
}

impl SearchField {
    pub fn new(placeholder: SharedString, window: &mut Window, cx: &mut Context<Self>) -> SearchField {
        let label = placeholder.clone();
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        // The field says nothing of a syllable that is being composed but that it is drawn anew.
        let _drawn = cx.observe(&input, |this, input, cx| {
            let (text, composing) = (input.read(cx).value(), input.read(cx).is_composing());
            if this.hands.follow(text.clone(), None, composing, |_, _| None) {
                this.text = text;
                cx.emit(FieldEvent::Typed);
                cx.notify();
            }
        });
        // Another view stands where it was, and it still has the keys: no shortcut would work then until something is clicked.
        let _gone = cx.on_focus_lost(window, |this, window, cx| {
            if this.has_keys(window, cx) {
                window.defer(cx, focus_message);
            }
        });
        SearchField { input, label, text: SharedString::default(), hands: Palette::default(), _drawn, _gone }
    }

    pub fn text(&self) -> &SharedString {
        &self.text
    }

    pub fn set_text(&self, text: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
        let text = text.into().to_string();
        self.input.update(cx, |input, cx| {
            let end = text.len();
            input.set_value(text, window, cx);
            input.set_selected_range(end..end, cx);
        });
    }

    pub fn set_placeholder(&mut self, placeholder: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        if self.label != placeholder {
            self.label = placeholder.clone();
            self.input.update(cx, |input, cx| input.set_placeholder(placeholder, window, cx));
        }
    }

    /// Gives it the keys, its text selected: what is typed next takes its place.
    pub fn take_keys(&self, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |input, cx| {
            input.select_all(window, cx);
            input.focus(window, cx);
        });
    }

    /// Gives it the keys, to go on after what is typed.
    pub fn take_keys_at_end(&self, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    pub fn has_keys(&self, window: &Window, cx: &App) -> bool {
        self.input.focus_handle(cx).is_focused(window)
    }

    fn enter(&mut self, enter: &Enter, _: &mut Window, cx: &mut Context<Self>) {
        // Neither the field nor a dialog around it has anything to do with it.
        cx.stop_propagation();
        if !self.hands.ends_a_composition() {
            cx.emit(FieldEvent::Enter { secondary: enter.secondary, shift: enter.shift });
        }
    }

    fn escape(&mut self, _: &Escape, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if !self.input.read(cx).is_composing() {
            cx.emit(FieldEvent::Escape);
        }
    }

    fn move_by(&mut self, by: isize, cx: &mut Context<Self>) {
        cx.stop_propagation();
        cx.emit(FieldEvent::Move(by));
    }
}

impl Render for SearchField {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = AppTheme::global(cx).font_ui;
        div()
            .flex_1()
            .min_w_0()
            .capture_key_down(cx.listener(|this, _, _, _| this.hands.pressed()))
            .capture_action(cx.listener(Self::enter))
            .capture_action(cx.listener(Self::escape))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| this.move_by(-1, cx)))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| this.move_by(1, cx)))
            .capture_action(cx.listener(|this, _: &MovePageUp, _, cx| this.move_by(-PAGE, cx)))
            .capture_action(cx.listener(|this, _: &MovePageDown, _, cx| this.move_by(PAGE, cx)))
            .child(Input::new(&self.input).aria_label(self.label.clone()).appearance(false).bordered(false).px(px(0.)).h(px(28.)).text_size(size))
    }
}

/// The plate that a field stands on: a picture of what it is for before it, and its switches after it.
pub fn plate(field: &Entity<SearchField>, icon: Option<IconName>, after: impl IntoIterator<Item = AnyElement>, app: &AppTheme) -> Div {
    h_flex()
        .w_full()
        .h(px(32.))
        .flex_none()
        .pl(px(8.))
        .pr(px(2.))
        .gap(px(6.))
        .rounded(app.radius_md)
        .bg(app.bg_base)
        .border_1()
        .border_color(app.border)
        .children(icon.map(|icon| Icon::new(icon).size(px(14.)).flex_none().text_color(app.icon_muted)))
        .child(field.clone())
        .children(after)
}

/// The cross that empties a field, while there is something in it.
pub fn clear_button(field: &Entity<SearchField>, app: &AppTheme, cx: &App) -> Option<AnyElement> {
    let typed = !field.read(cx).text().is_empty();
    let field = field.clone();
    let button = band_button("clear-search", IconName::Close, t(cx, "Clear search"), app).size(px(24.)).on_click(move |_, window, cx| {
        field.read(cx).input.clone().update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
    });
    typed.then(|| button.into_any_element())
}

/// A button that Tab reaches and Enter presses. A click on it leaves the keys where they are: whoever types goes on typing.
pub fn reached(button: Stateful<Div>, app: &AppTheme) -> Stateful<Div> {
    let ring = app.border_strong;
    let button = button.border_1().border_color(transparent_black()).tab_index(0).focus_visible(move |style| style.border_color(ring));
    button.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
}

/// A switch beside a field, which stays pressed while it is on.
pub fn switch(id: &'static str, face: impl IntoElement, label: SharedString, on: bool, app: &AppTheme) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .aria_selected(on)
        .size(px(24.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(app.radius_sm)
        .cursor_pointer()
        .text_size(app.font_micro)
        .text_color(if on { app.text } else { app.icon_muted })
        .when(on, |switch| switch.bg(app.pressed))
        .hover(|style| style.bg(if on { app.pressed } else { app.hover }).text_color(app.text))
        .child(face)
        .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(label.clone()).build(window, cx))
}
