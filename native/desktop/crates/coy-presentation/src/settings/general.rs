//! What the computer knows of the person, and the proxy: what has no subject of its own (docs/adr/0065).
use super::*;
use SettingChange::*;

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
    if groups.is_empty() {
        return Err(Refused::OldComputer);
    }
    Ok(sheet("general", words::GENERAL, groups))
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
        _ => drop(call(c, method, params).await?),
    }
    read(c, checked).await
}
