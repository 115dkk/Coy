use super::*;
use SettingChange::{On, Pressed};
use files::{Held, Text};
use layers::Layer;
use plugins::Plugin;
use skills::{Skill, Source};

async fn list(c: Client<'_>, group: &str) -> Result<Value> {
    call(c, "instructions/listInstructionFiles", json!({"group":group})).await
}
async fn layer_list(c: Client<'_>) -> Result<Vec<Layer>> {
    Ok(get(c, "instructions/listPromptLayers").await?["layers"].as_array().into_iter().flatten().filter_map(Layer::read).collect())
}
async fn layer(c: Client<'_>, id: &str) -> Result<Layer> {
    layer_list(c).await?.into_iter().find(|l| l.id == id).ok_or(Refused::Gone)
}
async fn file(c: Client<'_>, id: &str) -> Result<Text> {
    let (group, _) = part(id);
    if !matches!(group, "shared" | "role") {
        return Err(Refused::Gone);
    }
    list(c, group).await?.as_array().into_iter().flatten().filter_map(Text::read).find(|t| t.key == id).ok_or(Refused::Gone)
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
fn plugin_switches(l: &Layer, plugins: &[Plugin], ok: bool) -> Vec<Setting> {
    let known = plugins.iter().map(|p| (&p.id, &p.title));
    // One that is not installed any more stays until the person takes it out.
    let gone = l.plugins.iter().filter(|id| !plugins.iter().any(|p| p.id == **id)).map(|id| (id, id));
    known.chain(gone).map(|(id, title)| switch(&format!("{PLUGIN}{id}"), own(title), l.plugins.contains(id)).enabled(ok)).collect()
}
pub(super) async fn read(c: Client<'_>, id: &str, subject: &str) -> Result<SettingsPage> {
    match part(subject) {
        ("", _) => {
            let shared = optional(list(c, "shared").await)?;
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
                groups.push(group(words::YOUR_OWN, held.texts.iter().filter(|t| t.own).map(link).collect()).help(words::THEY_COME_AFTER_THOSE_OF_COY_FOR));
                if let Some(settings) = optional(get(c, "config/getToolModuleSettings").await)? {
                    let kinds = files::FILE_KINDS.iter().zip(files::files_read(&settings));
                    let items = kinds.map(|((kind, name, about), on)| switch(&format!("{READS}{kind}"), own(*name), on).help(*about)).collect();
                    groups.push(group(words::INSTRUCTION_FILES, items).help(words::FILES_WITH_RULES_FOR_AGENTS_WHAT_THEY));
                }
                groups.push(group(words::WAY_OF_WORKING, held.texts.iter().filter(|t| !t.own && !t.tools).map(link).collect()));
                groups.push(
                    group(words::FOR_SINGLE_TOOLS, held.texts.iter().filter(|t| !t.own && t.tools).map(link).collect())
                        .help(words::A_CONVERSATION_GETS_ONE_OF_THESE_ONLY),
                );
            }
            if let Some(layers) = optional(layer_list(c).await)? {
                let items = layers
                    .into_iter()
                    .map(|l| {
                        further(
                            &format!("instructions/layer/{}", l.id),
                            own(&l.id),
                            if l.problem.is_some() { Some(say(words::UNAVAILABLE)) } else { on_off(l.enabled) },
                        )
                        .help(own(files::first_line(&l.body)))
                    })
                    .collect();
                groups.push(group(words::MODEL_INSTRUCTIONS, items).help(words::YOUR_OWN_TEXT_FOR_THE_MODEL_AFTER));
            }
            if groups.is_empty() {
                return Err(Refused::OldComputer);
            }
            Ok(sheet(id, words::INSTRUCTIONS, groups))
        }
        ("file", key) => {
            let t = file(c, key).await?;
            let name = title(&t);
            let mut items = vec![];
            if let Some(meta) = optional(get(c, "instructions/getHarnessMeta").await)? {
                items.push(switch("enabled", words::ENABLED, !files::off(&meta).contains(&t.key)));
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
            let l = layer(c, key).await?;
            let ok = l.problem.is_none();
            let mut items = vec![switch("enabled", words::ENABLED, l.enabled).enabled(ok)];
            let mut brought = None;
            if l.can_bring {
                let (skills, plugins) = (subjects::skills(c).await?, subjects::plugins(c).await?);
                items.push(content(&l, &skills, &plugins).enabled(ok));
                brought = Some(group(words::PLUGINS, plugin_switches(&l, &plugins, ok)).help(words::SKILLS_MCP_SERVERS_AND_HOOKS_OF_THE));
            }
            if l.skill.is_none() {
                let title = if l.can_bring { words::OWN_TEXT } else { words::INSTRUCTION_CONTENT };
                items.push(written("body", title, &l.body, true).hint(words::ENTER_INSTRUCTIONS_TO_APPLY_TO_THIS_MODEL).enabled(ok));
            }
            let end = group("", vec![delete(&l.id)]);
            Ok(sheet(id, own(&l.id), [group("", items)].into_iter().chain(brought).chain([end]).collect()))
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
                ("enabled", On(on)) => {
                    let off = files::off(&get(c, "instructions/getHarnessMeta").await?);
                    ("instructions/saveHarnessMeta", json!({"input":{"disabledBlocks":files::switched(off,key,on)}}))
                }
                _ => return Err(invalid()),
            }
        }
        ("layer", key) => {
            let mut l = layer(c, key).await?;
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
                        l.plugins.retain(|held| held != id);
                        l.plugins.extend(on.then(|| id.to_owned()));
                    }
                    _ => return Err(invalid()),
                }
                if !l.has_content() {
                    return Err(invalid());
                }
                ("instructions/savePromptLayer", json!({"input":l.input(Some(&l))}))
            }
        }
        _ => return Err(Refused::Gone),
    };
    call(c, method, params).await?;
    Ok(setting == "delete")
}
