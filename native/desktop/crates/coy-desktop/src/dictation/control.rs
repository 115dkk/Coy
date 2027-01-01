//! The button with the microphone in the row below the message field, and what stands in its place while somebody speaks: how loud and how long it
//! is, a button that throws it away and one that ends it. Every field shows the one take that there is, so that it can be ended wherever the person is.

use coy_i18n::Arg;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::microphone::Trouble;
use super::models::At;
use super::stage::{Shows, Told};
use super::status::Way;
use super::{Dictation, NAME, NeedsModel, words};
use crate::composer::Composer;
use crate::extensions::title;
use crate::prefs::Prefs;
use crate::shell;
use crate::step_ring::StepRing;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets;
use crate::workbench::side::small_button;
use crate::workbench::with_keys;
use crate::working_mark::WorkingMark;

/// As wide from the first moment as it is with the longest time in it: nothing beside it moves. Where the row has less room than that, it takes what is
/// free, and has fewer bars or none.
const WIDTH: Pixels = px(188.);
/// What it takes without a bar. The row keeps that free while nobody speaks, too.
pub const LEAST: Pixels = px(96.);

pub struct Control {
    /// The field that it stands below.
    composer: WeakEntity<Composer>,
    /// The choice of a model is shown, and has the keys.
    open: bool,
    keys: FocusHandle,
    narrow: bool,
    /// The field takes nothing while the connection is down.
    blocked: bool,
    _follows: [Subscription; 3],
}

/// What the button looks like.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Face {
    Microphone,
    /// A model comes, and so much of it is here.
    Comes(Option<f32>),
    /// It is pressed, and asks the core whether there is a model.
    Pressed,
    /// The person must not speak yet.
    Starts,
    Records,
    Writes,
}

fn face(shows: Shows, way: Option<Way>) -> Face {
    match (shows, way) {
        (Shows::Rests, Some(Way::Comes { part, .. })) => Face::Comes(part),
        (Shows::Rests, _) => Face::Microphone,
        (Shows::Starts, Some(Way::Ready)) => Face::Starts,
        (Shows::Starts, _) => Face::Pressed,
        (Shows::Records, _) => Face::Records,
        (Shows::Writes, _) => Face::Writes,
    }
}

impl Control {
    pub fn new(composer: WeakEntity<Composer>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let dictation = Dictation::shared(cx);
        let needs = cx.subscribe(&dictation, |this, dictation, NeedsModel(composer), cx| {
            if *composer == this.composer {
                this.open = true;
                // What the core recommends may be another one by now.
                dictation.update(cx, Dictation::read);
                cx.notify();
            }
        });
        let changed = cx.observe_in(&dictation, window, |this, dictation, window, cx| {
            // It is done, and the button is ready.
            if this.open && matches!(dictation.read(cx).choice(), Some((.., Way::Ready))) {
                this.open = false;
                if this.keys.contains_focused(window, cx) {
                    this.back_to_the_field(window, cx);
                }
            }
            cx.notify();
        });
        let switched = cx.observe_global::<Prefs>(|_, cx| cx.notify());
        Control { composer, open: false, keys: cx.focus_handle(), narrow: false, blocked: false, _follows: [needs, changed, switched] }
    }

    pub fn set(&mut self, narrow: bool, blocked: bool, cx: &mut Context<Self>) {
        if (self.narrow, self.blocked) != (narrow, blocked) {
            (self.narrow, self.blocked) = (narrow, blocked);
            cx.notify();
        }
    }

    fn press(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        shell::dictate_into(self.composer.clone(), window, cx);
    }

    fn show(&mut self, open: bool, cx: &mut Context<Self>) {
        self.open = open;
        cx.notify();
    }

    /// What the line under the field says of the last take, or of the one that is for another field.
    pub fn line(&self, cx: &mut App) -> Option<AnyElement> {
        let (app, dictation) = (AppTheme::global(cx).clone(), Dictation::shared(cx));
        let dictation = dictation.read(cx);
        if let Some(told) = dictation.takes.told() {
            let ink = if *told == Told::NothingHeard { app.text_muted } else { app.danger };
            let words = div().min_w_0().text_color(ink).child(t(cx, words::words(told)?));
            // Linux has no page for this that every desktop opens.
            let page = (cfg!(windows) && *told == Told::Microphone(Trouble::NotAllowed))
                .then(|| widgets::text_link("microphone-page", t(cx, "Open microphone settings"), &app).on_click(|_, _, cx| cx.open_url(PAGE)));
            return Some(h_flex().min_w_0().flex_wrap().gap_x(px(10.)).child(words).children(page).into_any_element());
        }
        let other = dictation.field.as_ref().filter(|field| field.composer != self.composer && !dictation.rests())?;
        let name = shell::name_of_field(other, cx);
        Some(div().min_w_0().truncate().child(t_with(cx, "Dictating into “{{title}}”", &[("title", Arg::Str(&name))])).into_any_element())
    }

    /// The frame around a microphone that is open or about to be.
    fn frame(&self, inside: AnyElement, ready: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let discard = small_button("discard-recording", IconName::Close, t(cx, "Discard recording"), true, app).rounded_full();
        let discard = discard.on_click(cx.listener(|this, _, window, cx| {
            Dictation::shared(cx).update(cx, |dictation, cx| dictation.escape(cx));
            this.back_to_the_field(window, cx);
        }));
        let label = with_keys(t(cx, "Stop and transcribe"), NAME);
        let stop = div()
            .id("end-recording")
            .role(Role::Button)
            .aria_label(t(cx, "Stop and transcribe"))
            .size(px(24.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(app.accent_bg)
            // Not the square: that one stands beside it while a turn runs, and stops the turn.
            .child(Icon::new(IconName::Check).size(px(14.)).text_color(app.accent_fg))
            .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
            .map(|stop| match ready {
                true => stop.cursor_pointer().hover(|style| style.opacity(0.8)).on_click(cx.listener(|this, _, window, cx| {
                    this.press(window, cx);
                })),
                false => stop.opacity(0.4),
            });
        h_flex()
            .id("recording")
            .flex_1()
            .max_w(WIDTH)
            .h(px(28.))
            .px(px(2.))
            .gap(px(if self.narrow { 4. } else { 6. }))
            .rounded_full()
            .bg(app.hover)
            .child(discard)
            .child(div().flex_1().h_full().flex().items_center().child(inside))
            .child(stop)
            .into_any_element()
    }

    /// Whoever speaks goes on in the field: Enter ends the take there, and Escape throws it away.
    fn back_to_the_field(&self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.composer.update(cx, |composer, cx| composer.focus(window, cx));
    }

    /// The choice of a model, over the button.
    fn choice(&self, trigger: Button, window: &Window, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let models = Dictation::models(&Dictation::shared(cx), At::Button(&self.keys), app, cx);
        let highest = (window.viewport_size().height - px(130.)).max(px(200.));
        let parts = v_flex().w_full().gap(px(8.)).child(div().px(px(8.)).child(title(t(cx, NAME), app))).children(models);
        Popover::new("dictation-popover")
            .anchor(Anchor::BottomRight)
            .open(true)
            .track_focus(&self.keys)
            .trigger(trigger)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| this.show(*open, cx)))
            .child(div().id("dictation-models").track_focus(&self.keys).w(px(340.)).max_h(highest).overflow_y_scroll().py(px(4.)).child(parts))
            .into_any_element()
    }
}

/// The page of Windows' settings for this (https://learn.microsoft.com/windows/apps/develop/launch/launch-settings).
const PAGE: &str = "ms-settings:privacy-microphone";

impl Render for Control {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let shared = Dictation::shared(cx);
        let dictation = shared.read(cx);
        let (way, meter, connected) = (dictation.choice().map(|(.., way)| way), dictation.meter.clone(), dictation.core.is_some());
        let face = face(dictation.takes.shows(), way);
        let (picture, label) = match face {
            Face::Records => return self.frame(meter.into_any_element(), true, &app, cx),
            Face::Starts => {
                let words = div().min_w_0().truncate().text_size(app.font_meta).text_color(app.text_muted).child(t(cx, "Starting microphone…"));
                return self.frame(words.into_any_element(), false, &app, cx);
            }
            Face::Writes => (WorkingMark::new(app.icon_muted).with_size(Size::Small).into_any_element(), t(cx, "Transcribing…")),
            Face::Comes(part) => {
                let ring = StepRing::new(part.unwrap_or_default(), app.status_running, px(24.)).thin().moves(part.is_none());
                let sign = Icon::new(Lucide::Mic).size(px(12.)).text_color(app.icon_muted);
                let sign = div().absolute().inset_0().flex().items_center().justify_center().child(sign);
                (div().relative().size(px(24.)).child(ring).child(sign).into_any_element(), t(cx, "Downloading…"))
            }
            Face::Microphone | Face::Pressed => {
                (Icon::new(Lucide::Mic).size(px(16.)).flex_none().text_color(app.icon_muted).into_any_element(), with_keys(t(cx, NAME), NAME))
            }
        };
        let button = Button::new("dictate")
            .ghost()
            .size(px(28.))
            .p(px(0.))
            .flex_none()
            .disabled(!connected || self.blocked)
            .toggled(face == Face::Pressed)
            .accessibility_label(t(cx, NAME))
            .tooltip(label)
            .child(picture);
        if self.open {
            return self.choice(button, window, &app, cx);
        }
        button.on_click(cx.listener(|this, _, window, cx| this.press(window, cx))).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use serde_json::json;

    use super::super::stage::Shows;
    use super::super::status::tests::{ready, status};
    use super::{Face, face};

    #[test]
    fn the_button_shows_what_it_is_at() {
        let of = |shows: Shows, changes: serde_json::Value| {
            let status = status(changes);
            face(shows, Some(status.way(status.stands_on(None), false)))
        };
        assert_eq!((of(Shows::Rests, json!({})), face(Shows::Rests, None)), (Face::Microphone, Face::Microphone), "a press offers the models");
        let coming = json!({ "modelId": "light", "busy": true, "progress": { "part": "model", "downloaded": 1, "total": 2 } });
        assert_eq!(of(Shows::Rests, coming), Face::Comes(Some(0.5)));
        assert_eq!(of(Shows::Starts, json!({})), Face::Pressed, "the microphone stays closed");
        let here = [Shows::Rests, Shows::Starts, Shows::Records, Shows::Writes].map(|shows| of(shows, ready()));
        assert_eq!(here, [Face::Microphone, Face::Starts, Face::Records, Face::Writes]);
    }
}
