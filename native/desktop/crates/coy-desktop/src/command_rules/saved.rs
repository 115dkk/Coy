//! What the person has allowed for good on approval cards, below the two lists. The core remembers it by tool or by site, and answers later
//! questions with it in every conversation, so there has to be a place where it is seen and taken back.

use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder;
use mixdog_app_protocol::error::METHOD_NOT_FOUND;

use super::*;
use crate::approval;
use crate::extensions::{button, line, title};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Saved {
    id: String,
    covers: Covers,
    /// `None` for every agent.
    agent: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Covers {
    Tool(String),
    /// A kind of thing that a bot sends out.
    Kind(String),
    Site {
        origin: String,
        uploads: bool,
    },
}

impl Saved {
    fn read(row: &Value) -> Option<Saved> {
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let covers = &row["covers"];
        let covers = match covers["type"].as_str()? {
            "tool" => Covers::Tool(text(&covers["tool"])?),
            "kind" => Covers::Kind(text(&covers["kind"])?),
            "site" => Covers::Site { origin: text(&covers["origin"])?, uploads: covers["uploads"] == true },
            _ => return None,
        };
        // What a bot may never do asks nobody anything.
        (row["mode"] != "block").then_some(())?;
        Some(Saved { id: text(&row["id"])?, covers, agent: text(&row["agentId"]).filter(|agent| agent != "*") })
    }

    fn list(answer: &Value) -> Vec<Saved> {
        answer["grants"].as_array().into_iter().flatten().filter_map(Saved::read).collect()
    }

    /// The catalog key of what is allowed, and the name that tells it from others of its kind.
    fn says(&self) -> (Option<&'static str>, String) {
        match &self.covers {
            Covers::Tool(tool) if approval::runs_commands(tool) => (Some("All commands"), String::new()),
            Covers::Tool(tool) => {
                (approval::action_noun(tool), tool.strip_prefix("mcp__").map_or_else(|| tool.clone(), |tool| tool.replacen("__", " \u{203a} ", 1)))
            }
            Covers::Kind(kind) => (None, kind.clone()),
            Covers::Site { origin, uploads: true } => (Some("Upload files in the browser"), origin.clone()),
            Covers::Site { origin, uploads: false } => (Some("Send in the browser"), origin.clone()),
        }
    }
}

/// An answer on a card saves something while the page is open, also one from the phone.
pub const GRANTS_CHANGED: &str = "approvals/grantsChanged";

impl CommandRulesPanel {
    pub fn read_saved(&mut self, cx: &mut Context<Self>) {
        let Some(core) = &self.core else { return };
        let client = core.client.clone();
        let asked = core.spawn(async move { client.call_raw("approvals/listGrants", json!({}), CallOptions::default()).await });
        self.saved_task = Some(cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |panel, cx| panel.saved_answered(answer, cx));
        }));
    }

    fn revoke(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(core) = &self.core else { return };
        let client = core.client.clone();
        let asked = core.spawn(async move { client.call_raw("approvals/revokeGrant", json!({ "id": id }), CallOptions::default()).await });
        self.saved_task = Some(cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |panel, cx| panel.saved_answered(answer, cx));
        }));
    }

    fn saved_answered(&mut self, answer: Option<Result<Value, ClientError>>, cx: &mut Context<Self>) {
        match answer {
            Some(Ok(answer)) => {
                self.saved = Saved::list(&answer);
                self.error.take_if(|(what, _)| *what == NOT_TAKEN_BACK);
            }
            // An older core has no such list.
            Some(Err(ClientError::Rpc(body))) if body.code == METHOD_NOT_FOUND => {}
            Some(Err(error)) => {
                log::warn!("what is always allowed: {error}");
                self.error = Some((NOT_TAKEN_BACK, error_text(&error).into()));
            }
            None => {}
        }
        cx.notify();
    }

    /// Nothing at all where nothing is saved: most people never press such a button.
    pub(super) fn saved_group(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let rows = self.saved.iter().enumerate().map(|(at, saved)| {
            let (what, name) = saved.says();
            let named = what.map(|what| t(cx, what)).unwrap_or_else(|| name.clone().into());
            let names = [what.is_some().then_some(name).filter(|name| !name.is_empty()), saved.agent.clone()].into_iter().flatten();
            let text = v_flex().flex_1().min_w_0().py(px(6.)).gap(px(4.)).child(title(named, app));
            let text = text.children(names.map(|name| widgets::muted(name, app).truncate()));
            let id = saved.id.clone();
            let ready = self.core.is_some();
            let back = button(SharedString::from(format!("take-back-{id}")), t(cx, "Take back"), Look::Plain, ready, app)
                .when(ready, |button| button.on_click(cx.listener(move |this, _, _, cx| this.revoke(id.clone(), cx))));
            line(text, Some(back.into_any_element()), at + 1 == self.saved.len(), app).into_any_element()
        });
        let rows: Vec<_> = rows.collect();
        (!rows.is_empty()).then(|| widgets::group(t(cx, "Always allowed on approval cards"), None, rows, app).gap(px(10.)))
    }
}

pub(super) const NOT_TAKEN_BACK: &str = "What is always allowed could not be changed.";

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Covers, NOT_TAKEN_BACK, Saved};
    use crate::strings::tests::untranslated;

    #[test]
    fn what_was_allowed_for_good_is_named_by_what_it_covers() {
        let row =
            |id: &str, covers: serde_json::Value, agent: &str, mode: &str| json!({ "id": id, "agentId": agent, "mode": mode, "covers": covers, "atMs": 1 });
        let answer = json!({ "grants": [
            row("1", json!({ "type": "tool", "tool": "shell" }), "*", "allow"),
            row("2", json!({ "type": "tool", "tool": "mcp__notes__add_page" }), "*", "allow"),
            row("3", json!({ "type": "tool", "tool": "write" }), "*", "allow"),
            row("4", json!({ "type": "site", "origin": "https://example.com", "uploads": true }), "mailer", "allow"),
            row("5", json!({ "type": "kind", "kind": "comment" }), "mailer", "block"),
            row("6", json!({ "type": "of tomorrow" }), "*", "allow"),
        ] });
        let saved = Saved::list(&answer);
        let says: Vec<_> = saved.iter().map(|saved| saved.says()).collect();
        assert_eq!(
            says,
            [
                (Some("All commands"), String::new()),
                (None, "notes \u{203a} add_page".into()),
                (Some("Edit files"), "write".into()),
                (Some("Upload files in the browser"), "https://example.com".into()),
            ]
        );
        assert_eq!((saved[0].agent.as_deref(), saved[3].agent.as_deref()), (None, Some("mailer")));
        assert_eq!(saved[2].covers, Covers::Tool("write".into()));
        let keys = says.iter().filter_map(|(key, _)| *key);
        assert_eq!(untranslated(keys.chain([NOT_TAKEN_BACK, "Always allowed on approval cards", "Take back"])), [""; 0]);
    }
}
