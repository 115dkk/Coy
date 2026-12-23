//! A project may be below the work tree root. The exclusion belongs to the common directory.
use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;

pub(super) fn exclude(folder: &Path) -> io::Result<()> {
    let marker = folder.join(".coy/project.id");
    if !marker.is_file() || folder.metadata()?.permissions().readonly() {
        return Ok(());
    }
    let Ok(repo) = gix::discover(folder) else { return Ok(()) };
    let Some(root) = repo.workdir() else { return Ok(()) };
    let Ok(relative) = marker.strip_prefix(root) else { return Ok(()) };
    let Some(path) = relative.to_str() else { return Ok(()) };
    #[cfg(windows)]
    let path = path.replace('\\', "/");
    let Ok(index) = repo.index_or_empty() else { return Ok(()) };
    if path.contains(['\n', '\r']) || index.entry_index_by_path(path.as_bytes().into()).is_ok() {
        return Ok(());
    }
    let mut rule = String::from("/");
    for c in path.chars() {
        if matches!(c, '*' | '?' | '[' | ']' | '\\') {
            rule.push('\\');
        }
        rule.push(c);
    }
    let common = repo.common_dir();
    let info = common.join("info");
    if common.metadata()?.permissions().readonly() || root.metadata()?.permissions().readonly() {
        return Ok(());
    }
    if !info.exists() {
        fs::create_dir(&info)?;
    }
    let meta = info.symlink_metadata()?;
    if !meta.is_dir() || meta.permissions().readonly() {
        return Ok(());
    }
    let file = info.join("exclude");
    if let Ok(meta) = file.symlink_metadata()
        && (!meta.is_file() || meta.permissions().readonly())
    {
        return Ok(());
    }
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NOFOLLOW);
    let mut file = options.append(true).read(true).create(true).open(file)?;
    file.try_lock().map_err(io::Error::from)?;
    let mut old = Vec::new();
    file.read_to_end(&mut old)?;
    if old.split(|b| *b == b'\n').any(|line| line.strip_suffix(b"\r").unwrap_or(line) == rule.as_bytes()) {
        return Ok(());
    }
    if !old.is_empty() && !old.ends_with(b"\n") {
        rule.insert(0, '\n');
    }
    rule.push('\n');
    file.write_all(rule.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn git(cwd: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git").current_dir(cwd).args(args).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }
    #[test]
    fn the_common_exclude_keeps_old_bytes_and_skips_tracked_markers() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().canonicalize().unwrap();
        git(&dir, &["init", "repo"]);
        let repo = dir.join("repo");
        fs::create_dir(repo.join(".coy")).unwrap();
        fs::write(repo.join(".coy/project.id"), "app").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["-c", "user.email=test@example.invalid", "-c", "user.name=Test", "commit", "-m", "init"]);
        let file = repo.join(".git/info/exclude");
        fs::write(&file, b"old\xff").unwrap();
        exclude(&repo).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"old\xff");
        git(&repo, &["worktree", "add", "--detach", "../linked"]);
        let sub = dir.join("linked/sub[1]");
        fs::create_dir_all(sub.join(".coy")).unwrap();
        fs::write(sub.join(".coy/project.id"), "sub").unwrap();
        exclude(&sub).unwrap();
        exclude(&sub).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"old\xff\n/sub\\[1\\]/.coy/project.id\n");
        assert!(git(&sub, &["status", "--porcelain"]).is_empty());
        assert!(!sub.join(".gitignore").exists());
    }
}
