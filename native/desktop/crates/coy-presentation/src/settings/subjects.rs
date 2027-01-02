use super::*;
use SettingChange::*;
use agents::{Agent, EXPLORE, MAINTAINER, Told};
use mixdog_app_protocol::v2::stopped::{StoppedBy, WhenStoppedSettings};
use plugins::Plugin;
use servers::Server;
use skills::{Feature, Skill, Source};

fn agents(c: Client<'_>) -> Result<Vec<Agent>> {
    let section = c.store().section(mixdog_protocol::SectionName::Agents, None).ok_or(Refused::OldComputer)?;
    Agent::list(&section.value).ok_or(Refused::OldComputer)
}
fn agent(c: Client<'_>, id: &str) -> Result<Agent> {
    agents(c)?.into_iter().find(|a| a.id == id).ok_or(Refused::Gone)
}
async fn definition(c: Client<'_>, id: &str) -> Result<Told> {
    let (method, params) = if id == EXPLORE {
        ("instructions/getInstructionFile", json!({"group":"role","id":"explorer"}))
    } else {
        ("agent/getAgentDefinition", json!({"agentId":id}))
    };
    Ok(Told::read(&call(c, method, params).await?))
}
fn enabled(on: bool) -> Say {
    say(if on { words::ON } else { words::OFF })
}
fn about(a: &Agent) -> Say {
    a.shipped().filter(|(_, n, _)| *n == a.name).map_or_else(|| own(&a.about), |(_, _, words)| say(words))
}
fn agent_list(agents: &[Agent]) -> Vec<SettingsGroup> {
    let mut groups = vec![];
    for (i, title) in [words::SUB_AGENTS, words::BUILT_IN_AGENTS, words::PLUGINS].into_iter().enumerate() {
        let items: Vec<_> = agents
            .iter()
            .filter(|a| if a.plugin.is_some() { i == 2 } else { usize::from(a.built_in()) == i })
            .map(|a| further(&format!("agents/{}", a.id), own(&a.name), Some(enabled(a.on))).help(about(a)))
            .collect();
        if !items.is_empty() {
            groups.push(group(title, items));
        }
    }
    groups
}
/// What holds for the head and for every agent when an answer or a limit has stopped one.
async fn when_stopped(c: Client<'_>) -> Result<Vec<SettingsGroup>> {
    let mut groups = vec![];
    if let Some(answer) = optional(get(c, "config/getWhenStopped").await)?
        && let Ok(held) = serde_json::from_value::<WhenStoppedSettings>(answer)
    {
        let choices = stopped::CHOICES.map(|(by, title, help)| option(wire(by), title).help(help));
        let who = one("by", stopped::WHO, wire(held.by), choices).under(held.unread.then(|| say(words::THE_SAVED_CHOICE_COULD_NOT_BE_READ)));
        let route = held.route.and_then(|r| routes::RouteLabel::from_value(&json!(r)));
        let pick = model("route", words::MODEL, route.as_ref(), None).help(if route.is_none() { stopped::PICK_FIRST } else { stopped::PICKED[0] });
        groups.push(group(stopped::TITLE, vec![who, pick]).help(stopped::ABOUT));
    }
    if let Some(stored) = optional(config(c, &[resume::KEY]).await)? {
        groups.push(group("", vec![switch(resume::KEY, resume::TITLE, resume::is_on(&json!({"config":stored})))]));
    }
    Ok(groups)
}
fn stopped_call(key: &str, change: SettingChange) -> Result<Call> {
    Ok(match (key, change) {
        ("by", Chosen(v)) => ("config/setWhenStopped", json!({"input":{key:v}})),
        ("route", Model(Some(v))) => ("config/setWhenStopped", json!({"input":{"by":StoppedBy::Model,key:v}})),
        (resume::KEY, On(v)) => ("config/value/write", json!({"path":key,"value":v})),
        _ => return Err(invalid()),
    })
}
async fn agent_page(c: Client<'_>, id: &str, a: Agent) -> Result<SettingsPage> {
    if let Some(plugin) = a.plugin {
        return Ok(single(id, own(a.name), vec![further(&format!("plugins/{plugin}"), own(plugin), None)]));
    }
    let none = match a.id.as_str() {
        EXPLORE => None,
        MAINTAINER => Some(words::SET_NO_MODEL),
        _ => Some(agents::CONVERSATION),
    };
    let help = if a.wants_model() {
        Some(say(words::PICK_A_MODEL_TO_TURN_THIS_AGENT))
    } else if a.id == agents::SECURITY_TESTER {
        Some(say(agents::STOPPED_LESS))
    } else {
        None
    };
    let mut items = vec![
        switch("enabled", say(words::TURN_ON_NAME).with("name", &a.name), a.on).enabled(!a.wants_model()).help(about(&a)),
        model("model", words::MODEL, a.route.as_ref(), none).under(help),
        model("fallback", words::FALLBACK_MODEL, a.fallback().as_ref(), Some(agents::NO_FALLBACK)).enabled(a.route.is_some()).help(if a.route.is_none() {
            words::PICK_A_MODEL_FOR_THIS_AGENT_FIRST
        } else {
            ""
        }),
    ];
    if a.id != MAINTAINER
        && let Some(t) = optional(definition(c, &a.id).await)?
    {
        if a.shipped().is_none() {
            items.push(written("name", words::NAME, &t.name, false));
            items.push(written("description", words::WHEN_TO_USE, &t.about, false));
        }
        items.push(written("body", words::INSTRUCTIONS, t.text, true));
        if a.shipped().is_none() {
            items.push(press("delete", words::DELETE).asks(
                words::DELETE_AGENT,
                say(words::COY_CAN_NO_LONGER_HAND_WORK_TO).with("name", &a.name),
                words::DELETE,
            ));
        } else if t.changed || a.changed {
            items.push(press("reset", words::RESET_TO_DEFAULTS).asks(
                words::RESET_TO_DEFAULT,
                say(words::NAME_INSTRUCTIONS_RETURN_TO_THE_BUILT_IN).with("name", &a.name),
                words::RESET,
            ));
        }
    }
    Ok(single(id, own(a.name), items))
}
async fn servers(c: Client<'_>) -> Result<Vec<Server>> {
    Ok(Server::list(&get(c, "mcp/mcpStatus").await?, &Value::Null).unwrap_or_default())
}
fn new_server() -> SettingsPage {
    let mut draft = single(
        "mcp/new",
        words::ADD_MCP_SERVER,
        vec![
            written("name", words::NAME, "", false).help(words::LETTERS_A_TO_Z_DIGITS_DOTS_HYPHENS),
            written("url", servers::Kind::Address.label(), "", false),
            written("command", servers::Kind::Command.label(), "", false).help(words::YOU_CAN_PASTE_A_WHOLE_COMMAND_LINE),
            press("add", words::ADD_MCP_SERVER),
        ],
    );
    draft.draft = true;
    draft
}
fn add_server(fields: &[(String, String)]) -> Result<Value> {
    let name = field(fields, "name");
    let url = field(fields, "url");
    let line = field(fields, "command");
    if !servers::nameable(name) {
        return Err(Refused::Said(say(words::LETTERS_A_TO_Z_DIGITS_DOTS_HYPHENS)));
    }
    let input = match (url.is_empty(), line.is_empty()) {
        (false, true) => json!({"name":name,"url":url}),
        (true, false) => {
            let (program, args) = servers::split_command_line(line).unwrap_or_else(|| (line.into(), vec![]));
            json!({"name":name,"command":program,"args":args})
        }
        _ => return Err(Refused::Said(say(words::ENTER_A_SERVER_COMMAND_OR_URL))),
    };
    Ok(json!({"input":input}))
}
fn remove(title: &'static str, name: &str, local: bool) -> Setting {
    let what = if local { words::COY_WILL_NO_LONGER_USE_NAME } else { words::NAME_WILL_BE_REMOVED };
    press("remove", words::REMOVE).asks(title, say(what).with("name", name), words::REMOVE)
}
fn server_page(id: &str, s: Server) -> SettingsPage {
    let mut items = vec![
        item("status", words::STATUS, SettingKind::Shown { says: say(s.state.words().0) }),
        switch("enabled", words::ENABLED, s.enabled).enabled(s.switchable),
    ];
    if s.enabled {
        items.push(press("reconnect", words::RECONNECT));
    }
    if s.account.is_some() && s.signed_in {
        items.push(press("signOut", words::SIGN_OUT));
    }
    if s.removable {
        items.push(remove(words::REMOVE_MCP_SERVER, &s.name, false));
    }
    single(id, own(s.name), items)
}
pub(super) async fn skills(c: Client<'_>) -> Result<Vec<Skill>> {
    Ok(Skill::list(&get(c, "skills/skillsStatus").await?))
}
pub(super) async fn plugins(c: Client<'_>) -> Result<Vec<Plugin>> {
    Ok(Plugin::list(&get(c, "plugins/pluginsStatus").await?))
}
fn description(s: &Skill) -> Say {
    if s.source == Source::Coy { words::known(s.description.clone()) } else { own(&s.description) }
}
fn skill_line(s: &Skill) -> Setting {
    further(&format!("skills/{}", s.key), own(&s.name), Some(enabled(s.is_on()))).help(description(s))
}
/// The skills that go with `feature`, below the one switch for all of them.
fn feature_list(all: &[Skill], feature: Feature) -> Option<SettingsGroup> {
    let mut mine = all.iter().filter(|s| s.feature == Some(feature)).peekable();
    let on = mine.peek()?.is_on();
    Some(group(feature.title(), std::iter::once(switch(feature.id(), words::ENABLED, on)).chain(mine.map(skill_line)).collect()))
}
fn skill_list(all: &[Skill], plugins: &[Plugin]) -> Vec<SettingsGroup> {
    let alone = |i: &usize| !all[*i].feature.is_some_and(Feature::is_shared);
    let of_features = Feature::SHARED.into_iter().filter_map(|feature| feature_list(all, feature));
    skills::by_source(all)
        .into_iter()
        .map(|(source, indices)| (source, indices.into_iter().filter(alone).collect::<Vec<_>>()))
        .filter(|(_, indices)| !indices.is_empty())
        .map(|(source, indices)| {
            let title = match source {
                Source::Own => say(words::MY_SKILLS),
                Source::Coy => say(words::BUILT_IN),
                Source::Plugin(id) => own(plugins.iter().find(|p| p.id == id).map_or(id, |p| p.title.clone())),
            };
            SettingsGroup { title: Some(title), items: indices.into_iter().map(|i| skill_line(&all[i])).collect(), under: None }
        })
        .chain(of_features)
        .collect()
}
async fn skill_page(c: Client<'_>, id: &str, s: Skill) -> Result<SettingsPage> {
    // The switch of several says what it is for.
    let title = s.feature.filter(|feature| feature.is_shared()).map_or(words::ENABLED, Feature::title);
    let mut items = vec![
        switch("enabled", title, s.is_on()).enabled(s.switchable || s.feature.is_some()).help(description(&s)),
        switch("userOnly", words::ONLY_WHEN_I_ASK, s.only_asked).help(words::THE_SKILL_IS_READ_ONLY_WHEN_YOU_WRITE),
    ];
    if s.source == Source::Own
        && s.editable
        && let Some(value) = optional(call(c, "skills/skillContent", json!({"name":s.key})).await)?
    {
        let body = skills::body(&value);
        items.push(written("body", words::INSTRUCTIONS, body, true));
    }
    Ok(single(id, own(s.name), items))
}
fn plugin_page(id: &str, p: Plugin) -> SettingsPage {
    let mut items = vec![];
    if !p.gone {
        items.push(switch("enabled", words::ENABLED, p.enabled).help(own(&p.description)));
        items.push(item("version", words::VERSION, SettingKind::Shown { says: own(p.version) }));
        items.push(press("update", if p.local { words::RELOAD } else { words::UPDATE }));
    }
    items.push(remove(words::REMOVE_PLUGIN, &p.title, p.local));
    single(id, own(p.title), items)
}
pub(super) async fn read(c: Client<'_>, id: &str, category: &str, key: &str, title: &'static str) -> Result<SettingsPage> {
    let groups = match (category, key) {
        ("agents", "") => agent_list(&agents(c)?).into_iter().chain(when_stopped(c).await?).collect(),
        ("agents", _) => return agent_page(c, id, agent(c, key)?).await,
        ("mcp", "new") => return Ok(new_server()),
        ("mcp", "") => {
            let mut items = vec![further("mcp/new", words::ADD_MCP_SERVER, None)];
            items.extend(servers(c).await?.into_iter().map(|s| {
                let page = if s.name == "new" || s.name.starts_with('/') { format!("mcp//{}", s.name) } else { format!("mcp/{}", s.name) };
                further(&page, own(s.name), Some(say(s.state.words().0)))
            }));
            vec![group("", items)]
        }
        ("mcp", _) => return Ok(server_page(id, servers(c).await?.into_iter().find(|s| s.name == key.strip_prefix('/').unwrap_or(key)).ok_or(Refused::Gone)?)),
        ("plugins", "") => vec![group(
            "",
            plugins(c)
                .await?
                .into_iter()
                .map(|p| {
                    further(&format!("plugins/{}", p.id), own(p.title), Some(if p.gone { say(words::UNAVAILABLE) } else { enabled(p.enabled) }))
                        .help(own(p.description))
                })
                .collect(),
        )],
        ("plugins", _) => return Ok(plugin_page(id, plugins(c).await?.into_iter().find(|p| p.id == key).ok_or(Refused::Gone)?)),
        ("skills", "") => {
            let all = skills(c).await?;
            let plugins = if all.iter().any(|s| matches!(s.source, Source::Plugin(_))) { optional(plugins(c).await)?.unwrap_or_default() } else { vec![] };
            skill_list(&all, &plugins)
        }
        ("skills", _) => return skill_page(c, id, skills(c).await?.into_iter().find(|s| s.key == key).ok_or(Refused::Gone)?).await,
        _ => return Err(Refused::Gone),
    };
    Ok(sheet(id, title, groups))
}
type Call = (&'static str, Value);
async fn agent_call(c: Client<'_>, id: &str, key: &str, change: SettingChange, seen: Option<&SettingsPage>) -> Result<Call> {
    let a = agent(c, id)?;
    if a.plugin.is_some() {
        return Err(invalid());
    }
    let route = match (key, change) {
        ("enabled", On(on)) if !a.wants_model() => json!({"disabled":!on}),
        ("model", Model(None)) if id != EXPLORE => Value::Null,
        ("model", Model(Some(m))) => {
            let pick = m.pick();
            let next = a.with_model(&pick);
            let mut route = agents::route_of(&pick, next.on);
            route["fallbacks"] = json!(next.fallbacks);
            route
        }
        ("fallback", Model(m)) => agents::fallbacks_of(&a.with_fallback(m.as_ref().map(ModelChoice::pick).as_ref())).ok_or_else(invalid)?,
        ("delete", Pressed) if a.shipped().is_none() => return Ok(("agent/deleteAgentDefinition", json!({"agentId":id}))),
        ("reset", Pressed) if id == EXPLORE => {
            return Ok(("instructions/resetInstructionFile", json!({"group":"role","id":"explorer","expectedRevision":definition(c,id).await?.revision})));
        }
        ("reset", Pressed) if a.shipped().is_some() && id != MAINTAINER => return Ok(("agent/resetAgentDefinition", json!({"agentId":id}))),
        (_, Text(text)) if id != MAINTAINER => {
            let mut told = definition(c, id).await?;
            let part = match key {
                "body" => &mut told.text,
                "name" if a.shipped().is_none() => &mut told.name,
                "description" if a.shipped().is_none() => &mut told.about,
                _ => return Err(invalid()),
            };
            as_seen(seen, key, part)?;
            *part = text;
            if id == EXPLORE {
                return Ok((
                    "instructions/saveInstructionFile",
                    json!({"input":{"group":"role","id":"explorer","expectedRevision":told.revision,"body":told.text.trim()}}),
                ));
            }
            return Ok(("agent/saveAgentDefinition", json!({"payload":told.payload(Some(id))})));
        }
        _ => return Err(invalid()),
    };
    Ok(("route/set", json!({"agentId":id,"route":route})))
}
async fn server_call(c: Client<'_>, name: &str, key: &str, change: SettingChange) -> Result<Call> {
    if name == "new" {
        let ("add", Filled(fields)) = (key, change) else { return Err(invalid()) };
        return Ok(("mcp/addMcpServer", add_server(&fields)?));
    }
    let name = name.strip_prefix('/').unwrap_or(name);
    let s = servers(c).await?.into_iter().find(|s| s.name == name).ok_or(Refused::Gone)?;
    Ok(match (key, change) {
        ("enabled", On(on)) if s.switchable => ("mcp/setMcpServerEnabled", json!({"name":name,"enabled":on})),
        ("reconnect", Pressed) if s.enabled => ("mcp/reconnectMcp", json!({"name":name})),
        ("signOut", Pressed) if s.account.is_some() && s.signed_in => ("mcp/signOutMcpServer", json!({"name":name})),
        ("remove", Pressed) if s.removable => ("mcp/removeMcpServer", json!({"name":name})),
        _ => return Err(invalid()),
    })
}
async fn skill_call(c: Client<'_>, id: &str, key: &str, change: SettingChange, seen: Option<&SettingsPage>) -> Result<Call> {
    let s = skills(c).await?.into_iter().find(|s| s.key == id).ok_or(Refused::Gone)?;
    Ok(match (key, change) {
        ("enabled", On(on)) if s.switchable => ("skills/setSkillEnabled", json!({"key":id,"enabled":on})),
        ("enabled", On(on)) => s.feature.ok_or_else(invalid)?.switch(on),
        ("userOnly", On(on)) => ("skills/saveSkill", json!({"input":{"originalName":id,"userOnly":(on!=s.only_asked_by_file).then_some(on)}})),
        ("body", Text(text)) if s.source == Source::Own && s.editable => {
            as_seen(seen, key, &skills::body(&call(c, "skills/skillContent", json!({"name":id})).await?))?;
            ("skills/saveSkill", json!({"input":{"originalName":id,"name":s.name,"description":s.description,"whenToUse":s.trigger,"instructions":text}}))
        }
        _ => return Err(invalid()),
    })
}
pub(super) async fn write(c: Client<'_>, category: &str, id: &str, key: &str, change: SettingChange, seen: Option<&SettingsPage>) -> Result<bool> {
    if id.is_empty() && !matches!(category, "agents" | "skills") {
        return Err(Refused::Gone);
    }
    let (method, params) = match category {
        "agents" if id.is_empty() => stopped_call(key, change)?,
        "agents" => agent_call(c, id, key, change, seen).await?,
        "mcp" => server_call(c, id, key, change).await?,
        "skills" if id.is_empty() => match (Feature::SHARED.into_iter().find(|feature| feature.id() == key), change) {
            (Some(feature), On(on)) => feature.switch(on),
            _ => return Err(invalid()),
        },
        "skills" => skill_call(c, id, key, change, seen).await?,
        "plugins" => {
            let p = plugins(c).await?.into_iter().find(|p| p.id == id).ok_or(Refused::Gone)?;
            match (key, change) {
                ("enabled", On(on)) if !p.gone => ("plugins/setPluginEnabled", json!({"plugin":id,"enabled":on})),
                ("update", Pressed) if !p.gone => ("plugins/updatePlugin", json!({"plugin":id})),
                ("remove", Pressed) => ("plugins/removePlugin", json!({"plugin":id})),
                _ => return Err(invalid()),
            }
        }
        _ => return Err(invalid()),
    };
    call(c, method, params).await?;
    Ok(matches!(key, "add" | "delete" | "remove"))
}
