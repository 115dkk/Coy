#![allow(clippy::disallowed_methods, clippy::disallowed_types, reason = "blocking file bodies run only as lane jobs")]
//! Keeps Coy's own marker of a project, `.coy/project.id`, out of Git's sight: it is nobody's work, and would otherwise stand among
//! the new files, go into "commit all" and into a stash. The rule goes to `info/exclude`, which Git shares with nobody, and never to
//! the person's `.gitignore`.

use std::fs;
use std::io;
use std::io::Read;
use std::io::Write;
use std::path::Path;

use crate::pathguard::canonical;

const MARKER: &str = ".coy/project.id";

/// Adds the marker of the project in `folder` to the exclude file of its repository, once, below what stands there. Nothing is done
/// without a marker or a repository, for a repository that cannot be written, and for a marker that Git tracks already.
pub fn exclude(folder: &Path) -> io::Result<()> {
    if !folder.join(MARKER).is_file() {
        return Ok(());
    }
    // Follows the `.git` file of a linked worktree and of a submodule. Both name the work tree with `..` or by a link.
    let Ok(repo) = gix::discover(folder) else { return Ok(()) };
    let Some(root) = repo.workdir().and_then(|root| canonical(root).ok()) else { return Ok(()) };
    let folder = canonical(folder)?;
    let Some(below) = folder.strip_prefix(&root).ok().and_then(Path::to_str) else { return Ok(()) };
    let below = if cfg!(windows) { below.replace('\\', "/") } else { below.to_owned() };
    let path = if below.is_empty() { MARKER.to_owned() } else { format!("{below}/{MARKER}") };
    // The file has a rule on each line, and no way to write a name with a line end in it.
    if path.contains(['\n', '\r']) {
        return Ok(());
    }
    let mut rule = format!("/{}", escaped(&path));

    let info = repo.common_dir().join("info");
    let file = info.join("exclude");
    let writable = |path: &Path| fs::metadata(path).map_or(true, |meta| !meta.permissions().readonly());
    // A link leads to a file that the person shares between repositories.
    if ![repo.common_dir(), &info, &file].into_iter().all(writable) || file.is_symlink() {
        return Ok(());
    }
    fs::create_dir_all(&info)?;
    let mut file = fs::OpenOptions::new().append(true).read(true).create(true).open(file)?;
    // Another core that writes it now writes the same rule, or the next opening does.
    file.try_lock()?;
    let mut old = Vec::new();
    file.read_to_end(&mut old)?;
    if old.split(|byte| *byte == b'\n').any(|line| line.trim_ascii_end() == rule.as_bytes()) {
        return Ok(());
    }
    // Last, since a large repository takes its time here.
    let Ok(index) = repo.index_or_empty() else { return Ok(()) };
    if index.entry_index_by_path(path.as_str().into()).is_ok() {
        return Ok(());
    }
    if !old.is_empty() && !old.ends_with(b"\n") {
        rule.insert(0, '\n');
    }
    rule.push('\n');
    file.write_all(rule.as_bytes())
}

/// `path` as a pattern that names itself alone.
fn escaped(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        if matches!(c, '*' | '?' | '[' | ']' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn git(cwd: &Path, args: &[&str]) -> String {
        let identity = ["-c", "user.email=test@example.invalid", "-c", "user.name=Test", "-c", "protocol.file.allow=always"];
        let out = std::process::Command::new("git").current_dir(cwd).args(identity).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }

    fn repository(dir: &tempfile::TempDir) -> PathBuf {
        let repo = canonical(dir.path()).unwrap().join("repo");
        fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-q"]);
        fs::write(repo.join("a.txt"), "a\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-qm", "first"]);
        repo
    }

    fn mark(folder: &Path) {
        fs::create_dir_all(folder.join(".coy")).unwrap();
        fs::write(folder.join(MARKER), "name\n").unwrap();
    }

    fn new_files(folder: &Path) -> String {
        git(folder, &["status", "--porcelain", "--untracked-files=all"])
    }

    #[test]
    fn the_marker_is_excluded_once_and_what_stood_there_stays() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repository(&dir);
        let file = repo.join(".git/info/exclude");
        fs::write(&file, b"old\xff").unwrap();
        exclude(&repo).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"old\xff", "there is no marker yet");
        let below = repo.join("a [1]");
        for folder in [&repo, &below] {
            mark(folder);
            exclude(folder).unwrap();
            exclude(folder).unwrap();
        }
        assert_eq!(fs::read(&file).unwrap(), b"old\xff\n/.coy/project.id\n/a \\[1\\]/.coy/project.id\n");
        assert_eq!(new_files(&repo), "");
        assert!(!repo.join(".gitignore").exists());
        fs::remove_dir_all(repo.join(".git/info")).unwrap();
        exclude(&repo).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"/.coy/project.id\n", "a repository made without its templates has no folder for it");
    }

    #[test]
    fn a_linked_worktree_and_a_submodule_have_it_in_their_common_folder() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repository(&dir);
        git(&repo, &["worktree", "add", "-q", "--detach", "../linked"]);
        let linked = repo.parent().unwrap().join("linked");
        mark(&linked);
        exclude(&linked).unwrap();
        assert!(fs::read_to_string(repo.join(".git/info/exclude")).unwrap().ends_with("\n/.coy/project.id\n"));
        assert_eq!(new_files(&linked), "");

        let outer = tempfile::tempdir().unwrap();
        let outer = repository(&outer);
        git(&outer, &["submodule", "--quiet", "add", repo.to_str().unwrap(), "inner"]);
        let inner = outer.join("inner");
        mark(&inner);
        exclude(&inner).unwrap();
        assert!(fs::read_to_string(outer.join(".git/modules/inner/info/exclude")).unwrap().ends_with("\n/.coy/project.id\n"));
        assert_eq!(new_files(&inner), "");
    }

    #[test]
    fn a_marker_that_git_tracks_and_a_repository_that_cannot_be_written_are_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repository(&dir);
        let file = repo.join(".git/info/exclude");
        let before = fs::read(&file).unwrap();
        mark(&repo);
        let mut closed = fs::metadata(&file).unwrap().permissions();
        let open = closed.clone();
        closed.set_readonly(true);
        fs::set_permissions(&file, closed).unwrap();
        exclude(&repo).unwrap();
        fs::set_permissions(&file, open).unwrap();
        assert_eq!(fs::read(&file).unwrap(), before);
        git(&repo, &["add", "."]);
        exclude(&repo).unwrap();
        assert_eq!(fs::read(&file).unwrap(), before);
        exclude(dir.path()).unwrap();
    }
}
