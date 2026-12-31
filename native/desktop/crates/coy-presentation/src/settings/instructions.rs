use super::*;
use SettingChange::{On, Pressed};
use files::{Base, Held, STYLE, Style, Text};
use layers::Layer;
use plugins::Plugin;
use skills::{Skill, Source};

async fn list(c: Client<'_>, group: &str) -> Result<Value> {
    call(c, "instructions/listInstructionFiles", json!({"group":group})).await
}
async fn layer_list(c: Client<'_>) -> Result<Vec<Layer>> {
    Ok(get(c, "instructions/listPromptLayers").await?["layers"].as_array().into_iter().flatten().filter_map(Layer::read).collect())
}
fn find(layers: &[Layer], id: &str) -> Result<Layer> {
    layers.iter().find(|l| l.id == id).cloned().ok_or(Refused::Gone)
}
/// One whose models can have other base instructions, and those instructions in the groups of the page.
async fn switchable(c: Client<'_>, id: &str) -> Result<(Layer, [Vec<Base>; 3])> {
    let layers = layer_list(c).await?;
    let l = find(&layers, id)?;
    if !l.can_switch {
        return Err(Refused::OldComputer);
    }
    if l.is_general() {
        return Err(Refused::Gone);
    }
    let base = base(c, layers).await?;
    Ok((l, base))
}
/// What `layers` can switch for their models, as it stands for every model.
async fn base(c: Client<'_>, layers: Vec<Layer>) -> Result<[Vec<Base>; 3]> {
    let (shared, roles) = (list(c, "shared").await?, list(c, "role").await?);
    let switches = get(c, "instructions/getHarnessMeta").await?;
    let general = layers.into_iter().filter(Layer::is_general).collect();
    Ok(Held { style: style(c).await?, general, ..Held::read(&shared, &roles, &Value::Null, &switches) }.base())
}
async fn file(c: Client<'_>, id: &str) -> Result<Text> {
    let (group, _) = part(id);
    if !matches!(group, "shared" | "role") {
        return Err(Refused::Gone);
    }
    list(c, group).await?.as_array().into_iter().flatten().filter_map(Text::read).find(|t| t.key == id).ok_or(Refused::Gone)
}
/// `None` from an older core, whose styles are chosen on the general page.
pub(super) async fn style(c: Client<'_>) -> Result<Option<Style>> {
    Ok(optional(get(c, "instructions/getOutputStyle").await)?.as_ref().and_then(Style::read))
}
/// The keys of the texts that are switched off, if the core has such switches.
async fn switched_off(c: Client<'_>) -> Result<Option<Vec<String>>> {
    Ok(optional(get(c, "instructions/getHarnessMeta").await)?.as_ref().map(files::off))
}
async fn switching(c: Client<'_>, key: &str, on: bool) -> Result<(&'static str, Value)> {
    let off = files::off(&get(c, "instructions/getHarnessMeta").await?);
    Ok(("instructions/saveHarnessMeta", json!({"input":{"disabledBlocks":files::switched(off,key,on)}})))
}
fn style_link(style: &Style, off: &[String]) -> Setting {
    let says = if off.iter().any(|key| key == STYLE) { Some(say(words::OFF)) } else { style.chosen().map(|kind| words::known(kind.label.clone())) };
    further("instructions/style", words::OUTPUT_STYLE, says).help(words::OUTPUT_STYLE_ABOUT)
}
fn style_kinds(style: &Style) -> Setting {
    let kinds = style.kinds.iter().map(|kind| SettingOption {
        under: Some(kind.description.clone()).filter(|about| !about.trim().is_empty()).map(words::known),
        ..option(&kind.id, words::known(kind.label.clone()))
    });
    one("kind", words::STYLE_KIND, &style.kind, kinds)
}
fn title(t: &Text) -> Say {
    t.known().map_or_else(|| own(&t.title), |(_, name, _)| say(name))
}
fn link(t: &Text) -> Setting {
    let help = t.known().map(|(_, _, about)| say(about)).or_else(|| t.own.then(|| own(files::first_line(&t.body))));
    further(
        &format!("instructions/file/{}", t.key),
        title(t),
        if t.broken {
            Some(say(words::UNAVAILABLE))
        } else if t.changed && !t.own {
            Some(say(words::MODIFIED))
        } else {
            None
        },
    )
    .under(help)
}
fn layer_link(l: &Layer) -> Setting {
    let says = if l.problem.is_some() { Some(say(words::UNAVAILABLE)) } else { on_off(l.enabled) };
    further(&format!("instructions/layer/{}", l.id), own(&l.id), says).help(own(files::first_line(&l.body)))
}
fn base_link(l: &Layer, changes: usize) -> Setting {
    let says = (changes > 0).then(|| say(words::COUNT_CHANGED).with("count", changes));
    further(&format!("instructions/base/{}", l.id), words::CHANGE_BASE_INSTRUCTIONS, says)
}
fn base_switch(l: &Layer, base: &Base) -> Setting {
    // One of the person's own may be called what a key of the catalogs says.
    let title = if base.about.is_some() { words::known(base.title.clone()) } else { own(&base.title) };
    switch(&base.key, title, l.stands(&base.key, base.on)).under(base.about.map(say)).enabled(l.problem.is_none())
}
fn delete(name: &str) -> Setting {
    press("delete", words::DELETE).asks(words::DELETE, say(words::DELETE_NAME_PERMANENTLY_THIS_CANNOT_BE_UNDONE).with("name", name), words::DELETE)
}
fn on_off(on: bool) -> Option<Say> {
    Some(say(if on { words::ON } else { words::OFF }))
}
/// Whether the model gets the person's own text or that of a skill. The empty id stands for the former.
fn content(l: &Layer, skills: &[Skill], plugins: &[Plugin]) -> Setting {
    let from = |source: &Source| match source {
        Source::Own => say(words::MY_SKILLS),
        Source::Coy => say(words::BUILT_IN),
        Source::Plugin(id) => own(plugins.iter().find(|p| p.id == *id).map_or(id, |p| &p.title)),
    };
    let offered = skills.iter().filter(|s| !s.is_command()).map(|s| SettingOption { under: Some(from(&s.source)), ..option(&s.key, own(&s.name)) });
    // A hand may have written the name alone.
    let held = l.skill.as_ref().map(|held| skills.iter().find(|s| s.key == *held || s.name == *held).map_or(held, |s| &s.key));
    let chosen = held.map_or("", String::as_str);
    let is_there = chosen.is_empty() || skills.iter().any(|s| s.key == chosen);
    let setting = one("skill", words::INSTRUCTION_CONTENT, chosen, [option("", words::OWN_TEXT)].into_iter().chain(offered));
    if is_there { setting } else { setting.help(words::THIS_SKILL_IS_NOT_THERE_CHOOSE_ANOTHER) }
}
/// Before the kind of the files that are read.
const READS: &str = "reads/";
const PLUGIN: &str = "plugin/";
/// For a text of every model only those that it names already, to be taken out: it ties no plugin to some.
fn plugin_switches(l: &Layer, plugins: &[Plugin], ok: bool) -> Vec<Setting> {
    let known = plugins.iter().filter(|p| !l.is_general() || l.plugins.contains(&p.id)).map(|p| (&p.id, &p.title));
    // One that is not installed any more stays until the person takes it out.
    let gone = l.plugins.iter().filter(|id| !plugins.iter().any(|p| p.id == **id)).map(|id| (id, id));
    known.chain(gone).map(|(id, title)| switch(&format!("{PLUGIN}{id}"), own(title), l.plugins.contains(id)).enabled(ok)).collect()
}
pub(super) async fn read(c: Client<'_>, id: &str, subject: &str) -> Result<SettingsPage> {
    match part(subject) {
        ("", _) => {
            let shared = optional(list(c, "shared").await)?;
            let layers = optional(layer_list(c).await)?;
            // Without the list of the person's own texts, all stay in the one of the layers.
            let (general, some): (Vec<_>, Vec<_>) = layers.iter().flatten().partition(|l| shared.is_some() && l.can_switch && l.is_general());
            let mut groups = vec![];
            if let Some(shared) = shared {
                let roles = list(c, "role").await?;
                let held = Held::read(&shared, &roles, &Value::Null, &Value::Null);
                if let Some(intro) = optional(call(c, "instructions/getInstructionFile", json!({"group":"role","id":"lead-identity"})).await)?
                    && let Some(body) = intro["body"].as_str().filter(|s| !s.trim().is_empty())
                {
                    groups.push(
                        group(
                            words::HOW_THE_MODEL_IS_INTRODUCED,
                            vec![item("introduction", words::BY_THIS_LINE_THE_MODEL_KNOWS_THAT, SettingKind::Shown { says: own(body.trim()) })],
                        )
                        .help(words::THESE_LINES_CANNOT_BE_CHANGED_HERE),
                    );
                }
                let texts = held.texts.iter().filter(|t| t.own).map(link);
                let texts = general.into_iter().map(layer_link).chain(texts).collect();
                groups.push(group(words::YOUR_OWN, texts).help(words::SUB_AGENTS_GET_THEM_TOO));
                if let Some(settings) = optional(get(c, "config/getToolModuleSettings").await)? {
                    let kinds = files::FILE_KINDS.iter().zip(files::files_read(&settings));
                    let items = kinds.map(|((kind, name, about), on)| switch(&format!("{READS}{kind}"), own(*name), on).help(*about)).collect();
                    groups.push(group(words::INSTRUCTION_FILES, items));
                }
                let first = match style(c).await? {
                    Some(style) => Some(style_link(&style, &switched_off(c).await?.unwrap_or_default())),
                    None => None,
                };
                let working = held.texts.iter().filter(|t| !t.own && !t.tools).map(link);
                groups.push(group(words::WAY_OF_WORKING, first.into_iter().chain(working).collect()));
                groups.push(
                    group(words::FOR_SINGLE_TOOLS, held.texts.iter().filter(|t| !t.own && t.tools).map(link).collect())
                        .help(words::A_CONVERSATION_GETS_ONE_OF_THESE_ONLY),
                );
            }
            if layers.is_some() {
                let items = some.into_iter().map(layer_link).collect();
                groups.push(group(words::MODEL_INSTRUCTIONS, items).help(words::A_NEW_CONVERSATION_TAKES_A_CHANGE_AT_ONCE));
            }
            if groups.is_empty() {
                return Err(Refused::OldComputer);
            }
            Ok(sheet(id, words::INSTRUCTIONS, groups))
        }
        ("style", "") => {
            let style = style(c).await?.ok_or(Refused::OldComputer)?;
            let mut items = vec![];
            if let Some(off) = switched_off(c).await? {
                items.push(switch("enabled", words::ENABLED, !off.iter().any(|key| key == STYLE)));
            }
            items.push(style_kinds(&style));
            items.push(written("body", words::INSTRUCTION_CONTENT, &style.text.body, true).hint(words::ENTER_INSTRUCTIONS));
            Ok(sheet(id, words::OUTPUT_STYLE, vec![group("", items).help(words::OPEN_CONVERSATIONS_TAKE_IT_ONCE_COMPACTED)]))
        }
        ("file", key) => {
            let t = file(c, key).await?;
            let name = title(&t);
            let mut items = vec![];
            if let Some(off) = switched_off(c).await? {
                items.push(switch("enabled", words::ENABLED, !off.contains(&t.key)));
            }
            if t.own {
                items.push(written("label", words::TITLE, &t.title, false));
            }
            items.push(written("body", words::INSTRUCTION_CONTENT, &t.body, true).hint(words::ENTER_INSTRUCTIONS).usual(t.usual.as_deref()));
            if t.own {
                items.push(delete(&t.title));
            } else if t.copied {
                items.push(press("reset", words::RESET_TO_DEFAULTS).asks(
                    words::RESET_TO_DEFAULT,
                    say(words::NAME_SAYS_AGAIN_WHAT_COY_SHIPS_YOUR).with("name", &name.text),
                    words::RESET,
                ));
            }
            Ok(single(id, name, items))
        }
        ("layer", key) => {
            let layers = layer_list(c).await?;
            let l = find(&layers, key)?;
            let (ok, general) = (l.problem.is_none(), l.can_switch && l.is_general());
            let mut items = vec![switch("enabled", words::ENABLED, l.enabled).enabled(ok)];
            let mut brought = None;
            if l.can_bring {
                let (skills, plugins) = (subjects::skills(c).await?, subjects::plugins(c).await?);
                items.push(content(&l, &skills, &plugins).enabled(ok));
                let switches = plugin_switches(&l, &plugins, ok);
                brought = (!switches.is_empty()).then(|| group(words::PLUGINS, switches));
                if !general {
                    brought = brought.map(|group| group.help(words::SKILLS_MCP_SERVERS_AND_HOOKS_OF_THE));
                }
            }
            if l.skill.is_none() {
                let title = if l.can_bring { words::OWN_TEXT } else { words::INSTRUCTION_CONTENT };
                let hint = if general { words::ENTER_INSTRUCTIONS } else { words::ENTER_INSTRUCTIONS_TO_APPLY_TO_THIS_MODEL };
                items.push(written("body", title, &l.body, true).hint(hint).enabled(ok));
            }
            let mut switched = None;
            if l.can_switch && !general {
                // Without a key of its own nothing differs, and the base instructions need not be read.
                let same = l.base_on.is_empty() && l.base_off.is_empty();
                let changes = if same { 0 } else { l.changes(base(c, layers).await?.iter().flatten()) };
                switched = Some(group("", vec![base_link(&l, changes).enabled(ok)]));
            }
            let end = group("", vec![delete(&l.id)]);
            Ok(sheet(id, own(&l.id), [group("", items)].into_iter().chain(brought).chain(switched).chain([end]).collect()))
        }
        ("base", key) => {
            let (l, base) = switchable(c, key).await?;
            let names = [words::YOUR_OWN, words::WAY_OF_WORKING, words::FOR_SINGLE_TOOLS];
            let groups = names.into_iter().zip(&base).filter(|(_, held)| !held.is_empty());
            let groups = groups.map(|(name, held)| group(name, held.iter().map(|base| base_switch(&l, base)).collect())).collect();
            Ok(sheet(id, words::CHANGE_BASE_INSTRUCTIONS, groups))
        }
        _ => Err(Refused::Gone),
    }
}
pub(super) async fn write(c: Client<'_>, subject: &str, setting: &str, change: SettingChange, seen: Option<&SettingsPage>) -> Result<bool> {
    let (method, params) = match part(subject) {
        ("", _) => {
            let kind = setting.strip_prefix(READS).ok_or_else(invalid)?;
            let (at, On(on)) = (files::FILE_KINDS.iter().position(|(held, ..)| *held == kind).ok_or_else(invalid)?, change) else { return Err(invalid()) };
            let mut read = files::files_read(&get(c, "config/getToolModuleSettings").await?);
            read[at] = on;
            files::reading(read)
        }
        ("style", "") => match (setting, change) {
            ("enabled", On(on)) => switching(c, STYLE, on).await?,
            ("kind", SettingChange::Chosen(kind)) => {
                let style = style(c).await?.ok_or(Refused::OldComputer)?;
                if style.kind == kind {
                    return Ok(false);
                }
                if !style.kinds.iter().any(|held| held.id == kind) {
                    return Err(invalid());
                }
                Style::choosing(&kind)
            }
            ("body", SettingChange::Text(text)) => {
                let style = style(c).await?.ok_or(Refused::OldComputer)?;
                as_seen(seen, setting, &style.text.body)?;
                // Saving makes it the person's own kind, which a text that says the same is not.
                if text.trim() == style.text.body.trim() {
                    return Ok(false);
                }
                style.saving(text.trim())
            }
            _ => return Err(invalid()),
        },
        ("file", key) => {
            let t = file(c, key).await?;
            match (setting, change) {
                ("body", SettingChange::Text(text)) => {
                    as_seen(seen, setting, &t.body)?;
                    // Coy's own words again: without a copy of them the file goes on with what Coy ships later.
                    match t.usual.as_deref().map(str::trim) == Some(text.trim()) && !t.own {
                        true if t.copied => t.removing(),
                        true => return Ok(false),
                        false => t.saving(&t.title, &text),
                    }
                }
                ("label", SettingChange::Text(label)) if t.own => {
                    as_seen(seen, setting, &t.title)?;
                    t.saving(label.trim(), &t.body)
                }
                ("reset", Pressed) if !t.own && t.copied => t.removing(),
                ("delete", Pressed) if t.own => t.removing(),
                ("enabled", On(on)) => switching(c, key, on).await?,
                _ => return Err(invalid()),
            }
        }
        ("layer", key) => {
            let mut l = find(&layer_list(c).await?, key)?;
            if setting == "delete" && change == Pressed {
                ("instructions/deletePromptLayer", json!({"id":key,"expectedRevision":l.revision}))
            } else {
                if l.problem.is_some() {
                    return Err(invalid());
                }
                match (setting, change) {
                    ("body", SettingChange::Text(s)) => {
                        as_seen(seen, setting, &l.body)?;
                        l.body = s.trim().into();
                    }
                    ("enabled", On(on)) => l.enabled = on,
                    ("skill", SettingChange::Chosen(key)) if l.can_bring => l.skill = Some(key).filter(|key| !key.is_empty()),
                    (id, On(on)) if l.can_bring && id.starts_with(PLUGIN) => {
                        let id = &id[PLUGIN.len()..];
                        if on && l.can_switch && l.is_general() {
                            return Err(invalid());
                        }
                        l.plugins.retain(|held| held != id);
                        l.plugins.extend(on.then(|| id.to_owned()));
                    }
                    _ => return Err(invalid()),
                }
                if !l.has_content() {
                    return Err(invalid());
                }
                ("instructions/savePromptLayer", json!({"input": l.input(Some(&l))}))
            }
        }
        ("base", key) => {
            let (mut l, base) = switchable(c, key).await?;
            let (Some(base), On(on)) = (base.iter().flatten().find(|base| base.key == setting), change) else { return Err(invalid()) };
            l.switch(setting, on, base.on);
            if l.problem.is_some() || !l.has_content() {
                return Err(invalid());
            }
            ("instructions/savePromptLayer", json!({"input":l.input(Some(&l))}))
        }
        _ => return Err(Refused::Gone),
    };
    call(c, method, params).await?;
    Ok(setting == "delete")
}

#[cfg(test)]
mod tests {
    use super::super::{change, page};
    use super::*;
    use mixdog_app_server_client::{
        ConnectOptions, Target, connect,
        mock::{MockConn, MockNetwork},
    };
    use std::{future::Future, sync::Arc, time::Duration};
    use tokio::time::timeout;

    const WAIT: Duration = Duration::from_secs(5);

    async fn next(conn: &MockConn) -> Value {
        serde_json::from_str(&conn.next_sent().await).unwrap()
    }

    fn answer(method: &str, params: &Value, layers: &Value) -> Value {
        match method {
            "instructions/listPromptLayers" => json!({ "layers": layers }),
            "instructions/listInstructionFiles" if params["group"] == "shared" => json!([
                { "group": "shared", "id": "25-editing", "label": "Editing", "body": "- Edit.", "revision": "e" },
                { "group": "shared", "id": "50-skills", "label": "Skills", "body": "- Load.", "tools": ["Skill"], "revision": "s" },
                { "group": "shared", "id": "user-mine", "label": "Memory", "body": "Mine.", "custom": true, "revision": "u" }
            ]),
            "instructions/listInstructionFiles" => json!([{ "group": "role", "id": "lead", "label": "Lead", "body": "- Talk.", "revision": "l" }]),
            "instructions/getInstructionFile" => json!({ "body": "You are Coy." }),
            "instructions/getHarnessMeta" => json!({ "disabledBlocks": ["shared/50-skills"] }),
            "instructions/getOutputStyle" => json!({ "group": "outputStyle", "id": "chosen", "body": "Short.", "kind": "simple", "kinds": [] }),
            "config/getToolModuleSettings" => json!({ "instructionFiles": "off" }),
            "skills/skillsStatus" => json!({ "skills": [] }),
            "plugins/pluginsStatus" => json!({ "plugins": [{ "id": "korean", "version": "1.0" }] }),
            "instructions/savePromptLayer" => json!({ "ok": true }),
            _ => panic!("unexpected call {method}"),
        }
    }

    /// What `run` answers from a core with these layers, and the `input` that it saved.
    async fn with<T, F: Future<Output = T>>(layers: Value, run: impl FnOnce(Arc<dyn ProtocolClient>) -> F) -> (T, Option<Value>) {
        let options: Value = serde_json::from_str(include_str!("../../../../../../packages/protocol-client/conformance/options.json")).unwrap();
        let net = Arc::new(MockNetwork::default());
        let info = serde_json::from_value(options["clientInfo"].clone()).unwrap();
        let connecting = tokio::spawn(connect(ConnectOptions::new(Target { id: "local".into() }, net.clone(), info)));
        let conn = timeout(WAIT, net.accept()).await.unwrap();
        let hello = next(&conn).await;
        let mut result = options["initializeResult"].clone();
        result["serverInstanceId"] = json!("core");
        conn.server_send(&json!({ "id": hello["id"], "result": result }));
        assert_eq!(next(&conn).await["method"], "initialized");
        let client = Arc::new(connecting.await.unwrap().unwrap());
        let mut saved = None;
        let serve = async {
            loop {
                let frame = next(&conn).await;
                let method = frame["method"].as_str().unwrap();
                if method == "instructions/savePromptLayer" {
                    saved = Some(frame["params"]["input"].clone());
                }
                conn.server_send(&json!({ "id": frame["id"], "result": answer(method, &frame["params"], &layers) }));
            }
        };
        let done = tokio::select! { done = timeout(WAIT, run(client)) => done.unwrap(), () = serve => unreachable!() };
        (done, saved)
    }

    async fn read(layers: &Value, id: &str) -> Result<SettingsPage> {
        with(layers.clone(), |c| async move { page(&*c, id).await }).await.0
    }

    async fn switched(layers: &Value, id: &str, key: &str, on: bool) -> (Result<SettingsPage>, Option<Value>) {
        with(layers.clone(), |c| async move { change(&*c, id, key, On(on), None).await }).await
    }

    fn layer(id: &str, more: Value) -> Value {
        let mut value = json!({ "id": id, "enabled": true, "body": "Be brief.", "skill": null, "plugins": null, "baseOn": [], "baseOff": [],
            "revision": "r1" });
        value.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        value
    }

    fn ids<'a>(page: &'a SettingsPage, title: &str) -> Vec<&'a str> {
        let group = page.groups.iter().find(|group| group.title.as_ref().is_some_and(|held| held.text == title));
        group.unwrap_or_else(|| panic!("no group {title}")).items.iter().map(|item| item.id.as_str()).collect()
    }

    fn item<'a>(page: &'a SettingsPage, id: &str) -> Option<&'a Setting> {
        page.groups.iter().flat_map(|group| &group.items).find(|item| item.id == id)
    }

    fn is_on(page: &SettingsPage, id: &str) -> bool {
        item(page, id).unwrap().kind == SettingKind::Switch { on: true }
    }

    /// What stands beside the link to the base instructions.
    fn says(page: &SettingsPage) -> Option<&Say> {
        match &item(page, "instructions/base/claude").unwrap().kind {
            SettingKind::Further { says, .. } => says.as_ref(),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn a_text_for_every_model_stands_first_among_the_persons_own() {
        let layers = json!([layer("claude", json!({ "families": ["claude"] })), layer("everyone", json!({})), layer("nobody", json!({ "models": [] }))]);
        let page = read(&layers, "instructions").await.unwrap();
        assert_eq!(ids(&page, words::YOUR_OWN), ["instructions/layer/everyone", "instructions/file/shared/user-mine"]);
        assert_eq!(ids(&page, words::MODEL_INSTRUCTIONS), ["instructions/layer/claude", "instructions/layer/nobody"], "an empty list is for none");
    }

    #[tokio::test]
    async fn a_text_for_every_model_has_no_plugins_and_switches_nothing() {
        let layers = json!([layer("everyone", json!({})), layer("claude", json!({ "families": ["claude"] }))]);
        let hint = |page: &SettingsPage| match &item(page, "body").unwrap().kind {
            SettingKind::Written { hint, .. } => hint.clone().unwrap().text,
            other => panic!("{other:?}"),
        };
        let general = read(&layers, "instructions/layer/everyone").await.unwrap();
        assert_eq!(hint(&general), words::ENTER_INSTRUCTIONS);
        assert!(item(&general, "plugin/korean").is_none() && item(&general, "instructions/base/everyone").is_none());
        assert!(matches!(read(&layers, "instructions/base/everyone").await, Err(Refused::Gone)));
        let (refused, saved) = switched(&layers, "instructions/layer/everyone", "plugin/korean", true).await;
        assert!(refused.is_err() && saved.is_none());
        let older = json!([layer("everyone", json!({ "plugins": ["korean"] }))]);
        let id = "instructions/layer/everyone";
        assert!(is_on(&read(&older, id).await.unwrap(), "plugin/korean"), "one that it names already can be taken out");
        assert_eq!(switched(&older, id, "enabled", false).await.1.unwrap()["plugins"], json!(["korean"]));
        assert_eq!(switched(&older, id, "plugin/korean", false).await.1.unwrap()["plugins"], Value::Null);
        let some = read(&layers, "instructions/layer/claude").await.unwrap();
        assert_eq!(hint(&some), words::ENTER_INSTRUCTIONS_TO_APPLY_TO_THIS_MODEL);
        assert!(item(&some, "plugin/korean").is_some() && says(&some).is_none());
    }

    #[tokio::test]
    async fn the_base_instructions_of_some_models_are_a_page_of_switches() {
        let claude = layer("claude", json!({ "families": ["claude"], "baseOn": ["shared/50-skills"], "baseOff": ["layer/everyone"] }));
        let layers = json!([claude, layer("everyone", json!({}))]);
        let link = read(&layers, "instructions/layer/claude").await.unwrap();
        assert_eq!(says(&link), Some(&say(words::COUNT_CHANGED).with("count", 2)));
        let id = "instructions/base/claude";
        let page = read(&layers, id).await.unwrap();
        assert_eq!(page.title.text, words::CHANGE_BASE_INSTRUCTIONS);
        assert_eq!(ids(&page, words::YOUR_OWN), ["layer/everyone", "shared/user-mine"]);
        assert_eq!(ids(&page, words::WAY_OF_WORKING), [STYLE, "role/lead", "shared/25-editing"]);
        assert_eq!(ids(&page, words::FOR_SINGLE_TOOLS), ["shared/50-skills"]);
        assert!(!is_on(&page, "layer/everyone") && is_on(&page, "shared/user-mine") && is_on(&page, "shared/50-skills"));
        assert!(item(&page, "shared/user-mine").unwrap().title.own, "a name of the person's is no key of the catalogs");
        assert!(!item(&page, "role/lead").unwrap().title.own);

        let (answer, saved) = switched(&layers, id, "role/lead", false).await;
        assert_eq!(answer.unwrap().id, id);
        let saved = saved.unwrap();
        assert_eq!((&saved["baseOn"], &saved["baseOff"]), (&json!(["shared/50-skills"]), &json!(["layer/everyone", "role/lead"])));
        assert_eq!((&saved["previousId"], &saved["expectedRevision"]), (&json!("claude"), &json!("r1")));
        let (refused, saved) = switched(&layers, id, "shared/gone", false).await;
        assert!(refused.is_err() && saved.is_none());
    }

    #[tokio::test]
    async fn a_switch_that_is_put_back_leaves_no_entry() {
        let layers = json!([layer("claude", json!({ "families": ["claude"], "baseOn": ["shared/50-skills"], "baseOff": ["role/lead"] }))]);
        let id = "instructions/base/claude";
        let saved = switched(&layers, id, "role/lead", true).await.1.unwrap();
        assert_eq!((&saved["baseOn"], &saved["baseOff"]), (&json!(["shared/50-skills"]), &Value::Null));
        let saved = switched(&layers, id, "shared/50-skills", false).await.1.unwrap();
        assert_eq!((&saved["baseOn"], &saved["baseOff"]), (&Value::Null, &json!(["role/lead"])));
    }

    #[tokio::test]
    async fn a_key_of_a_text_that_was_deleted_does_not_count() {
        let of = |off: Value| json!([layer("claude", json!({ "families": ["claude"], "baseOff": off }))]);
        let page = read(&of(json!(["layer/gone", "shared/user-gone"])), "instructions/layer/claude").await.unwrap();
        assert_eq!(says(&page), None);
        let page = read(&of(json!(["layer/gone", "role/lead"])), "instructions/layer/claude").await.unwrap();
        assert_eq!(says(&page), Some(&say(words::COUNT_CHANGED).with("count", 1)));
    }

    #[tokio::test]
    async fn an_older_core_has_no_base_instructions_to_switch() {
        let layers = json!([{ "id": "claude", "families": ["claude"], "body": "Be brief.", "skill": null, "plugins": null, "revision": "r1" }]);
        let page = read(&layers, "instructions/layer/claude").await.unwrap();
        assert!(item(&page, "instructions/base/claude").is_none() && item(&page, "plugin/korean").is_some());
        let id = "instructions/base/claude";
        assert!(matches!(read(&layers, id).await, Err(Refused::OldComputer)));
        let (refused, saved) = switched(&layers, id, "role/lead", false).await;
        assert!(matches!(refused, Err(Refused::OldComputer)) && saved.is_none());
        let saved = switched(&layers, "instructions/layer/claude", "enabled", false).await.1.unwrap();
        assert!(saved.get("baseOn").is_none() && saved.get("baseOff").is_none());
        let old = json!([{"id":"all","body":"Brief.","skill":null,"plugins":["korean"],"revision":"r"}]);
        let page = read(&old, "instructions").await.unwrap();
        assert_eq!(ids(&page, words::MODEL_INSTRUCTIONS), ["instructions/layer/all"]);
        let id = "instructions/layer/all";
        assert!(is_on(&read(&old, id).await.unwrap(), "plugin/korean"));
        assert_eq!(switched(&old, id, "enabled", false).await.1.unwrap()["plugins"], json!(["korean"]));
    }
}
