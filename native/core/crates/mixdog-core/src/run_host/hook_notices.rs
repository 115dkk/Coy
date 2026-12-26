//! A hook that could not do its work, told in the conversation it was asked in (ADR 0039): the hook bus asks once for each hook
//! and conversation.

use std::sync::Arc;

use async_trait::async_trait;
use mixdog_mcp::hook_bus::FailureTeller;
use mixdog_mcp::hook_bus::Told;
use mixdog_services::bots::live::LiveSurface;
use serde_json::Value;
use serde_json::json;

use super::compose_parts::LateDirectory;
use super::heartbeat_parts::DirectoryLiveSurface;

pub struct HookNotices(pub Arc<LateDirectory>);

/// The notice as the transcript keeps it: the clients word it by `code` and `params`, and `text` is for one that does not know it.
fn notice(told: &Told) -> Value {
    let Told { event, plugin, failure, refused, .. } = told;
    let plugin = plugin.as_deref().and_then(|root| root.file_name()).map(|name| name.to_string_lossy().into_owned());
    let from = plugin.as_ref().map(|name| format!(" of the plugin {name}")).unwrap_or_default();
    let then = if *refused { "What it was asked about is refused until it works." } else { "Coy went on without it." };
    let text = format!("The {event} hook {}{from} {}. {then}", failure.program, failure.words);
    let mut params = json!({ "event": event, "program": failure.program, "why": failure.why, "refused": if *refused { "yes" } else { "no" } });
    for (name, value) in failure.names.iter().cloned().chain(plugin.map(|name| ("plugin", name))) {
        params[name] = json!(value);
    }
    json!({ "text": text, "tone": "warn", "code": "hook-failed", "params": params, "detail": failure.said })
}

#[async_trait]
impl FailureTeller for HookNotices {
    async fn tell(&self, told: Told) -> bool {
        let Some(directory) = self.0.directory() else { return false };
        DirectoryLiveSurface::new(directory).notice(&told.session, notice(&told)).await.unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use mixdog_mcp::hook_bus::Failure;

    use super::*;

    #[test]
    fn a_notice_names_the_program_the_plugin_and_what_follows() {
        let failure = Failure { program: "guard".into(), why: "notFound", words: "was not found".into(), ..Failure::default() };
        let told = Told { session: "s".into(), event: "PreToolUse".into(), plugin: Some("/data/plugins/secrets".into()), failure, refused: false };
        let shown = notice(&told);
        assert_eq!(shown["text"], "The PreToolUse hook guard of the plugin secrets was not found. Coy went on without it.");
        let params = json!({ "event": "PreToolUse", "program": "guard", "why": "notFound", "refused": "no", "plugin": "secrets" });
        assert_eq!((&shown["code"], &shown["params"], &shown["detail"]), (&json!("hook-failed"), &params, &Value::Null));
        let own = notice(&Told { plugin: None, refused: true, ..told });
        assert_eq!(own["text"], "The PreToolUse hook guard was not found. What it was asked about is refused until it works.");
    }
}
