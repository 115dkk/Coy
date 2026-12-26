//! The views of the side panel, where the sessions list is: which there are, what each can be asked, and the pieces that they are drawn
//! of. The sessions are the shell's own; the others are made once for each folder and kept, so that a view comes back as it was left
//! and never sees its folder change.

use std::rc::Rc;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::*;

use crate::connection::Core;
use crate::fonts::{self, CodeText};
use crate::strings::t;
use crate::theme::AppTheme;

/// What the side panel can show, in the order of the rail.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Sessions,
    Files,
    Search,
    Changes,
    /// The pull requests, where the folder is a repository.
    Pulls,
}

/// A view of the side panel, for one folder.
///
/// It is made when it is first shown for that folder. While [`SideView::shown`] says that it is not on the screen it ends its watches and
/// timers. It takes the focus with its own handle ([`Focusable`]) when a shortcut asks for it.
pub trait SideView: Render + Focusable + Sized {
    fn shown(&mut self, _shown: bool, _window: &mut Window, _cx: &mut Context<Self>) {}

    /// The connection to the core, `None` while there is none. It is given one when it is made, too.
    fn set_core(&mut self, _core: Option<Core>, _window: &mut Window, _cx: &mut Context<Self>) {}
}

#[derive(Clone)]
pub struct AnySideView(Rc<dyn Handle>);

impl AnySideView {
    pub fn new<V: SideView>(view: Entity<V>) -> AnySideView {
        AnySideView(Rc::new(view))
    }
}

impl std::ops::Deref for AnySideView {
    type Target = dyn Handle;
    fn deref(&self) -> &(dyn Handle + 'static) {
        self.0.as_ref()
    }
}

/// [`SideView`] behind an entity.
pub trait Handle {
    fn view(&self) -> AnyView;
    fn focus_handle(&self, cx: &App) -> FocusHandle;
    fn shown(&self, shown: bool, window: &mut Window, cx: &mut App);
    fn set_core(&self, core: Option<Core>, window: &mut Window, cx: &mut App);
}

impl<V: SideView> Handle for Entity<V> {
    fn view(&self) -> AnyView {
        self.clone().into()
    }
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.read(cx).focus_handle(cx)
    }
    fn shown(&self, shown: bool, window: &mut Window, cx: &mut App) {
        self.update(cx, |view, cx| view.shown(shown, window, cx))
    }
    fn set_core(&self, core: Option<Core>, window: &mut Window, cx: &mut App) {
        self.update(cx, |view, cx| view.set_core(core, window, cx))
    }
}

/// How tall a line of a list is: a file, a result, a change.
pub const LINE: f32 = 26.0;

/// The height of the band at the top of the side panel, of the tab strips and of a document's own head.
pub const BAND: f32 = 44.0;

/// The band at the top of a side view: its title, and its buttons ([`band_button`]) at the right.
pub fn band(title: SharedString, buttons: impl IntoIterator<Item = AnyElement>, app: &AppTheme) -> Div {
    band_of(div().truncate().child(title), buttons, app)
}

/// A [`band`] whose title is more than its words.
pub fn band_of(title: Div, buttons: impl IntoIterator<Item = AnyElement>, app: &AppTheme) -> Div {
    h_flex()
        .h(px(BAND))
        .w_full()
        .flex_none()
        .pl(px(6.))
        .pr(px(4.))
        .child(title.flex_1().min_w_0().text_size(app.font_panel_title).font_weight(fonts::LABEL).text_color(app.text))
        .children(buttons)
}

/// A 28px button with a picture alone, which `label` names, for the band of a view, a document or a field. Tab reaches it.
pub fn band_button(id: impl Into<ElementId>, icon: impl Into<Icon>, label: SharedString, app: &AppTheme) -> Stateful<Div> {
    let button = picture_button(id, label, app).size(px(28.)).cursor_pointer().hover(|style| style.bg(app.hover).text_color(app.text));
    reachable(button.child(icon.into().size(px(16.))), app)
}

/// A 24px one for a row, a card or a notice. Tab passes it: in a list a row has keys and a menu for what its buttons do, and most of them
/// are only seen under the pointer. Where nothing else does it, make it [`reachable`].
pub fn small_button(id: impl Into<ElementId>, icon: impl Into<Icon>, label: SharedString, enabled: bool, app: &AppTheme) -> Stateful<Div> {
    let button = picture_button(id, label, app).size(px(24.)).child(icon.into().size(px(14.)));
    if enabled { button.cursor_pointer().hover(|style| style.bg(app.pressed).text_color(app.text)) } else { button.opacity(0.5) }
}

fn picture_button(id: impl Into<ElementId>, label: SharedString, app: &AppTheme) -> Stateful<Div> {
    let button = div().id(id).flex_none().flex().items_center().justify_center().rounded(app.radius_md).text_color(app.icon_muted);
    button.role(Role::Button).aria_label(label.clone()).tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
}

/// Makes a button one that Tab reaches, with a ring while it has the keys, and that Enter and Space press. A click on it leaves the keys
/// where they are: whoever types goes on typing.
pub fn reachable(button: Stateful<Div>, app: &AppTheme) -> Stateful<Div> {
    let ring = app.border_strong;
    let button = button.border_1().border_color(transparent_black()).tab_index(0).focus_visible(move |style| style.border_color(ring));
    button.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
}

/// Opens the menu of a line that the keys have marked, as a press on it with the right button does. `line` gives the room of the list and
/// the height at which the middle of the line stands in the window. It is asked once the line has been drawn where it is seen.
pub fn menu_by_key(window: &mut Window, line: impl FnOnce() -> Option<(Bounds<Pixels>, Pixels)> + 'static) {
    window.on_next_frame(move |window, cx| {
        let Some((list, middle)) = line() else { return };
        let position = point(list.left() + px(60.), middle);
        if list.contains(&position) {
            let press = MouseDownEvent { button: MouseButton::Right, position, modifiers: Modifiers::default(), click_count: 1, first_mouse: false };
            window.dispatch_event(PlatformInput::MouseDown(press), cx);
        }
    });
}

/// What did not work, at the place where it was asked for: one sentence, the words of whoever refused it, what can be done about it, and a
/// cross that puts it away.
pub fn trouble(
    words: SharedString,
    detail: Option<SharedString>,
    more: Option<AnyElement>,
    close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    app: &AppTheme,
    cx: &App,
) -> Div {
    let detail = detail.map(|detail| div().id("said").max_h(px(140.)).overflow_y_scroll().text_color(app.text_muted).code_font(cx).child(detail));
    let text = v_flex().flex_1().min_w_0().gap(px(4.)).child(div().py(px(3.)).child(words)).children(detail).children(more);
    let cross = reachable(small_button("put-away", IconName::Close, t(cx, "Close"), true, app), app).on_click(close);
    let plate = h_flex().w_full().flex_none().items_start().gap(px(4.)).pl(px(10.)).pr(px(4.)).py(px(4.)).rounded(app.radius_md).bg(app.danger_wash);
    plate.text_size(app.font_meta).line_height(app.line_meta).text_color(app.text).child(text).child(cross)
}

/// What a view or a document says in place of what it cannot show: one sentence, and a button below it where something can be done.
pub fn says(words: SharedString, button: Option<AnyElement>, app: &AppTheme) -> Div {
    v_flex()
        .w_full()
        .items_start()
        .gap(px(12.))
        .px(px(6.))
        .py(px(12.))
        .text_size(app.font_ui)
        .line_height(app.line_ui)
        .text_color(app.text_muted)
        .child(words)
        .children(button)
}
