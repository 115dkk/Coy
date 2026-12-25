//! Settings, General, Context size: how large a context models get by themselves, and which models have a size of their own. The first is the
//! section `contextWindow` of the core's configuration: a number that no model's own default goes past, or the largest that each
//! model has. A model's own size is chosen in the composer (`context_size.rs`), and goes back to the common one here.

use std::collections::VecDeque;

use coy_i18n::{Arg, Strings};
use coy_presentation::models::provider_name;
use coy_presentation::reading::short_tokens;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_protocol::SectionName;
use serde_json::{Value, json};

use crate::account::error_text;
use crate::connection::Core;
use crate::model_picker::{ModelChoice, Models, Names};
use crate::strings::{I18n, t};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

pub const SECTION: &str = "contextWindow";

/// The size that models get which have none of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Common {
    /// A model's own default, and no more than this.
    UpTo(i64),
    /// The largest that the model has.
    Largest,
}

/// What holds without the section.
const DEFAULT: Common = Common::UpTo(500_000);
const OFFERED: [Common; 4] = [Common::UpTo(200_000), DEFAULT, Common::UpTo(1_000_000), Common::Largest];

const TITLE: &str = "All models";
const COST: &str = "The whole context goes with every request, so a larger one uses up more of the plan or costs more.";

impl Common {
    /// A value that is neither a size nor `max` is none, as for the core.
    fn read(section: &Value) -> Common {
        match &section["default"] {
            Value::String(word) if word == "max" => Common::Largest,
            size => size.as_i64().filter(|size| *size > 0).map_or(DEFAULT, Common::UpTo),
        }
    }

    /// The section with this in it; what else it has stays.
    fn write(self, section: Option<Value>) -> Value {
        let mut section = section.filter(Value::is_object).unwrap_or_else(|| json!({}));
        section["default"] = match self {
            Common::UpTo(size) => json!(size),
            Common::Largest => json!("max"),
        };
        section
    }

    fn label(self, strings: &Strings) -> String {
        match self {
            Common::Largest => strings.t("As large as the model has").into_owned(),
            Common::UpTo(size) => {
                let size = short_tokens(size);
                let key = if self == DEFAULT { "Up to {{size}} (default)" } else { "Up to {{size}}" };
                strings.t_with(key, &[("size", Arg::Str(&size))])
            }
        }
    }

    fn does(self) -> &'static str {
        match self {
            Common::UpTo(_) => "A model gets its own default size, and no more than this.",
            Common::Largest => "A model gets the largest size that it has, also past its own default. Some providers charge more for that.",
        }
    }
}

/// What can be chosen, and what holds where that is something else.
fn choices(held: Common) -> Vec<Common> {
    let mut choices = OFFERED.to_vec();
    if let Common::UpTo(size) = held
        && !choices.contains(&held)
    {
        let at = choices.iter().position(|choice| !matches!(choice, Common::UpTo(other) if *other < size)).unwrap_or(choices.len());
        choices.insert(at, held);
    }
    choices
}

/// A model with a size of its own.
#[derive(Clone, Debug, PartialEq)]
struct Own {
    model: ModelChoice,
    size: i64,
    /// The size that it goes back to.
    default: i64,
}

/// The models of the list that have a size of their own. `settings`: `agent.modelSettings`, whose keys are `provider/model`. A model that
/// no provider lists now is not told of: it has no default to go back to.
fn own_sizes(settings: &Value, models: &[ModelChoice]) -> Vec<Own> {
    let own = models.iter().filter_map(|model| {
        let (default, largest) = model.window?;
        let saved = &settings[format!("{}/{}", model.provider, model.id)];
        let share = || saved["contextPercent"].as_i64().map(|percent| largest * percent / 100);
        let size = saved["contextTokens"].as_i64().or_else(share).filter(|size| *size > 0)?;
        Some(Own { model: model.clone(), size: size.min(largest), default })
    });
    own.collect()
}

pub struct ContextSizes {
    core: Option<Core>,
    common: Common,
    /// The choices that are not saved yet. One is saved after the other, so that the last one made is the one that holds.
    waiting: VecDeque<Common>,
    models: (Models, Names),
    /// `agent.modelSettings`; null until it was read.
    settings: Value,
    /// The model whose size is being taken away.
    leaves: Option<(String, String)>,
    error: Option<(&'static str, Option<SharedString>)>,
    reading: Option<Task<()>>,
    saving: Option<Task<()>>,
}

impl ContextSizes {
    pub fn new(core: Option<Core>, cx: &mut Context<Self>) -> Self {
        let mut sizes = ContextSizes {
            core: None,
            common: DEFAULT,
            waiting: VecDeque::new(),
            models: Default::default(),
            settings: Value::Null,
            leaves: None,
            error: None,
            reading: None,
            saving: None,
        };
        sizes.set_core(core, cx);
        sizes
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        self.core = core;
        self.waiting.clear();
        (self.settings, self.leaves, self.error, self.saving) = (Value::Null, None, None, None);
        self.read(cx);
    }

    pub fn set_models(&mut self, models: Models, names: Names, cx: &mut Context<Self>) {
        if self.models.0 != models || self.models.1 != names {
            self.models = (models, names);
            cx.notify();
        }
    }

    fn section(&self) -> Option<Value> {
        self.core.as_ref()?.section(SectionName::Config, Some(SECTION))
    }

    /// Reads both anew.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if self.waiting.is_empty() {
            self.common = self.section().as_ref().map_or(DEFAULT, Common::read);
        }
        let Some(core) = &self.core else { return };
        let client = core.client.clone();
        let asked = core.spawn(async move { Core::saved_models(&client).await });
        self.reading = Some(cx.spawn(async move |this, cx| {
            let Some(answer) = asked.await else { return };
            let _ = this.update(cx, |sizes, cx| {
                match answer {
                    Ok(mut saved) => sizes.settings = saved["agent.modelSettings"].take(),
                    Err(error) => log::warn!("config/read: {error}"),
                }
                cx.notify();
            });
        }));
    }

    /// Shows the choice at once and saves it.
    fn choose(&mut self, common: Common, cx: &mut Context<Self>) {
        (self.common, self.error) = (common, None);
        self.waiting.push_back(common);
        if self.waiting.len() == 1 {
            self.save_next(cx);
        }
        cx.notify();
    }

    fn save_next(&mut self, cx: &mut Context<Self>) {
        let (Some(core), Some(common)) = (&self.core, self.waiting.front().copied()) else { return };
        let writing = core.spawn(Core::write_config(core.client.clone(), SECTION, common.write(self.section())));
        self.saving = Some(cx.spawn(async move |this, cx| {
            let answer = writing.await;
            let _ = this.update(cx, |sizes, cx| {
                sizes.waiting.pop_front();
                if let Some(Err(error)) = answer {
                    log::warn!("writing {SECTION} failed: {error}");
                    sizes.error = Some(("The setting could not be saved.", Some(error_text(&error).into())));
                    // As it holds.
                    sizes.waiting.clear();
                    return sizes.read(cx);
                }
                if !sizes.waiting.is_empty() {
                    sizes.save_next(cx);
                }
            });
        }));
    }

    /// Takes a model's own size away. The core remembers none that is the model's default.
    fn leave(&mut self, own: &Own, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone().filter(|_| self.leaves.is_none()) else { return };
        let (provider, model) = (own.model.provider.clone(), own.model.id.clone());
        let leaving = core.spawn(Core::remember_context_size(core.client.clone(), provider.clone(), model.clone(), own.default));
        (self.leaves, self.error) = (Some((provider, model)), None);
        cx.spawn(async move |this, cx| {
            let answer = leaving.await;
            let _ = this.update(cx, |sizes, cx| {
                sizes.leaves = None;
                match answer {
                    Some(Ok(true)) | None => {}
                    Some(Ok(false)) => sizes.error = Some(("The setting could not be saved.", None)),
                    Some(Err(error)) => {
                        log::warn!("the size of a model's context: {error}");
                        sizes.error = Some(("The setting could not be saved.", Some(error_text(&error).into())));
                    }
                }
                sizes.read(cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn common_row(&self, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let ready = self.core.is_some();
        let mut buttons = h_flex().flex_wrap().gap(px(6.));
        for (at, choice) in choices(self.common).into_iter().enumerate() {
            let on = choice == self.common;
            let label = choice.label(&cx.global::<I18n>().0);
            let button = widgets::button(("context-size", at), label, if on { Look::Primary } else { Look::Plain }, ready, app);
            buttons = buttons.child(button.when(ready && !on, |button| button.on_click(cx.listener(move |this, _, _, cx| this.choose(choice, cx)))));
        }
        let help = format!("{} {}", t(cx, self.common.does()), t(cx, COST));
        widgets::wrapping_setting(t(cx, TITLE), help.into(), buttons, last, app)
    }

    fn own_row(&self, at: usize, own: Own, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let leaves = self.leaves.as_ref().is_some_and(|(provider, model)| *provider == own.model.provider && *model == own.model.id);
        let ready = self.core.is_some() && self.leaves.is_none();
        let size = div().text_size(app.font_ui).text_color(app.text).child(short_tokens(own.size));
        let (name, provider) = (SharedString::from(own.model.name.clone()), provider_name(&own.model, &self.models.1));
        let button = widgets::button(("own-size", at), t(cx, "Use the common size"), Look::Plain, ready && !leaves, app)
            .when(ready, |button| button.on_click(cx.listener(move |this, _, _, cx| this.leave(&own, cx))));
        widgets::row(name, Vec::new(), Some(provider.into()), vec![size.into_any_element(), button.into_any_element()], last, app).into_any_element()
    }
}

impl Render for ContextSizes {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let own = own_sizes(&self.settings, &self.models.0.known);
        let error = self.error.clone().map(|(what, detail)| widgets::error_notice(t(cx, what), detail, &app));
        let mut rows = vec![self.common_row(own.is_empty(), &app, cx)];
        if !own.is_empty() {
            let title = widgets::section(t(cx, "Models with a size of their own"), Some(t(cx, "Open conversations keep the size that they have.")), true, &app);
            rows.push(title.pb(px(0.)).into_any_element());
        }
        let count = own.len();
        rows.extend(own.into_iter().enumerate().map(|(at, own)| self.own_row(at, own, at + 1 == count, &app, cx)));
        v_flex().w_full().gap(px(8.)).children(error).child(widgets::group(t(cx, "Context size"), None, rows, &app))
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI has a `test` of its own.
    use coy_i18n::{Locale, Strings};
    use serde_json::{Value, json};

    use super::{COST, Common, DEFAULT, OFFERED, TITLE, choices, own_sizes};
    use crate::model_picker::ModelChoice;
    use crate::strings::tests::untranslated;

    #[test]
    fn the_section_is_a_size_or_the_largest_and_without_it_the_default_holds() {
        let read = |default: Value| Common::read(&json!({ "default": default }));
        assert_eq!([read(json!(200_000)), read(json!("max"))], [Common::UpTo(200_000), Common::Largest]);
        assert_eq!([read(Value::Null), read(json!("large")), read(json!(0)), Common::read(&json!([]))], [DEFAULT; 4]);
        for common in OFFERED {
            assert_eq!(Common::read(&common.write(None)), common);
        }
        assert_eq!(
            Common::Largest.write(Some(json!({ "default": 500_000, "later": 1 }))),
            json!({ "default": "max", "later": 1 }),
            "what it does not know stays"
        );
        assert_eq!(DEFAULT.write(Some(json!("broken"))), json!({ "default": 500_000 }));
    }

    #[test]
    fn a_size_that_somebody_else_wrote_is_among_the_choices() {
        assert_eq!(choices(DEFAULT), OFFERED);
        let en = Strings::new(Locale::En);
        let labels = choices(Common::UpTo(300_000)).into_iter().map(|choice| choice.label(&en)).collect::<Vec<_>>();
        assert_eq!(labels, ["Up to 200k", "Up to 300k", "Up to 500k (default)", "Up to 1M", "As large as the model has"]);
        assert_eq!(choices(Common::UpTo(2_000_000))[3], Common::UpTo(2_000_000), "before the largest");
    }

    #[test]
    fn the_models_with_a_size_of_their_own_are_those_that_somebody_lists() {
        let models = ModelChoice::list(&json!([
            { "provider": "p", "id": "a/b", "contextWindow": 500_000, "maxContextWindow": 1_000_000 },
            { "provider": "p", "id": "c", "contextWindow": 500_000, "maxContextWindow": 1_000_000 },
            { "provider": "p", "id": "d", "contextWindow": 200_000 },
            { "provider": "p", "id": "e", "contextWindow": 200_000 },
        ]));
        let settings = json!({
            "p/a/b": { "contextTokens": 1_000_000 }, "p/c": { "contextPercent": 80, "effort": "high" }, "p/d": { "effort": "low" },
            "p/e": { "contextTokens": 900_000 }, "gone/m": { "contextTokens": 5 },
        });
        let own = own_sizes(&settings, &models).into_iter().map(|own| (own.model.id, own.size, own.default)).collect::<Vec<_>>();
        assert_eq!(own, [("a/b".into(), 1_000_000, 500_000), ("c".into(), 800_000, 500_000), ("e".into(), 200_000, 200_000)]);
        assert!(own_sizes(&Value::Null, &models).is_empty());
    }

    #[test]
    fn its_words_are_in_the_catalogs() {
        let words = OFFERED.map(Common::does);
        let labels = ["As large as the model has", "Up to {{size}}", "Up to {{size}} (default)", TITLE, COST];
        assert_eq!(untranslated(words.into_iter().chain(labels)), [] as [String; 0]);
    }
}
