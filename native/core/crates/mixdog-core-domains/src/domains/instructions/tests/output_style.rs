use super::*;
use mixdog_core_config::config::output_style::ANCHOR;

const GET: &str = "instructions/getOutputStyle";
const SAVE: &str = "instructions/saveOutputStyle";

#[tokio::test]
async fn an_edit_becomes_own_and_a_default_leaves_it_for_later() {
    let mut rig = rig().await;
    let before = rig.call(GET, json!({})).await.unwrap();
    let input = json!({"body":"Write to me.", "expectedRevision":before["revision"]});
    let own = rig.call(SAVE, json!({"input":input})).await.unwrap();
    assert_eq!(own["kind"], "own");
    assert_eq!(own["kinds"][4]["own"], true);
    let path = rig.data.path().join("output-styles/own.md");
    let file = std::fs::read_to_string(&path).unwrap();
    assert_eq!(file, "---\nname: own\ntitle: Own text\nkeep-shared-format: false\n---\n\nWrite to me.\n");
    assert_eq!(rig.service.styles.status().await.unwrap()["current"]["id"], "own");
    let error = rig.call(SAVE, json!({"input":input})).await.unwrap_err();
    assert_eq!(refusal(error).0.as_deref(), Some(CONFLICT));
    for body in [" \n", "a\0b", &"x".repeat(FILE_MAX_BYTES)] {
        assert!(rig.call(SAVE, json!({"input":{"body":body}})).await.is_err());
    }
    assert_eq!(*rig.announced.0.lock().unwrap(), 1);
    rig.service.styles.set("minimal").await.unwrap();
    assert_eq!(rig.call(GET, json!({})).await.unwrap()["kind"], "minimal");
    rig.service.styles.set("own").await.unwrap();
    assert_eq!(rig.call(GET, json!({})).await.unwrap(), own);
    let simple = rig.call(SAVE, json!({"input":{"body":before["body"]}})).await.unwrap();
    assert_eq!(simple["kind"], "simple");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), file);
    assert!(!backup_path(&path).exists());
    rig.service.styles.set("own").await.unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(rig.call(GET, json!({})).await.unwrap(), before);
}

#[tokio::test]
async fn editing_an_import_keeps_its_file_and_metadata_but_not_the_shared_prefix() {
    let mut rig = rig().await;
    let dir = rig.data.path().join("output-styles");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("common.md"), "Format.").unwrap();
    std::fs::write(dir.join("minimal.md"), "Short.").unwrap();
    let path = dir.join("imported.md");
    let header = "name: mine\ntitle: My Way\naliases: concise2\ncustom: kept";
    std::fs::write(&path, format!("---\n{header}\nkeep-shared-format: true\n---\n\nShort.")).unwrap();
    rig.service.styles.set("concise2").await.unwrap();
    let before = rig.call(GET, json!({})).await.unwrap();
    assert_eq!(before["kind"], "mine");
    assert_eq!(before["body"], format!("{ANCHOR}\n\nFormat.\n\nShort."));
    assert_eq!(before["kinds"][2]["own"], false);
    assert_eq!(before["kinds"][4]["own"], true);
    rig.service.styles.set("minimal").await.unwrap();
    let same_text = rig.call(GET, json!({})).await.unwrap();
    assert_eq!(before["body"], same_text["body"]);
    assert_ne!(before["revision"], same_text["revision"]);
    rig.service.styles.set("mine").await.unwrap();
    let after = rig.call(SAVE, json!({"input":{"body":"Be direct.", "expectedRevision":before["revision"]}})).await.unwrap();
    assert_eq!(after["kind"], "mine");
    assert_eq!(after["body"], "Be direct.");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), format!("---\n{header}\nkeep-shared-format: false\n---\n\nBe direct.\n"));
    assert!(backup_path(&path).exists());
    assert!(!dir.join("own.md").exists());
}
