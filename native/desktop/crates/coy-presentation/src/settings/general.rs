use super::*;
use crate::reading::short_tokens;
use SettingChange::*;
use mixdog_app_protocol::v2::{
    cache::{CacheRule, PromptCacheSettings},
    stopped::{StoppedBy, WhenStoppedSettings},
};
use mixdog_protocol::config::keys::{
    DESKTOP_SESSION_AUTO_ARCHIVE_DAYS as ARCHIVE, DESKTOP_SESSION_AUTO_DELETE_CHECKPOINTS as COPIES, DESKTOP_SESSION_AUTO_DELETE_DAYS as DELETE,
};

pub(super) async fn read(c: Client<'_>, checked: Option<Say>) -> Result<SettingsPage> {
    let mut groups = vec![];
    let mut about = vec![];
    if let Some(value) = optional(get(c, "config/getProfile").await)? {
        let p = profile::Profile::from_value(&value);
        about.push(written("title", words::PROFILE_TITLE, p.title, false).hint(words::YOUR_NAME_OR_ROLE));
        let mut levels: Vec<_> = p
            .levels
            .into_iter()
            .map(|(id, name)| {
                let mut entry = option(&id, words::known(name));
                entry.under = profile::LEVELS.iter().find(|x| x.0 == id).map(|x| say(x.1));
                entry
            })
            .collect();
        let (name, help) = profile::NOBODYS_BUSINESS;
        levels.push(option("", name).help(help));
        about.push(one("experienceLevel", profile::EXPERIENCE, p.experience_level, levels).help(profile::EXPERIENCE_HELP));
        about.push(one("language", words::RESPONSE_LANGUAGE, p.language, p.languages.into_iter().map(|(id, name)| option(id, words::known(name)))));
    }
    // A core that has the style among its instructions shows it there.
    if instructions::style(c).await?.is_none()
        && let Some(answer) = optional(get(c, "config/getOutputStyle").await)?
    {
        let styles = answer["styles"].as_array().into_iter().flatten().filter_map(|s| {
            let id = s["id"].as_str()?;
            let label = |v: &str| if s["source"] == "user" { own(v) } else { words::known(v.into()) };
            let mut entry = option(id, label(s["label"].as_str().unwrap_or(id)));
            entry.under = s["description"].as_str().filter(|d| !d.trim().is_empty()).map(label);
            Some(entry)
        });
        let style = one("style", words::OUTPUT_STYLE, answer["current"]["id"].as_str().unwrap_or_default(), styles);
        about.push(style.help(words::OPEN_CONVERSATIONS_TAKE_IT_ONCE_COMPACTED));
    }
    if !about.is_empty() {
        groups.push(group(words::ABOUT_YOU, about).help(words::A_CHANGE_COUNTS_FROM_YOUR_NEXT_MESSAGE));
    }
    if let Some(answer) = optional(proxy(c, "config/getNetworkProxy", None).await)?
        && let Some(held) = network::Held::read(&answer)
    {
        groups.push(proxy_group(held, checked));
    }
    if let Some(shell) = optional(get(c, "config/getSystemShell").await)?.as_ref().and_then(shell::choice) {
        groups.push(group(shell::GROUP, vec![shell]));
    }
    let stored = optional(config(c, &[resume::KEY, context::SECTION, ARCHIVE, DELETE, COPIES]).await)?;
    if let Some(s) = &stored {
        groups.push(group(words::CONVERSATION, vec![switch(resume::KEY, resume::TITLE, resume::is_on(&json!({"config":s})))]));
    }
    let prompt_cache = optional(get(c, "config/getPromptCacheSettings").await)?.and_then(|answer| serde_json::from_value(answer).ok());
    if let Some(held) = &prompt_cache {
        groups.push(cache_group(held));
    }
    if let Some(s) = &stored {
        groups.push(context_group(context::Common::read(&s[context::SECTION])));
    }
    if let Some(answer) = optional(get(c, "config/getCompactionSettings").await)? {
        groups.push(group(
            words::COMPACTION,
            profile::COMPACTION
                .iter()
                .enumerate()
                .map(|(i, (key, title, help))| {
                    switch(key, *title, answer[*key] != false).help(*help).enabled(i == 0 || answer[profile::COMPACTION[0].0] != false)
                })
                .collect(),
        ));
    }
    if let Some(answer) = optional(get(c, "config/getWhenStopped").await)?
        && let Ok(held) = serde_json::from_value::<WhenStoppedSettings>(answer)
    {
        let choices = stopped::CHOICES.map(|(by, title, help)| option(wire(by), title).help(help));
        let who = one("by", stopped::WHO, wire(held.by), choices).under(held.unread.then(|| say(words::THE_SAVED_CHOICE_COULD_NOT_BE_READ)));
        let route = held.route.and_then(|r| routes::RouteLabel::from_value(&json!(r)));
        let pick = model("route", words::MODEL, route.as_ref(), None).help(if route.is_none() { stopped::PICK_FIRST } else { stopped::PICKED[0] });
        groups.push(group(stopped::TITLE, vec![who, pick]).help(stopped::ABOUT));
    }
    if let Some(s) = stored {
        groups.push(sessions(retention::Kept::read(&s)));
    }
    if groups.is_empty() {
        return Err(Refused::OldComputer);
    }
    Ok(SettingsPage { prompt_cache, ..sheet("general", words::GENERAL, groups) })
}
fn sessions(held: retention::Kept) -> SettingsGroup {
    let days = |id, title, chosen: Option<i64>, values: &[i64]| {
        one(id, title, chosen.map(|n| n.to_string()).unwrap_or_default(), values.iter().map(|n| option(*n, retention::label(*n))))
    };
    let archive = days(ARCHIVE, retention::ARCHIVE, held.archive, &retention::ARCHIVE_AFTER);
    let mut delete = days(DELETE, retention::DELETE, held.delete, &retention::DELETE_AFTER).help(words::COUNTED_FROM_THE_DAY_A_SESSION_WAS_ARCHIVED);
    if !held.deletes() {
        delete = delete.asks(words::DELETE_ARCHIVED_SESSIONS_AUTOMATICALLY, words::COUNTED_FROM_THE_DAY_A_SESSION_WAS_ARCHIVED, words::TURN_ON);
    }
    let copies = switch(COPIES, words::DELETE_THEIR_COPIES_OF_CHANGED_FILES_TOO, held.copies).enabled(held.deletes()).help(if held.deletes() {
        words::COY_COPIES_FILES_BEFORE_IT_CHANGES_THEM_SO
    } else {
        words::SET_A_DELETION_PERIOD_FOR_ARCHIVED_SESSIONS
    });
    group(words::SESSIONS, vec![archive, delete, copies]).help(words::SESSIONS_THAT_ARE_OPEN_OR_STILL_WORKING)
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
async fn proxy(c: Client<'_>, method: &str, patch: Option<Value>) -> Result<Value> {
    let mut params = json!({});
    if let Some(answer) = optional(get(c, "agent/getLeadHomeRoute").await)?
        && let Some(provider) = answer["provider"].as_str()
    {
        params["options"] = json!({"provider":provider});
    }
    if let Some(patch) = patch {
        params["patch"] = patch;
    }
    call(c, method, params).await
}
fn proxy_group(held: network::Held, checked: Option<Say>) -> SettingsGroup {
    let way = held.way().map(|key| say(key).with("host", &held.host).with("proxy", &held.proxy).with("variable", &held.variable));
    let mode = one("mode", words::PROXY, wire(held.mode), network::CHOICES.map(|(v, t)| option(wire(v), t))).under(way);
    let url =
        written("url", words::PROXY_ADDRESS, if held.url.contains('@') { String::new() } else { held.url }, false).help(words::YOU_CAN_USE_AN_HTTP_HTTPS_OR);
    let exceptions = written("exceptions", words::EXCEPTIONS, held.exceptions, false).help(words::COMMA_SEPARATED_ADDRESSES_BYPASSING_THE_PROXY);
    let check = press("check", words::CHECK_CONNECTION).help(checked.unwrap_or_else(|| say(words::TRIES_TO_CONNECT_TO_HOST_WITH_THE).with("host", held.host)));
    group(network::GROUP, vec![mode, url, exceptions, check])
}
pub(super) async fn write(c: Client<'_>, key: &str, change: SettingChange) -> Result<SettingsPage> {
    let mut checked = None;
    let (method, params) = match (key, change) {
        ("title", Text(v)) => ("config/setProfile", json!({"input":{key:v.trim()}})),
        ("experienceLevel" | "language", Chosen(v)) => ("config/setProfile", json!({"input":{key:v}})),
        ("style", Chosen(v)) => ("thread/setOutputStyle", json!({"value":v})),
        ("command", Chosen(v)) => ("config/setSystemShell", json!({"input":{key:v}})),
        ("mode", Chosen(v)) if network::CHOICES.iter().any(|(m, _)| wire(m) == v) => ("config/setNetworkProxy", json!({key:v})),
        ("url", Text(v)) => {
            if v.trim().is_empty() {
                return Err(Refused::Said(say(words::ENTER_THE_PROXY_ADDRESS)));
            }
            if v.contains('@') {
                return Err(Refused::Said(say(words::A_USER_NAME_AND_PASSWORD_CANNOT_BE)));
            }
            ("config/setNetworkProxy", json!({"mode":network::Mode::Manual,key:network::whole(&v)}))
        }
        ("exceptions", Text(v)) => ("config/setNetworkProxy", json!({key:v.trim()})),
        ("check", Pressed) => ("config/testNetworkProxy", Value::Null),
        (ARCHIVE | DELETE, Chosen(v)) => {
            let n = v.parse::<i64>().map_err(|_| invalid())?;
            let choices: &[i64] = if key == ARCHIVE { &retention::ARCHIVE_AFTER } else { &retention::DELETE_AFTER };
            if !choices.contains(&n) {
                return Err(invalid());
            }
            ("config/value/write", json!({"path":key,"value":n}))
        }
        (COPIES | resume::KEY, On(v)) => ("config/value/write", json!({"path":key,"value":v})),
        (context::SECTION, Chosen(v)) => {
            let common = if v == "max" { context::Common::Largest } else { context::Common::UpTo(v.parse().ok().filter(|n| *n > 0).ok_or_else(invalid)?) };
            merge(c, key, common.write(None)).await?;
            return read(c, None).await;
        }
        ("keep", On(on)) => ("config/setPromptCacheSettings", json!({"input":{key:on}})),
        ("share", Amount(n)) => ("config/setPromptCacheSettings", json!({"input":{key:n.clamp(cache::SHARES.0.into(),cache::SHARES.1.into())}})),
        ("before" | "whenStopped" | "whenGone", Chosen(v)) => ("config/setPromptCacheSettings", json!({"input":{key:v}})),
        ("by", Chosen(v)) => ("config/setWhenStopped", json!({"input":{key:v}})),
        ("route", Model(Some(v))) => ("config/setWhenStopped", json!({"input":{"by":StoppedBy::Model,key:v}})),
        (_, On(on)) if profile::COMPACTION.iter().any(|s| s.0 == key) => ("config/setCompactionSettings", json!({"input":{key:on}})),
        _ => return Err(invalid()),
    };
    match method {
        "config/setNetworkProxy" => {
            proxy(c, method, Some(params)).await?;
        }
        "config/testNetworkProxy" => {
            let o = outcome::outcome(&proxy(c, method, None).await?);
            checked = Some(say(o.says).with("proxy", o.proxy).with("host", o.host).with("code", o.code));
        }
        _ => {
            let off = key == "keep" && params["input"][key] == false;
            let answer = call(c, method, params).await?;
            if off && answer["rule"] != wire(CacheRule::Off) {
                call(c, "config/setCacheWarmingEnabled", json!({"enabled":false})).await?;
            }
        }
    }
    read(c, checked).await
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
