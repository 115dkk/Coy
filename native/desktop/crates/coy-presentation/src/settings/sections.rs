use super::*;
use crate::models::Answers;
use SettingChange::*;
use mixdog_protocol::{
    command_rules::{CommandList, SECTION as COMMANDS},
    config::NotificationScope,
    ultracode::GUIDE,
};

pub(super) async fn read(c: Client<'_>, id: &str, title: &'static str) -> Result<SettingsPage> {
    let (category, subject) = part(id);
    match category {
        "auto" if subject.is_empty() => auto(c, auto_mode::AutoMode::read(Some(section(c, auto_mode::SECTION).await?))).await,
        "commands" if subject.is_empty() => {
            let shell = optional(get(c, "config/getSystemShell").await)?.as_ref().and_then(shell::choice);
            Ok(commands_page(shell, section(c, COMMANDS).await?))
        }
        "ultracode" => ultracode(id, subject, &section(c, ultra::SECTION).await?),
        "notifications" if subject.is_empty() => Ok(notify(title, &section(c, "notifications").await?)),
        _ => Err(Refused::Gone),
    }
}
async fn decisions(c: Client<'_>) -> Result<(Vec<crate::models::ModelChoice>, Vec<String>)> {
    Ok(optional(get(c, "autoMode/models").await)?.as_ref().map(auto_mode::decision_models).unwrap_or_default())
}
async fn auto(c: Client<'_>, mode: auto_mode::AutoMode) -> Result<SettingsPage> {
    use auto_mode::*;
    let two = mode.two_judges();
    let probability = mode.probability();
    let field = |field: &Field| written(field.path[1], field.title, mode.text(field), true).usual(field.own(probability)).help(field.help(probability));
    let on = switch("enabled", words::AUTO_MODE, mode.enabled()).help(words::EACH_CHECK_IS_ONE_MORE_REQUEST_TO_THE);
    let stages = one("stages", words::HOW_CALLS_ARE_JUDGED, if two { 2 } else { 1 }, [option(1, words::ONE_JUDGE), option(2, words::TWO_JUDGES)])
        .help(if two { words::THE_FIRST_JUDGE_LETS_PLAIN_CALLS_THROUGH } else { words::ONE_JUDGE_READS_EVERY_CALL_AND_DECIDES });
    let mut groups = vec![group("", vec![on]), group(words::JUDGES_AND_RULES, vec![stages])];
    let judge = mode.judge();
    if two {
        let (models, failed) = decisions(c).await?;
        let first = mode.first();
        let asked = first.as_ref().or(judge.as_ref());
        let answers = asked.and_then(|r| models.iter().find(|m| routes::matches_route(m, r))).map(|m| m.answers);
        let custom = asked.and_then(|r| r.provider.as_deref()).is_some_and(|p| p.starts_with("custom-"));
        let mut rows = vec![
            model("firstJudge", words::MODEL, first.as_ref(), Some(words::USE_THE_SECOND_JUDGE_S))
                .under((!failed.is_empty()).then(|| say(words::NO_LIST_OF_DECISION_MODELS_FROM_PROVIDERS).with("providers", failed.join(", ")))),
        ];
        // The regular picker lists chat models. Decision-only models are available here alone.
        if !models.is_empty() {
            let options = models.iter().map(|m| option(format!("{}/{}", m.provider, m.id), own(&m.name)));
            let chosen = first.as_ref().map(|r| format!("{}/{}", r.provider.as_deref().unwrap_or_default(), r.model)).unwrap_or_default();
            rows.push(one("decision", words::MODELS, chosen, options));
        }
        if asks_how_it_answers(answers, custom, probability) {
            rows.push(
                one(
                    "answer",
                    words::HOW_IT_ANSWERS,
                    if probability { PROBABILITY } else { WORDS },
                    [option(WORDS, words::YES_OR_NO), option(PROBABILITY, words::PROBABILITY)],
                )
                .help(words::DECISION_MODELS_SUCH_AS_JEV_ANSWER_WITH),
            );
        }
        if probability {
            let value = mode.pass_up_to();
            rows.push(
                item("passUpToPercent", words::LET_THROUGH_UP_TO, SettingKind::Number { value: value.into(), least: 0, most: 100 }).help(if value == 100 {
                    words::AT_100_EVERY_CALL_GOES_THROUGH_AND
                } else {
                    words::HOW_LIKELY_IT_MAY_BE_THAT_A
                }),
            );
        }
        rows.push(field(&FIELDS[CRITERIA]));
        groups.push(group(words::FIRST_JUDGE, rows).help(words::ITS_PROVIDER_RECEIVES_THE_CALL_S_ARGUMENTS));
    }
    let judge = model("judge", words::MODEL, judge.as_ref(), None)
        .under((mode.enabled() && judge.is_none()).then(|| say(words::CHOOSE_A_MODEL_WITHOUT_ONE_EVERY_CHECK)));
    let failure = one(
        "onJudgeFailure",
        words::WHEN_A_CHECK_FAILS,
        if mode.blocks_on_failure() { "block" } else { "allow" },
        [option("allow", words::GO_ON_AS_USUAL), option("block", words::BLOCK_THE_CALL)],
    )
    .help(words::THE_MODEL_DOES_NOT_ANSWER_IN_TIME);
    groups.push(group(if two { words::SECOND_JUDGE } else { words::JUDGE }, vec![judge, failure, field(&FIELDS[DENIAL])]));
    groups.push(group(words::RULES, FIELDS[..RULES].iter().map(field).collect()).help(words::ONE_RULE_A_LINE_IN_YOUR_OWN));
    Ok(sheet("auto", words::AUTO_MODE, groups))
}
async fn auto_patch(c: Client<'_>, id: &str, change: SettingChange) -> Result<Value> {
    use auto_mode::*;
    let empty = AutoMode::read(None);
    Ok(match (id, change) {
        ("enabled", On(on)) => json!({id:on}),
        ("stages", Chosen(s)) if matches!(s.as_str(), "1" | "2") => json!({id:if s=="1"{1}else{2}}),
        ("onJudgeFailure", Chosen(s)) if matches!(s.as_str(), "block" | "allow") => json!({id:s}),
        ("answer", Chosen(s)) if matches!(s.as_str(), WORDS | PROBABILITY) => json!({"firstJudge":{id:s}}),
        ("passUpToPercent", Amount(v)) => json!({"firstJudge":{id:v.clamp(0,100)}}),
        ("decision", Chosen(s)) => {
            let (models, _) = decisions(c).await?;
            let m = models.iter().find(|m| s == format!("{}/{}", m.provider, m.id)).ok_or(Refused::Gone)?;
            empty.with_route("firstJudge", Some(&routes::RoutePick::of(m, None))).with(&["firstJudge", "answer"], json!(PROBABILITY)).0
        }
        ("judge", Model(Some(m))) => empty.with_route(id, Some(&m.pick())).0,
        ("firstJudge", Model(m)) => {
            let pick = m.as_ref().map(ModelChoice::pick);
            let mut answer = WORDS;
            if let Some(p) = &pick
                && decisions(c).await?.0.iter().any(|m| routes::matches_route(m, &p.label()) && m.answers != Answers::Words)
            {
                answer = PROBABILITY;
            }
            empty.with_route(id, pick.as_ref()).with(&[id, "answer"], json!(answer)).0
        }
        (_, Text(text)) => {
            let field = FIELDS.iter().find(|f| f.path[1] == id).ok_or_else(invalid)?;
            if field.own.is_none() {
                section(c, SECTION).await?;
            }
            empty.with(&field.path, field.value(&text)).0
        }
        _ => return Err(invalid()),
    })
}
fn commands_page(shell: Option<Setting>, section: Value) -> SettingsPage {
    let rules = rules::Rules::read(Some(section));
    let groups = rules::LISTS.map(|list| {
        let w = commands::words(list);
        let entries = rules.entries(list).into_iter().filter_map(|e| Some(Entry { first: e.command?, second: e.message })).collect();
        let second = (list == CommandList::Deny).then(|| say(words::MESSAGE_FOR_THE_AGENT));
        let kind = SettingKind::Listed { entries, first: say(words::COMMAND), second, code: true };
        group("", vec![item(rules::name(list), w.title, kind).help(w.about)]).help(w.know)
    });
    let shell = shell.map(|shell| group(shell::GROUP, vec![shell]));
    sheet("commands", words::COMMANDS, shell.into_iter().chain(groups).collect())
}
fn command_patch(section: Value, id: &str, entries: Vec<Entry>, seen: Option<&[Entry]>) -> Result<Value> {
    let list = rules::LISTS.into_iter().find(|l| rules::name(*l) == id).ok_or_else(invalid)?;
    let rules = rules::Rules::read(Some(section));
    let mut old = rules.entries(list);
    let mut next = vec![];
    for (at, e) in entries.iter().enumerate() {
        let command = e.first.trim();
        if command.is_empty() {
            continue;
        }
        let same = old.iter().position(|r| r.command.as_deref() == Some(command));
        let was = same
            .or_else(|| {
                // A command that was written anew: its old words are those that stood in this row when the person saw it.
                let row = match seen {
                    Some(seen) => old.iter().position(|r| seen.get(at).is_some_and(|e| r.command.as_deref() == Some(e.first.trim()))),
                    None => old.iter().position(|r| r.at == at),
                }?;
                old[row].command.as_ref().is_some_and(|was| !entries.iter().any(|e| e.first.trim() == was)).then_some(row)
            })
            .map(|i| old.remove(i));
        next.push(rules::stored(list, was.as_ref().map(|r| &r.stored), command, e.second.trim()));
    }
    if let Some(seen) = seen {
        let news = old.iter().filter(|r| r.command.as_deref().is_some_and(|command| !command.is_empty() && !seen.iter().any(|e| e.first.trim() == command)));
        next.extend(news.map(|r| r.stored.clone()));
    }
    for (at, v) in rules.all(list).iter().enumerate() {
        if rules::command_of(list, v).is_none_or(|cmd| cmd.is_empty()) {
            next.insert(at.min(next.len()), v.clone());
        }
    }
    Ok(json!({id:next}))
}
fn scope_words(scope: &scope::Scope) -> Say {
    let lists = [&scope.families, &scope.models, &scope.providers];
    if lists.iter().all(|v| v.is_none()) {
        return say(words::ALL_MODELS);
    }
    if lists.into_iter().flatten().any(Vec::is_empty) {
        return say(words::NO_CONFIGURED_MODEL_MATCHES);
    }
    own(scope
        .families
        .iter()
        .flatten()
        .map(|f| scope::family_name(f))
        .chain(scope.models.iter().chain(&scope.providers).flatten().map(String::as_str))
        .collect::<Vec<_>>()
        .join(", "))
}
fn ultracode(id: &str, subject: &str, section: &Value) -> Result<SettingsPage> {
    use ultra::*;
    if subject == "new" {
        let mut page = single(
            id,
            words::ADD_DIRECTIVE,
            vec![written("text", words::TEXT, "", true).hint(words::FOR_EXAMPLE_HAVE_A_SECOND_AGENT_CHECK), press("add", words::ADD_DIRECTIVE)],
        );
        page.draft = true;
        return Ok(page);
    }
    if !subject.is_empty() {
        let entry = directives(section).get(subject.parse::<usize>().map_err(|_| Refused::Gone)?).ok_or(Refused::Gone)?;
        let d = Directive::read(entry);
        let setting = |key: &str| format!("{key}/{}", version(entry));
        let scope = if d.unclear { say(words::UNAVAILABLE) } else { scope_words(&d.scope) };
        return Ok(single(
            id,
            words::EDIT_DIRECTIVE,
            vec![
                written(&setting("text"), words::TEXT, d.text, true).hint(words::FOR_EXAMPLE_HAVE_A_SECOND_AGENT_CHECK),
                switch(&setting("enabled"), words::ENABLED, d.enabled),
                item("models", words::MODELS, SettingKind::Shown { says: scope }),
                press(&setting("delete"), words::DELETE).asks(words::DELETE_DIRECTIVE, words::THE_MODEL_NO_LONGER_GETS_THIS_TEXT, words::DELETE),
            ],
        ));
    }
    let switches = SWITCHES.iter().map(|s| switch(s.0, s.2, is_on(section, s)).help(s.3)).collect();
    let limits = BOUNDS
        .iter()
        .map(|b| {
            item(b.key, b.title, SettingKind::Number { value: b.of(section) as i64, least: 1, most: b.most as i64 }).help(say(b.help).with("most", b.most))
        })
        .collect();
    let mut guide_rows =
        vec![written("guide", words::GUIDE, guide(section).unwrap_or(GUIDE), true).usual(Some(GUIDE)).help(words::CLAUDE_MODELS_DO_NOT_GET_THIS_TEXT)];
    if guide(section).is_some() {
        guide_rows.push(press("reset", words::RESET_TO_DEFAULTS).asks(words::RESET_TO_DEFAULT, words::YOUR_GUIDE_IS_DELETED_AND_COY_S, words::RESET));
    }
    let mut rows: Vec<_> = directives(section)
        .iter()
        .enumerate()
        .map(|(at, entry)| {
            let d = Directive::read(entry);
            further(&format!("ultracode/{at}"), own(files::first_line(&d.text)), Some(if d.broken { say(words::UNAVAILABLE) } else { scope_words(&d.scope) }))
        })
        .collect();
    rows.push(further("ultracode/new", words::ADD_DIRECTIVE, None));
    Ok(sheet(
        id,
        words::ULTRACODE,
        vec![
            group("", switches),
            group(words::LIMITS, limits).help(words::A_RUN_WITH_A_HUNDRED_AGENTS_COSTS_ABOUT),
            group("", guide_rows),
            group(words::DIRECTIVES, rows).help(words::THE_AGENTS_OF_A_SCRIPT_DO_NOT_GET),
        ],
    ))
}
async fn ultra_patch(c: Client<'_>, subject: &str, key: &str, change: SettingChange) -> Result<(Value, bool)> {
    use ultra::*;
    if subject.is_empty() {
        let patch = match (key, change) {
            (_, On(on)) if SWITCHES.iter().any(|s| s.0 == key) => json!({key:on}),
            (_, Amount(n)) => {
                let b = BOUNDS.iter().find(|b| b.key == key).ok_or_else(invalid)?;
                json!({key:n.clamp(1,b.most as i64)})
            }
            ("guide", Text(s)) => json!({key:guide_value(&s)}),
            ("reset", Pressed) => json!({"guide":null}),
            _ => return Err(invalid()),
        };
        return Ok((patch, false));
    }
    let mut all = directives(&section(c, SECTION).await?).to_vec();
    if subject == "new" {
        let ("add", Filled(fields)) = (key, change) else { return Err(invalid()) };
        let text = field(&fields, "text");
        if text.is_empty() {
            return Err(invalid());
        }
        all.push(json!({"text":text,"enabled":true,"families":[],"models":[]}));
        return Ok((json!({"directives":all}), true));
    }
    let (key, was) = part(key);
    let at = all.iter().position(|e| version(e) == was).ok_or(Refused::Gone)?;
    let deleting = matches!(change, Pressed);
    if !all[at].is_object() {
        all[at] = json!({});
    }
    match (key, change) {
        ("delete", Pressed) => {
            all.remove(at);
        }
        ("text", Text(text)) if !text.trim().is_empty() => all[at][key] = json!(text.trim()),
        ("enabled", On(on)) => all[at][key] = json!(on),
        _ => return Err(invalid()),
    }
    Ok((json!({"directives":all}), deleting || at.to_string() != subject))
}
fn notify(title: &'static str, section: &Value) -> SettingsPage {
    use notifications::*;
    let saved = read(Some(section));
    let told = saved.scope != NotificationScope::Off;
    let choices = scopes(saved.scope).into_iter().map(|s| {
        let (k, t) = scope_name(s);
        option(k, t)
    });
    let mut events = vec![one("scope", words::NOTIFICATION_SCOPE, scope_name(saved.scope).0, choices)];
    events.extend(EVENTS.map(|(key, title, on)| switch(key, title, on(&saved.events)).enabled(told)));
    let q = saved.quiet_hours;
    let mut quiet = vec![switch("enabled", words::USE_QUIET_HOURS, q.enabled)];
    for ((key, title), time) in TIMES.into_iter().zip([&q.start, &q.end]) {
        quiet.push(item(key, title, SettingKind::Time { at: time.clone() }));
    }
    quiet.push(one("days", words::DAYS, wire(q.days), DAYS.map(|(d, t)| option(wire(d), t))).help(words::WHAT_COUNTS_IS_THE_DAY_ON_WHICH));
    quiet.push(switch("allowWaiting", words::STILL_NOTIFY_QUESTIONS_AND_APPROVALS, q.allow_waiting));
    for item in &mut quiet {
        item.enabled = told;
    }
    let mut quiet = group(words::QUIET_HOURS, quiet);
    if q.start == q.end {
        quiet = quiet.help(words::START_AND_END_ARE_THE_SAME_SO);
    }
    let here = vec![switch("taskbarFlash", words::TASKBAR_FLASH, saved.taskbar_flash).enabled(told), press("test", words::SEND_TEST_NOTIFICATION)];
    sheet("notifications", title, vec![group(words::WHAT_TO_NOTIFY, events), quiet, group(words::ON_THIS_PC, here)])
}
fn notification_patch(id: &str, change: SettingChange) -> Result<Value> {
    use notifications::*;
    Ok(match (id, change) {
        ("scope", Chosen(s)) if scopes(NotificationScope::Bots).iter().any(|v| scope_name(*v).0 == s) => json!({id:s}),
        ("days", Chosen(s)) if DAYS.iter().any(|(v, _)| wire(v) == s) => json!({"quietHours":{id:s}}),
        ("start" | "end", Text(s)) => json!({"quietHours":{id:clock(&s).ok_or_else(||Refused::Said(say(words::NOT_SAVED_WRITE_THE_TIME_LIKE_23)))?}}),
        ("enabled" | "allowWaiting", On(on)) => json!({"quietHours":{id:on}}),
        ("taskbarFlash", On(on)) => json!({id:on}),
        (_, On(on)) if EVENTS.iter().any(|e| e.0 == id) => json!({"events":{id:on}}),
        _ => return Err(invalid()),
    })
}
pub(super) async fn write(c: Client<'_>, category: &str, subject: &str, key: &str, change: SettingChange, seen: Option<&SettingsPage>) -> Result<bool> {
    let (section_name, patch, back) = match category {
        "auto" => (auto_mode::SECTION, auto_patch(c, key, change).await?, false),
        "commands" if key == shell::KEY => {
            let Chosen(program) = change else { return Err(invalid()) };
            call(c, "config/setSystemShell", json!({"input":{key:program}})).await?;
            return Ok(false);
        }
        "commands" => {
            let Entries(entries) = change else { return Err(invalid()) };
            let seen = match held(seen, key) {
                Some(SettingKind::Listed { entries, .. }) => Some(entries.as_slice()),
                _ => None,
            };
            (COMMANDS, command_patch(section(c, COMMANDS).await?, key, entries, seen)?, false)
        }
        "ultracode" => {
            let (patch, back) = ultra_patch(c, subject, key, change).await?;
            (ultra::SECTION, patch, back)
        }
        "notifications" if key == "test" && change == Pressed => {
            if call(c, "notify/test", json!({"target":"pc"})).await?["ok"] != true {
                return Err(Refused::Said(say(words::COULD_NOT_SEND_THE_TEST_NOTIFICATION)));
            }
            return Ok(false);
        }
        "notifications" => ("notifications.devices.pc", notification_patch(key, change)?, false),
        _ => return Err(invalid()),
    };
    merge(c, section_name, patch).await?;
    Ok(back)
}
