//! The Codex view of a Coy call (<https://learn.chatgpt.com/docs/hooks>): a command is `Bash`, every change of files is an
//! `apply_patch`, and both have their text in `command`. The other tools keep their own names and arguments, as Codex's do.

use std::path::Path;

use serde_json::Value;
use serde_json::json;

use super::after::expand_home;
use super::claude;
use super::claude::Call;
use super::claude::Field;
use super::claude::Inverse;
use crate::hooks::Matcher;

const PATCH: &str = "apply_patch";
const COMMAND: &[Field] = &[("command", &["command"])];
const PATCH_TEXT: &[Field] = &[("command", &["patch"])];

/// Whether `matcher` names the tool `name`: a patch is also called an `Edit` and a `Write`.
pub(super) fn fires(matcher: &Matcher, name: &str) -> bool {
    matcher.fires(name) || (name == PATCH && ["Edit", "Write"].iter().any(|other| matcher.fires(other)))
}

pub(super) fn project(name: &str, args: &Value, cwd: &Path) -> Call {
    match claude::name_of(name) {
        // A terminal also has calls without a command, such as a look at its output.
        Some("Bash") if args["command"].is_string() => Call::fields("Bash", args, COMMAND, cwd),
        Some("Edit" | "Write") => Call { name: PATCH.into(), input: json!({"command": patch(name, args, cwd)}), inverse: Inverse::Split },
        _ if name == PATCH => Call::fields(PATCH, args, PATCH_TEXT, cwd),
        _ => Call { name: name.to_owned(), input: args.clone(), inverse: Inverse::Identity },
    }
}

/// The patch by which Codex would have made this change, as far as the call itself says it: the file is not read for it.
fn patch(name: &str, args: &Value, cwd: &Path) -> String {
    let mut out = vec!["*** Begin Patch".to_owned()];
    let path = |keys: &[&str]| {
        let named = keys.iter().find_map(|key| args[*key].as_str()).unwrap_or_default();
        cwd.join(expand_home(named)).to_string_lossy().into_owned()
    };
    match args["op"].as_str() {
        Some("delete") => out.push(format!("*** Delete File: {}", path(&["file_path", "path"]))),
        Some("move") => {
            out.push(format!("*** Update File: {}", path(&["file_path", "path"])));
            out.push(format!("*** Move to: {}", path(&["to"])));
        }
        _ => {
            let mut updated = String::new();
            for Call { name, input, .. } in claude::project(name, args, cwd) {
                let text = |key: &str| input[key].as_str().unwrap_or_default();
                let file = text("file_path");
                if name == "Write" {
                    out.push(format!("*** Add File: {file}"));
                    out.extend(text("content").lines().map(|line| format!("+{line}")));
                    continue;
                }
                if updated != file {
                    out.push(format!("*** Update File: {file}"));
                    file.clone_into(&mut updated);
                }
                hunk(&mut out, text("old_string"), text("new_string"));
            }
        }
    }
    out.push("*** End Patch".to_owned());
    out.join("\n")
}

/// The longest common subsequence of the lines stands as context: a hook that reads the added lines is to find no others.
fn hunk(out: &mut Vec<String>, old: &str, new: &str) {
    let (old, new): (Vec<_>, Vec<_>) = (old.lines().collect(), new.lines().collect());
    // A bit for each pair of lines, whether the old one goes before the new one is looked at: a whole file may stand here.
    let bit = |i: usize, j: usize| ((i * new.len() + j) / 64, 1_u64 << ((i * new.len() + j) % 64));
    let mut old_first = vec![0_u64; (old.len() * new.len()).div_ceil(64)];
    // How many lines of `old[i + 1..]` and `new[j..]` can stay, and the same from `i` on.
    let (mut below, mut here) = (vec![0_u32; new.len() + 1], vec![0_u32; new.len() + 1]);
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            here[j] = if old[i] == new[j] { below[j + 1] + 1 } else { below[j].max(here[j + 1]) };
            if below[j] >= here[j + 1] {
                let (word, mask) = bit(i, j);
                old_first[word] |= mask;
            }
        }
        std::mem::swap(&mut below, &mut here);
    }
    let old_goes_first = |i: usize, j: usize| {
        let (word, mask) = bit(i, j);
        old_first[word] & mask != 0
    };
    out.push("@@".to_owned());
    let (mut i, mut j) = (0, 0);
    while i < old.len() || j < new.len() {
        if i < old.len() && j < new.len() && old[i] == new[j] {
            out.push(format!(" {}", old[i]));
            (i, j) = (i + 1, j + 1);
        } else if i < old.len() && (j == new.len() || old_goes_first(i, j)) {
            out.push(format!("-{}", old[i]));
            i += 1;
        } else {
            out.push(format!("+{}", new[j]));
            j += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(name: &str, args: &Value, cwd: &Path) -> String {
        let call = project(name, args, cwd);
        assert_eq!(call.name, PATCH);
        call.input["command"].as_str().unwrap().to_owned()
    }

    #[test]
    fn a_change_of_a_file_is_a_patch_that_adds_only_what_is_new() {
        let cwd = Path::new("/workspace");
        let (a, b) = (cwd.join("a.md"), cwd.join("b.md"));
        let (a, b) = (a.display(), b.display());
        let patch = |lines: String| format!("*** Begin Patch\n{lines}\n*** End Patch");
        let cases = [
            (json!({"file_path":"a.md", "old_string":"", "new_string":"one\r\ntwo\n"}), format!("*** Add File: {a}\n+one\n+two")),
            (json!({"file_path":"a.md", "op":"overwrite", "new_string":"one"}), format!("*** Add File: {a}\n+one")),
            (
                json!({"file_path":"a.md", "old_string":"head\nold\ntail", "new_string":"head\nnew\nmore\ntail"}),
                format!("*** Update File: {a}\n@@\n head\n-old\n+new\n+more\n tail"),
            ),
            (json!({"file_path":"a.md", "old_string":"x\nx", "new_string":"x"}), format!("*** Update File: {a}\n@@\n x\n-x")),
            (
                json!({"file_path":"a.md", "old_string":"a\nstays\nb", "new_string":"A\nstays\nB\nC"}),
                format!("*** Update File: {a}\n@@\n-a\n+A\n stays\n-b\n+B\n+C"),
            ),
            (
                json!({"file_path":"a.md", "view":"A", "edits":[{"lines":[2],"text":"two"}, {"old_string":"three", "new_string":"3"}]}),
                format!("*** Update File: {a}\n@@\n+two\n@@\n-three\n+3"),
            ),
            (json!({"file_path":"a.md", "op":"delete"}), format!("*** Delete File: {a}")),
            (json!({"file_path":"a.md", "op":"move", "to":"b.md"}), format!("*** Update File: {a}\n*** Move to: {b}")),
        ];
        for (args, expected) in cases {
            assert_eq!(text("edit", &args, cwd), patch(expected), "{args}");
        }
        assert!(project("edit", &json!({"file_path":"a.md", "new_string":"x"}), cwd).rewrite(&json!({}), json!({"command":"y"})).is_none());
    }

    #[test]
    fn a_command_and_a_patch_of_the_models_own_can_be_changed_and_other_tools_stay_as_they_are() {
        let cwd = Path::new("/workspace");
        let args = json!({"command":"ls", "cwd":"sub", "timeout_ms":5});
        let call = project("shell", &args, cwd);
        assert_eq!((call.name.as_str(), &call.input), ("Bash", &json!({"command":"ls"})));
        assert_eq!(call.rewrite(&args, json!({"command":"pwd"})), Some(json!({"command":"pwd", "cwd":"sub", "timeout_ms":5})));
        let args = json!({"patch":"*** Begin Patch\n*** End Patch", "base_path":"sub"});
        let call = project(PATCH, &args, cwd);
        assert_eq!((call.name.as_str(), &call.input), (PATCH, &json!({"command":"*** Begin Patch\n*** End Patch"})));
        assert_eq!(call.rewrite(&args, json!({"command":"other"})), Some(json!({"patch":"other", "base_path":"sub"})));
        assert!(call.rewrite(&args, json!({})).is_none(), "a patch without its text is none");
        for name in ["mcp__db__read", "read", "terminal"] {
            let call = project(name, &args, cwd);
            assert_eq!((call.name.as_str(), &call.input), (name, &args));
        }
    }

    #[test]
    fn a_patch_goes_by_three_names() {
        for named in ["apply_patch", "^apply_patch$", "Edit|Write", "Write", "^(apply_patch|Bash)$|^mcp__", "*"] {
            assert!(fires(&Matcher::parse(Some(named)), PATCH), "{named}");
        }
        assert!(!fires(&Matcher::parse(Some("Bash")), PATCH));
        assert!(!fires(&Matcher::parse(Some("Edit")), "Bash"));
    }
}
