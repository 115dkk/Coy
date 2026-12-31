//! How full the context is and how large it can be, at the top of the popover of the composer's context button. The size stands behind what
//! is used, and a click on it opens the sizes that the model has. They open above that line, for the popover stands on its lower
//! edge: so the line stays under the hand. A size counts from the next turn, and the core remembers it for the model. One that the
//! conversation has no room in costs the conversation, which the core then puts a summary in the place of. That is said before.

use std::sync::Arc;

use coy_i18n::{Arg, Strings};
use coy_presentation::ContextUse;
use coy_presentation::reading::short_tokens;
use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_server_client::engine::Client;
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClient};
use serde_json::{Value, json};

use crate::connection::Core;
use crate::fonts;
use crate::model_picker::ModelChoice;
use crate::plan_line::has_plan;
use crate::strings::{I18n, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

/// The preset that the core keeps its main model in, and what it writes there (`upsert_workflow_preset`).
const MAIN_PRESET: &str = "workflow-lead";
const MAIN_NAME: &str = "WORKFLOW LEAD";
const MAIN_FIELDS: [&str; 11] = ["id", "name", "type", "provider", "model", "effort", "fast", "modelParameters", "account", "fallbacks", "tools"];
/// The parts of the core's configuration that say which sizes are remembered, and what the main model is.
const SAVED: [&str; 3] = ["agent.modelSettings", "agent.presets", "agent.default"];

/// How the core remembers a size for a model.
#[derive(Clone, Debug, PartialEq)]
enum Remember {
    /// With any choice of it.
    Plainly,
    /// It is the main model. The core remembers nothing for that one unless the choice is for the main model, so it is chosen once more as
    /// it stands.
    AsMain(Value),
    /// It is the main model, and choosing it once more would change more than the size.
    Never,
}

/// `saved`: the values of [`SAVED`] by their paths.
fn remembering(saved: &Value, provider: &str, model: &str) -> Remember {
    let text = |value: &Value| value.as_str().unwrap_or_default().trim().to_lowercase();
    let main = text(&saved["agent.default"]);
    let is_main = |preset: &&Value| !main.is_empty() && (text(&preset["id"]) == main || text(&preset["name"]) == main);
    let Some(preset) = saved["agent.presets"].as_array().into_iter().flatten().find(is_main) else { return Remember::Plainly };
    if preset["provider"] != provider || preset["model"] != model {
        return Remember::Plainly;
    }
    let as_written = saved["agent.default"] == MAIN_PRESET
        && [("id", MAIN_PRESET), ("name", MAIN_NAME), ("type", "agent"), ("tools", "full")].iter().all(|(key, value)| preset[key] == *value)
        && preset.as_object().is_some_and(|fields| fields.keys().all(|key| MAIN_FIELDS.contains(&key.as_str())));
    if !as_written {
        return Remember::Never;
    }
    // An account that is not named would be the one of the core's last choice.
    let mut route = json!({ "provider": provider, "model": model, "keepMainModel": false, "account": preset["account"] });
    let settings = &saved["agent.modelSettings"][format!("{provider}/{model}")];
    for key in ["effort", "fast", "modelParameters"] {
        // The model's own settings come first. The core fills them in by itself.
        if settings[key].is_null() && !preset[key].is_null() {
            route[key] = preset[key].clone();
        }
    }
    Remember::AsMain(route)
}

impl Core {
    /// What the core has saved of the models: [`SAVED`], by their paths.
    pub async fn saved_models(client: &Client) -> Result<Value, ClientError> {
        Ok(client.call_raw("config/read", json!({ "keys": SAVED }), CallOptions::default()).await?["config"].take())
    }

    /// Has an open session go on with a context of `tokens` on `route`, which is the one in use, and new ones with the same model as well.
    pub async fn set_context_size(client: Arc<Client>, thread_id: String, mut route: Value, tokens: i64) -> Result<(), ClientError> {
        let (provider, model) = (route["provider"].clone(), route["model"].clone());
        route["contextTokens"] = json!(tokens);
        Core::set_route(client.clone(), thread_id, route).await?;
        let saved = Core::saved_models(&client).await?;
        // It was remembered with that already, for any other model.
        if let Remember::AsMain(route) = remembering(&saved, provider.as_str().unwrap_or_default(), model.as_str().unwrap_or_default()) {
            Core::choose_size(&client, route, tokens).await?;
        }
        Ok(())
    }

    /// Has new sessions with the model go on with a context of `tokens`. Its default is what it has when nothing is remembered. Answers
    /// whether the core remembers it.
    pub async fn remember_context_size(client: Arc<Client>, provider: String, model: String, tokens: i64) -> Result<bool, ClientError> {
        let route = match remembering(&Core::saved_models(&client).await?, &provider, &model) {
            Remember::Plainly => json!({ "provider": provider, "model": model }),
            Remember::AsMain(route) => route,
            Remember::Never => return Ok(false),
        };
        Core::choose_size(&client, route, tokens).await.map(|()| true)
    }

    /// `route/set` for no session.
    async fn choose_size(client: &Client, mut route: Value, tokens: i64) -> Result<(), ClientError> {
        route["contextTokens"] = json!(tokens);
        client.call_raw("route/set", json!({ "route": route }), CallOptions::default()).await.map(drop)
    }
}

/// A size as it is written on a button.
pub fn size_word(strings: &Strings, size: i64, is_default: bool) -> String {
    let size = short_tokens(size);
    if is_default { strings.t_with("{{size}} (default)", &[("size", Arg::Str(&size))]) } else { size }
}

/// What a larger context costs.
fn cost(provider: &str) -> &'static str {
    if has_plan(provider) { "A larger one uses up more of the plan." } else { "A larger one costs more." }
}

/// What becomes of a conversation that has no room in the size, by whether Auto-compact is on.
fn no_room(auto: bool) -> &'static str {
    if auto {
        "This conversation holds {{used}} tokens and is compacted with your next message."
    } else {
        "This conversation holds {{used}} tokens and goes past the size, because Auto-compact is off."
    }
}

/// The person has chosen this many tokens.
pub struct SizePicked(pub i64);

#[derive(Default)]
pub struct ContextSize {
    core: Option<Core>,
    context: Option<ContextUse>,
    /// The size that the next turn has.
    chosen: Option<i64>,
    /// The model in use, as far as it is known.
    model: Option<ModelChoice>,
    /// The connection takes a choice.
    enabled: bool,
    /// The sizes are shown.
    is_open: bool,
    /// A size that the conversation has no room in, until the person says that it shall be.
    asks: Option<i64>,
    /// Whether Auto-compact is on; `None` until it was read.
    auto: Option<bool>,
    reading: Option<Task<()>>,
}

impl EventEmitter<SizePicked> for ContextSize {}

impl ContextSize {
    pub fn set_core(&mut self, core: Option<&Core>) {
        self.core = core.cloned();
    }

    pub fn set(&mut self, context: Option<ContextUse>, chosen: Option<i64>, model: Option<ModelChoice>, cx: &mut Context<Self>) {
        if self.context != context || self.chosen != chosen || self.model != model {
            // A question about a size is one about the model that has it.
            self.asks = self.asks.filter(|_| self.model == model);
            (self.context, self.chosen, self.model) = (context, chosen, model);
            cx.notify();
        }
    }

    pub fn set_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.fold(cx);
        }
    }

    /// The popover opens or closes, and the sizes are folded away either way.
    pub fn fold(&mut self, cx: &mut Context<Self>) {
        (self.is_open, self.asks) = (false, None);
        cx.notify();
    }

    fn unfold(&mut self, cx: &mut Context<Self>) {
        (self.is_open, self.asks) = (!self.is_open, None);
        cx.notify();
        let Some(core) = self.core.as_ref().filter(|_| self.is_open) else { return };
        let asked = core.spawn(Core::compaction_settings(core.client.clone(), None));
        self.reading = Some(cx.spawn(async move |this, cx| {
            let Some(answer) = asked.await else { return };
            let _ = this.update(cx, |size, cx| {
                size.auto = answer.inspect_err(|error| log::warn!("config/getCompactionSettings: {error}")).ok().map(|settings| settings["auto"] != false);
                cx.notify();
            });
        }));
    }

    fn sizes(&self) -> Vec<i64> {
        self.model.as_ref().filter(|_| self.enabled).map(|model| model.sizes(self.chosen)).unwrap_or_default()
    }

    /// The size that the core goes on with, or the model's own while it does not say.
    fn in_use(&self) -> Option<i64> {
        self.chosen.or_else(|| Some(self.model.as_ref()?.window?.0))
    }

    fn press(&mut self, size: i64, cx: &mut Context<Self>) {
        if Some(size) != self.in_use() && self.context.is_some_and(|context| context.exceeds(size)) {
            self.asks = Some(size);
            return cx.notify();
        }
        self.pick(size, cx);
    }

    fn pick(&mut self, size: i64, cx: &mut Context<Self>) {
        if Some(size) != self.in_use() {
            cx.emit(SizePicked(size));
        }
        self.fold(cx);
    }

    fn size_rows(&self, sizes: &[i64], app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let default = self.model.as_ref().and_then(|model| model.window).map(|(default, _)| default);
        let rows = sizes.iter().map(|&size| {
            let (chosen, ring) = (self.in_use() == Some(size), app.border_strong);
            // Those that the conversation has no room in stand back.
            let tight = !chosen && self.context.is_some_and(|context| context.exceeds(size));
            h_flex()
                .id(("size", size as usize))
                .w_full()
                .h(px(28.))
                .px(px(8.))
                .gap(px(8.))
                .rounded(app.radius_md)
                .border_1()
                .border_color(transparent_black())
                .tab_index(0)
                .focus_visible(move |style| style.border_color(ring))
                .cursor_pointer()
                .text_size(app.font_ui)
                .text_color(if tight { app.text_muted } else { app.text })
                .when(self.asks == Some(size), |row| row.bg(app.pressed))
                .hover(|style| style.bg(app.hover))
                .child(div().flex_1().child(size_word(&cx.global::<I18n>().0, size, default == Some(size))))
                .when(tight, |row| row.child(Icon::new(IconName::TriangleAlert).size(px(12.)).flex_none().text_color(app.warning)))
                .when(chosen, |row| row.child(Icon::new(IconName::Check).size(px(14.)).flex_none().text_color(app.text_muted)))
                .on_click(cx.listener(move |this, _, _, cx| this.press(size, cx)))
        });
        v_flex().w_full().children(rows.collect::<Vec<_>>())
    }

    /// Below the sizes: what one costs, or what the one that was pressed does to the conversation.
    fn words(&self, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        // The higher of the two holds the place for both, so that no size moves away from under the hand.
        let place = v_flex().w_full().min_h(px(92.)).gap(px(8.));
        let Some(size) = self.asks else {
            let provider = self.model.as_ref().map(|model| model.provider.as_str()).unwrap_or_default();
            let when = t(cx, "It counts from your next message, and for new conversations with this model.");
            return place.child(widgets::muted(t(cx, cost(provider)), app)).child(widgets::muted(when, app));
        };
        let used = short_tokens(self.context.map_or(0, |context| context.used));
        let warning = t_with(cx, no_room(self.auto != Some(false)), &[("used", Arg::Str(&used))]);
        let take = t_with(cx, "Use {{size}}", &[("size", Arg::Str(&short_tokens(size)))]);
        let take = widgets::button("take-size", take, Look::Plain, true, app).on_click(cx.listener(move |this, _, _, cx| this.pick(size, cx)));
        let leave = widgets::button("leave-size", t(cx, "Cancel"), Look::Plain, true, app).on_click(cx.listener(|this, _, _, cx| {
            this.asks = None;
            cx.notify();
        }));
        place.child(widgets::muted(warning, app).text_color(app.warning)).child(h_flex().w_full().justify_end().gap(px(8.)).child(leave).child(take))
    }
}

impl Render for ContextSize {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let Some(context) = self.context else { return div() };
        let sizes = self.sizes();
        let can_choose = !sizes.is_empty();
        let ring = app.border_strong;
        // After the context was changed there is an estimate, until the provider counts it with the next answer.
        let used = short_tokens(context.used);
        let used = if context.estimated { t_with(cx, "about {{tokens}}", &[("tokens", Arg::Str(&used))]).to_string() } else { used };
        let tokens = format!("{used} / {}", short_tokens(context.window));
        let tokens = h_flex().id("size-in-use").gap(px(4.)).text_color(app.text_muted).child(tokens).when(can_choose, |button| {
            button
                .px(px(4.))
                .mr(px(-5.))
                .rounded(app.radius_md)
                .border_1()
                .border_color(transparent_black())
                .tab_index(0)
                .focus_visible(move |style| style.border_color(ring))
                .cursor_pointer()
                .hover(|style| style.bg(app.hover))
                .child(Icon::new(if self.is_open { IconName::ChevronDown } else { IconName::ChevronUp }).size(px(12.)).text_color(app.icon_muted))
                .on_click(cx.listener(|this, _, _, cx| this.unfold(cx)))
        });
        let line = h_flex().w_full().justify_between().gap(px(12.)).text_size(app.font_ui).line_height(app.line_ui);
        let line = line.child(div().font_weight(fonts::LABEL).text_color(app.text).child(t(cx, "Context usage"))).child(tokens);
        let bar = widgets::bar(context.percent() as f64, px(6.), context_ink(&context, &app), app.border_muted);
        // Which sizes are offered says whether the core settles the size at all: an agent of its own does that by itself.
        let next = self.chosen.filter(|chosen| can_choose && *chosen != context.size).map(|chosen| {
            let next = t_with(cx, "From your next message on: {{size}}", &[("size", Arg::Str(&short_tokens(chosen)))]);
            widgets::muted(next, &app)
        });
        let choice = (self.is_open && can_choose).then(|| {
            let title = div().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::LABEL).text_color(app.text).child(t(cx, "Context size"));
            let words = self.words(&app, cx);
            let rows = self.size_rows(&sizes, &app, cx);
            v_flex().w_full().gap(px(6.)).child(title).child(rows).child(words).child(div().w_full().h(px(1.)).bg(app.border_muted))
        });
        v_flex().w_full().gap(px(10.)).children(choice).child(line).child(bar).children(next)
    }
}

pub fn context_ink(context: &ContextUse, app: &AppTheme) -> Hsla {
    if context.is_nearly_full() { app.warning } else { app.text_muted }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI has a `test` of its own.
    use coy_i18n::{Locale, Strings};
    use serde_json::{Value, json};

    use super::{Core, Remember, cost, no_room, remembering, size_word};
    use crate::connection::tests::{answered, connected};
    use crate::strings::tests::untranslated;

    fn saved(preset: Value, settings: Value) -> Value {
        let mut main =
            json!({ "id": "workflow-lead", "name": "WORKFLOW LEAD", "type": "agent", "provider": "p", "model": "m", "fast": false, "tools": "full" });
        main.as_object_mut().unwrap().extend(preset.as_object().unwrap().clone());
        json!({ "agent.presets": [{ "id": "other", "provider": "p", "model": "n" }, main], "agent.default": "workflow-lead", "agent.modelSettings": settings })
    }

    #[test]
    fn the_main_model_is_chosen_once_more_as_it_stands() {
        let plain = saved(json!({}), json!({ "p/m": { "fast": false, "effort": "high" } }));
        assert_eq!(remembering(&plain, "p", "n"), Remember::Plainly, "a preset, but not the main one");
        assert_eq!(remembering(&json!({}), "p", "m"), Remember::Plainly, "there is no main model yet");
        let route = |main: &Value| match remembering(main, "p", "m") {
            Remember::AsMain(route) => route,
            other => panic!("{other:?}"),
        };
        assert_eq!(route(&plain), json!({ "provider": "p", "model": "m", "keepMainModel": false, "account": null }));
        let pinned = saved(json!({ "account": "acc-1", "effort": "low", "fallbacks": [{ "provider": "q", "model": "x" }] }), json!({}));
        let expected = json!({ "provider": "p", "model": "m", "keepMainModel": false, "account": "acc-1", "effort": "low", "fast": false });
        assert_eq!(route(&pinned), expected, "what the model's own settings do not say; the core keeps the fallbacks");
    }

    /// The core would write such a preset anew without what it does not know, or make another one the main one.
    #[test]
    fn a_main_model_that_the_core_did_not_write_itself_is_left_alone() {
        assert_eq!(remembering(&saved(json!({ "tools": "readonly" }), json!({})), "p", "m"), Remember::Never);
        assert_eq!(remembering(&saved(json!({ "contextPercent": 80 }), json!({})), "p", "m"), Remember::Never);
        let mut renamed = saved(json!({}), json!({}));
        (renamed["agent.default"], renamed["agent.presets"][0]["name"]) = (json!("Mine"), json!("mine"));
        assert_eq!(remembering(&renamed, "p", "n"), Remember::Never);
        assert_eq!(remembering(&renamed, "p", "m"), Remember::Plainly);
    }

    /// A session's own choice comes first and keeps the main model. Only when it is that one's, the size is saved by a second call.
    #[tokio::test]
    async fn a_size_goes_to_the_session_and_to_the_model() {
        for (model, calls) in [("m", 3), ("n", 2)] {
            let (client, conn, _) = connected().await;
            let route = json!({ "provider": "p", "model": model, "effort": "high", "modelParameters": {} });
            let setting = tokio::spawn(Core::set_context_size(client, "t".into(), route, 1_000_000));
            let (method, params) = answered(&conn, json!({})).await;
            let route = json!({
                "provider": "p", "model": model, "effort": "high", "modelParameters": {}, "contextTokens": 1_000_000, "applyToCurrentSession": true, "keepMainModel": true
            });
            assert_eq!((method.as_str(), params["threadId"].as_str(), &params["route"]), ("route/set", Some("t"), &route));
            let (method, params) = answered(&conn, json!({ "config": saved(json!({}), json!({ "p/m": { "fast": false } })) })).await;
            assert_eq!((method.as_str(), &params["keys"]), ("config/read", &json!(["agent.modelSettings", "agent.presets", "agent.default"])));
            if calls == 3 {
                let (method, params) = answered(&conn, json!({})).await;
                let main = json!({ "provider": "p", "model": "m", "keepMainModel": false, "account": null, "contextTokens": 1_000_000 });
                assert_eq!((method.as_str(), &params["threadId"], &params["route"]), ("route/set", &Value::Null, &main));
            }
            setting.await.unwrap().unwrap();
        }
    }

    #[test]
    fn a_size_says_whether_it_is_the_default() {
        let en = Strings::new(Locale::En);
        assert_eq!([size_word(&en, 500_000, true), size_word(&en, 1_000_000, false), size_word(&en, 272_000, false)], ["500k (default)", "1M", "272k"]);
        assert_ne!(cost("anthropic-oauth"), cost("anthropic"));
        let words = [cost("anthropic-oauth"), cost("anthropic"), no_room(true), no_room(false)];
        assert_eq!(untranslated(words.into_iter().chain(["{{size}} (default)", "Use {{size}}"])), [] as [String; 0]);
    }
}
