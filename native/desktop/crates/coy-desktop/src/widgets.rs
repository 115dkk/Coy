//! The small pieces the Settings page, the first-run wizard and the import screen share (17-settings.css,
//! 21-onboarding.css): action buttons, status pills, setting groups and rows, text fields and notices.

use gpui_kit::accesskit::Toggled;
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::fonts;
use crate::provider_model::{Notice, Status, Tone};
use crate::rewind::Told;
use crate::strings::{I18n, t};
use crate::theme::AppTheme;

mod facts;

pub use facts::{BETWEEN, Fact, fact, facts, facts_at_end, facts_in_lines};

/// How an action button reads (`.settings-action`, `.primary`, `.danger`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// The quiet plate (`--mx-action-bg`).
    Plain,
    /// The accent fill: the one action a screen leads with.
    Primary,
    /// Rests neutral and turns red on intent; the confirmation states the danger.
    Danger,
}

/// A settings action button: 28px tall, 11px inset, the medium radius. Disabled buttons fade and take no clicks.
pub fn action(id: impl Into<ElementId>, label: impl Into<SharedString>, look: Look, enabled: bool, app: &AppTheme) -> Stateful<Div> {
    let label = label.into();
    div()
        .id(id)
        .h(px(28.))
        .flex_none()
        .px(px(11.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(app.radius_md)
        .text_size(app.font_ui)
        .whitespace_nowrap()
        .map(|button| match look {
            Look::Primary => button.bg(app.accent_bg).text_color(app.accent_fg).when(enabled, |b| b.hover(|style| style.bg(app.accent_bg_hover))),
            Look::Plain => button.bg(app.hover).text_color(app.text).when(enabled, |b| b.hover(|style| style.bg(app.pressed))),
            Look::Danger => button.bg(app.hover).text_color(app.text).when(enabled, |b| b.hover(|style| style.bg(app.pressed).text_color(app.danger))),
        })
        .map(|button| if enabled { button.cursor_pointer() } else { button.opacity(0.6) })
        .child(label)
}

/// An [`action`] that Tab reaches and Enter presses.
pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, look: Look, enabled: bool, app: &AppTheme) -> Stateful<Div> {
    let ring = app.border_strong;
    action(id, label, look, enabled, app)
        .border_1()
        .border_color(transparent_black())
        .when(enabled, |button| button.tab_index(0).focus_visible(move |style| style.border_color(ring)))
}

/// A status pill (`.settings-status`): a neutral plate whose dot alone is green when healthy; warning and danger
/// keep their tint because they ask for action.
pub fn pill(label: impl Into<SharedString>, tone: Tone, app: &AppTheme) -> Div {
    let (ink, wash, dot) = match tone {
        Tone::Positive => (app.text_muted, app.hover, app.success),
        Tone::Warning => (app.warning, app.warning_wash, app.warning),
        Tone::Danger => (app.danger, app.danger_wash, app.danger),
        Tone::Neutral => (app.text_muted, app.hover, app.text_muted),
    };
    h_flex()
        .h(px(18.))
        .flex_none()
        .gap(px(5.))
        .px(px(6.))
        .rounded_full()
        .bg(wash)
        .text_color(ink)
        .text_size(app.font_meta)
        .whitespace_nowrap()
        .child(div().size(px(5.)).rounded_full().bg(dot))
        .child(label.into())
}

/// A status pill for a [`Status`], its label translated.
pub fn status_pill(status: &Status, app: &AppTheme, cx: &App) -> Div {
    pill(t(cx, &status.label), status.tone, app)
}

/// The heading of a settings group.
pub fn heading(title: impl Into<SharedString>, app: &AppTheme) -> Div {
    div().text_size(app.font_body).line_height(app.line_ui).font_weight(fonts::TITLE).text_color(app.text).child(title.into())
}

/// A settings group (`.settings-group`): its heading and the card its rows sit on.
pub fn group(title: impl Into<SharedString>, header_action: Option<AnyElement>, rows: Vec<AnyElement>, app: &AppTheme) -> Div {
    group_under(h_flex().w_full().justify_between().child(heading(title, app)).children(header_action), rows, app)
}

/// A settings group whose heading is more than its title.
pub fn group_under(heading: Div, rows: Vec<AnyElement>, app: &AppTheme) -> Div {
    v_flex().w_full().gap(px(16.)).child(heading).child(card(rows, app))
}

/// The plate rows sit on (`.settings-group-body`).
pub fn card(rows: Vec<AnyElement>, app: &AppTheme) -> Div {
    v_flex().w_full().px(px(20.)).rounded(app.radius_lg).bg(app.bg_layer_1).border_1().border_color(app.border_muted).children(rows)
}

/// The card over the message field in which the person is asked something.
pub fn asking_card(app: &AppTheme) -> Div {
    let shadow = |y: f32, blur: f32, dark: f32| BoxShadow {
        color: hsla(0., 0., 0., dark),
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(0.),
        inset: false,
    };
    v_flex()
        .w_full()
        .p(px(16.))
        .gap(px(12.))
        .rounded(app.radius_xl)
        .border_1()
        .border_color(app.border_muted)
        .bg(app.popup_bg)
        .shadow(vec![shadow(12., 28., 0.28), shadow(2., 6., 0.16)])
        .text_size(app.font_ui)
        .line_height(app.line_ui)
        .text_color(app.text)
}

/// A row (`.settings-resource`): the title with its pills and meta line on the left, the actions on the right; a
/// hairline under every row but the last.
pub fn row(title: impl Into<SharedString>, pills: Vec<AnyElement>, meta: Option<SharedString>, actions: Vec<AnyElement>, last: bool, app: &AppTheme) -> Div {
    row_with(title, pills, meta.map(fact), actions, last, app)
}

/// A [`row`] whose meta line has several facts.
pub fn row_with(
    title: impl Into<SharedString>,
    pills: Vec<AnyElement>,
    meta: impl IntoIterator<Item = Fact>,
    actions: Vec<AnyElement>,
    last: bool,
    app: &AppTheme,
) -> Div {
    let meta: Vec<Fact> = meta.into_iter().collect();
    h_flex()
        .w_full()
        .min_h(px(56.))
        .py(px(12.))
        .gap(px(16.))
        .when(!last, |row| row.border_b_1().border_color(app.border_muted))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    h_flex()
                        .gap(px(8.))
                        .min_w_0()
                        .child(
                            div()
                                .flex_none()
                                .text_size(app.font_ui)
                                .line_height(app.line_ui)
                                .font_weight(fonts::LABEL)
                                .text_color(app.text)
                                .child(title.into()),
                        )
                        .children(pills),
                )
                .when(!meta.is_empty(), |copy| copy.child(quiet(facts(meta), app).mt(px(6.)))),
        )
        .child(h_flex().flex_none().gap(px(8.)).justify_end().children(actions))
}

/// A setting (`.mixdog-settings__row`): its title with a line of help on the left, its control on the right. An empty help is none.
pub fn setting(title: SharedString, help: Option<SharedString>, control: impl IntoElement, last: bool, app: &AppTheme) -> AnyElement {
    h_flex()
        .w_full()
        .py(px(14.))
        .gap(px(24.))
        .justify_between()
        .when(!last, |row| row.border_b_1().border_color(app.border_muted))
        .child(
            v_flex()
                .min_w_0()
                .flex_1()
                .gap(px(4.))
                .child(div().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::LABEL).text_color(app.text).child(title))
                .children(help.filter(|help| !help.is_empty()).map(|help| muted(help, app))),
        )
        .child(div().flex_none().child(control))
        .into_any_element()
}

/// A [`setting`] whose control goes under its title where the page is too narrow for both.
pub fn wrapping_setting(title: SharedString, help: impl Into<Option<SharedString>>, control: impl IntoElement, last: bool, app: &AppTheme) -> AnyElement {
    let title = div().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::LABEL).text_color(app.text).child(title);
    h_flex()
        .w_full()
        .flex_wrap()
        .py(px(14.))
        .gap_x(px(24.))
        .gap_y(px(8.))
        .when(!last, |row| row.border_b_1().border_color(app.border_muted))
        .child(v_flex().flex_1().min_w(px(220.)).gap(px(4.)).child(title).children(help.into().filter(|help| !help.is_empty()).map(|help| muted(help, app))))
        .child(div().flex_none().max_w_full().child(control))
        .into_any_element()
}

/// Moves the page that `scroll` moves so that the element is seen in which this is drawn.
pub fn shows_itself(scroll: ScrollHandle) -> impl IntoElement + use<> {
    let look = move |place: Bounds<Pixels>, window: &mut Window, _: &mut App| {
        let (page, around, mut offset) = (scroll.bounds(), px(24.), scroll.offset());
        let (above, below) = (page.top() + around - place.top(), place.bottom() + around - page.bottom());
        if above > px(0.) {
            offset.y += above;
        } else if below > px(0.) {
            // Of something higher than the page its beginning is seen.
            offset.y -= below.min(-above);
        }
        let least = (-scroll.max_offset().y.abs()).min(px(0.));
        offset.y = offset.y.max(least).min(px(0.));
        if offset != scroll.offset() {
            scroll.set_offset(offset);
            // The page is already laid out where it was, and a refresh asked for in the middle of a frame is lost.
            window.on_next_frame(|window, _| window.refresh());
        }
    };
    canvas(look, |_, _, _, _| {}).absolute().size_full()
}

/// The box of a choice, in the look of the Kit's own: empty, with a line where it is chosen in part, or with a check.
pub fn tick(chosen: Toggled, app: &AppTheme) -> Div {
    let side = app.font_ui;
    let tick = div().size(side).flex_none().flex().items_center().justify_center().rounded(px(4.)).border_1();
    let sign = |icon: IconName| Icon::new(icon).size(side * 0.75).text_color(app.accent_fg);
    match chosen {
        Toggled::False => tick.border_color(app.text_muted),
        Toggled::Mixed => tick.border_color(app.accent_bg).bg(app.accent_bg).child(sign(IconName::Minus)),
        Toggled::True => tick.border_color(app.accent_bg).bg(app.accent_bg).child(sign(IconName::Check)),
    }
}

/// A bar as wide as its place, of which `percent` is filled.
pub fn bar(percent: f64, height: Pixels, ink: Hsla, ground: Hsla) -> Div {
    let filled = relative(percent.clamp(0., 100.) as f32 / 100.);
    div().w_full().h(height).rounded_full().overflow_hidden().bg(ground).child(div().h_full().w(filled).rounded_full().bg(ink))
}

/// A part of a form on a card: its title with a line of help, and below them what the caller adds; a hairline under every part but
/// the last.
pub fn section(title: SharedString, help: Option<SharedString>, last: bool, app: &AppTheme) -> Div {
    let title = div().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::LABEL).text_color(app.text).child(title);
    let head = v_flex().gap(px(4.)).child(title).children(help.map(|help| muted(help, app)));
    v_flex().w_full().py(px(14.)).gap(px(8.)).when(!last, |section| section.border_b_1().border_color(app.border_muted)).child(head)
}

/// A field of several lines on the page's plate; a click beside the text goes to it too.
pub fn text_plate(id: &'static str, state: &Entity<TextareaState>, app: &AppTheme) -> Stateful<Div> {
    text_plate_or_text(id, state, false, app)
}

/// The same, or while `readonly` a text that can be read and copied and not changed.
pub fn text_plate_or_text(id: &'static str, state: &Entity<TextareaState>, readonly: bool, app: &AppTheme) -> Stateful<Div> {
    let field = Textarea::new(state).readonly(readonly).appearance(false).bordered(false).text_size(app.font_ui).line_height(app.line_ui);
    let state = state.clone();
    div()
        .id(id)
        .w_full()
        .px(px(10.))
        .py(px(6.))
        .rounded(app.radius_md)
        .bg(app.bg_base)
        .border_1()
        .border_color(app.border)
        .cursor_text()
        .on_click(move |_, window, cx| state.update(cx, |state, cx| state.focus(window, cx)))
        .child(field)
}

/// What is `height` high at the interface's usual size, as high as larger text needs it.
pub fn grown(height: f32, app: &AppTheme) -> Pixels {
    px(height - 20.) + app.line_ui.max(px(20.))
}

/// The text of a field in the interface's size, on a line of its own height. The Kit's line is 20 pixels high whatever the text, and
/// larger text slips down in it.
pub fn typed_line(input: Input, height: f32, app: &AppTheme) -> Input {
    input.h(grown(height, app)).text_size(app.font_ui).line_height(app.line_ui)
}

/// A text field on the page's plate (`.settings-form-controls input`).
pub fn field(state: &Entity<InputState>, app: &AppTheme) -> Div {
    field_or_text(state, false, app)
}

/// The same, or while `readonly` a line that can be read and copied and not changed.
pub fn field_or_text(state: &Entity<InputState>, readonly: bool, app: &AppTheme) -> Div {
    div().w_full().h(grown(32., app)).rounded(app.radius_md).bg(app.bg_base).border_1().border_color(app.border).child(typed_line(
        Input::new(state).readonly(readonly).appearance(false).bordered(false),
        30.,
        app,
    ))
}

/// The title of a part that is folded away until somebody wants it. Tab reaches it, and Enter folds it out.
pub fn fold(id: impl Into<ElementId>, title: SharedString, open: bool, app: &AppTheme) -> Stateful<Div> {
    let ring = app.border_strong;
    h_flex()
        .id(id)
        .px(px(4.))
        .ml(px(-5.))
        .gap(px(6.))
        .min_h(px(24.))
        .rounded(app.radius_md)
        .border_1()
        .border_color(transparent_black())
        .tab_index(0)
        .focus_visible(move |style| style.border_color(ring))
        .cursor_pointer()
        .text_size(app.font_body)
        .line_height(app.line_ui)
        .font_weight(fonts::TITLE)
        .text_color(app.text)
        .child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).size(px(14.)).text_color(app.icon_muted))
        .child(title)
}

/// A muted line of help or a placeholder for an empty list (`ListEmpty`).
pub fn muted(text: impl Into<SharedString>, app: &AppTheme) -> Div {
    quiet(div(), app).child(text.into())
}

/// A line of several facts in the look of a [`muted`] one.
pub fn quiet(line: Div, app: &AppTheme) -> Div {
    line.text_size(app.font_meta).line_height(app.line_meta).text_color(app.text_muted)
}

/// An error line (`.settings-error`, `ErrorNotice`): the summary, then the raw detail in muted type.
pub fn error_notice(summary: impl Into<SharedString>, detail: Option<SharedString>, app: &AppTheme) -> Div {
    v_flex()
        .w_full()
        .gap(px(2.))
        .px(px(10.))
        .py(px(8.))
        .rounded(app.radius_md)
        .bg(app.danger_wash)
        .text_size(app.font_meta)
        .line_height(app.line_meta)
        .child(div().text_color(app.danger).child(summary.into()))
        .when_some(detail, |notice, detail| notice.child(div().text_color(app.text_muted).child(detail)))
}

/// The plate of what a person should know before they go on.
pub fn warning_plate(app: &AppTheme) -> Div {
    div().w_full().px(px(10.)).py(px(8.)).rounded(app.radius_md).bg(app.warning_wash)
}

pub fn warning_notice(text: impl Into<SharedString>, app: &AppTheme) -> Div {
    warning_plate(app).child(muted(text, app).text_color(app.warning))
}

/// What did not happen, and below it the files or the work that it is about. Buttons stand at its right, on the first line.
pub fn told(told: &Told, app: &AppTheme) -> Div {
    let about = told.about.iter().map(|it| {
        let tag = it.tag.clone().map(|tag| div().flex_none().text_color(app.text_muted).child(tag));
        // A path that is too long gives way, and its reason does not.
        h_flex().w_full().gap(px(8.)).child(div().min_w_0().truncate().text_color(app.text_soft).child(it.name.clone())).children(tag)
    });
    // In a narrow window it goes on in a second line: it does not go under the buttons.
    let line = div().min_w_0().text_color(app.text).child(told.line.clone());
    let why = told.why.clone().map(|why| div().pb(px(if told.about.is_empty() { 4. } else { 2. })).text_color(app.text_muted).child(why));
    h_flex()
        .w_full()
        .items_start()
        .gap(px(8.))
        .text_size(app.font_meta)
        .line_height(app.line_meta)
        .child(div().h(px(24.)).flex().items_center().flex_none().child(Icon::new(IconName::TriangleAlert).size(px(14.)).text_color(app.warning)))
        .child(v_flex().flex_1().min_w_0().child(div().min_h(px(24.)).flex().items_center().child(line)).children(why).children(
            (!told.about.is_empty()).then(|| v_flex().id("about").w_full().max_h(px(120.)).overflow_y_scroll().gap(px(2.)).pb(px(4.)).children(about)),
        ))
}

/// How much something matters that a page says over everything else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    /// It is told, and that is all.
    Quiet,
    Warning,
    /// Somebody could get in who should not.
    Grave,
}

/// What a page says over everything else: a sentence behind its sign, and below it what can be done.
pub fn notice(id: impl Into<ElementId>, weight: Weight, text: SharedString, below: impl IntoIterator<Item = AnyElement>, app: &AppTheme) -> Stateful<Div> {
    let (wash, icon, ink) = match weight {
        Weight::Quiet => (app.hover, IconName::Info, app.icon_muted),
        Weight::Warning => (app.warning_wash, IconName::TriangleAlert, app.warning),
        Weight::Grave => (app.danger_wash, IconName::TriangleAlert, app.danger),
    };
    let icon = div().h(app.line_ui).flex().items_center().flex_none().child(Icon::new(icon).size(px(16.)).text_color(ink));
    let words = div().text_size(app.font_ui).line_height(app.line_ui).text_color(app.text).child(text);
    let plate = h_flex().id(id).w_full().items_start().gap(px(10.)).px(px(14.)).py(px(12.)).rounded(app.radius_lg).bg(wash);
    plate.child(icon).child(v_flex().flex_1().min_w_0().gap(px(10.)).child(words).children(below))
}

/// Words that lead somewhere. Tab reaches them, and Enter goes there.
pub fn text_link(id: impl Into<ElementId>, words: SharedString, app: &AppTheme) -> Stateful<Div> {
    let link = div().id(id).flex_none().text_size(app.font_meta).line_height(app.line_meta).text_color(app.accent_ink).cursor_pointer().child(words);
    link.tab_index(0).focus_visible(|link| link.underline()).hover(|link| link.underline())
}

/// The same to a page on the web.
pub fn link(id: impl Into<ElementId>, words: SharedString, page: String, app: &AppTheme) -> Stateful<Div> {
    text_link(id, words, app).on_click(move |_, _, cx| cx.open_url(&page))
}

/// A success line (`.settings-success`).
pub fn success_notice(text: impl Into<SharedString>, app: &AppTheme) -> Div {
    div().w_full().px(px(10.)).py(px(8.)).rounded(app.radius_md).bg(app.success_bg).text_size(app.font_meta).text_color(app.success).child(text.into())
}

/// A [`Notice`] in the interface language: its summary and, apart, the raw text behind it.
pub fn notice_text(notice: &Notice, cx: &App) -> (SharedString, Option<SharedString>) {
    match notice {
        Notice::Worded { key, args, detail } => {
            let strings = cx.global::<I18n>().0;
            let args: Vec<(&str, coy_i18n::Arg<'_>)> = args.iter().map(|(name, value)| (*name, coy_i18n::Arg::Str(value.as_str()))).collect();
            (SharedString::from(strings.t_with(key, &args)), detail.clone().map(SharedString::from))
        }
        Notice::Raw(text) => (SharedString::from(text.clone()), None),
    }
}
