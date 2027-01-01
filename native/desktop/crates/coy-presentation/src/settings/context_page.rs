//! How large a context is, whether a conversation is compacted by itself, and what becomes of the provider's cache.
use super::*;
use crate::reading::short_tokens;
use SettingChange::*;
use mixdog_app_protocol::v2::cache::{CacheRule, PromptCacheSettings};

pub(super) async fn read(c: Client<'_>) -> Result<SettingsPage> {
    let mut groups = vec![];
    if let Some(stored) = optional(config(c, &[context::SECTION]).await)? {
        groups.push(context_group(context::Common::read(&stored[context::SECTION])));
    }
    if let Some(answer) = optional(get(c, "config/getCompactionSettings").await)? {
        let on = |key: &str| answer[key] != false;
        let switches = profile::COMPACTION.iter().enumerate();
        let switches = switches.map(|(i, (key, title, help))| switch(key, *title, on(key)).help(*help).enabled(i == 0 || on(profile::COMPACTION[0].0)));
        groups.push(group(words::COMPACTION, switches.collect()));
    }
    let prompt_cache = optional(get(c, "config/getPromptCacheSettings").await)?.and_then(|answer| serde_json::from_value(answer).ok());
    groups.extend(prompt_cache.as_ref().map(cache_group));
    if groups.is_empty() {
        return Err(Refused::OldComputer);
    }
    Ok(SettingsPage { prompt_cache, ..sheet("context", words::CONTEXT, groups) })
}
fn context_group(held: context::Common) -> SettingsGroup {
    use context::*;
    let id = |c: Common| match c {
        Common::Largest => "max".to_owned(),
        Common::UpTo(n) => n.to_string(),
    };
    let options = choices(held).into_iter().map(|c| {
        let label = match c {
            Common::Largest => say(words::AS_LARGE_AS_THE_MODEL_HAS),
            Common::UpTo(n) => say(if c == DEFAULT { words::UP_TO_SIZE_DEFAULT } else { words::UP_TO_SIZE }).with("size", short_tokens(n)),
        };
        option(id(c), label).help(c.does())
    });
    group(words::CONTEXT_SIZE, vec![one(SECTION, TITLE, id(held), options).help(held.does())]).help(COST)
}
fn cache_group(held: &PromptCacheSettings) -> SettingsGroup {
    use cache::*;
    let on = held.rule != CacheRule::Off;
    let time = |ttl| {
        let seconds = lead(held, held.share, ttl) / 1000;
        format!("{}:{:02}", seconds / 60, seconds % 60)
    };
    let when = say(words::HOUR_BEFORE_THE_END_OF_AN_HOUR).with("hour", time(HOUR_MS)).with("five", time(FIVE_MINUTES_MS));
    let keep = switch("keep", words::MANAGE_THE_CACHE_BEFORE_IT_ENDS, on);
    let share = item("share", words::WHEN_TO_ACT, SettingKind::Number { value: held.share.into(), least: SHARES.0.into(), most: SHARES.1.into() })
        .enabled(on)
        .help(when);
    let before = one("before", words::BEFORE_THE_CACHE_ENDS, wire(held.before), BEFORE.all.iter().map(|(v, t, h)| option(wire(v), *t).help(h)))
        .enabled(on)
        .help(if held.before_applies || !on { BEFORE.does(held.before) } else { BEFORE_IDLE });
    let stopped = asks_when_stopped(held).then(|| {
        one(
            "whenStopped",
            words::WHEN_RENEWAL_HAS_STOPPED_BEFORE_THE_CACHE_ENDS,
            wire(held.when_stopped),
            WHEN_STOPPED.all.iter().map(|(v, t, h)| option(wire(v), *t).help(h)),
        )
        .help(if held.when_stopped_applies { WHEN_STOPPED.does(held.when_stopped) } else { WHEN_STOPPED_IDLE })
    });
    let gone = one("whenGone", words::WHEN_THE_CACHE_IS_GONE, wire(held.when_gone), WHEN_GONE.all.iter().map(|(v, t, h)| option(wire(v), *t).help(h)))
        .help(if held.when_gone_applies { WHEN_GONE.does(held.when_gone) } else { WHEN_GONE_IDLE });
    group(words::PROMPT_CACHE, [Some(keep), Some(share), Some(before), stopped, Some(gone)].into_iter().flatten().collect())
}
pub(super) async fn write(c: Client<'_>, key: &str, change: SettingChange) -> Result<SettingsPage> {
    let (method, input) = match (key, change) {
        (context::SECTION, Chosen(v)) => {
            let common = if v == "max" { context::Common::Largest } else { context::Common::UpTo(v.parse().ok().filter(|n| *n > 0).ok_or_else(invalid)?) };
            merge(c, key, common.write(None)).await?;
            return read(c).await;
        }
        ("keep", On(on)) => ("config/setPromptCacheSettings", json!({key:on})),
        ("share", Amount(n)) => ("config/setPromptCacheSettings", json!({key:n.clamp(cache::SHARES.0.into(),cache::SHARES.1.into())})),
        ("before" | "whenStopped" | "whenGone", Chosen(v)) => ("config/setPromptCacheSettings", json!({key:v})),
        (_, On(on)) if profile::COMPACTION.iter().any(|s| s.0 == key) => ("config/setCompactionSettings", json!({key:on})),
        _ => return Err(invalid()),
    };
    let off = key == "keep" && input[key] == false;
    let answer = call(c, method, json!({"input":input})).await?;
    if off && answer["rule"] != wire(CacheRule::Off) {
        call(c, "config/setCacheWarmingEnabled", json!({"enabled":false})).await?;
    }
    read(c).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_about_a_stopped_refresh_stands_under_the_refresh_alone() {
        let rows = |on: bool, before: &str| {
            let held = json!({
                "keep":on,"rule":if on { "share" } else { "off" },"share":10,"before":before,"whenGone":"leave","beforeApplies":true,"whenGoneApplies":true
            });
            let rows = cache_group(&serde_json::from_value(held).unwrap()).items;
            rows.into_iter().map(|row| format!("{}{}", row.id, if row.enabled { "" } else { " off" })).collect::<Vec<_>>()
        };
        assert_eq!(rows(true, "refresh"), ["keep", "share", "before", "whenStopped", "whenGone"]);
        assert_eq!(rows(true, "compact"), ["keep", "share", "before", "whenGone"]);
        assert_eq!(rows(false, "refresh"), ["keep", "share off", "before off", "whenGone"], "what is done before the end follows the switch");
    }
}
