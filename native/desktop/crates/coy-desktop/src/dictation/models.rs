//! The choice of one of the two models, as the button at the message field and Settings show it: what each is called, how large it is, whether it is
//! here, and below them what has to be done with the one that the choice stands on.

use coy_i18n::Arg;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::Dictation;
use super::status::{Model, Status, Way};
use crate::confirm::{self, Question};
use crate::strings::{size, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look, fact};
use crate::workbench::side::{reachable, small_button};

/// Where the choice is shown.
#[derive(Clone, Copy)]
pub enum At<'a> {
    /// Over the button, where this has the keys. Nothing can be removed there.
    Button(&'a FocusHandle),
    Settings,
}

impl At<'_> {
    fn is_settings(self) -> bool {
        matches!(self, At::Settings)
    }
}

/// What stands below the models.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Below {
    Nothing,
    /// The button that fetches the model.
    Fetch,
    /// How far it is, and whether it can be stopped.
    Comes(bool),
    Again(&'static str),
}

fn below(way: Way) -> Below {
    match way {
        Way::Ready | Way::Unused => Below::Nothing,
        Way::Missing => Below::Fetch,
        Way::Comes { can_stop, .. } => Below::Comes(can_stop),
        Way::Failed(why) => Below::Again(why),
    }
}

/// The last line below the models: what there is to say, and a button at the right.
fn with_end(words: Option<Div>, button: Stateful<Div>) -> Div {
    h_flex().w_full().gap(px(12.)).child(div().flex_1().min_w_0().children(words)).child(button)
}

impl Dictation {
    /// `None` until the core has said how it stands.
    pub(super) fn models(shared: &Entity<Dictation>, at: At<'_>, app: &AppTheme, cx: &App) -> Option<Div> {
        let dictation = shared.read(cx);
        let (status, stands_on, way) = dictation.choice()?;
        let free = !dictation.is_busy();
        let rows = status.models.iter().map(|model| Self::row(shared, status, model, model.model_id == stands_on, free, at, app, cx));
        // In Settings the marks stand below the words over them, and the plates of the rows go beyond.
        let rows = v_flex().gap(px(2.)).children(rows).map(|rows| if at.is_settings() { rows.ml(px(-9.)) } else { rows.w_full() });
        let below = match below(way) {
            Below::Nothing => None,
            Below::Fetch => {
                let bytes = status.models.iter().find(|model| model.model_id == stands_on).map_or(0, |model| model.bytes);
                // Over the button the sizes stand right above it.
                let label = if at.is_settings() { t_with(cx, "Download ({{size}})", &[("size", Arg::Str(&size(bytes)))]) } else { t(cx, "Download") };
                Some(with_end(None, Self::act("fetch-model", label, Look::Primary, free, shared, Dictation::download, at, app)))
            }
            Below::Again(why) => {
                let again = Self::act("fetch-again", t(cx, "Try again"), Look::Primary, free, shared, Dictation::download, at, app);
                Some(v_flex().w_full().gap(px(10.)).child(widgets::error_notice(t(cx, why), None, app)).child(with_end(None, again)))
            }
            Below::Comes(can_stop) => {
                let bytes = status.progress.as_ref().filter(|progress| progress.total > 0).map(|progress| {
                    let (received, total) = (size(progress.downloaded), size(progress.total));
                    t_with(cx, "{{received}} of {{total}}", &[("received", Arg::Str(&received)), ("total", Arg::Str(&total))])
                });
                let Way::Comes { part, .. } = way else { unreachable!("only what comes is below as this") };
                let label = t(cx, "Downloading…");
                let bar = widgets::bar(part.unwrap_or_default() as f64 * 100., px(4.), app.status_running, app.border_muted).id("voice-progress");
                let bar = bar.role(Role::ProgressIndicator).aria_label(label).aria_min_numeric_value(0.).aria_max_numeric_value(100.);
                let bar = bar.when_some(part, |bar, part| bar.aria_numeric_value((part as f64 * 100.).round()));
                let words = widgets::muted(bytes.unwrap_or_else(|| t(cx, "Preparing download…")), app).font_features(crate::fonts::figures());
                let stop = Self::act("stop-fetching", t(cx, "Cancel"), Look::Plain, can_stop, shared, Dictation::stop_download, at, app);
                Some(v_flex().w_full().gap(px(8.)).child(bar).child(with_end(Some(words), stop)))
            }
        };
        let trouble = dictation.trouble.map(|trouble| widgets::error_notice(t(cx, trouble), None, app));
        let inset = if at.is_settings() { px(0.) } else { px(8.) };
        let below = trouble.into_iter().chain(below).map(|below| div().w_full().px(inset).child(below));
        Some(v_flex().w_full().gap(px(10.)).child(rows).children(below))
    }

    #[allow(clippy::too_many_arguments, reason = "each is a word of the button")]
    fn act(
        id: &'static str,
        label: SharedString,
        look: Look,
        enabled: bool,
        shared: &Entity<Dictation>,
        act: fn(&mut Dictation, &mut Context<Dictation>),
        at: At<'_>,
        app: &AppTheme,
    ) -> Stateful<Div> {
        let shared = shared.clone();
        let keys = if let At::Button(keys) = at { Some(keys.clone()) } else { None };
        let button = widgets::button(id, label, look, enabled, app).role(Role::Button);
        button.when(enabled, |button| {
            button.on_click(move |_, window, cx| {
                shared.update(cx, act);
                // Another button takes the place of this one. Escape still closes what is over the field.
                if let Some(keys) = &keys {
                    window.focus(keys, cx);
                }
            })
        })
    }

    /// A model: the mark of a choice, its name, and its size.
    #[allow(clippy::too_many_arguments, reason = "each is seen in the row")]
    fn row(shared: &Entity<Dictation>, status: &Status, model: &Model, chosen: bool, free: bool, at: At<'_>, app: &AppTheme, cx: &App) -> Div {
        let name = SharedString::from(model.name());
        let ring = app.border_strong;
        let mark = div().size(px(14.)).flex_none().rounded_full().border_1().border_color(if chosen { app.accent_bg } else { app.border_strong });
        let mark = mark.flex().items_center().justify_center().when(chosen, |mark| mark.child(div().size(px(8.)).rounded_full().bg(app.accent_bg)));
        let is_best = status.recommended_model_id == model.model_id;
        let best = is_best.then(|| div().flex_none().px(px(6.)).rounded_full().bg(app.hover).child(widgets::muted(t(cx, "Recommended"), app)));
        let called = div().min_w_0().truncate().text_size(app.font_ui).line_height(app.line_ui).text_color(app.text).child(name.clone());
        // The sizes stand below each other.
        let facts = model.installed.then(|| fact(t(cx, "Installed"))).into_iter().chain([fact(size(model.bytes))]);
        let about = h_flex().flex_none().child(widgets::quiet(widgets::facts(facts), app));
        let (choice, id) = (shared.clone(), model.model_id.clone());
        let line = h_flex()
            .id(SharedString::from(format!("voice-model-{}", model.model_id)))
            .role(Role::RadioButton)
            .aria_label(name.clone())
            .aria_toggled(if chosen { Toggled::True } else { Toggled::False })
            .flex_1()
            .min_w_0()
            .min_h(px(36.))
            .gap(px(10.))
            .px(px(8.))
            .rounded(app.radius_md)
            .border_1()
            .border_color(transparent_black())
            .child(mark)
            .child(h_flex().flex_1().min_w_0().gap(px(8.)).child(called).children(best))
            .child(about)
            .when(free, |line| {
                line.tab_index(0)
                    .focus_visible(move |style| style.border_color(ring))
                    .cursor_pointer()
                    .hover(|style| style.bg(app.hover))
                    .on_click(move |_, _, cx| choice.update(cx, |dictation, cx| dictation.choose(&id, cx)))
            });
        // Its room is there for every model, for the same.
        let remove = (at.is_settings()).then(|| {
            let slot = div().size(px(24.)).flex_none();
            slot.children(model.installed.then(|| Self::remover(shared, status, model, name, free, app, cx)))
        });
        h_flex().w_full().gap(px(4.)).child(line).children(remove)
    }

    fn remover(shared: &Entity<Dictation>, status: &Status, model: &Model, name: SharedString, free: bool, app: &AppTheme, cx: &App) -> Stateful<Div> {
        let button = small_button(SharedString::from(format!("remove-voice-{}", model.model_id)), Lucide::Trash, t(cx, "Delete"), free, app);
        if !free {
            return button;
        }
        let (shared, id, bytes) = (shared.clone(), model.model_id.clone(), size(model.bytes));
        let in_use = status.model_id == model.model_id;
        reachable(button, app).on_click(move |_, window, cx| {
            let (shared, id) = (shared.clone(), id.clone());
            if !in_use {
                return shared.update(cx, |dictation, cx| dictation.remove(&id, cx));
            }
            let about = "This frees {{size}} and cannot be undone. To use the model again, it has to be downloaded again.";
            let question = Question {
                title: t_with(cx, "Delete {{name}}", &[("name", Arg::Str(&name))]),
                about: t_with(cx, about, &[("size", Arg::Str(&bytes))]),
                confirm: t(cx, "Delete"),
                look: ButtonVariant::Danger,
            };
            confirm::ask(question, window, cx, move |_, cx| shared.update(cx, |dictation, cx| dictation.remove(&id, cx)));
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::status::tests::{ready, status};
    use super::super::status::{IN_USE, NO_ROOM, NOT_INSTALLED, OFFLINE};
    use super::{Below, below};
    use crate::strings::I18n;

    #[test]
    fn below_the_models_stands_what_can_be_done() {
        let of = |changes: serde_json::Value, model: &str| below(status(changes).way(model, false));
        assert_eq!(of(json!({}), "light"), Below::Fetch);
        assert_eq!(of(json!({ "modelId": "light", "busy": true, "canCancel": true }), "light"), Below::Comes(true));
        assert_eq!(of(json!({ "modelId": "light", "busy": true }), "light"), Below::Comes(false), "it ends already");
        assert_eq!(of(json!({ "modelId": "light", "error": "Voice setup failed: fetch failed" }), "light"), Below::Again(OFFLINE));
        assert_eq!((of(ready(), "light"), of(ready(), "standard")), (Below::Nothing, Below::Fetch));
    }

    #[test]
    fn the_words_are_in_the_catalog() {
        let I18n(ko) = I18n(coy_i18n::Strings::new(coy_i18n::Locale::Ko));
        for words in
            [IN_USE, NO_ROOM, NOT_INSTALLED, OFFLINE, "Preparing download…", "Installed", "Recommended", "Download", "Download ({{size}})", "Delete {{name}}"]
        {
            assert_ne!(ko.t(words), words);
        }
    }
}
