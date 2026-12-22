//! The folder a new task starts in until the person picks one.

use std::path::{Path, PathBuf};

use mixdog_protocol::ThreadSummary;

/// The folder the app was started in, when it is one to work in, as a terminal's is.
pub fn started_in() -> Option<String> {
    let folder = std::env::current_dir().ok()?;
    let program = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
    let system = std::env::var_os("SystemRoot").map(PathBuf::from);
    chosen(&folder, program.as_deref(), std::env::home_dir().as_deref(), system.as_deref()).then(|| folder.display().to_string())
}

/// A launcher starts a program in its own folder, the home folder, the root of a drive or the system's folder. The person chose
/// none of these, and a task must not write into the first or the last.
fn chosen(folder: &Path, program: Option<&Path>, home: Option<&Path>, system: Option<&Path>) -> bool {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let folder = real(folder);
    let within = |outer: Option<&Path>| outer.is_some_and(|outer| folder.starts_with(real(outer)));
    folder.parent().is_some() && home.map(real).as_ref() != Some(&folder) && !within(program) && !within(system)
}

/// The project of the newest session that has one, if its folder is still there.
pub fn last_used<'a>(newest_first: impl IntoIterator<Item = &'a ThreadSummary>) -> Option<String> {
    newest_first.into_iter().filter_map(|thread| thread.project_path.as_ref()).find(|path| Path::new(path).is_dir()).cloned()
}

#[cfg(test)]
mod tests {
    use std::fs::create_dir_all;

    use serde_json::json;

    use super::*;

    fn folders(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("coy-project-{name}-{}", std::process::id()));
        for folder in ["home/work", "home/app/core", "windows/System32"] {
            create_dir_all(root.join(folder)).unwrap();
        }
        root
    }

    #[test]
    fn a_folder_that_a_launcher_starts_programs_in_is_not_taken() {
        let root = folders("started");
        let (home, program, system) = (root.join("home"), root.join("home/app"), root.join("windows"));
        let taken = |folder: &Path| chosen(folder, Some(&program), Some(&home), Some(&system));
        assert!(taken(&home.join("work")), "a terminal's folder");
        assert!(!taken(&program) && !taken(&program.join("core")), "the program's own");
        assert!(!taken(&home) && !taken(&home.join("work/..")), "the home folder, however it is written");
        assert!(!taken(&system.join("System32")));
        assert!(!taken(root.ancestors().last().unwrap()), "the root");
        assert!(chosen(&home, None, None, None), "nothing is known of the others");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_newest_project_that_is_still_there_is_gone_on_with() {
        let root = folders("last");
        let thread = |project: Option<PathBuf>| -> ThreadSummary {
            let value = json!({"id":"t","title":"t","preview":"","updatedAt":1,"messageCount":0,"cwd":"/w","classification":{},"projectPath":project});
            serde_json::from_value(value).unwrap()
        };
        let work = root.join("home/work");
        let threads = [thread(None), thread(Some(root.join("gone"))), thread(Some(work.clone())), thread(Some(root.join("home")))];
        assert_eq!(last_used(&threads), Some(work.display().to_string()));
        assert_eq!(last_used(&threads[..2]), None);
        std::fs::remove_dir_all(root).unwrap();
    }
}
