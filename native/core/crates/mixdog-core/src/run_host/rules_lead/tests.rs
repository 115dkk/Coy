#![allow(clippy::disallowed_methods, reason = "fixture files for the live prompt")]
use super::*;
use mixdog_core_base::support::testing::{request, value, with_op};
use mixdog_core_config::config::output_style::ANCHOR;
use mixdog_core_prompt::prompt::notice::{OwnedSections, acknowledge_pending, snapshot_pending, stage_prompt_settings_notice};
use mixdog_core_prompt::prompt::source_files::LiveFiles;
use mixdog_store::schema::record::Header;
use serde_json::json;

use super::super::rules::tests::instruction_service;

#[tokio::test]
async fn the_editor_and_the_prompt_send_the_same_output_style() {
    let root = tempfile::tempdir().unwrap();
    let service = instruction_service(root.path()).await;
    let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../src");
    let paths = LeadPaths { route: None, plugin_root: &shipped, data_dir: root.path(), config: None, files: &LiveFiles };
    let read = || value(&*service, request("instructions/getOutputStyle", json!({}), None));
    let edit = |method, input, op| value(&*service, request(method, with_op(json!({"input":input}), op), Some(op)));
    let initial = read().await.unwrap();
    assert_eq!(initial["kind"], "simple");
    let kinds = initial["kinds"].as_array().unwrap();
    assert_eq!(kinds.len(), 4);
    for (kind, id) in kinds.iter().zip(["detailed", "simple", "minimal", "extreme-minimal"]) {
        assert_eq!(kind["id"], id);
        assert_eq!(kind["own"], false);
        let config = json!({"outputStyle":id});
        let meta = build_lead_meta_content(&LeadPaths { config: Some(&config), ..paths }, true);
        let source = |id| strip_frontmatter(&std::fs::read_to_string(shipped.join(format!("output-styles/{id}.md"))).unwrap());
        assert_eq!(kind["body"], format!("{ANCHOR}\n\n{}\n\n{}", source("common"), source(id)));
        assert_eq!(meta, format!("# Output Style: {}\n\n{}", kind["label"].as_str().unwrap(), kind["body"].as_str().unwrap()));
    }
    let live = || OwnedSections { meta: build_lead_meta_content(&paths, true), ..OwnedSections::default() };
    let mut session = Header::new();
    session.insert("promptSettings".into(), live().record());
    let mut told_once = |message: &str| {
        let sections = live();
        stage_prompt_settings_notice(&mut session, &sections, 1);
        let (revision, content) = snapshot_pending(&session).unwrap();
        assert!(content.contains(message), "{content}");
        assert!(acknowledge_pending(&mut session, revision));
        stage_prompt_settings_notice(&mut session, &sections, 1);
        assert!(snapshot_pending(&session).is_none());
    };
    let body = "# Prose\nUse examples.";
    let saved = edit("instructions/saveOutputStyle", json!({"body":body, "expectedRevision":initial["revision"]}), 1).await.unwrap();
    assert_eq!(saved, read().await.unwrap());
    assert_eq!(live().meta, format!("# Output Style: Own text\n\n{body}"));
    told_once(body);
    let off = json!({"disabledBlocks":["outputStyle/chosen"]});
    let meta = edit("instructions/saveHarnessMeta", off.clone(), 2).await.unwrap();
    assert_eq!(meta["disabledBlocks"], off["disabledBlocks"]);
    assert!(live().meta.is_empty());
    assert_eq!(read().await.unwrap(), saved);
    let profile = json!({"agent":{"profile":{"language":"ko","experienceLevel":"expert"}}});
    let profiled = LeadPaths { config: Some(&profile), ..paths };
    assert!(!build_lead_meta_content(&profiled, true).contains("Output style"));
    let language = build_lead_language_content(&profiled, true, "ko");
    assert!(!language.contains("output style") && language.contains("Keep identifiers"));
    told_once("No output style applies any more.");
    edit("instructions/saveHarnessMeta", json!({"disabledBlocks":[]}), 3).await.unwrap();
    told_once(body);
}
