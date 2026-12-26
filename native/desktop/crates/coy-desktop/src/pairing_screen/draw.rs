//! The card, drawn where the layout has put each part.

use std::rc::Rc;

use gpui_kit::component::{Icon, IconName, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::code::Code;
use super::conversation::{DIGITS, Phone, Press, Step};
use super::layout::{Layout, Measure, Part, Rect, Sizes, Style};
use super::pages::{Action, Bond, ESC, Figure, Page};
use crate::fonts::{self, Fonts};
use crate::theme::AppTheme;

fn weight(style: Style) -> FontWeight {
    match style {
        Style::Title => fonts::TITLE,
        Style::Name | Style::PhoneName | Style::Button => fonts::LABEL,
        _ => fonts::BODY,
    }
}

/// Measures texts as the card draws them.
pub fn measure<'a>(text_system: &'a WindowTextSystem, fonts: &'a Fonts, sizes: &'a Sizes) -> Box<Measure<'a>> {
    Box::new(move |text, style, width| {
        let (size, line) = sizes.of_style(style);
        let run = TextRun {
            len: text.len(),
            font: fonts.interface_font(weight(style)),
            color: Default::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shaped = text_system.shape_text(SharedString::from(text.to_owned()), px(size), &[run], width.map(px), None).unwrap_or_default();
        let lines = shaped.iter().map(|line| line.wrap_boundaries().len() + 1).sum::<usize>().max(1);
        let widest = shaped.iter().map(|line| f32::from(line.width())).fold(0., f32::max);
        (widest, lines as f32 * line)
    })
}

/// What a press does.
pub type OnPress = Rc<dyn Fn(Press, &mut Window, &mut App)>;

pub struct Card<'a> {
    pub layout: &'a Layout,
    pub sizes: &'a Sizes,
    pub page: &'a Page,
    pub step: &'a Step,
    pub code: Option<Rc<Code>>,
    /// A press the core has not answered yet: until then only the way out can be pressed.
    pub pressed: Option<Press>,
    /// The digits so far.
    pub typed: &'a str,
    pub focus: &'a dyn Fn(Press) -> FocusHandle,
    pub on_press: OnPress,
    pub scroll: &'a ScrollHandle,
}

fn at(rect: Rect) -> Div {
    div().absolute().left(px(rect.x)).top(px(rect.y)).w(px(rect.width)).h(px(rect.height))
}

impl Card<'_> {
    pub fn draw(&self, app: &AppTheme) -> AnyElement {
        let layout = self.layout;
        let round = app.radius_sheet;
        // Everything but the scrolling text stands on the window itself, so that each edge is where the layout put it.
        let plate = at(layout.card)
            .id("card")
            .role(Role::Dialog)
            .aria_label(self.page.title.clone())
            .rounded(round)
            .bg(app.popup_bg)
            .border_1()
            .border_color(app.border)
            .shadow(vec![
                BoxShadow { color: hsla(0., 0., 0., 0.36), offset: point(px(0.), px(18.)), blur_radius: px(48.), spread_radius: px(0.), inset: false },
                BoxShadow { color: hsla(0., 0., 0., 0.18), offset: point(px(0.), px(2.)), blur_radius: px(8.), spread_radius: px(0.), inset: false },
            ])
            .occlude();
        // The button for a new code, where the code itself has no room for it.
        let on_foot = if let (Figure::Code { renew: Some((_, action)) }, None) = (&self.page.figure, &layout.renew) { Some(action) } else { None };
        let foot = Rect { x: layout.footer.x + 1., width: layout.footer.width - 2., height: layout.footer.height - 1., ..layout.footer };
        let footer = at(foot).rounded_b(round - px(1.)).bg(app.bg_layer_1).border_t_1().border_color(app.border_muted);
        div()
            .absolute()
            .inset_0()
            .text_color(app.text)
            .child(plate)
            .child(footer)
            .children(layout.name.map(|rect| self.set(at(rect), Style::Name).text_color(app.text_soft).child("Coy")))
            .child(self.text(app))
            .child(self.figure(app))
            .child(self.way_out(app))
            .children(self.page.actions.iter().chain(on_foot).zip(&layout.actions).map(|(action, rect)| self.action(action, *rect, app.text, app)))
            .into_any_element()
    }

    fn set(&self, text: Div, style: Style) -> Div {
        let (size, line) = self.sizes.of_style(style);
        text.text_size(px(size)).line_height(px(line)).font_weight(weight(style))
    }

    fn text(&self, app: &AppTheme) -> AnyElement {
        let layout = self.layout;
        let parts = layout.parts.iter().filter_map(|(part, rect)| {
            let spot = at(*rect);
            Some(match part {
                Part::Title => self.set(spot, Style::Title).child(self.page.title.clone()),
                Part::Lead => self.set(spot, Style::Lead).text_color(if self.page.wrong { app.danger } else { app.text_soft }).child(self.page.lead.clone()?),
                Part::Phone => self.phone(spot, self.page.phone.as_ref()?, app),
                Part::Badge(at) => self
                    .set(spot, Style::Note)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(app.hover)
                    .text_color(app.text_soft)
                    .font_weight(fonts::LABEL)
                    .child(SharedString::from((at + 1).to_string())),
                Part::Step(at) => self.set(spot, Style::Step).child(self.page.steps.get(*at)?.clone()),
                Part::NoteIcon => spot.child(Icon::new(IconName::Info).size(px(rect.width)).text_color(app.icon_muted)),
                Part::Note => self.set(spot, Style::Note).text_color(app.text_muted).child(self.page.note.clone()?),
            })
        });
        let column = div().relative().w_full().h(px(layout.text_height)).children(parts);
        let seen = at(layout.text).id("text").child(column);
        if !layout.scrolls() {
            return seen.into_any_element();
        }
        // The text fades where it goes on.
        let more = layout.text_height - layout.text.height + f32::from(self.scroll.offset().y) > 1.;
        let depth = 32.;
        let edge = Rect { y: layout.text.bottom() - depth, height: depth, ..layout.text };
        let clear = linear_gradient(180., linear_color_stop(app.popup_bg.opacity(0.), 0.), linear_color_stop(app.popup_bg, 1.));
        let seen = seen.overflow_y_scroll().track_scroll(self.scroll);
        div().absolute().inset_0().child(seen).children(more.then(|| at(edge).bg(clear))).into_any_element()
    }

    /// The phone by its own words: a plate sets them apart from what Coy says, and a long name ends in dots.
    fn phone(&self, spot: Div, phone: &Phone, app: &AppTheme) -> Div {
        let model = if phone.model == phone.name { "" } else { phone.model.as_str() };
        let words = v_flex()
            .flex_1()
            .min_w_0()
            .child(self.set(div().w_full().truncate(), Style::PhoneName).child(SharedString::from(phone.name.clone())))
            .when(!model.is_empty(), |words| {
                words.child(self.set(div().w_full().truncate(), Style::PhoneModel).text_color(app.text_muted).child(SharedString::from(model.to_owned())))
            });
        spot.flex()
            .items_center()
            .gap(px(12.))
            .px(px(14.))
            .rounded(app.radius_lg)
            .bg(app.bg_layer_1)
            .border_1()
            .border_color(app.border_muted)
            .child(Icon::new(gpui_kit::assets::IconName::Smartphone).size(px(self.sizes.badge())).text_color(app.icon).flex_none())
            .child(words)
    }

    fn figure(&self, app: &AppTheme) -> AnyElement {
        let rect = self.layout.figure;
        let plate = at(rect).rounded(app.radius_xl).bg(app.bg_layer_1).border_1().border_color(app.border_muted);
        match (&self.page.figure, self.step) {
            (Figure::Devices(bond), _) => plate.child(devices(*bond, app)).into_any_element(),
            (Figure::Digits, _) => {
                let Some(entry) = &self.layout.entry else { return plate.into_any_element() };
                let next = self.typed.len();
                let fields = entry.fields.iter().enumerate().map(|(at_field, rect)| {
                    let edge = if at_field == next && self.pressed.is_none() { app.accent_ink } else { app.border_strong };
                    at(*rect)
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(app.radius_md)
                        .bg(app.popup_bg)
                        .border_1()
                        .border_color(edge)
                        .text_size(px(entry.size))
                        .line_height(px(rect.height - 2.))
                        .font_weight(fonts::LABEL)
                        .children(self.typed.get(at_field..=at_field).map(|digit| SharedString::from(digit.to_owned())))
                });
                let keys = entry.keys.iter().map(|(press, rect)| {
                    let (label, face) = match press {
                        Press::Digit(digit) => (SharedString::from(digit.to_string()), SharedString::from(digit.to_string()).into_any_element()),
                        _ => (self.page.erase.clone(), Icon::new(IconName::ArrowLeft).size(px(self.sizes.badge() * 0.8)).into_any_element()),
                    };
                    self.button(*press, label, *rect, false, self.pressed.is_none(), app).child(face)
                });
                let typed = SharedString::from(self.typed.to_owned());
                let fields =
                    div().id("digits").role(Role::TextInput).aria_label(self.page.title.clone()).aria_value(typed).absolute().inset_0().children(fields);
                div().absolute().inset_0().child(plate).child(fields).children(keys).into_any_element()
            }
            (Figure::Code { renew }, _) => {
                // White in both themes. On a white card it needs an edge to be seen as the same field as the others.
                let edge = if app.mode == coy_theme::Mode::Light { app.border } else { white() };
                let field = at(rect).rounded(app.radius_xl).bg(white()).border_1().border_color(edge);
                let ink = if renew.is_some() { black().opacity(0.1) } else { black() };
                let modules = self.code.clone().map(|code| canvas(|_, _, _| (), move |_, (), window, _| paint_code(&code, rect, ink, window)).size_full());
                let over = renew.as_ref().zip(self.layout.renew.as_ref()).map(|((line, action), spots)| {
                    let line = self.set(at(spots.line), Style::Note).text_center().text_color(black().opacity(0.72)).child(line.clone());
                    // A clear field under the words: on the pattern they would be hard to read.
                    let (left, right) = (spots.line.x.min(spots.button.x) - 16., spots.line.right().max(spots.button.right()) + 16.);
                    let clear = Rect { x: left, y: spots.line.y - 12., width: right - left, height: spots.button.bottom() - spots.line.y + 28. };
                    let clear = at(clear).rounded(app.radius_lg).bg(white());
                    div().absolute().inset_0().child(clear).child(line).child(self.action(action, spots.button, black(), app))
                });
                div().absolute().inset_0().child(field.children(modules)).children(over).into_any_element()
            }
        }
    }

    /// `ring` marks the focus: it has to stand out from what the button lies on.
    fn action(&self, action: &Action, rect: Rect, ring: Hsla, app: &AppTheme) -> AnyElement {
        let meanwhile = action.meanwhile.as_ref().filter(|_| self.pressed == Some(action.press));
        let label = meanwhile.unwrap_or(&action.label).clone();
        let ready = self.pressed.is_none() && (action.press != Press::Connect || self.typed.len() == DIGITS);
        self.button(action.press, label.clone(), rect, action.leads, ready, app)
            .focus_visible(move |style| style.border_color(ring))
            .child(label)
            .into_any_element()
    }

    fn way_out(&self, app: &AppTheme) -> AnyElement {
        let label = self.page.way_out.clone();
        // On the last page it is the one thing left to do.
        let leads = matches!(self.step, Step::Paired(_));
        let (size, line) = self.sizes.of_style(Style::Key);
        let ink = if leads { app.accent_fg } else { app.text_muted };
        let key = div()
            .flex_none()
            .px(px(5.))
            .text_size(px(size))
            .line_height(px(line - 2.))
            .rounded(app.radius_sm + px(1.))
            .border_1()
            .border_color(ink.opacity(0.4))
            .text_color(ink)
            .child(ESC);
        let button = self.button(Press::Leave, label.clone(), self.layout.way_out, leads, true, app).aria_keyshortcuts(ESC);
        button.gap(px(10.)).child(label).child(key).into_any_element()
    }

    fn button(&self, press: Press, label: SharedString, rect: Rect, leads: bool, enabled: bool, app: &AppTheme) -> Stateful<Div> {
        let on_press = self.on_press.clone();
        let ring = app.text;
        self.set(at(rect), Style::Button)
            .id(SharedString::from(format!("{press:?}")))
            .role(Role::Button)
            .aria_label(label)
            .track_focus(&(self.focus)(press))
            .flex()
            .items_center()
            .justify_center()
            .whitespace_nowrap()
            .rounded(app.radius_md + px(2.))
            .border_2()
            .border_color(transparent_black())
            .focus_visible(move |style| style.border_color(ring))
            .map(|button| {
                let (plate, hover, ink) =
                    if leads { (app.accent_bg, app.accent_bg_hover, app.accent_fg) } else { (app.approval_button, app.approval_button_hover, app.text) };
                button.bg(plate).text_color(ink).when(enabled, |button| button.hover(move |style| style.bg(hover)).cursor_pointer())
            })
            .when(!enabled, |button| button.opacity(0.6))
            .when(enabled, |button| button.on_click(move |_, window, cx| on_press(press, window, cx)))
    }
}

/// `field` in logical pixels of the window, whose corner is the monitor's.
fn paint_code(code: &Code, field: Rect, ink: Hsla, window: &mut Window) {
    let scale = window.scale_factor();
    let device = |value: f32| (value * scale).round() as i32;
    let place = code.place(device(field.x), device(field.y), device(field.width.min(field.height)) as u32);
    let logical = |value: i32| px(value as f32 / scale);
    for run in code.runs() {
        let module = place.module as i32;
        let origin = point(logical(place.left + run.columns.start as i32 * module), logical(place.top + run.row as i32 * module));
        window.paint_quad(fill(Bounds::new(origin, size(logical(run.columns.len() as i32 * module), logical(module))), ink));
    }
}

/// The computer and the phone, from plain shapes: they are as sharp as the text at every scale.
fn devices(bond: Bond, app: &AppTheme) -> impl IntoElement {
    let (ink, plate, quiet) = (app.text_muted, app.popup_bg, app.border_strong);
    let made = app.success;
    let accent = app.accent_ink;
    canvas(
        |_, _, _| (),
        move |field, (), window, _| {
            let unit = f32::from(field.size.width) / 320.;
            let mut shape = |x: f32, y: f32, width: f32, height: f32, round: f32, fill: Hsla, border: f32, ink: Hsla| {
                let origin = point(field.left() + px(x * unit), field.top() + px(y * unit));
                let bounds = Bounds::new(origin, size(px(width * unit), px(height * unit)));
                window.paint_quad(quad(bounds, px(round * unit), fill, px(border * unit), ink, BorderStyle::Solid));
            };
            let none = transparent_black();
            // The screen, its foot, and the card on it.
            shape(40., 74., 190., 126., 10., plate, 2., ink);
            shape(127., 200., 16., 20., 0., plate, 2., ink);
            shape(98., 219., 74., 5., 2.5, ink, 0., none);
            shape(75., 104., 120., 66., 6., quiet.opacity(0.18), 1.5, quiet);
            shape(85., 116., 42., 5., 2.5, quiet, 0., none);
            shape(85., 127., 30., 5., 2.5, quiet.opacity(0.6), 0., none);
            shape(85., 153., 24., 7., 3.5, if matches!(bond, Bond::None | Bond::Plugged) { quiet } else { accent }, 0., none);
            // Something of a code on the card: three corners and a few modules.
            let code = if bond == Bond::Looking { ink } else { quiet };
            for (x, y) in [(145., 114.), (171., 114.), (145., 140.)] {
                shape(x, y, 13., 13., 2., none, 3., code);
            }
            for (x, y) in [(171., 140.), (179., 140.), (175., 147.), (171., 151.), (180., 151.)] {
                shape(x, y, 4., 4., 0., code, 0., none);
            }
            // The phone before it.
            shape(206., 128., 78., 142., 15., plate, 2., ink);
            shape(234., 137., 22., 4., 2., quiet, 0., none);
            match bond {
                Bond::Looking => {
                    // The corners of the camera's view.
                    for (x, y, across, down) in [(220., 172., 1., 1.), (270., 172., -1., 1.), (220., 222., 1., -1.), (270., 222., -1., -1.)] {
                        let (left, top) = (if across > 0. { x } else { x - 14. }, if down > 0. { y } else { y - 14. });
                        shape(left, if down > 0. { y } else { y - 3. }, 14., 3., 1.5, accent, 0., none);
                        shape(if across > 0. { x } else { x - 3. }, top, 3., 14., 1.5, accent, 0., none);
                    }
                }
                Bond::Made => shape(224., 176., 42., 42., 21., made, 0., none),
                Bond::Plugged => shape(238., 270., 14., 13., 3., ink, 0., none),
                Bond::None => shape(231., 195., 28., 4., 2., quiet, 0., none),
            }
            let spot = |x: f32, y: f32| point(field.left() + px(x * unit), field.top() + px(y * unit));
            if bond == Bond::Plugged {
                let mut cable = PathBuilder::stroke(px(4. * unit));
                cable.move_to(spot(135., 224.));
                cable.line_to(spot(135., 274.));
                cable.curve_to(spot(159., 298.), spot(135., 298.));
                cable.line_to(spot(221., 298.));
                cable.curve_to(spot(245., 283.), spot(245., 298.));
                if let Ok(cable) = cable.build() {
                    window.paint_path(cable, accent);
                }
            }
            if bond == Bond::Made {
                let mut tick = PathBuilder::stroke(px(4. * unit));
                tick.move_to(spot(235., 198.));
                tick.line_to(spot(242.5, 205.));
                tick.line_to(spot(256., 190.5));
                if let Ok(tick) = tick.build() {
                    window.paint_path(tick, plate);
                }
            }
        },
    )
    .size_full()
}
