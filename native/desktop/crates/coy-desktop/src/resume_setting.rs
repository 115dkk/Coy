//! Settings, Usage, below the limits: whether a conversation that a limit has stopped goes on by itself once the limit starts anew. The core does it
//! (`quotaAutoResume`), and does so unless it is told otherwise. Turned off, it also drops what it had planned by itself, and keeps what a person asked
//! for at the end of a conversation (`shell/ways_on.rs`).

use std::sync::Arc;

use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, v_flex};
use gpui_kit::*;
use mixdog_app_server_client::engine::Client;
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClient};
use serde_json::{Value, json};

use crate::account::error_text;
use crate::connection::Core;
use crate::strings::t;
use crate::theme::AppTheme;
use crate::widgets;

const KEY: &str = "quotaAutoResume";
const TITLE: &str = "Continue when the limit resets";
const HELP: &str = "A conversation that a limit stopped goes on by itself.";

/// Only a stored "no" is one.
fn is_on(answer: &Value) -> bool {
    answer["config"].get(KEY) != Some(&Value::Bool(false))
}

impl Core {
    async fn goes_on_by_itself(client: Arc<Client>) -> Result<bool, ClientError> {
        client.call_raw("config/read", json!({ "keys": [KEY] }), CallOptions::default()).await.map(|answer| is_on(&answer))
    }
}

pub struct ResumeSetting {
    core: Option<Core>,
    /// `None` until it was read.
    on: Option<bool>,
    /// What went wrong, and the core's words for it.
    error: Option<(&'static str, SharedString)>,
    /// The last one that was begun counts.
    work: Option<Task<()>>,
}

impl ResumeSetting {
    pub fn new(core: Option<Core>, cx: &mut Context<Self>) -> Self {
        let mut setting = ResumeSetting { core, on: None, error: None, work: None };
        setting.read(cx);
        setting
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        (self.core, self.on, self.error, self.work) = (core, None, None, None);
        cx.notify();
    }

    /// The page comes on the screen, or has another core behind it.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let asked = core.spawn(Core::goes_on_by_itself(core.client.clone()));
        self.work = Some(cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |setting, cx| {
                match answer {
                    Some(Ok(on)) => (setting.on, setting.error) = (Some(on), None),
                    Some(Err(error)) => {
                        log::warn!("config/read: {error}");
                        setting.error = Some(("Couldn't load settings.", error_text(&error).into()));
                    }
                    None => {}
                }
                cx.notify();
            });
        }));
    }

    fn set(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let saving = core.spawn(Core::write_config(core.client.clone(), KEY, json!(on)));
        (self.on, self.error) = (Some(on), None);
        cx.notify();
        self.work = Some(cx.spawn(async move |this, cx| {
            if let Some(Err(error)) = saving.await {
                log::warn!("config/value/write: {error}");
                let _ = this.update(cx, |setting, cx| {
                    (setting.on, setting.error) = (Some(!on), Some(("The setting could not be saved.", error_text(&error).into())));
                    cx.notify();
                });
            }
        }));
    }
}

impl Render for ResumeSetting {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let switch = Switch::new("goes-on-by-itself")
            .checked(self.on.unwrap_or(true))
            .disabled(self.on.is_none())
            .on_click(cx.listener(|this, on: &bool, _, cx| this.set(*on, cx)));
        let error = self.error.clone().map(|(what, detail)| widgets::error_notice(t(cx, what), Some(detail), &app));
        let row = widgets::setting(t(cx, TITLE), Some(t(cx, HELP)), switch, true, &app);
        v_flex().w_full().gap(px(12.)).children(error).child(widgets::card(vec![row], &app))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{HELP, TITLE, is_on};
    use crate::strings::tests::untranslated;

    #[test]
    fn it_goes_on_unless_the_person_has_said_no() {
        assert!(is_on(&json!({ "config": {} })) && is_on(&json!({ "config": { "quotaAutoResume": true } })));
        assert!(!is_on(&json!({ "config": { "quotaAutoResume": false } })));
        assert_eq!(untranslated([TITLE, HELP]), [] as [String; 0]);
    }
}
