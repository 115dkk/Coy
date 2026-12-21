//! `canonicalizeUnifiedConfig` (`runtime/shared/config.mjs`): the shape Node's config reads
//! serve and its saves write. Retired keys from old installs are dropped, not folded in, so no
//! reader of the document (the agent section among them) meets one: [`read_file`] applies it to
//! every document read, and every save applies it before the document is written and installed.
//!
//! [`read_file`]: super::read_file

use serde_json::Value;

use super::Doc;

// Drop retired route keys on read and save, including fallback routes. Leave arbitrary
// provider data (in particular modelParameters) alone.
fn drop_retired_route_keys(route: &mut Doc) {
    route.shift_remove("effortAuto");
    route.shift_remove("autoEffort");
    if let Some(chain) = route.get_mut("fallbacks").and_then(Value::as_array_mut) {
        for entry in chain.iter_mut().filter_map(Value::as_object_mut) {
            drop_retired_route_keys(entry);
        }
    }
}

/// Apply only ADR 0012's deletions, without normalizing any other imported settings.
pub fn remove_auto_effort(agent: &mut Doc) {
    agent.shift_remove("autoEffortBase");
    if let Some(modules) = agent.get_mut("modules").and_then(Value::as_object_mut) {
        modules.shift_remove("autoEffort");
    }
    for key in ["modelSettings", "agents", "workflowRoutes", "maintenance"] {
        if let Some(routes) = agent.get_mut(key).and_then(Value::as_object_mut) {
            for route in routes.values_mut().filter_map(Value::as_object_mut) {
                drop_retired_route_keys(route);
            }
        }
    }
    if let Some(presets) = agent.get_mut("presets").and_then(Value::as_array_mut) {
        for route in presets.iter_mut().filter_map(Value::as_object_mut) {
            drop_retired_route_keys(route);
        }
    }
    if let Some(route) = agent.get_mut("webSearchRoute").and_then(Value::as_object_mut) {
        drop_retired_route_keys(route);
    }
}

/// The document a read or a save settles on.
pub(super) fn canonicalize(mut next: Doc) -> Doc {
    super::desktop_separation::preserve_retention(&mut next);
    let had_agent = next.get("agent").is_some_and(Value::is_object);
    let mut agent = next.get("agent").and_then(Value::as_object).cloned().unwrap_or_default();

    agent.shift_remove("outputStyle");
    for key in ["autoClear", "compaction", "shell", "mcpServers"] {
        next.shift_remove(key);
    }
    agent.shift_remove("search");
    agent.shift_remove("capabilities");

    remove_auto_effort(&mut agent);
    if let Some(modules) = agent.get_mut("modules").and_then(Value::as_object_mut) {
        modules.shift_remove("memory");
    }

    if let Some(memory) = next.get("memory").and_then(Value::as_object) {
        let mut memory = memory.clone();
        let mut user = memory.get("user").and_then(Value::as_object).cloned().unwrap_or_default();
        user.shift_remove("title");
        if user.is_empty() {
            memory.shift_remove("user");
        } else {
            memory.insert("user".into(), Value::Object(user));
        }
        memory.shift_remove("enabled");
        if memory.is_empty() {
            next.shift_remove("memory");
        } else {
            next.insert("memory".into(), Value::Object(memory));
        }
    }

    // `canonicalizeStoredChannelsConfig`: schedules live in the scheduler store and prompt
    // injection moved to runtime hooks. The Discord channel is gone with its token.
    if let Some(channels) = next.get("channels").and_then(Value::as_object) {
        let mut channels = channels.clone();
        channels.shift_remove("promptInjection");
        channels.shift_remove("schedules");
        channels.shift_remove("discord");
        next.insert("channels".into(), Value::Object(channels));
    }

    next.shift_remove("search");
    next.shift_remove("capabilities");
    if had_agent || !agent.is_empty() {
        next.insert("agent".into(), Value::Object(agent));
    }
    next
}

#[cfg(test)]
#[path = "canonical_tests.rs"]
mod tests;
