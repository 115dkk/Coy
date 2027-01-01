//! Settings, Context: how large a context is (`context_settings.rs`), whether the core compacts a conversation by itself, and what becomes of the
//! provider's cache (`prompt_cache.rs`). To compact is to put a summary in place of what was said, so a person who wants to choose the moment
//! switches it off and compacts from the composer's context button.

use coy_presentation::settings::profile::COMPACTION;
use coy_presentation::settings::words as settings_words;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, v_flex};
use gpui_kit::*;
use serde_json::{Value, json};

use crate::account::error_text;
use crate::connection::Core;
use crate::context_settings::ContextSizes;
use crate::model_picker::{Models, Names};
use crate::prompt_cache::CacheGroup;
use crate::strings::t;
use crate::theme::AppTheme;
use crate::widgets;

pub struct ContextPage {
    core: Option<Core>,
    sizes: Entity<ContextSizes>,
    /// `config/getCompactionSettings`; `None` until it was read.
    compaction: Option<Value>,
    cache: Entity<CacheGroup>,
    error: Option<SharedString>,
}

impl ContextPage {
    pub fn new(core: Option<Core>, cx: &mut Context<Self>) -> Self {
        let cache = cx.new(|cx| CacheGroup::new(None, cx));
        // Whether it has anything to show is asked here.
        cx.observe(&cache, |_, _, cx| cx.notify()).detach();
        let sizes = cx.new(|cx| ContextSizes::new(None, cx));
        let mut page = ContextPage { core: None, sizes, compaction: None, cache, error: None };
        page.set_core(core, cx);
        page
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        self.cache.update(cx, |cache, cx| cache.set_core(core.clone(), cx));
        self.sizes.update(cx, |sizes, cx| sizes.set_core(core.clone(), cx));
        (self.core, self.compaction) = (core, None);
        self.compaction(None, cx);
    }

    pub fn set_models(&mut self, models: Models, names: Names, cx: &mut Context<Self>) {
        self.sizes.update(cx, |sizes, cx| sizes.set_models(models, names, cx));
    }

    pub fn section_changed(&mut self, cx: &mut Context<Self>) {
        self.sizes.update(cx, |sizes, cx| sizes.read(cx));
    }

    /// The page comes on the screen. The core tells nobody when an agent changed one of these by a tool.
    pub fn shown(&mut self, cx: &mut Context<Self>) {
        self.compaction(None, cx);
        self.cache.update(cx, |cache, cx| cache.read(cx));
        self.sizes.update(cx, |sizes, cx| sizes.read(cx));
    }

    /// Reads the compaction settings, or writes those that `changed` names. The answer is what holds then.
    fn compaction(&mut self, changed: Option<Value>, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return cx.notify() };
        let writes = changed.is_some();
        let asked = core.spawn(Core::compaction_settings(core.client.clone(), changed));
        self.error = None;
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |page, cx| {
                match answer {
                    Some(Ok(settings)) => {
                        page.compaction = Some(settings);
                        // A summary that was chosen for a cache that ends needs Auto-compact.
                        if writes {
                            page.cache.update(cx, |cache, cx| cache.read(cx));
                        }
                    }
                    Some(Err(error)) => {
                        log::warn!("the compaction settings: {error}");
                        page.error = Some(error_text(&error).into());
                    }
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The switches of the core's compaction settings. Both are on when they were never set.
    fn compaction_group(&self, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let rows = COMPACTION.iter().enumerate().map(|(at, (field, title, help))| {
            let on = self.compaction.as_ref().map(|settings| settings[*field] != false);
            // While nothing is compacted automatically, a change of the model does not do it either.
            let idle = at > 0 && self.compaction.as_ref().is_some_and(|settings| settings[COMPACTION[0].0] == false);
            let switch = Switch::new(*field)
                .checked(on.unwrap_or_default())
                .disabled(on.is_none() || idle)
                .on_click(cx.listener(move |this, on: &bool, _, cx| this.compaction(Some(json!({ *field: on })), cx)));
            widgets::setting(t(cx, title), Some(t(cx, help)), switch, at + 1 == COMPACTION.len(), app)
        });
        let rows = rows.collect();
        widgets::group(t(cx, settings_words::COMPACTION), None, rows, app)
    }
}

impl Render for ContextPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        v_flex()
            .w_full()
            .gap(px(24.))
            .children(self.error.clone().map(|detail| widgets::error_notice(detail, None, &app)))
            .child(self.sizes.clone())
            .child(self.compaction_group(&app, cx))
            .children((!self.cache.read(cx).is_empty()).then(|| self.cache.clone()))
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};

    use super::COMPACTION;

    #[test]
    fn the_switches_are_named_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        for text in COMPACTION.iter().flat_map(|(_, title, help)| [*title, *help]).filter(|text| !text.is_empty()).chain(["Compaction"]) {
            assert_ne!(ko.t(text), text);
        }
    }
}
