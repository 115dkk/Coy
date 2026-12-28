use mixdog_app_server_client::ClientError;
use serde_json::{Value, json};

use super::*;

/// A hook as the core lists it: from a program's own file, on, and running.
fn hook(over: Value) -> Value {
    let mut hook = json!({"name": "own/PreToolUse/1", "source": {"kind": "own"}, "event": "PreToolUse", "matcher": "", "kind": "command",
        "runs": "guard", "on": true, "silent": null, "agents": null, "models": false, "isNew": false});
    hook.as_object_mut().unwrap().extend(over.as_object().unwrap().clone());
    hook
}

fn of_folder(name: &str, over: Value) -> Value {
    let mut hook = hook(json!({"name": name, "source": {"kind": "project", "path": "/w"}}));
    hook.as_object_mut().unwrap().extend(over.as_object().unwrap().clone());
    hook
}

fn list(all_off: bool, folder: Value, hooks: Vec<Value>) -> HooksList {
    serde_json::from_value(json!({"allOff": all_off, "hooks": hooks, "folder": folder, "problems": []})).unwrap()
}

fn page(hooks: Vec<Value>) -> Page {
    Page::read(&list(false, Value::Null, hooks), &Switches::default())
}

fn card(list: &HooksList, switches: &Switches) -> Option<Card> {
    Card::read(list.folder.as_ref(), &list.hooks, switches)
}

#[test]
fn every_event_of_the_document_is_a_moment() {
    // The table "What a hook is told" of docs/hooks.md.
    let named = "PreToolUse PostToolUse PostToolUseFailure PostToolBatch UserPromptSubmit Stop StopFailure SubagentStart SubagentStop SessionStart \
        SessionEnd PreCompact PostCompact CwdChanged";
    let read: Vec<Moment> = named.split_whitespace().map(Moment::read).collect();
    assert!(read.iter().all(Moment::is_known));
    assert_eq!(read, Moment::known().collect::<Vec<_>>());
    assert_eq!(Moment::read("Notification"), Moment::Unknown("Notification".into()));
    assert!(Moment::known().is_sorted(), "the table is in the order of the list");
}

#[test]
fn the_groups_are_the_persons_the_plugins_by_title_and_the_project() {
    let plugin = |id: &str, title: &str, event: &str| hook(json!({"name": id, "event": event, "source": {"kind": "plugin", "id": id, "title": title}}));
    let page = page(vec![
        of_folder("p", json!({})),
        plugin("z", "Alpha", "Stop"),
        plugin("a", "beta", "Stop"),
        hook(json!({"name": "late", "event": "Notification"})),
        hook(json!({"name": "stop", "event": "Stop"})),
        plugin("z", "Alpha", "PreToolUse"),
        hook(json!({"name": "first"})),
        hook(json!({"name": "second", "source": {"kind": "own"}})),
    ]);
    let titles: Vec<&str> = page
        .groups
        .iter()
        .map(|group| match &group.owner {
            Owner::Own => "own",
            Owner::Env => "env",
            Owner::Plugin { title, .. } => title,
            Owner::Project { path } => path,
        })
        .collect();
    assert_eq!(titles, ["own", "Alpha", "beta", "/w"]);
    let names: Vec<&str> = page.groups[0].rows.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(names, ["first", "second", "stop", "late"], "by their moment, and else as they stand in the file");
    assert_eq!(page.groups[1].rows[0].moment, Moment::BeforeTool);
    let of_variable = hook(json!({"source": {"kind": "env"}}));
    assert_eq!(self::page(vec![of_folder("p", json!({})), of_variable]).groups[0].owner, Owner::Env);
    let nameless = hook(json!({"source": {"kind": "plugin", "id": "guard"}}));
    assert_eq!(self::page(vec![nameless]).groups[0].owner, Owner::Plugin { id: "guard".into(), title: "guard".into() });
}

#[test]
fn a_row_says_what_runs_and_for_whom() {
    let row = |over: Value| page(vec![hook(over)]).groups.remove(0).rows.remove(0);
    let all = row(json!({}));
    assert!(all.is_for_all() && all.quiet.is_none() && all.switch.on);
    assert_eq!((all.runs, all.matcher), (Runs::Program("guard".into()), None));
    let some = row(json!({"agents": ["reviewer"], "models": true}));
    assert_eq!((some.who.clone(), some.by_model, some.is_for_all()), (Who::These(vec!["reviewer".into()]), true, false));
    assert!(row(json!({"kind": "prompt", "runs": "Is it safe?"})).runs.asks_a_model());
    assert_eq!(row(json!({"kind": "http", "runs": "https://a.b/c"})).runs, Runs::Address("https://a.b/c".into()));
    assert_eq!(row(json!({"kind": "mcp_tool", "runs": "guard check"})).runs, Runs::Tool("guard check".into()));
    let does = |action: &str| row(json!({"kind": "rule", "runs": action})).runs;
    assert_eq!(["deny", "ask", "modify", "allow"].map(does), [RuleAction::Refuse, RuleAction::Ask, RuleAction::Change, RuleAction::Allow].map(Runs::Rule));
    assert_eq!(does("deny").name(), None);
}

#[test]
fn a_matcher_is_a_list_of_names_or_a_pattern() {
    let shown = ["", "*", " * ", "|", "Bash", "Bash|Edit,Write", "write | edit", "mcp__.*", "^(?!Read)"].map(applies_to);
    let names = |text: &str| Some(text.to_owned());
    let expected = [None, None, None, None, names("Bash"), names("Bash, Edit, Write"), names("write, edit"), names("mcp__.*"), names("^(?!Read)")];
    assert_eq!(shown, expected);
}

#[test]
fn a_program_is_known_by_its_name() {
    let named = [
        ("/home/me/bin/guard", "guard"),
        (r"C:\hooks\guard.exe --strict", "guard.exe"),
        (r"C:\Program Files\Guard\guard.exe --strict", "guard.exe"),
        (r#""C:\Program Files\Guard\guard.exe" --strict"#, "guard.exe"),
        ("${CLAUDE_PLUGIN_ROOT}/bin/guard", "guard"),
        (r#""${CLAUDE_PLUGIN_ROOT}/bin/guard" now"#, "guard"),
        (r#""${CLAUDE_PLUGIN_ROOT}"/bin/guard now"#, "guard"),
        ("node /hooks/guard.mjs --strict", "guard.mjs"),
        (r#"node.exe "C:\my hooks\guard.mjs""#, "guard.mjs"),
        ("/usr/bin/env python3", "python3"),
        ("bun run --silent guard.ts", "guard.ts"),
        ("python3 -m guard.main", "guard.main"),
        ("bash -c 'echo hi >> /tmp/log'", "bash"),
        ("powershell -NoProfile -Command Get-Date", "powershell"),
        ("STRICT=1 guard --now", "guard"),
        ("echo ran >> /tmp/log", "echo"),
        ("node", "node"),
        ("한글/훅.sh 하나", "훅.sh"),
        ("\"unclosed", "unclosed"),
        ("", ""),
    ];
    for (line, name) in named {
        assert_eq!(program_name(line), name, "{line}");
    }
}

#[test]
fn a_line_is_cut_before_the_name_of_its_program() {
    assert_eq!(Runs::Program("guard now".into()).parts(), ("", "guard now"), "nothing stands before it");
    let line = r#"node "/my hooks/guard/guard.mjs" --strict"#;
    assert_eq!(Runs::Program(line.into()).parts(), (r#"node "/my hooks/guard/"#, r#"guard.mjs" --strict"#), "a folder of the same name is not it");
    assert_eq!(Runs::Program(String::new()).parts(), ("", ""));
    assert_eq!(Runs::Question("Is it safe?".into()).parts(), ("", "Is it safe?"));
    assert_eq!(Runs::Rule(RuleAction::Ask).parts(), ("", ""));
}

#[test]
fn what_is_on_says_why_it_does_not_run() {
    let quiet = |over: Value| page(vec![hook(over)]).groups[0].rows[0].quiet;
    assert_eq!(quiet(json!({"silent": "pluginOff"})), Some(Quiet::PluginOff));
    assert_eq!(quiet(json!({"silent": "platform"})), Some(Quiet::OtherSystem));
    assert_eq!(quiet(json!({"silent": "disabled"})), Some(Quiet::OffInFile));
    assert_eq!(quiet(json!({"event": "Notification"})), Some(Quiet::UnknownMoment), "the core lists it and never comes to it");
    assert_eq!(quiet(json!({"agents": []})), Some(Quiet::Nobody));
    assert_eq!(quiet(json!({"event": "Notification", "on": false})), None, "its own switch says enough");
    for (answer, silent, says) in
        [("none", json!("folder"), Some(Quiet::Unanswered)), ("no", json!("folderNo"), Some(Quiet::Refused)), ("yes", Value::Null, None)]
    {
        let list = list(false, json!({"path": "/w", "answer": answer, "hooks": 1}), vec![of_folder("p", json!({"silent": silent}))]);
        assert_eq!(Page::read(&list, &Switches::default()).groups[0].rows[0].quiet, says);
    }
}

#[test]
fn all_off_leaves_every_switch_where_it_is() {
    let hooks = vec![hook(json!({"name": "on", "silent": "allOff"})), hook(json!({"name": "off", "on": false}))];
    let page = Page::read(&list(true, Value::Null, hooks), &Switches::default());
    assert!(!page.all.on);
    let rows: Vec<_> = page.groups[0].rows.iter().map(|row| (row.switch.on, row.quiet)).collect();
    assert_eq!(rows, [(true, Some(Quiet::AllOff)), (false, None)]);
}

#[test]
fn a_change_is_shown_until_a_read_has_it_and_a_refused_one_goes_back() {
    let before = list(false, Value::Null, vec![hook(json!({"name": "a"}))]);
    let after = list(false, Value::Null, vec![hook(json!({"name": "a", "on": false}))]);
    let switch = |list: &HooksList, switches: &Switches| Page::read(list, switches).groups[0].rows[0].switch.clone();
    let off = Change::Switch { name: "a".into(), on: false };
    let mut switches = Switches::default();
    let early = switches.read();
    assert!(switches.begin(&off));
    assert!(!switches.begin(&Change::Switch { name: "a".into(), on: true }), "one after the other");
    assert_eq!(switch(&before, &switches), Switch { on: false, is_changing: true, refused: None });
    switches.made(&off);
    assert!(switches.answered(early), "a read from before the change");
    assert!(!switch(&before, &switches).on, "it does not jump back");
    let late = switches.read();
    assert!(switches.answered(late));
    assert_eq!(switch(&after, &switches), Switch { on: false, is_changing: false, refused: None });

    assert!(switches.begin(&Change::Switch { name: "a".into(), on: true }));
    switches.refused(&off, "The disk is full.".into());
    assert_eq!(switch(&after, &switches), Switch { on: false, is_changing: false, refused: Some("The disk is full.".into()) });
    assert!(switches.begin(&off) && switch(&after, &switches).refused.is_none(), "the next one begins anew");
}

#[test]
fn the_switch_over_all_and_the_answer_count_at_once() {
    let unanswered = list(false, json!({"path": "/w", "answer": "none", "hooks": 1}), vec![of_folder("p", json!({"silent": "folder"}))]);
    let quiet = |list: &HooksList, switches: &Switches| Page::read(list, switches).groups[0].rows[0].quiet;
    let mut switches = Switches::default();
    let yes = Change::Answer { path: "/w".into(), answer: FolderAnswer::Yes };
    switches.begin(&yes);
    let folder = Page::read(&unanswered, &switches).folder.unwrap();
    assert_eq!((folder.answer, folder.is_changing, quiet(&unanswered, &switches)), (FolderAnswer::Yes, true, None));
    switches.begin(&Change::All { on: false });
    assert_eq!(quiet(&unanswered, &switches), Some(Quiet::AllOff));
    switches.forget();
    let all_off = list(true, json!({"path": "/w", "answer": "none", "hooks": 1}), vec![of_folder("p", json!({"silent": "allOff"}))]);
    switches.begin(&Change::All { on: true });
    assert_eq!(quiet(&all_off, &switches), Some(Quiet::Unanswered), "all are on again, and the folder still waits");
}

#[test]
fn new_ones_are_counted() {
    let rows = vec![hook(json!({})), of_folder("p", json!({"isNew": true})), of_folder("q", json!({"isNew": true})), of_folder("r", json!({}))];
    let page = Page::read(&list(false, json!({"path": "/w", "answer": "yes", "hooks": 3}), rows), &Switches::default());
    assert_eq!((page.count_new(), page.groups[0].count_new(), page.groups[1].count_new()), (2, 0, 2));
}

#[test]
fn the_card_asks_for_what_waits_for_an_answer() {
    let folder = |answer: &str| json!({"path": "/w", "answer": answer, "hooks": 3});
    let waiting = || vec![of_folder("stop", json!({"event": "Stop", "silent": "folder"})), of_folder("tool", json!({"silent": "folder"}))];
    let mut switches = Switches::default();
    let asked = card(&list(false, folder("none"), waiting()), &switches).unwrap();
    assert_eq!((asked.path.as_str(), asked.is_changing), ("/w", false));
    assert_eq!(asked.rows.iter().map(|row| row.name.as_str()).collect::<Vec<_>>(), ["tool", "stop"]);

    // One that is off by itself is not asked about, nor one that never comes, nor one of the person's own.
    let mut more = waiting();
    more.extend([of_folder("off", json!({"on": false})), of_folder("never", json!({"event": "Notification", "silent": "folder"})), hook(json!({}))]);
    assert_eq!(card(&list(false, folder("none"), more), &switches).unwrap().rows.len(), 2);

    let quiet = |over: Value| vec![of_folder("tool", over)];
    assert!(card(&list(false, folder("none"), quiet(json!({"on": false}))), &switches).is_none());
    assert!(card(&list(true, folder("none"), quiet(json!({"silent": "allOff"}))), &switches).is_none());
    assert!(card(&list(false, folder("no"), quiet(json!({"silent": "folderNo"}))), &switches).is_none());
    assert!(card(&list(false, folder("yes"), quiet(json!({}))), &switches).is_none());
    assert!(card(&list(false, Value::Null, vec![hook(json!({}))]), &switches).is_none(), "a folder without hooks");

    // The answer to `hooks/folder` has no word of its own for all of them.
    let told: HooksFolder = serde_json::from_value(json!({"folder": folder("none"), "hooks": quiet(json!({"silent": "allOff"}))})).unwrap();
    assert!(Card::read(told.folder.as_ref(), &told.hooks, &switches).is_none());

    let (list, no) = (list(false, folder("none"), waiting()), Change::Answer { path: "/w".into(), answer: FolderAnswer::No });
    switches.begin(&no);
    assert!(card(&list, &switches).unwrap().is_changing);
    switches.refused(&no, "The disk is full.".into());
    let asked = card(&list, &switches).unwrap();
    assert_eq!((asked.is_changing, asked.refused.as_deref()), (false, Some("The disk is full.")), "the buttons work again");
}

#[test]
fn a_change_is_what_the_core_takes() {
    let calls = [
        (Change::Switch { name: "own/Stop/1".into(), on: false }, "hooks/setSwitch", json!({"name": "own/Stop/1", "on": false})),
        (Change::All { on: true }, "hooks/setAll", json!({"on": true})),
        (Change::Answer { path: "/w".into(), answer: FolderAnswer::Yes }, "hooks/answerFolder", json!({"path": "/w", "run": true})),
        (Change::Answer { path: "/w".into(), answer: FolderAnswer::No }, "hooks/answerFolder", json!({"path": "/w", "run": false})),
        (Change::Answer { path: "/w".into(), answer: FolderAnswer::None }, "hooks/answerFolder", json!({"path": "/w", "run": null})),
        (Change::Seen { path: "/w".into() }, "hooks/markSeen", json!({"path": "/w"})),
    ];
    for (change, method, params) in calls {
        assert_eq!(change.call(), (method, params));
    }
}

#[test]
fn an_older_core_is_told_from_one_that_refuses() {
    let error = |code: i64, reason: &str| {
        let body = serde_json::from_value(json!({"code": code, "message": "no", "data": {"reason": reason}})).unwrap();
        ClientError::Rpc(body)
    };
    assert!(is_missing(&error(-32601, "")) && is_missing(&error(-32600, "methodNotFound")) && is_missing(&error(-32600, "permissionDenied")));
    assert!(!is_missing(&error(-32600, "domainError")) && !is_missing(&ClientError::ConnectionLost));
}
