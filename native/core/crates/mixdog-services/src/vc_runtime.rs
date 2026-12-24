//! Microsoft's C and C++ runtime (`VCRUNTIME140.dll`, `MSVCP140.dll`) for the programs that Coy downloads on Windows: memory's PostgreSQL, the
//! servers of local models and of speech. They come built for it, and a fresh Windows does not have it. Coy has it beside its browser engine,
//! so these programs get that folder at the end of their `PATH`: whatever lies beside them or in Windows itself is taken before.

use std::ffi::OsStr;
use std::path::Path;
use std::path::PathBuf;
use std::sync::LazyLock;

/// Where a packed core has it, from the folder of `coyd`.
const BESIDE: &str = "native-tools/engine";
const LIBRARY: &str = "vcruntime140.dll";

/// The folder of this core, which does not change while it runs.
static HERE: LazyLock<Option<PathBuf>> = LazyLock::new(|| folder(std::env::current_exe().ok()?.parent()?));

#[allow(clippy::disallowed_methods, reason = "one look at one file beside the program, once in the life of a core")]
fn folder(programs: &Path) -> Option<PathBuf> {
    let folder = programs.join(BESIDE);
    folder.join(LIBRARY).is_file().then_some(folder)
}

fn with_folder(path: &OsStr, folder: PathBuf) -> Option<String> {
    let folders = std::env::split_paths(path).chain([folder]);
    Some(std::env::join_paths(folders).ok()?.to_string_lossy().into_owned())
}

/// The `PATH` for a program that would have `path` otherwise. `None` where there is nothing to add: on other systems, and in a core that is not
/// packed.
pub(crate) fn path(path: &OsStr) -> Option<String> {
    if !cfg!(windows) {
        return None;
    }
    with_folder(path, HERE.clone()?)
}

/// The variable for a program that inherits this one's environment.
pub(crate) fn variable() -> Option<(String, String)> {
    Some(("PATH".to_owned(), path(&std::env::var_os("PATH").unwrap_or_default())?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_of_the_runtime_comes_last_and_only_when_it_is_there() {
        let core = tempfile::tempdir().unwrap();
        assert_eq!(folder(core.path()), None, "a core that is not packed");
        let engine = core.path().join("native-tools").join("engine");
        std::fs::create_dir_all(&engine).unwrap();
        assert_eq!(folder(core.path()), None, "an engine without it");
        std::fs::write(engine.join(LIBRARY), "").unwrap();
        let before = std::env::join_paths(["first", "second"]).unwrap();
        let after = with_folder(&before, folder(core.path()).unwrap()).unwrap();
        let folders: Vec<_> = std::env::split_paths(&after).collect();
        assert_eq!(folders, [PathBuf::from("first"), PathBuf::from("second"), core.path().join(BESIDE)]);
    }
}
