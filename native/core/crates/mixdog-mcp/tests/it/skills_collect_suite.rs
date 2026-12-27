//! Collecting skills from the global, plugin and bundled roots, and which collected skill is offered: every root's skill of a name is
//! collected in root order, a skill outside a plugin lives in a folder of its own name, a document that does not parse is skipped, and a bundled skill that
//! needs a feature follows that feature rather than the switched-off list.
#![allow(clippy::disallowed_methods, reason = "test fixtures lay out skill folders")]

use std::collections::HashSet;
use std::path::Path;
use std::path::PathBuf;

use mixdog_mcp::skills::SkillGate;
use mixdog_mcp::skills::SkillRoot;
use mixdog_mcp::skills::SkillSource;
use mixdog_mcp::skills::build_manifest;
use mixdog_mcp::skills::collect_skills;
use mixdog_rt::LaneToken;
use tokio_util::sync::CancellationToken;

fn write(root: &Path, relative: &str, text: &str) {
    let file = root.join(relative);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

fn document(name: &str, description: &str, extra: &str) -> String {
    format!("---\nname: {name}\ndescription: {description}\n{extra}---\n\nBody of {name}\n")
}

async fn collected(data: PathBuf, roots: Vec<SkillRoot>) -> Vec<mixdog_mcp::skills::Skill> {
    let tokens = mixdog_rt::testing::tokens();
    tokens.maintenance_io.submit(&CancellationToken::new(), move |lane| collect_skills(lane, &data, &roots)).unwrap().await.unwrap()
}

#[tokio::test]
async fn equal_skill_names_keep_registry_precedence_but_commands_have_namespaces() {
    let dir = tempfile::tempdir().unwrap();
    let mut roots = Vec::new();
    for name in ["a", "b"] {
        let root = dir.path().join(name);
        write(&root, ".claude-plugin/plugin.json", &format!(r#"{{"name":"{name}"}}"#));
        write(&root, "skills/check/SKILL.md", &document("check", name, ""));
        write(&root, "commands/go.md", "Go");
        roots.push(SkillRoot { dir: root, source: SkillSource::Plugin, plugin: Some(name.to_owned()) });
    }
    let skills = collected(dir.path().join("data"), roots).await;
    let mut gate = SkillGate::default();
    let offered = |gate: &SkillGate| gate.offered(&skills).iter().map(|s| s.key()).collect::<HashSet<_>>();
    let names = offered(&gate);
    assert!(names.contains("plugin:a:check") && !names.contains("plugin:b:check"));
    assert!(names.contains("plugin:a:a:go") && names.contains("plugin:b:b:go"));
    gate.disabled.insert("plugin:a:check".into());
    assert!(offered(&gate).contains("plugin:b:check"));
    let mut many = vec![skills[0].clone(); 500];
    for (i, skill) in many.iter_mut().enumerate() {
        skill.name = format!("test-{i}");
        skill.description = "x".repeat(200);
    }
    let manifest = build_manifest(&many.iter().collect::<Vec<_>>());
    assert!(manifest.len() <= mixdog_mcp::skills::PLUGIN_LISTING_BYTES + 150);
}

#[tokio::test]
async fn command_sources_stay_inside_the_plugin_and_can_be_renamed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("demo");
    write(
        &root,
        ".claude-plugin/plugin.json",
        r#"{"name":"sample","commands":{"safe":{"source":"./real.md","description":"From manifest"},"escape":{"source":"../bad.md"},"link":{"source":"./linked.md"}}}"#,
    );
    write(&root, "real.md", "Run this");
    write(dir.path(), "bad.md", "Not a command");
    #[cfg(unix)]
    std::os::unix::fs::symlink("../bad.md", root.join("linked.md")).unwrap();
    let skills = collected(dir.path().join("data"), vec![SkillRoot { dir: root, source: SkillSource::Plugin, plugin: Some("id".into()) }]).await;
    assert_eq!(skills.len(), 1);
    assert_eq!(skills[0].name, "sample:safe");
    assert_eq!(skills[0].description, "From manifest");
}
