//! A shallow fetch into an empty directory, never a pull in an existing checkout. In particular
//! a local marketplace's `.git/config`, attributes, alternates and hooks are not trusted.
#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "blocking maintenance job; Git needs a private environment, a pack limit and process-tree containment"
)]

use std::fs;
use std::io::Read;
use std::path::Path;
use std::process::Command;
use std::process::Stdio;
use std::time::Duration;
use std::time::Instant;

use super::files::component;
use crate::containment::Containment;

const MAX_BYTES: u64 = 256 * 1024 * 1024;
const MAX_INVENTORY: u64 = 8 * 1024 * 1024;

fn oid(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn valid_ref(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 512
        && !s.starts_with('-')
        && !s.contains("..")
        && s.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && !part.ends_with(".lock")
                && !part.ends_with('.')
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        })
}

/// Resolve the shorthand before passing anything to Git. Do not accept credentials, relative
/// transports, remote helpers, ambiguous URLs, or two different places to specify the ref.
fn remote(source: &str, reference: Option<&str>, sha: Option<&str>) -> Result<(String, String), String> {
    let (source, fragment) = source.split_once('#').map_or((source, None), |(url, r)| (url, Some(r)));
    if (reference.is_some() && fragment.is_some()) || reference.or(fragment).is_some_and(|r| !valid_ref(r)) {
        return Err("invalid or duplicate Git ref".into());
    }
    if sha.is_some_and(|s| !oid(s)) {
        return Err("sha must be a full 40-character lowercase Git commit ID".into());
    }
    let bad = "expected owner/repo or a credential-free HTTPS or SSH Git URL";
    let word =
        |s: &str| !s.is_empty() && !s.starts_with('-') && !matches!(s, "." | "..") && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    let url = if let Some((owner, repo)) = source.split_once('/')
        && word(owner)
        && word(repo)
    {
        format!("https://github.com/{owner}/{}.git", repo.strip_suffix(".git").unwrap_or(repo))
    } else if let Some(scp) = source.strip_prefix("git@") {
        let (host, path) = scp.split_once(':').ok_or(bad)?;
        if !word(host) || !path.trim_start_matches('/').split('/').all(word) {
            return Err(bad.into());
        }
        source.to_owned()
    } else {
        let parsed = url::Url::parse(source).map_err(|_| bad)?;
        if !source.starts_with("https://") && !source.starts_with("ssh://")
            || !parsed.host_str().is_some_and(word)
            || parsed.password().is_some()
            || !parsed.username().is_empty() && (parsed.scheme() != "ssh" || !word(parsed.username()))
            || parsed.query().is_some()
            || !parsed.path().trim_matches('/').split('/').all(word)
            || source.contains(['%', '\\'])
            || source.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(bad.into());
        }
        parsed.to_string()
    };
    // The pin wins over the branch, even if the branch has since been removed.
    Ok((url, sha.or(reference).or(fragment).unwrap_or("HEAD").to_owned()))
}

pub(super) fn validate(source: &str, reference: Option<&str>, sha: Option<&str>) -> Result<(), String> {
    remote(source, reference, sha).map(|_| ())
}

fn io(e: std::io::Error) -> String {
    format!("Git: {e}")
}

fn pack_size(root: &Path) -> std::io::Result<u64> {
    let mut bytes = 0u64;
    for item in fs::read_dir(root.join(".git/objects/pack"))? {
        // index-pack renames its temporary files as soon as verification finishes.
        match item?.metadata() {
            Ok(meta) => bytes = bytes.saturating_add(meta.len()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(bytes)
}

const ACCESS: &str = "Repository not found or access denied. Check the URL and sign in with Git.";
const NETWORK: &str = "Cannot reach the Git host. Check the address, network and proxy settings.";
const MISSING_REF: &str = "Git branch or tag not found. Check the requested ref or commit.";
const NO_GIT: &str = "Git was not found. Install Git and make sure it is on PATH.";

fn spawn_error(e: std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::NotFound { NO_GIT.into() } else { "Could not start Git. Check the Git installation.".into() }
}

fn failure(stderr: impl Read) -> &'static str {
    // Even a URL in Git's own diagnostics can contain a credential.
    let mut bytes = Vec::new();
    let _ = stderr.take(4096).read_to_end(&mut bytes);
    let line = String::from_utf8_lossy(&bytes).lines().next().unwrap_or_default().to_ascii_lowercase();
    let has = |patterns: &[&str]| patterns.iter().any(|s| line.contains(s));
    if has(&["couldn't find remote ref", "not our ref", "unadvertised object", "remote branch"]) {
        MISSING_REF
    } else if has(&["could not resolve", "failed to connect", "connection refused", "connection timed out", "network is unreachable", "no route to host"]) {
        NETWORK
    } else if (line.contains("repository") && line.contains("not found"))
        || has(&[
            "authentication failed",
            "permission denied",
            "could not read username",
            "could not read password",
            "terminal prompts disabled",
            "error: 401",
            "error: 403",
            "error: 404",
            "access denied",
        ])
    {
        ACCESS
    } else if line.contains("host key verification failed") {
        "SSH host key verification failed. Verify the host in your SSH configuration."
    } else {
        "Git failed. Check the repository address and your Git settings."
    }
}

fn git_command(root: &Path, args: &[&str], ssh: Option<&str>) -> Command {
    let mut command = Command::new("git");
    for (key, _) in std::env::vars_os() {
        let name = key.to_string_lossy().to_ascii_uppercase();
        if name.starts_with("GIT_") && name != "GIT_SSL_CAINFO" && name != "GIT_SSL_CAPATH" {
            command.env_remove(key);
        }
    }
    command
        .current_dir(root)
        .stdin(Stdio::null())
        .env("GIT_DIR", ".git")
        .env("GIT_WORK_TREE", ".")
        .env("LC_ALL", "C")
        .env("GCM_INTERACTIVE", "never")
        .env("SSH_ASKPASS_REQUIRE", "never")
        .env("GIT_ALLOW_PROTOCOL", "https:ssh")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env_remove("GIT_ASKPASS")
        .env_remove("SSH_ASKPASS")
        .args([
            "-c",
            "credential.interactive=false",
            "-c",
            "core.askPass=",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.symlinks=false",
            "-c",
            "core.attributesFile=.git/disabled-attributes",
            "-c",
            "core.pager=",
            "-c",
            "submodule.recurse=false",
            "-c",
            "fetch.writeCommitGraph=false",
            "-c",
            "maintenance.auto=false",
            "-c",
            "gc.auto=0",
            "-c",
            "init.defaultObjectFormat=sha1",
            "-c",
            "core.hooksPath=.git/disabled-hooks",
            "-c",
            "http.followRedirects=initial",
            "-c",
            "fetch.fsckObjects=true",
            "-c",
            "fetch.unpackLimit=1",
            "-c",
            "core.protectHFS=true",
            "-c",
            "core.protectNTFS=true",
        ]);
    if let Some(ssh) = ssh {
        command.env("GIT_SSH_COMMAND", format!("{ssh} -oBatchMode=yes -oStrictHostKeyChecking=yes -oClearAllForwardings=yes -oForwardAgent=no"));
    }
    command.args(args);
    command
}

/// Keep the pack on disk so we can check its size during and after fetch.
fn run(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let ssh = if args[0] == "fetch" {
        let bytes = run(root, &["config", "--default", "ssh", "--get", "core.sshCommand"])?;
        Some(String::from_utf8(bytes).map_err(|_| "Invalid Git SSH command")?)
    } else {
        None
    };
    let mut command = git_command(root, args, ssh.as_deref().map(str::trim_end));
    // A pipe can block on progress output or a helper that keeps it open.
    let git = root.join(".git");
    let output = git.join("plugin-output");
    let errors = if args[0] == "init" { root.join("init-error") } else { git.join("plugin-error") };
    let capture = matches!(args[0], "config" | "rev-parse" | "ls-tree");
    if args[0] == "update-index" {
        command.stdin(fs::File::open(git.join("plugin-index")).map_err(io)?);
    }
    command.stdout(if capture { Stdio::from(fs::File::create_new(&output).map_err(io)?) } else { Stdio::null() });
    command.stderr(fs::File::create_new(&errors).map_err(io)?);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: only async-signal-safe operations before exec, as in the stdio transport.
        unsafe {
            command.pre_exec(|| {
                mixdog_spawn::warden::enter_session()?;
                let cap = MAX_BYTES as libc::rlim_t;
                let limit = libc::rlimit { rlim_cur: cap, rlim_max: cap };
                if libc::setrlimit(libc::RLIMIT_FSIZE, &limit) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW | CREATE_SUSPENDED; Containment resumes it inside its job.
        command.creation_flags(0x0800_0000 | 0x0000_0004);
    }
    let mut child = command.spawn().map_err(spawn_error)?;
    drop(command);
    let start = Instant::now();
    let result = (|| {
        let tree = Containment::attach_std(&child).map_err(io)?;
        loop {
            let status = child.try_wait().map_err(io)?;
            if status.is_some() {
                tree.mark_exited();
            }
            if start.elapsed() > Duration::from_secs(120) {
                return Err("Git timed out".into());
            }
            if args[0] == "fetch" && pack_size(root).map_err(io)? > MAX_BYTES {
                return Err("Git pack exceeds 256 MiB".into());
            }
            if fs::metadata(&errors).map_err(io)?.len() > MAX_INVENTORY {
                return Err("Git produced too much diagnostic output".into());
            }
            if capture && fs::metadata(&output).map_err(io)?.len() > MAX_INVENTORY {
                return Err("Git tree listing exceeds 8 MiB".into());
            }
            if let Some(status) = status {
                if !status.success() {
                    return Err(failure(fs::File::open(&errors).map_err(io)?).into());
                }
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        if !capture {
            return Ok(Vec::new());
        }
        let bytes = fs::read(&output).map_err(io)?;
        fs::remove_file(&output).map_err(io)?;
        Ok(bytes)
    })();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let _ = fs::remove_file(errors);
    result
}

/// Validate the *expanded* tree (including repeated blobs) before Git writes any plugin file.
#[derive(Default)]
struct Inventory {
    trees: String,
    paths: String,
    index: String,
}

fn inventory(bytes: &[u8]) -> Result<Inventory, String> {
    let bad = "invalid Git tree listing";
    let mut listing = Inventory::default();
    let mut remaining = MAX_BYTES;
    for (index, record) in std::str::from_utf8(bytes).map_err(|_| bad)?.split_terminator('\0').enumerate() {
        if index >= 50_000 {
            return Err("Git checkout exceeds 50,000 entries".into());
        }
        let (fields, path) = record.split_once('\t').ok_or(bad)?;
        // Do not let a nonportable filename in an unrelated directory block checkout.
        if path.split('/').any(|part| component(part).is_err()) {
            continue;
        }
        if path.split('/').count() > 65 {
            return Err("Git checkout is too deep".into());
        }
        let mut fields = fields.split_ascii_whitespace();
        let (mode, _kind, hash, size) = (fields.next().ok_or(bad)?, fields.next(), fields.next().filter(|s| oid(s)).ok_or(bad)?, fields.next().ok_or(bad)?);
        match mode {
            "040000" => listing.trees.push_str(&format!("{hash}\t{path}\n")),
            "100644" | "100755" | "120000" => {
                listing.index.push_str(&format!("{mode} {hash}\t{path}\0"));
                remaining = remaining.checked_sub(size.parse().map_err(|_| bad)?).ok_or("Git checkout exceeds 256 MiB")?;
            }
            "160000" => continue, // Never initialize submodules.
            _ => return Err("unsupported Git entry".into()),
        }
        listing.paths.push_str(&format!("{mode}\t{path}\n"));
    }
    Ok(listing)
}

pub(super) fn checkout(source: &str, reference: Option<&str>, sha: Option<&str>, dest: &Path) -> Result<String, String> {
    let (url, target) = remote(source, reference, sha)?;
    fs::create_dir(dest).map_err(io)?;
    run(dest, &["init", "--quiet", "--template=", "--", "."])?;
    run(dest, &["fetch", "--quiet", "--depth=1", "--no-tags", "--no-auto-maintenance", "--no-recurse-submodules", "--", &url, &target])?;
    let bytes = run(dest, &["rev-parse", "--verify", "--end-of-options", "FETCH_HEAD^{commit}"])?;
    let commit = std::str::from_utf8(&bytes).unwrap_or_default().trim();
    if !oid(commit) || sha.is_some_and(|expected| expected != commit) {
        return Err("Git commit does not match the requested sha".into());
    }
    run(dest, &["update-ref", "--no-deref", "--", "HEAD", commit])?;
    materialize(dest, commit)?;
    Ok(commit.to_owned())
}

fn materialize(dest: &Path, commit: &str) -> Result<(), String> {
    let listing = inventory(&run(dest, &["ls-tree", "-rltz", "--full-tree", commit, "--"])?)?;
    fs::write(dest.join(".git/plugin-trees"), listing.trees).map_err(io)?;
    fs::write(dest.join(".git/plugin-paths"), listing.paths).map_err(io)?;
    let index = dest.join(".git/plugin-index");
    fs::write(&index, listing.index).map_err(io)?;
    fs::create_dir_all(dest.join(".git/info")).map_err(io)?;
    fs::write(dest.join(".git/info/attributes"), "* -filter -text -ident -working-tree-encoding\n").map_err(io)?;
    run(dest, &["update-index", "-z", "--index-info"])?;
    fs::remove_file(index).map_err(io)?;
    run(dest, &["checkout-index", "--all"])?;
    Ok(())
}

/// Never launch Git in a user's folder. Ignore linked worktrees, redirects and unusual ref
/// storage. For local repositories without our tree inventory, use the repository commit.
pub(super) fn revision(root: &Path, relative: &Path) -> Option<String> {
    let git = root.join(".git");
    let read = |name: &str, limit: u64| -> Option<String> {
        let path = super::files::inside(&git, Path::new(name)).ok()?;
        let meta = fs::symlink_metadata(&path).ok()?;
        if !meta.is_file() || meta.len() > limit {
            return None;
        }
        let mut text = String::new();
        fs::File::open(path).ok()?.take(limit + 1).read_to_string(&mut text).ok()?;
        (text.len() as u64 <= limit).then_some(text)
    };
    let head = read("HEAD", 1024)?;
    let head = head.trim();
    let commit = if let Some(name) = head.strip_prefix("ref: ") {
        if !name.starts_with("refs/heads/") || !valid_ref(name) {
            return None;
        }
        read(name, 128).map(|s| s.trim().to_owned()).or_else(|| {
            read("packed-refs", MAX_INVENTORY)?.lines().filter_map(|l| l.split_once(' ')).find(|(_, key)| *key == name).map(|(id, _)| id.to_owned())
        })?
    } else {
        head.to_owned()
    };
    if !oid(&commit) {
        return None;
    }
    if !relative.as_os_str().is_empty()
        && let Some(trees) = read("plugin-trees", MAX_INVENTORY)
    {
        for (id, path) in trees.lines().filter_map(|line| line.split_once('\t')) {
            if oid(id) && Path::new(path) == relative {
                return Some(id.to_owned());
            }
        }
    }
    Some(commit)
}

#[cfg(test)]
mod tests {
    use super::*;
    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn refs_and_transports_are_not_git_options_or_helpers() {
        for bad in [
            "--help",
            "ext::git fake",
            "file:///tmp/repo",
            "http://host/repo",
            "ssh://-p22/repo",
            "git@-p22:repo",
            "https://u:p@host/repo",
            "../repo",
            "a/b#--help",
            "a/b#refs/../tag",
            "a/b#main:other",
            "a/b#v1.lock",
            "a/b#",
        ] {
            assert!(validate(bad, None, None).is_err(), "{bad}");
        }
        assert_eq!(remote("owner/repo#feature/a", None, None).unwrap(), ("https://github.com/owner/repo.git".into(), "feature/a".into()));
        assert_eq!(remote("ssh://git@host:22/repo", Some("deleted"), Some(COMMIT)).unwrap().1, COMMIT);
        assert!(validate("git@host:owner/repo.git", None, None).is_ok());
        assert!(validate("owner/repo", None, Some(&COMMIT.to_uppercase())).is_err());
        assert!(validate("owner/repo", None, Some("1234")).is_err());
    }

    #[test]
    fn check_before_expanding_the_tree() {
        let big = format!("100644 blob {COMMIT} 200000000\tfile\0");
        assert!(inventory(big.as_bytes()).is_ok());
        assert!(inventory(big.repeat(2).as_bytes()).is_err());
        let link = format!("120000 blob {COMMIT} 3\tlink\0");
        assert!(inventory(link.as_bytes()).unwrap().paths.contains("120000\tlink\n"));
        assert!(inventory(format!("100644 blob {COMMIT} 3\tsub/CON.txt\0").as_bytes()).unwrap().index.is_empty());
    }

    #[test]
    fn checkout_uses_personal_settings_without_prompts_or_repository_programs() {
        let command = git_command(Path::new("."), &["fetch"], Some("ssh -i personal"));
        let args: Vec<_> = command.get_args().map(|s| s.to_str().unwrap()).collect();
        for key in [
            "core.symlinks=false",
            "core.fsmonitor=false",
            "core.hooksPath=.git/disabled-hooks",
            "fetch.fsckObjects=true",
            "http.followRedirects=initial",
            "submodule.recurse=false",
            "core.askPass=",
        ] {
            assert!(args.windows(2).any(|pair| pair == ["-c", key]), "{key}");
        }
        assert!(!args.iter().any(|s| s.starts_with("credential.helper=")));
        let env = |key: &str| command.get_envs().find(|(k, _)| *k == key).and_then(|(_, v)| v?.to_str());
        for key in ["GIT_CONFIG_NOSYSTEM", "GIT_CONFIG_GLOBAL", "SSH_ASKPASS"] {
            assert_eq!(env(key), None);
        }
        assert_eq!(env("GIT_ASKPASS"), None);
        assert_eq!(env("GIT_TERMINAL_PROMPT"), Some("0"));
        assert_eq!(env("GCM_INTERACTIVE"), Some("never"));
        assert_eq!(env("GIT_ALLOW_PROTOCOL"), Some("https:ssh"));
        assert_eq!(env("GIT_SSH_COMMAND"), Some("ssh -i personal -oBatchMode=yes -oStrictHostKeyChecking=yes -oClearAllForwardings=yes -oForwardAgent=no"));
    }

    #[test]
    fn diagnostics_are_fixed_messages_from_the_first_line_only() {
        for (line, message) in [
            ("remote: Repository not found.", ACCESS),
            ("fatal: could not read Username for 'private': terminal prompts disabled", ACCESS),
            ("fatal: Authentication failed for private", ACCESS),
            ("fatal: unable to access private: Could not resolve host: private", NETWORK),
            ("ssh: connect to host private port 22: Connection refused", NETWORK),
            ("fatal: couldn't find remote ref private", MISSING_REF),
        ] {
            assert_eq!(failure(line.as_bytes()), message);
        }
        let fallback = failure(&b""[..]);
        assert_eq!(failure(&b"private\nfatal: Authentication failed"[..]), fallback);
        let bytes = format!("{}Authentication failed", "x".repeat(4096));
        let mut input = bytes.as_bytes();
        assert_eq!(failure(&mut input), fallback);
        assert_eq!(input, b"Authentication failed");
        assert_eq!(spawn_error(std::io::ErrorKind::NotFound.into()), NO_GIT);
    }

    #[test]
    fn git_links_are_text_until_the_selected_plugin_is_copied() {
        use super::super::files::{CopyBudget, Folder, Tree};
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("checkout");
        fs::create_dir(&root).unwrap();
        run(&root, &["init", "--quiet", "--template=", "--", "."]).unwrap();
        // Construct the tree without requiring permission to create links on Windows.
        let git = |args: &[&str]| {
            let output = git_command(&root, args, None).output().unwrap();
            assert!(output.status.success());
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        for (mode, path, content) in [
            ("120000", "CLAUDE.md", "AGENTS.md"),
            ("100644", "AGENTS.md", "guide"),
            ("120000", "alias", "plugins/one"),
            ("120000", "plugins/one/shared", "../two/skills"),
            ("100644", "plugins/two/skills/SKILL.md", "shared skill"),
            ("120000", "plugins/one/file", "../../CLAUDE.md"),
            ("120000", "plugins/one/cycle", "cycle"),
            ("120000", "plugins/one/parent", ".."),
            ("120000", "plugins/one/out", "../../../outside"),
            ("120000", "plugins/one/abs", "/outside"),
            ("120000", "plugins/one/unlisted", "../../extra"),
            ("120000", "plugins/one/private", "../../.git/HEAD"),
        ] {
            fs::write(root.join(".git/blob"), content).unwrap();
            let hash = git(&["hash-object", "-w", "--no-filters", ".git/blob"]);
            git(&["update-index", "--add", "--cacheinfo", mode, &hash, path]);
        }
        let hash = git(&["write-tree"]);
        git(&["read-tree", "--empty"]);
        materialize(&root, &hash).unwrap();
        assert!(!root.join("CLAUDE.md").is_symlink());
        assert_eq!(fs::read_to_string(root.join("CLAUDE.md")).unwrap(), "AGENTS.md");
        fs::write(root.join("extra"), "not in the Git tree").unwrap();
        let tree = Tree::open(&root, false).unwrap();
        let (path, hops) = tree.folder(Path::new("alias")).unwrap();
        let dest = temp.path().join("installed");
        CopyBudget::default().copy(&Folder { tree, path, hops }, &dest).unwrap();
        assert_eq!(fs::read_to_string(dest.join("file")).unwrap(), "guide");
        assert_eq!(fs::read_to_string(dest.join("shared/SKILL.md")).unwrap(), "shared skill");
        assert_eq!(fs::read_dir(dest).unwrap().count(), 2);
    }

    #[test]
    fn local_revision_does_not_use_git_or_follow_gitdir_links() {
        let root = tempfile::tempdir().unwrap();
        let git = root.path().join(".git");
        fs::create_dir(&git).unwrap();
        fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(git.join("packed-refs"), format!("{COMMIT} refs/heads/main\n")).unwrap();
        assert_eq!(revision(root.path(), Path::new("")).as_deref(), Some(COMMIT));
        fs::write(git.join("HEAD"), "ref: refs/heads/../../../untrusted\n").unwrap();
        assert_eq!(revision(root.path(), Path::new("")), None);
    }

    #[test]
    #[ignore = "explicit network smoke test only"]
    fn https_marketplace() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("checkout");
        let commit = checkout("115dkk/agent-skills", None, None, &root).unwrap();
        assert_eq!(revision(&root, Path::new("")), Some(commit));
        assert!(root.join(".claude-plugin/marketplace.json").is_file());
    }
}
