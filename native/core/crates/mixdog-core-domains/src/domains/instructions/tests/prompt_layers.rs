use std::fs;

use super::*;

const LIST: &str = "instructions/listPromptLayers";
const SAVE: &str = "instructions/savePromptLayer";
const DELETE: &str = "instructions/deletePromptLayer";
const MATCH: &str = "instructions/matchPromptLayer";

fn input(id: &str) -> Value {
    json!({"input":{"id":id,"enabled":true,"body":"layer"}})
}

#[tokio::test]
async fn layer_lifecycle_preserves_metadata_and_replays_without_a_second_change() {
    let mut rig = rig().await;
    let dir = rig.data.path().join("prompt-layers");
    let empty = rig.call(LIST, json!({})).await.unwrap();
    assert_eq!(empty["layers"], json!([]));
    assert_eq!(empty["folder"], json!(dir));
    assert_eq!(empty["families"], json!(["claude", "gpt", "gemini", "gemma", "grok", "deepseek", "qwen", "glm", "kimi", "mistral", "llama"]));
    assert!(!dir.exists());
    let create = with_op(
        json!({"input":{"id":"  짧게 답하기  ","enabled":false,"families":["GPT","gpt"],"models":[" x* ","x*"],"providers":null,"body":"  한글\r\n본문  ","expectedRevision":null}}),
        80,
    );
    let first = value(&*rig.service, request(SAVE, create.clone(), Some(80))).await.unwrap();
    assert_eq!(first, value(&*rig.service, request(SAVE, create, Some(80))).await.unwrap());
    assert_eq!(first["id"], "짧게 답하기");
    assert_eq!(first["enabled"], false);
    assert_eq!(first["families"], json!(["gpt"]));
    assert_eq!(first["models"], json!(["x*"]));
    assert!(first["providers"].is_null());
    assert_eq!(first["body"], "한글\n본문");
    assert!(first.get("problem").is_none());
    let path = dir.join("짧게 답하기.md");
    assert_eq!(first["path"], json!(path));
    let mut edit = input("짧게 답하기");
    edit["input"]["expectedRevision"] = first["revision"].clone();
    let edited = rig.call(SAVE, edit).await.unwrap();
    assert_ne!(first["revision"], edited["revision"]);
    assert_eq!(fs::read_to_string(&path).unwrap(), "layer\n");
    fs::write(&path, "---\nother:\n  - keep\n---\nlayer\n").unwrap();
    let manual = rig.call(LIST, json!({})).await.unwrap()["layers"][0].clone();
    assert_ne!(manual["revision"], edited["revision"]);
    let rename = |old: &str, new: &str, rev: &Value| json!({"input":{"id":new,"previousId":old,"expectedRevision":rev,"enabled":true,"body":"new"}});
    let renamed = rig.call(SAVE, rename("짧게 답하기", "New", &manual["revision"])).await.unwrap();
    assert!(!path.exists());
    let renamed = rig.call(SAVE, rename("New", "new", &renamed["revision"])).await.unwrap();
    assert_eq!(renamed["id"], "new");
    assert_eq!(fs::read_to_string(dir.join("new.md")).unwrap(), "---\nother:\n  - keep\n---\n\nnew\n");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    fs::write(dir.join("new.md.bak"), "mine").unwrap();
    let delete = with_op(json!({"id":"new","expectedRevision":renamed["revision"]}), 81);
    for _ in 0..2 {
        assert_eq!(value(&*rig.service, request(DELETE, delete.clone(), Some(81))).await.unwrap(), json!({"id":"new","deleted":true}));
    }
    assert_eq!(fs::read_to_string(dir.join("new.md.bak")).unwrap(), "mine");
    assert_eq!(rig.call(LIST, json!({})).await.unwrap()["layers"], json!([]));
    assert_eq!(*rig.announced.0.lock().unwrap(), 5);
}

#[tokio::test]
async fn layers_list_in_prompt_order_with_problems_and_byte_revisions() {
    let mut rig = rig().await;
    let dir = rig.data.path().join("prompt-layers");
    fs::create_dir_all(dir.join("folder.md")).unwrap();
    let raw = "---\r\nmodels: x\r\n";
    for (file, text) in [
        ("a.md", "---\nmodels: []\n---\nModel"),
        ("z.md", "---\nfamilies: gpt\n---\nFamily"),
        ("b.md", "---\nenabled: false\n---\nDisabled"),
        ("c.md", raw),
        ("d.md", "---\nextra: test\n---\n"),
        ("notes.txt", "ignore"),
    ] {
        fs::write(dir.join(file), text).unwrap();
    }
    fs::write(dir.join("e.md"), [0xff]).unwrap();
    fs::write(dir.join("f.md"), vec![b'a'; FILE_MAX_BYTES + 2]).unwrap();
    let result = rig.call(LIST, json!({})).await.unwrap();
    let layers = result["layers"].as_array().unwrap();
    assert_eq!(layers.iter().map(|l| l["id"].as_str().unwrap()).collect::<Vec<_>>(), ["b", "c", "d", "e", "f", "z", "a"]);
    assert_eq!(layers[0]["enabled"], false);
    assert_eq!(layers[6]["models"], json!([]));
    assert_eq!(layers[1]["body"], raw);
    for (i, problem) in ["unclosed", "empty", "not-text", "too-large"].iter().enumerate() {
        assert_eq!(layers[i + 1]["problem"], *problem);
        if i != 0 {
            assert_eq!(layers[i + 1]["body"], "");
        }
    }
    fs::write(dir.join("e.md"), [0xfe]).unwrap();
    let mut bytes = vec![b'a'; FILE_MAX_BYTES + 2];
    bytes[FILE_MAX_BYTES + 1] = b'b';
    fs::write(dir.join("f.md"), bytes).unwrap();
    let again = rig.call(LIST, json!({})).await.unwrap();
    for i in [3, 4] {
        assert_ne!(layers[i]["revision"], again["layers"][i]["revision"]);
    }
}

#[tokio::test]
async fn layer_names_are_portable_and_normalized() {
    let mut rig = rig().await;
    let mut invalid = vec!["", "   ", ".dot", "end.", "con", "PrN", "aUx.x", "NUL.txt", "COM1", "com9.log", "lpt1", "LPT9.md", "a\u{7f}b", "a\nb"];
    let long = "한".repeat(81);
    invalid.push(&long);
    for id in invalid {
        assert!(rig.call(SAVE, input(id)).await.is_err(), "{id}");
    }
    for c in "/\\:*?\"<>|".chars() {
        assert!(rig.call(SAVE, input(&format!("a{c}b"))).await.is_err());
    }
    for name in ["COM0", "lpt10", "한글 이름", &"한".repeat(80)] {
        assert_eq!(rig.call(SAVE, input(name)).await.unwrap()["id"], name);
    }
    assert_eq!(rig.call(SAVE, input("e\u{301}")).await.unwrap()["id"], "é");
    assert!(rig.call(DELETE, json!({"id":"../bad"})).await.is_err());
    let mut bad = input("valid");
    bad["input"]["previousId"] = json!("../bad");
    assert!(rig.call(SAVE, bad).await.is_err());
}

#[tokio::test]
async fn layer_selectors_body_and_serialized_size_are_checked() {
    let mut rig = rig().await;
    for key in ["families", "models", "providers"] {
        let mut invalid = vec![json!([]), json!([""]), json!(["   "]), json!(vec!["x"; 51])];
        for item in ["a,b", "[", "x]", "a'b", "\"test", " #comment", "a\rb", "a\nb"] {
            invalid.push(json!([item]));
        }
        if key == "families" {
            invalid.extend([json!(["name_"]), json!(["한국어"]), json!(["a b"])]);
        }
        for list in invalid {
            let mut args = input("test");
            args["input"][key] = list;
            assert!(rig.call(SAVE, args.clone()).await.is_err(), "{args}");
        }
    }
    for body in ["", " \r\n", "a\0b", &"x".repeat(FILE_MAX_BYTES - 1)] {
        let mut args = input("test");
        args["input"]["body"] = json!(body);
        args["input"]["enabled"] = json!(false);
        assert!(rig.call(SAVE, args).await.is_err());
    }
    assert_eq!(*rig.announced.0.lock().unwrap(), 0);
    let mut args = input("test");
    args["input"]["body"] = json!("x".repeat(FILE_MAX_BYTES - 1));
    assert_eq!(rig.call(SAVE, args).await.unwrap()["body"].as_str().unwrap().len(), FILE_MAX_BYTES - 1);
}

#[tokio::test]
async fn layer_creates_cannot_clobber_and_edits_require_current_revisions() {
    let mut rig = rig().await;
    let create = |name: &str, op| value(&*rig.service, request(SAVE, with_op(input(name), op), Some(op)));
    let (a, b) = tokio::join!(create("Test", 31), create("test", 32));
    let (winner, loser) = match (a, b) {
        (Ok(v), Err(e)) | (Err(e), Ok(v)) => (v, e),
        other => panic!("{other:?}"),
    };
    assert_eq!(refusal(loser).0.as_deref(), Some("PROMPT_LAYER_EXISTS"));
    let id = winner["id"].as_str().unwrap();
    let mut duplicate = input(id);
    duplicate["input"]["expectedRevision"] = Value::Null;
    assert_eq!(refusal(rig.call(SAVE, duplicate).await.unwrap_err()).0.as_deref(), Some("PROMPT_LAYER_EXISTS"));
    rig.call(SAVE, input("other")).await.unwrap();
    let mut rename = input("Other");
    rename["input"]["previousId"] = json!(id);
    rename["input"]["expectedRevision"] = winner["revision"].clone();
    assert_eq!(refusal(rig.call(SAVE, rename).await.unwrap_err()).0.as_deref(), Some("PROMPT_LAYER_EXISTS"));
    for (method, args) in [
        (SAVE, json!({"input":{"id":id,"enabled":true,"body":"x","expectedRevision":"stale"}})),
        (SAVE, json!({"input":{"id":"new","previousId":id,"enabled":true,"body":"x"}})),
        (SAVE, json!({"input":{"id":"missing","enabled":true,"body":"x","expectedRevision":winner["revision"]}})),
        (DELETE, json!({"id":id,"expectedRevision":"stale"})),
        (DELETE, json!({"id":id,"expectedRevision":null})),
    ] {
        assert_eq!(refusal(rig.call(method, args).await.unwrap_err()).0.as_deref(), Some(CONFLICT));
    }
    assert_eq!(*rig.announced.0.lock().unwrap(), 2);
}

#[cfg(unix)]
#[tokio::test]
async fn a_link_is_never_read_replaced_or_deleted() {
    let mut rig = rig().await;
    let target = rig.call(SAVE, input("real")).await.unwrap();
    let dir = rig.data.path().join("prompt-layers");
    let link = dir.join("link.md");
    std::os::unix::fs::symlink(dir.join("real.md"), &link).unwrap();
    assert_eq!(rig.call(LIST, json!({})).await.unwrap()["layers"], json!([target]));
    assert!(rig.call(SAVE, input("link")).await.is_err());
    let mut edit = input("link");
    edit["input"]["expectedRevision"] = target["revision"].clone();
    assert!(rig.call(SAVE, edit).await.is_err());
    assert!(rig.call(DELETE, json!({"id":"link"})).await.is_err());
    assert!(link.is_symlink());
    assert_eq!(fs::read_to_string(dir.join("real.md")).unwrap(), "layer\n");
}

#[tokio::test]
async fn matching_is_bounded_and_empty_selectors_match_nothing() {
    let mut rig = rig().await;
    let candidate = json!({"model":"o3","provider":"openai"});
    let mut args = json!({"candidates":vec![candidate.clone();5000]});
    assert_eq!(rig.call(MATCH, args.clone()).await.unwrap()["matches"], json!(vec![true; 5000]));
    args["candidates"].as_array_mut().unwrap().push(candidate.clone());
    assert!(rig.call(MATCH, args).await.is_err());
    for key in ["families", "models", "providers"] {
        let mut args = json!({"candidates":[candidate]});
        args[key] = json!([]);
        assert_eq!(rig.call(MATCH, args).await.unwrap(), json!({"matches":[false]}));
    }
}

/// `:` is refused in a name that Coy gives, since Windows has no such file; one made by hand on Linux is still the user's to edit and delete.
#[cfg(unix)]
#[tokio::test]
async fn a_file_named_by_hand_and_a_linked_folder_are_served() {
    let mut rig = rig().await;
    let (dir, elsewhere) = (rig.data.path().join("prompt-layers"), rig.data.path().join("dotfiles"));
    fs::create_dir_all(&elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &dir).unwrap();
    for name in ["a: b.md", "c?.md"] {
        fs::write(elsewhere.join(name), "layer\n").unwrap();
    }
    let layers = rig.call(LIST, json!({})).await.unwrap()["layers"].clone();
    let mut rename = input("a b");
    rename["input"]["previousId"] = layers[0]["id"].clone();
    rename["input"]["expectedRevision"] = layers[0]["revision"].clone();
    assert_eq!(rig.call(SAVE, rename).await.unwrap()["id"], "a b");
    rig.call(DELETE, json!({ "id": layers[1]["id"], "expectedRevision": layers[1]["revision"] })).await.unwrap();
    assert_eq!(mixdog_testkit::entry_names(&elsewhere), ["a b.md"]);
    assert!(dir.is_symlink());
}

#[tokio::test]
async fn an_older_editor_keeps_a_layers_skill_and_plugins_and_null_removes_them() {
    let mut rig = rig().await;
    let args = json!({"input":{"id":"one","enabled":true,"body":"", "skill":"plugin:p:style", "plugins":["p"]}});
    let saved = rig.call(SAVE, args).await.unwrap();
    assert!(saved.get("problem").is_none());
    let mut old = input("one");
    old["input"]["expectedRevision"] = saved["revision"].clone();
    let saved = rig.call(SAVE, old).await.unwrap();
    assert_eq!(saved["body"], "layer");
    assert_eq!(saved["skill"], "plugin:p:style");
    assert_eq!(saved["plugins"], json!(["p"]));
    assert_eq!(rig.call(LIST, json!({})).await.unwrap()["layers"][0], saved);
    let mut args = json!({"input":{"id":"one","enabled":true,"body":"", "skill":null, "expectedRevision":saved["revision"]}});
    let plugin_only = rig.call(SAVE, args.clone()).await.unwrap();
    assert_eq!(plugin_only.get("skill"), Some(&Value::Null));
    assert!(plugin_only.get("problem").is_none());
    args["input"]["expectedRevision"] = plugin_only["revision"].clone();
    args["input"]["plugins"] = Value::Null;
    assert!(rig.call(SAVE, args.clone()).await.is_err());
    args["input"]["skill"] = json!("other");
    let skill_only = rig.call(SAVE, args).await.unwrap();
    assert_eq!(skill_only.get("plugins"), Some(&Value::Null));
    assert_eq!(skill_only["skill"], "other");
    assert!(skill_only.get("problem").is_none());
}

#[tokio::test]
async fn layer_skill_and_plugins_must_fit_their_lines() {
    let mut rig = rig().await;
    for skill in ["bad\nkey", "bad\tkey", "two\u{2028}lines", &"한".repeat(201)] {
        let mut args = input("test");
        args["input"]["skill"] = json!(skill);
        assert!(rig.call(SAVE, args).await.is_err());
    }
    for plugins in [json!(["bad,id"]), json!(vec!["x"; 51]), json!([""])] {
        let mut args = input("test");
        args["input"]["plugins"] = plugins;
        assert!(rig.call(SAVE, args).await.is_err());
    }
}

#[tokio::test]
async fn a_layer_may_only_switch_texts_and_an_older_editor_keeps_the_switches() {
    let mut rig = rig().await;
    let mut args = json!({"input":{"id":"gpt","families":["gpt"],"enabled":true,"body":"", "baseOn":["shared/user-mine"],"baseOff":["role/agent"]}});
    let saved = rig.call(SAVE, args.clone()).await.unwrap();
    assert!(saved.get("problem").is_none());
    assert_eq!(rig.call(LIST, json!({})).await.unwrap()["layers"][0], saved);
    let mut old = json!({"input":{"id":"gpt","families":["gpt"],"enabled":false,"body":"old","expectedRevision":saved["revision"]}});
    let edited = rig.call(SAVE, old.clone()).await.unwrap();
    assert_eq!(edited["baseOn"], json!(["shared/user-mine"]));
    assert_eq!(edited["baseOff"], json!(["role/agent"]));
    old["input"]["expectedRevision"] = edited["revision"].clone();
    old["input"]["baseOff"] = json!([]);
    old["input"]["baseOn"] = Value::Null;
    let cleared = rig.call(SAVE, old).await.unwrap();
    assert_eq!((&cleared["baseOn"], &cleared["baseOff"]), (&json!([]), &json!([])));
    assert!(!fs::read_to_string(rig.data.path().join("prompt-layers/gpt.md")).unwrap().contains("base-"));
    args["input"]["id"] = json!("bad");
    for key in ["role/lead-identity", "role/lead-persona", "role/mixy", "model/lead", "project/a", "shared/", "layer/a/b", "shared/x\nmodels: x"] {
        args["input"]["baseOn"] = json!([key]);
        assert!(rig.call(SAVE, args.clone()).await.is_err(), "{key}");
    }
    args["input"]["baseOn"] = json!(vec!["role/lead"; 101]);
    assert!(rig.call(SAVE, args.clone()).await.is_err());
    args["input"]["baseOn"] = Value::Null;
    args["input"]["families"] = Value::Null;
    args["input"]["body"] = json!("general");
    args["input"]["baseOff"] = json!(["role/lead"]);
    assert!(rig.call(SAVE, args.clone()).await.is_err(), "a general layer switches nothing");
    args["input"]["families"] = json!(["claude"]);
    args["input"]["baseOff"] = json!(["layer/gpt", "layer/gone", "role/lead"]);
    let saved = rig.call(SAVE, args).await.unwrap();
    assert_eq!(saved["baseOff"], json!(["layer/gone", "role/lead"]), "that for one family is no base instruction, and does not hold up a save");
}

#[tokio::test]
async fn a_rename_updates_both_lists_but_not_the_body_or_other_keys() {
    let mut rig = rig().await;
    let first = rig.call(SAVE, input("mine")).await.unwrap();
    let path = rig.data.path().join("prompt-layers/some.md");
    let untouched = "models:\n - gpt-*\n# layer/mine\nextra: layer/mine\n---\n  layer/mine  \n";
    fs::write(&path, format!("---\nbase-on: [layer/mine, layer/mine2]\nbase-off:\n  - layer/mine\n{untouched}")).unwrap();
    let args = json!({"input":{"id":"a, b","previousId":"mine","enabled":true,"body":"new","expectedRevision":first["revision"]}});
    rig.call(SAVE, args).await.unwrap();
    let layers = rig.call(LIST, json!({})).await.unwrap();
    let some = &layers["layers"][1];
    assert_eq!(some["baseOn"], json!(["layer/a, b", "layer/mine2"]));
    assert_eq!(some["baseOff"], json!(["layer/a, b"]));
    assert!(fs::read_to_string(path).unwrap().ends_with(untouched));
}
