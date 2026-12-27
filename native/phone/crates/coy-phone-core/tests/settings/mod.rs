//! Pages through the real phone connection, including the contract's outgoing field check.
use super::*;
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
        "config/getSystemShell" => json!({"command":"pwsh"}),
        "config/getToolModuleSettings" => json!({"instructionFiles":"claude"}),
        "config/getPromptCacheSettings" => {
            json!({"rule":"off","share":5,"keep":false,"before":"refresh","whenGone":"leave","beforeApplies":true,"whenGoneApplies":true})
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
        "instructions/getHarnessMeta" => json!({"disabledBlocks":["other"]}),
        "instructions/listPromptLayers" => json!({"layers":[
            {"id":"mine","body":"go","models":["m"],"revision":"r"},
            {"id":"claude","body":"Old words.","families":["claude"],"revision":"r","skill":"global:notes","plugins":["gone"]}
        ]}),
        "agent/getAgentDefinition" => json!({"id":"worker","name":"Worker","body":"Work","userOverride":true}),
        "mcp/mcpStatus" => {
            json!({"servers":[{"name":"issues","status":"connected","configured":true,"transport":"http","oauth":{"signedIn":true},"error":"private","headers":{"private":"private"},"env":{"private":"private"}}]})
        }
        "skills/skillsStatus" => json!({"skills":[{"key":"global:notes","name":"notes","sourceKey":"global","editable":true,"switchable":true}]}),
        "skills/skillContent" => json!({"content":"A note."}),
        "plugins/pluginsStatus" => json!({"plugins":[{"id":"mine","version":"1.0"}]}),
        _ => panic!("unexpected call {method}"),
    }
}
/// The computer can alter a list before a change, and the page is read again after the write.
async fn exchange(core: &mut Core, request: impl Future<Output = Result<SettingsPage, Refused>>, expected: Option<(&str, Value)>) -> SettingsPage {
    let mut expected = expected;
    let serve = async {
        loop {
            let frame = core.next().await;
            let name = frame["method"].as_str().unwrap();
            let mut params = frame["params"].clone();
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
async fn every_page_is_read_from_the_paired_computer() {
    let (_net, phone, _app, mut core) = online().await;
    core.tell("app", 1, "app/snapshot", json!({"sections":[{"section":"agents","revision":1,"value":[{"id":"worker","label":"Worker"}]}]}));
    let root = phone.settings_page("").await.unwrap();
    assert_eq!(root.groups[0].items.len(), 10);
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
    assert!(!find(page("general"), "onModelChange").enabled);
    assert!(matches!(&find(page("general"),"contextWindow").kind,SettingKind::OneOf{options,..} if options.len()==5));
    assert!(matches!(&find(page("auto"),"decision").kind,SettingKind::OneOf{options,..} if options[0].id=="p/decide"));
    assert!(matches!(&find(page("commands"),"deny").kind,SettingKind::Listed{entries,..} if entries[0].second=="ask"));
    assert!(matches!(find(page("ultracode"), "atOnce").kind, SettingKind::Number { value: 8, .. }));
    assert!(find(page("ultracode/0"), "delete").asks.is_some());
    assert!(matches!(&find(page("instructions/file/shared/25-editing"),"body").kind,SettingKind::Written{usual:Some(s),..} if s=="original"));
    assert!(find(page("instructions/layer/mine"), "delete").asks.is_some());
    assert!(!find(page("agents/worker"), "fallback").enabled);
    assert!(page("mcp/new").draft);
    assert!(!json!(page("mcp/issues")).to_string().contains("private"));
    assert!(find(page("mcp/issues"), "remove").asks.is_some());
    assert!(find(page("plugins/mine"), "remove").asks.is_some());
    assert!(matches!(&find(page("skills/global:notes"),"body").kind,SettingKind::Written{text,..} if text=="A note."));
    assert!(!find(page("notifications"), "finished").enabled);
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
    let (_net, phone, _app, core) = online().await;
    let (page, ()) = tokio::join!(soon("the agents", phone.settings_page("agents")), async {
        tokio::task::yield_now().await;
        core.tell("app", 1, "app/snapshot", json!({"sections":[{"section":"agents","revision":1,"value":[{"id":"worker","label":"Worker"}]}]}));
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
        ("general", "contextWindow", Chosen("max".into()), "contextWindow", json!({"default":"max"})),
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
            let again = core.asked("config/read").await;
            core.answer(&again, recorded("config/read", &json!({})));
        });
        answer.unwrap();
    }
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
