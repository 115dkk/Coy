//! Embeds the shipped tree (ADR 0018) and fails a release-profile build with a development-only feature (native/core/build-support/dev_only.rs).

#![allow(clippy::disallowed_methods, reason = "a build script runs before any runtime exists")]

#[path = "../../build-support/dev_only.rs"]
mod dev_only;

use std::fmt::Write;
use std::fs;
use std::path::Path;

use sha2::{Digest, Sha256};

const FOLDERS: &[&str] = &["agents", "defaults", "orchestration", "output-styles", "rules", "runtime/channels/data", "workflows"];

fn collect(root: &Path, dir: &str, files: &mut Vec<String>) {
    for entry in fs::read_dir(root.join(dir)).expect("read shipped directory") {
        let entry = entry.expect("shipped directory entry");
        let name = entry.file_name().into_string().expect("UTF-8 shipped name");
        let path = format!("{dir}/{name}");
        let kind = entry.file_type().expect("shipped file type");
        if kind.is_dir() {
            collect(root, &path, files);
        } else if !name.ends_with(".test.mjs") {
            assert!(kind.is_file(), "not a regular shipped file: {path}");
            files.push(path);
        }
    }
}

fn embed() {
    let root = Path::new("../../../../src");
    let mut files = Vec::new();
    for folder in FOLDERS {
        println!("cargo:rerun-if-changed={}/{folder}", root.display());
        collect(root, folder, &mut files);
    }
    files.sort_unstable();
    let mut hash = Sha256::new();
    let mut table = String::from("static FILES: &[(&str, &[u8])] = &[\n");
    for path in files {
        let bytes = fs::read(root.join(&path)).expect("read shipped file");
        for part in [path.as_bytes(), &bytes] {
            hash.update((part.len() as u64).to_le_bytes());
            hash.update(part);
        }
        writeln!(table, r#"({path:?}, include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../src/", {path:?}))),"#).unwrap();
    }
    writeln!(table, "];\nconst HASH: &str = \"{:x}\";", hash.finalize()).unwrap();
    let out = std::env::var_os("OUT_DIR").expect("Cargo output directory");
    fs::write(Path::new(&out).join("shipped.rs"), table).expect("write shipped table");
}

fn main() {
    embed();
    dev_only::refuse_in_release(&["replay-controls", "test-hooks"]);
}
