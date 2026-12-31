//! A prefix for the approval card, never a change to the verdict.
use super::{Reading, Rule, Shell, Word, matching};

// These prefixes are too broad for a single press. They remain legal in Settings.
#[rustfmt::skip]
const MANUAL: &[&str] = &[
    "csh", "ksh93", "tcsh", "nu", "elvish", "xonsh", "rbash", "yash", "mksh", "powershell_ise", "wscript", "cscript", "mshta", "python",
    "pythonw", "pypy", "py", "pyw", "ipython", "node", "nodejs", "perl", "ruby", "php", "lua", "luajit", "java", "js", "julia", "rscript",
    "awk", "gawk", "mawk", "sed", "npx", "bunx", "uvx", "tsx", "ts-node", "runas", "call", "start",
    "rm", "trash", "unlink", "rmdir", "rd", "del", "erase", "shred", "truncate", "dd", "mkfs", "format", "diskpart", "fdisk", "bcdedit",
    "diskutil", "wipefs", "shutdown", "reboot", "halt", "poweroff", "kill", "killall", "pkill", "taskkill", "chmod", "chown", "chgrp",
    "icacls", "cp", "copy", "xcopy", "robocopy", "mv", "ln", "move", "ren", "rename", "tee", "install", "patch", "tar", "unzip",
    "curl", "wget", "tftp", "wget2", "scp", "sftp", "ftp", "rsync", "nc", "ncat", "netcat", "socat", "sendmail", "mail", "sshpass",
    "ssh-keygen", "rclone",
    "remove-item", "remove-itemproperty", "set-item", "set-itemproperty", "copy-item", "copy-itemproperty", "move-item",
    "move-itemproperty", "rename-item", "clear-content", "clear-item", "clear-itemproperty", "set-content", "add-content", "out-file",
    "tee-object", "export-csv", "invoke-command", "invoke-item", "invoke-webrequest", "invoke-restmethod", "start-job", "start-threadjob",
    "new-item", "stop-process", "stop-service", "stop-computer", "restart-computer", "send-mailmessage", "set-acl", "format-volume",
    "clear-disk", "start-bitstransfer",
    "git push", "git reset", "git clean", "git branch", "git tag", "git stash", "git worktree", "git update-ref", "git filter-branch",
    "git revert", "git rm", "git restore", "git checkout", "git rebase", "git apply", "git send-email",
    "gh pr", "gh secret", "gh variable", "gh gist", "gh ssh-key", "gh repo create", "gh repo edit", "gh repo fork", "gh repo sync",
    "gh run delete", "gh run rerun", "gh issue edit", "gh issue close", "gh api", "gh auth", "gh release", "gh repo delete",
    "gh issue delete", "gh issue create", "gh issue comment", "gh workflow run",
    "docker run", "docker cp", "docker kill", "docker stop", "docker compose kill", "docker compose stop", "docker container kill",
    "docker container stop", "docker container remove", "docker image remove", "docker volume remove", "docker network remove",
    "docker exec", "docker rm", "docker rmi", "docker push", "docker system", "docker compose run", "docker compose exec",
    "docker compose down", "docker compose rm", "docker compose push", "docker container run", "docker container exec",
    "docker container rm", "docker container prune", "docker image rm", "docker image prune", "docker image push", "docker volume rm",
    "docker volume prune", "docker network rm", "docker network prune", "podman", "docker-compose", "buildah",
    "kubectl delete", "kubectl create", "kubectl edit", "kubectl scale", "kubectl rollout", "kubectl exec", "kubectl apply",
    "kubectl replace", "kubectl patch", "kubectl cp", "kubectl run", "terraform apply", "terraform destroy", "terraform state",
    "helm uninstall", "helm delete", "systemctl reboot", "systemctl poweroff",
    "deno run", "dotnet exec", "dotnet fsi", "go run", "cargo uninstall", "cargo login", "cargo yank", "deno eval", "deno repl", "bun run",
    "bun x", "bun exec", "uv run", "uv tool run", "uv pip uninstall", "poetry run", "npm exec", "npm x", "pnpm exec", "pnpm dlx",
    "yarn exec", "yarn dlx",
    "npm publish", "npm uninstall", "npm rm", "pnpm remove", "yarn remove", "bun remove", "uv remove", "poetry remove", "npm unpublish",
    "pnpm publish", "yarn publish", "bun publish", "cargo publish", "cargo clean", "dotnet publish", "uv publish", "poetry publish",
    "deno publish", "pip uninstall", "pip3 uninstall", "brew uninstall", "apt remove", "apt purge", "winget uninstall", "rustup uninstall",
];

fn subcommand(word: &Word) -> Option<&str> {
    let text = word.text.as_str();
    (word.literal
        && !text.starts_with('-')
        && text.chars().any(|c| c.is_alphabetic())
        && text.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ':'))
        && !text.ends_with(':')
        && !text.starts_with(':')
        && text.as_bytes().get(1) != Some(&b':'))
    .then_some(text)
}

fn program(text: &str, reading: Reading) -> String {
    let name = matching::program_name(text, reading);
    let leaf = text.rsplit(['/', '\\']).next().unwrap_or_default();
    if let Some(bare) = leaf.get(..name.len()).filter(|bare| bare.eq_ignore_ascii_case(&name)) {
        return bare.to_owned();
    }
    // Only expand aliases known to the matcher.
    match name.as_str() {
        "get-childitem" => "Get-ChildItem".into(),
        "get-content" => "Get-Content".into(),
        "get-item" => "Get-Item".into(),
        "get-process" => "Get-Process".into(),
        _ => name,
    }
}

pub(super) fn rule(words: &[Word], reading: Reading) -> Option<String> {
    let mut prefix = program(&words.first()?.text, reading);
    let name = prefix.to_ascii_lowercase();
    if !prefix.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_')) || !prefix.chars().any(char::is_alphabetic) {
        return None;
    }
    // Versioned interpreters have the same reach as the unversioned program.
    if ["python", "pypy", "ruby", "perl", "php", "lua", "node"]
        .iter()
        .any(|base| name.strip_prefix(base).is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit())))
    {
        return None;
    }
    let arg = |at| words.get(at).and_then(subcommand);
    let first = arg(1).unwrap_or_default().to_ascii_lowercase();
    let count = match name.as_str() {
        "npm" | "pnpm" | "yarn" | "bun" if matches!(first.as_str(), "run" | "run-script") => 2,
        "docker" if matches!(first.as_str(), "compose" | "container" | "image" | "volume" | "network") => 2,
        "uv" if matches!(first.as_str(), "pip" | "tool") => 2,
        "gh" => 2,
        "cargo" | "git" | "npm" | "pnpm" | "yarn" | "bun" | "docker" | "kubectl" | "go" | "dotnet" | "pip" | "pip3" | "uv" | "systemctl" | "brew" | "apt"
        | "winget" | "rustup" | "make" | "just" | "deno" | "poetry" | "terraform" | "helm" => 1,
        _ => 0,
    };
    for at in 1..=count {
        prefix.push(' ');
        prefix.push_str(arg(at)?);
    }
    let lower = prefix.to_ascii_lowercase();
    if MANUAL.iter().any(|key| lower.strip_prefix(key).is_some_and(|tail| tail.is_empty() || tail.starts_with(' '))) {
        return None;
    }
    if reading.shell == Shell::PowerShell && matches!(name.split_once('-'), Some(("remove" | "invoke" | "send" | "clear" | "export" | "set", _))) {
        return None;
    }
    Rule::read(&prefix, reading).ok()?.covers(words, reading).then_some(prefix)
}
