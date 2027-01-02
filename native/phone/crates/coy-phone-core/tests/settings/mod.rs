//! Pages through the real phone connection, including the contract's outgoing field check.
use super::*;
use mixdog_protocol::config::keys::{
    DESKTOP_SESSION_AUTO_ARCHIVE_DAYS as ARCHIVE, DESKTOP_SESSION_AUTO_DELETE_CHECKPOINTS as COPIES, DESKTOP_SESSION_AUTO_DELETE_DAYS as DELETE,
};

use coy_phone_core::settings::{Entry, ModelChoice, Refused, Setting, SettingChange::*, SettingKind, SettingsPage, words};

fn find<'a>(page: &'a SettingsPage, key: &str) -> &'a Setting {
    page.groups.iter().flat_map(|g| &g.items).find(|s| s.id.split('/').next() == Some(key) || s.id == key).unwrap_or_else(|| panic!("{}: no {key}", page.id))
}
fn recorded(method: &str, params: &Value) -> Value {
    match method {
        "config/read" => json!({"config":{
          "autoMode":{"stages":2,"firstJudge":{"answer":"probability"}},
          "commandRules":{"deny":[{"command":"git push","message":"ask","future":3}],"extra":42},
          "ultracode":{"atOnce":999,"word":"broken","directives":[{"id":"one","text":"Review it","extra":true}]},
          "contextWindow":{"default":300000},"notifications":{"devices":{"pc":{"scope":"off"}}}
        }}),
        "config/getProfile" => json!({"title":"A","languages":[{"id":"system","label":"System (locale)"}]}),
        "config/getOutputStyle" => json!({"styles":[{"id":"extreme-minimal","label":"Extreme Minimal"}]}),
        "config/getNetworkProxy" => json!({"mode":"off"}),
        "config/getSystemShell" => json!({"command":"coy-bash","effective":"coy-bash","coyBashAvailable":true,"installed":["pwsh.exe","powershell.exe"]}),
        "config/getToolModuleSettings" => json!({"instructionFiles":"claude"}),
        "config/getPromptCacheSettings" => {
            json!({"rule":"share","share":5,"keep":true,"before":"refresh","whenGone":"leave","beforeApplies":true,"whenGoneApplies":true})
        }
        "config/getWhenStopped" => json!({"by":"nobody","unread":false}),
        "config/getCompactionSettings" => json!({"auto":false}),
        "agent/getLeadHomeRoute" => json!({"provider":"p"}),
        "autoMode/models" => json!({"models":[{"provider":"p","id":"decide","name":"Decision"}]}),
        "instructions/listInstructionFiles" if params["group"] == "shared" => {
            json!([{"group":"shared","id":"25-editing","body":"new","defaultBody":"original","userOverride":true,"revision":"rev"}])
        }
        "instructions/listInstructionFiles" => json!([]),
        "instructions/getInstructionFile" => json!({"body":"Coy"}),
        "instructions/getOutputStyle" => json!({
            "group":"outputStyle", "id":"chosen", "label":"Output style", "kind":"simple", "body":"Keep it short.", "revision":"style1",
            "kinds":[{"id":"simple","label":"Simple","description":"Short answers","body":"Keep it short.","own":false},
                     {"id":"own","label":"Own text","description":"","body":"My way.","own":true}]
        }),
        "instructions/getHarnessMeta" => json!({"disabledBlocks":["other"]}),
        "instructions/listPromptLayers" => json!({"layers":[
            {"id":"mine","body":"go","models":["m"],"revision":"r"},
            {"id":"claude","body":"Old words.","families":["claude"],"revision":"r","skill":"global:notes","plugins":["gone"]}
        ]}),
        "agent/getAgentDefinition" => json!({"id":"worker","name":"Worker","body":"Work","userOverride":true}),
        "mcp/mcpStatus" => {
            json!({"servers":[{"name":"issues","status":"connected","configured":true,"transport":"http","oauth":{"signedIn":true},"error":"private","headers":{"private":"private"},"env":{"private":"private"}}]})
        }
        "skills/skillsStatus" => {
            let of = |name: &str, tool: &str, on: bool| {
                json!({"key":format!("builtin:{name}"),"name":name,"sourceKey":"builtin","switchable":false,"state":if on { "inUse" } else { "off" },
                    "offBy":(!on).then_some("feature"),"toolDependencies":[{"type":"tool","value":tool}]})
            };
            json!({"skills":[
                {"key":"global:notes","name":"notes","sourceKey":"global","editable":true,"switchable":true},
                of("code-tidy", "tidy", false), of("computer-use", "computer", false), of("docx", "office", false), of("image", "media", true), of("pdf", "office", false)
            ]})
        }
        "skills/skillContent" => json!({"content":"A note."}),
        "plugins/pluginsStatus" => json!({"plugins":[{"id":"mine","version":"1.0"}]}),
        "memory/readEntries" => memories(&["Speaks Korean", "Uses Rust"], &["Releases from main"]),
        "storage/getStorageSummary" => json!({"totalBytes":1200000,"safeBytes":34000,"safeCount":2,"measuring":false,"kinds":[
            {"kind":"worktrees","bytes":1100000,"measuring":false,"cleanable":true},
            {"kind":"other","bytes":100000,"measuring":false,"cleanable":false}
        ]}),
        "storage/listStorageItems" => {
            assert_eq!(params, &json!({"query":{"kind":"worktrees","limit":100}}));
            json!({"total":0,"totalBytes":0,"measuring":false,"items":[]})
        }
        _ => panic!("unexpected call {method}"),
    }
}
fn memories(everywhere: &[&str], coy: &[&str]) -> Value {
    let entries = |held: &[&str]| -> Vec<Value> { held.iter().enumerate().map(|(at, text)| json!({ "id": at + 1, "text": text })).collect() };
    json!({"enabled":true,"state":"ready","failure":null,"historyPaused":true,"groups":[
        {"project":null,"revision":format!("all{}", everywhere.len()),"entries":entries(everywhere)},
        {"project":"coy","name":"Coy","folder":"/home/a/coy","revision":"coy1","entries":entries(coy)}
    ]})
}
/// The computer can alter a list before a change, and the page is read again after the write.
async fn exchange(core: &mut Core, request: impl Future<Output = Result<SettingsPage, Refused>>, expected: Option<(&str, Value)>) -> SettingsPage {
    serve_settings(core, request, expected, false).await
}
async fn serve_settings(
    core: &mut Core,
    request: impl Future<Output = Result<SettingsPage, Refused>>,
    expected: Option<(&str, Value)>,
    old: bool,
) -> SettingsPage {
    let mut expected = expected;
    let serve = async {
        loop {
            let frame = core.next().await;
            let name = frame["method"].as_str().unwrap();
            let mut params = frame["params"].clone();
            if old && name == "instructions/getOutputStyle" {
                core.refuse(&frame, json!({"reason":"methodNotFound"}));
                continue;
            }
            let result = if name == "thread/list" {
                json!({"data":[]})
            } else if name == "ultracode/list" {
                json!({"runs":[]})
            } else if name == "app/subscribe" {
                json!({"subscription":subscription("snapshot",1)})
            } else if expected.as_ref().is_some_and(|e| e.0 == name) {
                params.as_object_mut().unwrap().remove("opId");
                assert_eq!(params, expected.take().unwrap().1, "{name}");
                json!({"ok":true})
            } else {
                recorded(name, &params)
            };
            core.answer(&frame, result);
        }
    };
    let page = tokio::select! {result=soon("settings",request)=>result.unwrap(),()=serve=>unreachable!()};
    assert_eq!(expected, None);
    page
}
#[tokio::test]
async fn a_stopped_cache_has_its_own_choice_under_the_refresh() {
    let (_net, phone, _app, mut core) = online().await;
    let page = exchange(&mut core, phone.settings_page("context"), None).await;
    for (key, title, first) in [("before", "Before the cache ends", "refresh"), ("whenStopped", "When renewal has stopped, before the cache ends", "leave")] {
        let choice = find(&page, key);
        assert_eq!((choice.title.text.as_str(), choice.enabled), (title, true));
        let SettingKind::OneOf { chosen, options } = &choice.kind else { panic!("{key}") };
        assert_eq!(chosen.as_deref(), Some(first));
        assert_eq!(options.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(), [first, "compact", "headEdits"]);
    }
    for (key, value) in [("whenStopped", "headEdits"), ("before", "compact")] {
        let change = phone.change_setting("context", key, Chosen(value.into()));
        exchange(&mut core, change, Some(("config/setPromptCacheSettings", json!({"input":{key:value}})))).await;
    }
}

#[tokio::test]
async fn a_followed_conversation_takes_the_settings_read_after_a_write() {
    let (_net, phone, mut app, mut core) = reading().await;
    let call = core.asked("config/getPromptCacheSettings").await;
    let mut first = recorded("config/getPromptCacheSettings", &Value::Null);
    first["whenGone"] = json!("headEdits");
    core.answer(&call, first);
    app.until("the choice before the write", |a| a.state.cache_settings.is_some()).await;
    let change = phone.change_setting("context", "whenGone", Chosen("leave".into()));
    let page = exchange(&mut core, change, Some(("config/setPromptCacheSettings", json!({"input":{"whenGone":"leave"}})))).await;
    assert!(page.prompt_cache.is_some());
    app.until("the choice after the write", |a| a.state.cache_settings == page.prompt_cache).await;
}

/// Whoever is not at the computer chooses from what it has, by its path.
#[tokio::test]
async fn a_shell_is_chosen_from_those_of_the_computer() {
    let (_net, phone, _app, mut core) = online().await;
    for shell in ["", "powershell.exe"] {
        let change = phone.change_setting("commands", "command", Chosen(shell.into()));
        let page = exchange(&mut core, change, Some(("config/setSystemShell", json!({"input":{"command":shell}})))).await;
        assert_eq!(page.id, "commands");
        assert_eq!(page.groups[0].items[0].id, "command", "before the lists");
    }
}

#[tokio::test]
async fn every_page_is_read_from_the_paired_computer() {
    let (_net, phone, _app, mut core) = online().await;
    core.tell("app", 1, "app/snapshot", json!({"sections":[{"section":"agents","revision":1,"value":[{"id":"worker","label":"Worker"}]}]}));
    let root = phone.settings_page("").await.unwrap();
    let order: Vec<_> = root.groups[0].items.iter().map(|item| item.id.as_str()).collect();
    let (person, model, acts) = (["general", "notifications"], ["context", "instructions", "memory", "agents", "ultracode"], ["auto", "commands", "mcp"]);
    assert_eq!(order, [&person[..], &model, &acts, &["skills", "plugins", "storage"]].concat());
    let mut pages = vec![];
    for category in &root.groups[0].items {
        let page = exchange(&mut core, phone.settings_page(&category.id), None).await;
        assert_eq!(page.title, category.title);
        let links: Vec<_> = page
            .groups
            .iter()
            .flat_map(|g| &g.items)
            .filter_map(|s| match &s.kind {
                SettingKind::Further { page, .. } => Some(page.clone()),
                _ => None,
            })
            .collect();
        pages.push(page);
        for id in links {
            pages.push(exchange(&mut core, phone.settings_page(&id), None).await);
        }
    }
    let page = |id: &str| pages.iter().find(|p| p.id == id).unwrap_or_else(|| panic!("missing page: {id}"));
    let titles = |id: &str| page(id).groups.iter().filter_map(|group| Some(group.title.as_ref()?.text.as_str())).collect::<Vec<_>>();
    assert_eq!(titles("general"), ["About you", "Network"]);
    assert_eq!(titles("context"), ["Context size", "Compaction", "Prompt cache"]);
    assert!(!find(page("context"), "onModelChange").enabled);
    assert!(matches!(&find(page("context"),"contextWindow").kind,SettingKind::OneOf{options,..} if options.len()==5));
    assert!(matches!(&find(page("commands"),"command").kind,SettingKind::OneOf{chosen:Some(shell),options} if shell=="coy-bash" && options.len()==4));
    assert!(matches!(&find(page("auto"),"decision").kind,SettingKind::OneOf{options,..} if options[0].id=="p/decide"));
    assert!(matches!(&find(page("commands"),"deny").kind,SettingKind::Listed{entries,..} if entries[0].second=="ask"));
    assert!(matches!(find(page("ultracode"), "atOnce").kind, SettingKind::Number { value: 8, .. }));
    assert!(find(page("ultracode/0"), "delete").asks.is_some());
    assert!(matches!(&find(page("instructions/file/shared/25-editing"),"body").kind,SettingKind::Written{usual:Some(s),..} if s=="original"));
    assert!(find(page("instructions/layer/mine"), "delete").asks.is_some());
    assert!(!find(page("agents/worker"), "fallback").enabled);
    assert_eq!(
        page("agents").groups.iter().flat_map(|group| &group.items).map(|item| item.id.as_str()).collect::<Vec<_>>(),
        ["agents/worker", "by", "route", "quotaAutoResume"]
    );
    assert!(page("mcp/new").draft);
    assert!(!json!(page("mcp/issues")).to_string().contains("private"));
    assert!(find(page("mcp/issues"), "remove").asks.is_some());
    assert!(find(page("plugins/mine"), "remove").asks.is_some());
    assert!(matches!(&find(page("skills/global:notes"),"body").kind,SettingKind::Written{text,..} if text=="A note."));
    let skills = page("skills").groups.iter().map(|group| {
        let items: Vec<_> = group.items.iter().map(|item| item.id.as_str()).collect();
        (group.title.as_ref().unwrap().text.as_str(), items)
    });
    let of_coy = [
        ("My skills", vec!["skills/global:notes"]),
        ("Built-in", vec!["skills/builtin:code-tidy"]),
        ("Documents", vec!["office", "skills/builtin:docx", "skills/builtin:pdf"]),
        ("Images and video", vec!["media", "skills/builtin:image"]),
    ];
    assert_eq!(skills.collect::<Vec<_>>(), of_coy);
    assert_eq!(find(page("skills"), "office").kind, SettingKind::Switch { on: false });
    assert_eq!(find(page("skills/builtin:docx"), "enabled").title.text, "Documents");
    assert!(!find(page("notifications"), "finished").enabled);
    let storage = page("storage");
    assert_eq!(storage.title.text, "Settings: Storage");
    assert!(matches!(&find(storage,"total").kind, SettingKind::Shown { says } if says.own && says.text=="1.2 MB"));
    let clean = find(storage, "clean");
    assert_eq!(clean.kind, SettingKind::Press { danger: false });
    assert_eq!(clean.title.given, [("name".into(), "34 KB".into())]);
    assert_eq!(clean.under.as_ref().unwrap().text, "Items no longer needed");
    let ask = clean.asks.as_ref().unwrap();
    assert_eq!(ask.what.text, "Items no longer needed: {{size}}");
    assert_eq!(ask.what.given, [("size".into(), "34 KB".into())]);
    assert_eq!(storage.groups[1].items[0].title.text, "Worktrees");
    assert!(matches!(&storage.groups[1].items[1].kind,SettingKind::Shown { says } if says.text=="100 KB"));
    assert_eq!(storage.groups[2].title.as_ref().unwrap().text, "Sessions");
    assert_eq!(page("storage/worktrees").groups[0].under.as_ref().unwrap().text, "No items to delete.");
    fn marked(value: &Value) {
        match value {
            Value::Object(obj) => {
                if value["own"] == false {
                    let key = value["text"].as_str().unwrap();
                    assert!(words::ALL.contains(&key), "{key}");
                }
                obj.values().for_each(marked)
            }
            Value::Array(v) => v.iter().for_each(marked),
            _ => {}
        }
    }
    marked(&json!(pages));
}
#[tokio::test]
async fn the_agents_are_waited_for_right_after_the_connection_stands() {
    let (_net, phone, _app, mut core) = online().await;
    let (page, ()) = tokio::join!(soon("the agents", phone.settings_page("agents")), async {
        tokio::task::yield_now().await;
        core.tell("app", 1, "app/snapshot", json!({"sections":[{"section":"agents","revision":1,"value":[{"id":"worker","label":"Worker"}]}]}));
        for method in ["config/getWhenStopped", "config/read"] {
            let call = core.asked(method).await;
            core.answer(&call, recorded(method, &Value::Null));
        }
    });
    assert_eq!(page.unwrap().groups[0].items.len(), 1);
}
#[tokio::test]
async fn changes_only_name_what_changed_and_read_the_page_again() {
    let (_net, phone, _app, mut core) = online().await;
    let model = ModelChoice { provider: "p".into(), model: "m".into(), effort: Some("high".into()) };
    let cases = [
        ("auto", "enabled", On(true), "autoMode", json!({"enabled":true})),
        ("auto", "judge", Model(Some(model)), "autoMode", json!({"judge":{"provider":"p","model":"m","effort":"high"}})),
        ("auto", "denialAnswer", Text("".into()), "autoMode", json!({"judge":{"denialAnswer":null}})),
        ("ultracode", "atOnce", Amount(400), "ultracode", json!({"atOnce":16})),
        ("context", "contextWindow", Chosen("max".into()), "contextWindow", json!({"default":"max"})),
        (
            "commands",
            "deny",
            Entries(vec![Entry { first: "git push".into(), second: "later".into() }]),
            "commandRules",
            json!({"deny":[{"command":"git push","message":"later","future":3}]}),
        ),
        ("notifications", "start", Text("8:00".into()), "notifications.devices.pc", json!({"quietHours":{"start":"08:00"}})),
    ];
    for (id, key, change, path, value) in cases {
        let expected = json!({"path":path,"mode":"mergePatch","value":value});
        let page = exchange(&mut core, phone.change_setting(id, key, change), Some(("config/value/write", expected))).await;
        assert_eq!(page.id, id);
        if id == "auto" {
            assert_eq!(find(&page, "enabled").kind, SettingKind::Switch { on: false }, "the answer is not optimistic");
        }
    }
    let others = [
        ("agents", "by", Chosen("provider".into()), "config/setWhenStopped", json!({"input":{"by":"provider"}})),
        ("agents", "quotaAutoResume", On(false), "config/value/write", json!({"path":"quotaAutoResume","value":false})),
        ("context", "auto", On(true), "config/setCompactionSettings", json!({"input":{"auto":true}})),
        ("storage", ARCHIVE, Chosen("30".into()), "config/value/write", json!({"path":ARCHIVE,"value":30})),
        ("storage", COPIES, On(false), "config/value/write", json!({"path":COPIES,"value":false})),
        ("skills", "office", On(true), "config/installBuiltinFeature", json!({"name":"office"})),
        ("skills", "media", On(false), "config/setBuiltinToolEnabled", json!({"name":"media","enabled":false})),
        ("skills/builtin:docx", "enabled", On(false), "config/setBuiltinToolEnabled", json!({"name":"office","enabled":false})),
        ("skills/builtin:code-tidy", "enabled", On(true), "config/installBuiltinFeature", json!({"name":"tidy"})),
    ];
    core.tell("app", 1, "app/snapshot", json!({"sections":[{"section":"agents","revision":1,"value":[{"id":"worker","label":"Worker"}]}]}));
    for (id, key, change, method, params) in others {
        let page = exchange(&mut core, phone.change_setting(id, key, change), Some((method, params))).await;
        assert_eq!(page.id, id);
    }
    let never = phone.change_setting("storage", ARCHIVE, Chosen("3".into())).await;
    assert!(matches!(never, Err(Refused::Said(_))), "the core has no such period");
    let draft = Filled(vec![("command".into(), "node 'my script.js'".into()), ("name".into(), "issues".into())]);
    let input = json!({"input":{"name":"issues","command":"node","args":["my script.js"]}});
    let page = exchange(&mut core, phone.change_setting("mcp/new", "add", draft), Some(("mcp/addMcpServer", input))).await;
    assert_eq!(page.id, "mcp");
    let params = json!({"name":"issues"});
    exchange(&mut core, phone.change_setting("mcp/issues", "reconnect", Pressed), Some(("mcp/reconnectMcp", params))).await;
}
/// The computer's window added a command while the list was open on the phone. It is neither lost nor taken for the one that was written anew.
#[tokio::test]
async fn a_command_added_at_the_computer_meanwhile_stays() {
    let (_net, phone, _app, mut core) = online().await;
    let entry = |first: &str| Entry { first: first.into(), second: String::new() };
    let cases = [
        (vec![entry("git push --force")], json!([{"command":"git push --force","future":3},{"command":"rm"}])),
        (vec![], json!([{"command":"rm"}])),
        (vec![entry("git push"), entry("dd")], json!([{"command":"git push","future":3},{"command":"dd"},{"command":"rm"}])),
    ];
    for (entries, kept) in cases {
        exchange(&mut core, phone.settings_page("commands"), None).await;
        let request = phone.change_setting("commands", "deny", Entries(entries));
        let (answer, ()) = tokio::join!(soon("a list", request), async {
            let read = core.asked("config/read").await;
            core.answer(&read, json!({"config":{"commandRules":{"deny":[{"command":"rm"},{"command":"git push","message":"ask","future":3}]}}}));
            let write = core.asked("config/value/write").await;
            assert_eq!(write["params"]["value"], json!({"deny":kept}));
            core.answer(&write, json!({"ok":true}));
            for method in ["config/getSystemShell", "config/read"] {
                let again = core.asked(method).await;
                core.answer(&again, recorded(method, &json!({})));
            }
        });
        answer.unwrap();
    }
}
#[tokio::test]
async fn the_style_is_chosen_edited_and_switched_among_instructions() {
    let (_net, phone, _app, mut core) = online().await;
    let general = exchange(&mut core, phone.settings_page("general"), None).await;
    assert!(!general.groups.iter().flat_map(|g| &g.items).any(|s| s.id == "style"));
    let page = exchange(&mut core, phone.settings_page("instructions"), None).await;
    let id = "instructions/style";
    let working = page.groups.iter().find(|g| g.title.as_ref().is_some_and(|title| title.text == words::WAY_OF_WORKING)).unwrap();
    let first = working.items.first().unwrap();
    assert_eq!(first.id, id);
    assert!(matches!(&first.kind, SettingKind::Further { says: Some(s), .. } if s.text == "Simple"));
    let page = exchange(&mut core, phone.settings_page(id), None).await;
    assert_eq!(find(&page, "enabled").kind, SettingKind::Switch { on: true });
    assert!(matches!(&find(&page, "kind").kind, SettingKind::OneOf { chosen: Some(s), options }
        if s == "simple" && options[0].under.as_ref().unwrap().text == "Short answers"));
    assert!(matches!(&find(&page, "body").kind, SettingKind::Written { text, lines: true, .. } if text == "Keep it short."));
    let choose = phone.change_setting(id, "kind", Chosen("own".into()));
    exchange(&mut core, choose, Some(("thread/setOutputStyle", json!({"value":"own"})))).await;
    let write = phone.change_setting(id, "body", Text("Be exact.".into()));
    let saved = json!({"input":{"body":"Be exact.","expectedRevision":"style1"}});
    exchange(&mut core, write, Some(("instructions/saveOutputStyle", saved))).await;
    let switch = phone.change_setting(id, "enabled", On(false));
    let off = json!({"input":{"disabledBlocks":["other","outputStyle/chosen"]}});
    exchange(&mut core, switch, Some(("instructions/saveHarnessMeta", off))).await;
    let (answer, ()) = tokio::join!(soon("refused", phone.change_setting(id, "body", Text("mine".into()))), async {
        let read = core.asked("instructions/getOutputStyle").await;
        let mut changed = recorded("instructions/getOutputStyle", &Value::Null);
        changed["body"] = json!("Changed elsewhere.");
        core.answer(&read, changed);
    });
    assert!(matches!(answer, Err(Refused::Said(s)) if s.text == words::THE_FILE_CHANGED_ELSEWHERE_WHILE_THIS_EDIT));
}

#[tokio::test]
async fn an_older_computer_still_offers_its_styles_in_general() {
    let (_net, phone, _app, mut core) = online().await;
    let instructions = serve_settings(&mut core, phone.settings_page("instructions"), None, true).await;
    assert!(!instructions.groups.iter().flat_map(|g| &g.items).any(|s| s.id == "instructions/style"));
    let general = serve_settings(&mut core, phone.settings_page("general"), None, true).await;
    assert!(matches!(&find(&general, "style").kind, SettingKind::OneOf { options, .. } if options[0].id == "extreme-minimal"));
    let choose = phone.change_setting("general", "style", Chosen("extreme-minimal".into()));
    serve_settings(&mut core, choose, Some(("thread/setOutputStyle", json!({"value":"extreme-minimal"}))), true).await;
}

/// Coy's own words are not kept as a copy: the file goes on with what Coy ships later.
#[tokio::test]
async fn an_instruction_that_says_what_coy_ships_is_reset() {
    let (_net, phone, _app, mut core) = online().await;
    let page = "instructions/file/shared/25-editing";
    exchange(&mut core, phone.settings_page(page), None).await;
    let reset = json!({"group":"shared","id":"25-editing","expectedRevision":"rev"});
    exchange(&mut core, phone.change_setting(page, "body", Text("original\n".into())), Some(("instructions/resetInstructionFile", reset))).await;
}
/// Another kind of files is read, and the one that is read already goes on.
#[tokio::test]
async fn which_instruction_files_are_read_is_switched_one_by_one() {
    let (_net, phone, _app, mut core) = online().await;
    let page = exchange(&mut core, phone.settings_page("instructions"), None).await;
    let on = |key: &str| page.groups.iter().flat_map(|group| &group.items).any(|item| item.id == key && matches!(item.kind, SettingKind::Switch { on: true }));
    assert!(on("reads/claude") && !on("reads/agents"));
    let set = |mode: &str| Some(("instructions/setInstructionFiles", json!({ "mode": mode })));
    exchange(&mut core, phone.change_setting("instructions", "reads/agents", On(true)), set("all")).await;
    exchange(&mut core, phone.change_setting("instructions", "reads/claude", On(false)), set("off")).await;
}
/// What was written at the computer after the page came is not written over, until the person has seen it.
#[tokio::test]
async fn a_text_that_was_changed_at_the_computer_meanwhile_is_not_written_over() {
    let (_net, phone, _app, mut core) = online().await;
    let (page, key) = ("instructions/file/shared/25-editing", "body");
    let files = |body: &str| json!([{"group":"shared","id":"25-editing","body":body,"defaultBody":"original","userOverride":true,"revision":"later"}]);
    exchange(&mut core, phone.settings_page(page), None).await;
    let (answer, ()) = tokio::join!(soon("refused", phone.change_setting(page, key, Text("mine".into()))), async {
        let read = core.asked("instructions/listInstructionFiles").await;
        core.answer(&read, files("theirs"));
    });
    assert!(matches!(answer, Err(Refused::Said(s)) if s.text == words::THE_FILE_CHANGED_ELSEWHERE_WHILE_THIS_EDIT));
    // Read again, it is theirs that the person sees, and then their own holds.
    let (seen, ()) = tokio::join!(soon("read again", phone.settings_page(page)), async {
        let read = core.asked("instructions/listInstructionFiles").await;
        core.answer(&read, files("theirs"));
        let meta = core.asked("instructions/getHarnessMeta").await;
        core.answer(&meta, json!({}));
    });
    assert!(matches!(&find(&seen.unwrap(), key).kind, SettingKind::Written { text, .. } if text == "theirs"));
    let (answer, ()) = tokio::join!(soon("written", phone.change_setting(page, key, Text("mine".into()))), async {
        let read = core.asked("instructions/listInstructionFiles").await;
        core.answer(&read, files("theirs"));
        let write = core.asked("instructions/saveInstructionFile").await;
        assert_eq!((&write["params"]["input"]["body"], &write["params"]["input"]["expectedRevision"]), (&json!("mine"), &json!("later")));
        core.answer(&write, json!({"ok":true}));
        let read = core.asked("instructions/listInstructionFiles").await;
        core.answer(&read, files("mine"));
        let meta = core.asked("instructions/getHarnessMeta").await;
        core.answer(&meta, json!({}));
    });
    answer.unwrap();
}
/// ADR 0046. A computer that does not know of it is sent nothing of it: the text "mine" is of one.
#[tokio::test]
async fn the_instructions_for_a_model_can_be_a_skill_and_hold_plugins() {
    let (_net, phone, _app, mut core) = online().await;
    let id = "instructions/layer/claude";
    let page = exchange(&mut core, phone.settings_page(id), None).await;
    assert!(matches!(&find(&page,"skill").kind,SettingKind::OneOf{chosen:Some(key),options} if key=="global:notes" && options[0].id.is_empty()));
    assert!(!page.groups.iter().flat_map(|g| &g.items).any(|s| s.id == "body"), "the text in the file is not sent");
    let on = |id: &str| matches!(find(&page, id).kind, SettingKind::Switch { on: true });
    assert_eq!((on("plugin/mine"), on("plugin/gone")), (false, true));
    let sent = |skill: Value, plugins: Value| {
        json!({"input":{"id":"claude","previousId":"claude","enabled":true,"families":["claude"],"models":null,"providers":null,"body":"Old words.",
            "skill":skill,"plugins":plugins,"expectedRevision":"r"}})
    };
    for (setting, change, params) in [
        ("plugin/mine", On(true), sent(json!("global:notes"), json!(["gone", "mine"]))),
        ("plugin/gone", On(false), sent(json!("global:notes"), Value::Null)),
        ("skill", Chosen(String::new()), sent(Value::Null, json!(["gone"]))),
    ] {
        exchange(&mut core, phone.change_setting(id, setting, change), Some(("instructions/savePromptLayer", params))).await;
    }
    let old = exchange(&mut core, phone.settings_page("instructions/layer/mine"), None).await;
    assert!(!old.groups.iter().flat_map(|g| &g.items).any(|s| s.id == "skill" || s.id.starts_with("plugin/")));
    let kept =
        json!({"input":{"id":"mine","previousId":"mine","enabled":false,"families":null,"models":["m"],"providers":null,"body":"go","expectedRevision":"r"}});
    exchange(&mut core, phone.change_setting(&old.id, "enabled", On(false)), Some(("instructions/savePromptLayer", kept))).await;
}
#[tokio::test]
async fn a_directive_that_went_away_is_not_the_one_now_in_its_place() {
    let (_net, phone, _app, mut core) = online().await;
    let page = exchange(&mut core, phone.settings_page("ultracode/0"), None).await;
    let request = phone.change_setting(&page.id, &find(&page, "delete").id, Pressed);
    let (answer, ()) = tokio::join!(soon("gone", request), async {
        let call = core.asked("config/read").await;
        core.answer(&call, json!({"config":{"ultracode":{"directives":[{"id":"two","text":"other"}]}}}));
    });
    assert!(matches!(answer, Err(Refused::Gone)));
}
#[tokio::test]
async fn old_computers_and_coded_refusals_never_repeat_the_computers_message() {
    let (_net, phone, _app, mut core) = online().await;
    for (reason, code) in [("methodNotFound", ""), ("permissionDenied", ""), ("domainError", "REMOTE_DESKTOP_ONLY"), ("domainError", "configNoAccess")] {
        let (answer, ()) = tokio::join!(phone.settings_page("auto"), async {
            let call = core.asked("config/read").await;
            core.refuse(&call, json!({"reason":reason,"code":code,"message":"private"}));
        });
        if code == "configNoAccess" {
            assert!(matches!(answer,Err(Refused::Said(s)) if s.text==words::COY_MAY_NOT_WRITE_TO_ITS_SETTINGS));
        } else {
            assert!(matches!(answer, Err(Refused::OldComputer)));
        }
    }
}

const LIST: &str = "storage/listStorageItems";
const TREE: &str = "storage/item/worktrees/tree/a";

fn tree() -> Value {
    json!({"id":"tree/a","subject":"a","kind":"worktrees","name":"fix","bytes":1100000,"measuring":false,"safe":false,
           "detail":{"ownerTitle":"Fix the login","projectPath":"/projects/app"}})
}
fn listed(items: &[Value]) -> Value {
    json!({"items":items,"total":items.len(),"totalBytes":1100000,"measuring":false})
}
async fn storage(
    core: &mut Core,
    request: impl Future<Output = Result<SettingsPage, Refused>>,
    calls: impl IntoIterator<Item = (&'static str, Value, Value)>,
) -> Result<SettingsPage, Refused> {
    let mut calls = calls.into_iter().peekable();
    let serve = async {
        while let Some((method, _, _)) = calls.peek() {
            let mut frame = core.asked(method).await;
            let (method, expected, result) = calls.next().unwrap();
            let params = &mut frame["params"];
            if matches!(method, "storage/cleanStorage" | "storage/cancelStorageClean") {
                assert!(params.as_object_mut().unwrap().remove("opId").unwrap().is_string());
            }
            assert_eq!(params, &expected, "{method}");
            core.answer(&frame, result);
        }
        let unexpected = core.next().await;
        panic!("unexpected call {unexpected}");
    };
    let page = tokio::select! {result=soon("storage",request)=>result,()=serve=>unreachable!()};
    assert_eq!(calls.next(), None);
    page
}
#[tokio::test]
async fn storage_lists_the_largest_first_and_explains_what_cannot_go() {
    let (_net, phone, _app, mut core) = online().await;
    let mut busy = tree();
    busy["id"] = json!("b");
    busy["name"] = json!("");
    busy["detail"] = json!({"owner":"orphan"});
    busy["inUse"] = json!("running");
    busy["bytes"] = json!(44);
    let mut items = listed(&[tree(), busy]);
    items["total"] = json!(12);
    let calls = [(LIST, json!({"query":{"kind":"worktrees","limit":100}}), items)];
    let page = storage(&mut core, phone.settings_page("storage/worktrees"), calls).await.unwrap();
    let group = &page.groups[0];
    assert_eq!(group.items.len(), 2);
    assert!(group.items[0].title.own);
    assert!(matches!(&group.items[0].kind,SettingKind::Further { page, says:Some(s) } if page==TREE && s.text=="1.1 MB"));
    assert_eq!(group.items[1].title.text, "Deleted conversation");
    assert!(!group.items[1].title.own);
    assert!(matches!(&group.items[1].kind,SettingKind::Shown { says } if says.text=="44 B"));
    assert_eq!(group.items[1].under.as_ref().unwrap().text, "In use");
    let hint = group.under.as_ref().unwrap();
    assert_eq!(hint.text, "Storage: and {{n}} more");
    assert_eq!(hint.given, [("n".into(), "10".into())]);
}

const PREVIEW: &str = "storage/previewStorageClean";
fn loss(stamp: &str) -> Value {
    json!({"id":"tree/a","uncommitted":2,"copies":[".env"],"files":["src/a"],"unmerged":3,"stamp":stamp})
}
fn lookup() -> (&'static str, Value, Value) {
    (LIST, json!({"query":{"kind":"worktrees","limit":500}}), listed(&[tree()]))
}
fn preview(losses: Value) -> (&'static str, Value, Value) {
    (PREVIEW, json!({"input":{"ids":["tree/a"]}}), json!({"count":1,"bytes":1100000,"losses":losses}))
}
#[tokio::test]
async fn storage_finds_the_exact_item_and_names_the_work_at_stake() {
    let (_net, phone, _app, mut core) = online().await;
    let mut other = tree();
    other["id"] = json!("tree");
    let mut first = listed(&[other]);
    first["total"] = json!(2);
    first["nextCursor"] = json!("next");
    let mut second = lookup();
    second.1["query"]["cursor"] = json!("next");
    let calls = [(LIST, lookup().1, first), second, preview(json!([loss("a/b")]))];
    let page = storage(&mut core, phone.settings_page(TREE), calls).await.unwrap();
    assert_eq!(page.title.text, "fix");
    assert!(page.title.own);
    for (key, text) in [("size", "1.1 MB"), ("conversation", "Fix the login"), ("project", "/projects/app"), ("uncommitted", "2"), ("unmerged", "3")] {
        assert!(matches!(&find(&page,key).kind,SettingKind::Shown { says } if says.own && says.text==text));
    }
    let lost = &page.groups[1];
    assert_eq!(lost.title.as_ref().unwrap().text, "Items that can't be restored");
    assert_eq!((&*lost.items[1].title.text, &*lost.items[2].title.text), (".env", "src/a"));
    assert!(lost.items[1].title.own && lost.items[2].title.own);
    let delete = find(&page, "delete/a/b");
    assert_eq!(delete.kind, SettingKind::Press { danger: true });
    let ask = delete.asks.as_ref().unwrap();
    assert_eq!(ask.what.text, words::DELETE_NAME_PERMANENTLY_THIS_CANNOT_BE_UNDONE);
    assert_eq!(ask.what.given, [("name".into(), "fix".into())]);
    let gone = storage(&mut core, phone.settings_page(TREE), [(LIST, lookup().1, listed(&[]))]).await;
    assert!(matches!(gone, Err(Refused::Gone)));
}

#[tokio::test]
async fn storage_never_confirms_work_that_was_not_in_the_question() {
    let (_net, phone, _app, mut core) = online().await;
    let mut page = storage(&mut core, phone.settings_page(TREE), [lookup(), preview(json!([loss("first")]))]).await.unwrap();
    for (now, expected) in [(json!([loss("second")]), "delete/second"), (json!([]), "delete/"), (json!([loss("third")]), "delete/third")] {
        let press = phone.change_setting(TREE, &find(&page, "delete").id, Pressed);
        page = storage(&mut core, press, [lookup(), preview(now)]).await.unwrap();
        assert_eq!(page.id, TREE);
        assert_eq!(find(&page, "delete").id, expected);
    }
    let mut refused = preview(json!([]));
    refused.2["count"] = json!(0);
    let page = storage(&mut core, phone.change_setting(TREE, "delete/third", Pressed), [lookup(), refused]).await.unwrap();
    assert!(matches!(&find(&page,"refusal").kind,SettingKind::Shown { says } if says.text=="Changed since"));
    assert!(page.groups.iter().flat_map(|g| &g.items).all(|s| !matches!(s.kind, SettingKind::Press { .. })));
}

const CLEAN: &str = "storage/cleanStorage";
const SUMMARY: &str = "storage/getStorageSummary";
fn run(state: &str) -> Value {
    json!({"runId":"ours","seq":2,"total":2,"done":1,"state":state,"freedBytes":1100000,"failed":0,"failures":[],"startedAt":10})
}
fn report(run: Value) -> (&'static str, Value, Value) {
    let mut data = recorded(SUMMARY, &json!({}));
    data["clean"] = run;
    (SUMMARY, json!({}), data)
}
/// How long sessions are kept, which stands below the sizes.
fn kept() -> (&'static str, Value, Value) {
    ("config/read", json!({"keys":[ARCHIVE,DELETE,COPIES]}), json!({"config":{}}))
}
fn start(input: Value, started: bool) -> (&'static str, Value, Value) {
    (CLEAN, json!({"input":input}), json!({"started":started,"run":run("running"),"left":0}))
}
#[tokio::test]
async fn storage_confirms_exactly_the_preview_and_goes_back_to_the_kind() {
    let (_net, phone, _app, mut core) = online().await;
    for losses in [json!([loss("work/1")]), json!([])] {
        let page = storage(&mut core, phone.settings_page(TREE), [lookup(), preview(losses.clone())]).await.unwrap();
        let mut input = json!({"ids":["tree/a"],"kind":"worktrees"});
        if losses != json!([]) {
            input["confirmed"] = losses.clone();
        }
        let calls = [
            lookup(),
            preview(losses),
            start(input, true),
            report(run("running")),
            report(run("completed")),
            (LIST, json!({"query":{"kind":"worktrees","limit":100}}), listed(&[])),
        ];
        let press = phone.change_setting(TREE, &find(&page, "delete").id, Pressed);
        let after = storage(&mut core, press, calls).await.unwrap();
        assert_eq!(after.id, "storage/worktrees");
        let freed = &after.groups[0].items[0];
        assert_eq!(freed.title.text, "{{size}} freed");
        assert_eq!(freed.title.given, [("size".into(), "1.1 MB".into())]);
        assert_eq!(after.groups[1].under.as_ref().unwrap().text, "No items to delete.");
    }
}

fn disposable(id: &str) -> Value {
    json!({"id":id,"subject":id,"kind":"temporary","name":"","detail":{},"bytes":20,"measuring":false,"safe":true})
}
#[tokio::test]
async fn storage_cleans_safe_items_across_pages_and_names_the_first_five_failures() {
    let (_net, phone, _app, mut core) = online().await;
    let mut busy = disposable("busy");
    busy["inUse"] = json!("recent");
    let mut first = listed(&[busy, disposable("a")]);
    first["nextCursor"] = json!("page2");
    let second = listed(&[disposable("b"), disposable("c"), disposable("d"), disposable("e"), disposable("f")]);
    let mut done = run("completed");
    done["freedBytes"] = json!(0);
    done["total"] = json!(6);
    done["done"] = json!(6);
    done["failed"] = json!(6);
    done["failures"] = json!(["a", "b", "c", "d", "e", "f"].map(|id| json!({"id":id,"reason":"locked","name":id})));
    let calls = [
        (LIST, json!({"query":{"safe":true,"limit":500}}), first),
        (LIST, json!({"query":{"safe":true,"limit":500,"cursor":"page2"}}), second),
        start(json!({"ids":["a","b","c","d","e","f"]}), true),
        report(done),
        kept(),
    ];
    let page = storage(&mut core, phone.change_setting("storage", "clean", Pressed), calls).await.unwrap();
    assert_eq!(page.id, "storage");
    let failures = &page.groups[0].items;
    assert_eq!(failures.len(), 5);
    assert_eq!(failures[4].title.text, "e");
    assert!(matches!(&failures[4].kind,SettingKind::Shown { says } if says.text=="Open in another program"));
}
#[tokio::test]
async fn storage_reports_when_another_cleanup_got_there_first() {
    let (_net, phone, _app, mut core) = online().await;
    let calls = [(LIST, json!({"query":{"safe":true,"limit":500}}), listed(&[disposable("a")])), start(json!({"ids":["a"]}), false)];
    let answer = storage(&mut core, phone.change_setting("storage", "clean", Pressed), calls).await;
    assert!(matches!(answer,Err(Refused::Said(s)) if s.text=="Another cleanup is running."));
}

#[tokio::test]
async fn storage_cancels_the_running_cleanup_and_waits_for_its_result() {
    let (_net, phone, _app, mut core) = online().await;
    for state in ["running", "stopping"] {
        let page = storage(&mut core, phone.settings_page("storage"), [report(run(state)), kept()]).await.unwrap();
        assert!(matches!(&find(&page,"progress").kind,SettingKind::Shown { says } if says.own && says.text=="1/2"));
        assert_eq!(find(&page, "cancel").enabled, state == "running");
        assert!(!page.groups[0].items.iter().any(|item| item.id == "clean"));
    }
    let calls = [
        report(run("running")),
        ("storage/cancelStorageClean", json!({"runId":"ours"}), json!({"cancelled":true})),
        report(run("stopping")),
        report(run("cancelled")),
        kept(),
    ];
    let after = storage(&mut core, phone.change_setting("storage", "cancel", Pressed), calls).await.unwrap();
    assert_eq!(after.id, "storage");
    assert_eq!(after.groups[0].items[0].title.text, "{{size}} freed");
    assert_eq!(after.groups[1].items[1].id, "clean");
}
#[tokio::test]
async fn storage_does_not_report_somebody_elses_cleanup_as_ours() {
    let (_net, phone, _app, mut core) = online().await;
    let mut other = run("completed");
    other["runId"] = json!("other");
    let calls = [(LIST, json!({"query":{"safe":true,"limit":500}}), listed(&[disposable("a")])), start(json!({"ids":["a"]}), true), report(other), kept()];
    let page = storage(&mut core, phone.change_setting("storage", "clean", Pressed), calls).await.unwrap();
    assert_eq!(page.groups[0].items[0].title.text, "Storage: Total");
}
#[tokio::test]
async fn storage_on_an_older_computer_has_what_that_one_knows() {
    let (_net, phone, _app, mut core) = online().await;
    for knows in [true, false] {
        let (answer, ()) = tokio::join!(phone.settings_page("storage"), async {
            let call = core.asked(SUMMARY).await;
            core.refuse(&call, json!({"reason":"methodNotFound"}));
            let call = core.asked("config/read").await;
            if knows { core.answer(&call, kept().2) } else { core.refuse(&call, json!({"reason":"methodNotFound"})) }
        });
        match answer {
            Ok(page) => assert!(knows && page.groups.len() == 1 && find(&page, ARCHIVE).enabled),
            Err(refused) => assert!(!knows && matches!(refused, Refused::OldComputer)),
        }
    }
}

#[tokio::test]
async fn storage_does_not_delete_an_item_that_is_now_in_use() {
    let (_net, phone, _app, mut core) = online().await;
    let mut busy = lookup();
    busy.2["items"][0]["inUse"] = json!("running");
    let calls = [busy, preview(json!([]))];
    let page = storage(&mut core, phone.change_setting(TREE, "delete/", Pressed), calls).await.unwrap();
    assert!(matches!(&find(&page,"refusal").kind,SettingKind::Shown { says } if says.text=="In use"));
}

#[tokio::test]
async fn storage_stops_at_the_cores_limit_for_one_cleanup() {
    let (_net, phone, _app, mut core) = online().await;
    let mut calls = Vec::new();
    for page in 0..10 {
        let mut query = json!({"safe":true,"limit":500});
        if page > 0 {
            query["cursor"] = json!(page.to_string());
        }
        let items = (page * 500..page * 500 + 500).map(|i| disposable(&i.to_string())).collect::<Vec<_>>();
        let mut part = listed(&items);
        part["total"] = json!(5100);
        part["nextCursor"] = json!((page + 1).to_string());
        calls.push((LIST, json!({"query":query}), part));
    }
    let ids = (0..5000).map(|i| i.to_string()).collect::<Vec<_>>();
    calls.push(start(json!({"ids":ids}), true));
    calls.push(report(run("completed")));
    calls.push(kept());
    let page = storage(&mut core, phone.change_setting("storage", "clean", Pressed), calls).await.unwrap();
    assert_eq!(page.groups[0].items[0].title.text, "{{size}} freed");
}

fn memory_page<'a>(page: &'a SettingsPage, says: &str) -> &'a str {
    let rows = page.groups.iter().flat_map(|group| &group.items);
    let mut found = rows.filter(|row| row.title.own && row.title.text == says).filter_map(|row| match &row.kind {
        SettingKind::Further { page, .. } => Some(page.as_str()),
        _ => None,
    });
    found.next().unwrap_or_else(|| panic!("no memory {says}"))
}

/// Serves one change of a memory: what holds before it, what the phone asks for, and what holds then.
async fn changing_memory(
    core: &mut Core,
    request: impl Future<Output = Result<SettingsPage, Refused>>,
    before: Value,
    expected: Value,
    answer: Result<Value, Value>,
) -> Result<SettingsPage, Refused> {
    let (page, ()) = tokio::join!(soon("a memory", request), async {
        let read = core.asked("memory/readEntries").await;
        core.answer(&read, before);
        let write = core.asked("memory/changeEntry").await;
        assert_eq!(write["params"]["change"], expected);
        match answer {
            Ok(now) => core.answer(&write, now),
            Err(why) => core.refuse(&write, why),
        }
    });
    page
}

#[tokio::test]
async fn memories_are_listed_written_moved_and_deleted() {
    let (_net, phone, _app, mut core) = online().await;
    let page = exchange(&mut core, phone.settings_page("memory"), None).await;
    assert_eq!((&find(&page, "enabled").kind, &find(&page, "recap").kind), (&SettingKind::Switch { on: true }, &SettingKind::Switch { on: false }));
    let titles: Vec<_> = page.groups.iter().filter_map(|group| group.title.as_ref()).map(|title| (title.text.as_str(), title.own)).collect();
    assert_eq!(titles, [(words::ALL_PROJECTS, false), ("Coy", true)]);
    let rust = memory_page(&page, "Uses Rust").to_owned();

    // At the computer the one before it was deleted meanwhile. It is still known, and written under the number that it has now.
    let (before, edit) = (memories(&["Uses Rust"], &[]), json!({"type":"edit","project":null,"revision":"all1","id":1,"text":"Uses Go"}));
    let change = phone.change_setting(&rust, "text", Text(" Uses Go ".into()));
    let page = changing_memory(&mut core, change, before.clone(), edit, Ok(memories(&["Uses Go"], &[]))).await.unwrap();
    assert!(matches!(&find(&page, "text").kind, SettingKind::Written { text, lines: true, .. } if text == "Uses Go"));
    assert_ne!(page.id, rust);

    let edit = json!({"type":"edit","project":null,"revision":"all1","id":1,"to":{"project":"coy"}});
    let change = phone.change_setting(&rust, "project", Chosen("coy".into()));
    let page = changing_memory(&mut core, change, before.clone(), edit, Ok(memories(&[], &["Uses Rust"]))).await.unwrap();
    assert!(matches!(&find(&page, "project").kind, SettingKind::OneOf { chosen: Some(id), options } if id == "coy" && options.len() == 2));

    let delete = json!({"type":"delete","project":null,"revision":"all1","id":1});
    let page = changing_memory(&mut core, phone.change_setting(&rust, "delete", Pressed), before, delete, Ok(memories(&[], &[]))).await.unwrap();
    assert_eq!(page.id, "memory");
    assert_eq!(page.groups.last().unwrap().under.as_ref().unwrap().text, words::NO_SAVED_MEMORIES);
    // It is gone, and so is its page.
    let (gone, ()) = tokio::join!(soon("a memory that is gone", phone.settings_page(&rust)), async {
        let read = core.asked("memory/readEntries").await;
        core.answer(&read, memories(&[], &[]));
    });
    assert!(matches!(gone, Err(Refused::Gone)));
}

#[tokio::test]
async fn a_new_memory_is_a_form_and_what_the_computer_refuses_is_said() {
    let (_net, phone, _app, mut core) = online().await;
    let form = exchange(&mut core, phone.settings_page("memory/new"), None).await;
    assert!(form.draft);
    let filled = |text: &str| Filled(vec![("text".into(), text.into()), ("project".into(), "coy".into())]);
    let add = json!({"type":"add","project":"coy","text":"Uses Rust"});
    let before = memories(&[], &[]);
    let change = phone.change_setting("memory/new", "add", filled("Uses Rust"));
    let page = changing_memory(&mut core, change, before.clone(), add.clone(), Ok(memories(&[], &["Uses Rust"]))).await.unwrap();
    assert_eq!(page.id, "memory");
    memory_page(&page, "Uses Rust");
    let refused = json!({"reason":"domainError","code":"memoryTooLong","detail":{"limit":1000}});
    let change = phone.change_setting("memory/new", "add", filled("Uses Rust"));
    let Err(Refused::Said(why)) = changing_memory(&mut core, change, before, add, Err(refused)).await else { panic!("not refused") };
    assert_eq!((why.text.as_str(), why.given), (words::A_MEMORY_CAN_HAVE, vec![("limit".into(), "1000".into())]));
    let (empty, ()) = tokio::join!(soon("nothing", phone.change_setting("memory/new", "add", filled("  "))), async {
        let read = core.asked("memory/readEntries").await;
        core.answer(&read, memories(&[], &[]));
    });
    assert!(matches!(empty, Err(Refused::Said(why)) if why.text == words::ENTER_THE_MEMORY));
}

/// The first look at the memories starts their database.
#[tokio::test]
async fn the_page_comes_with_the_memories_and_the_switches_are_written() {
    let (_net, phone, _app, mut core) = online().await;
    let (page, ()) = tokio::join!(soon("the memories", phone.settings_page("memory")), async {
        for state in ["starting", "starting", "ready"] {
            let read = core.asked("memory/readEntries").await;
            let mut held = memories(&["Uses Rust"], &[]);
            held["state"] = json!(state);
            core.answer(&read, held);
        }
    });
    memory_page(&page.unwrap(), "Uses Rust");
    for (setting, method) in [("enabled", "config/setMemoryToolsEnabled"), ("recap", "config/setRecapEnabled")] {
        let page = exchange(&mut core, phone.change_setting("memory", setting, On(false)), Some((method, json!({"enabled":false})))).await;
        assert_eq!(page.id, "memory");
    }
}
