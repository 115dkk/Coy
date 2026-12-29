//! PowerShell programs can change between spawns, but the conversation keeps its language.

/// `shellTypeFor(shell) === 'posix'`: a `bash`, `zsh` or `sh` program. Every other name is
/// PowerShell on Windows (`shellTypeFor`'s fallback there).
fn is_posix_shell(program: &str) -> bool {
    let stem = program_name(program).to_lowercase();
    matches!(stem.strip_suffix(".exe").unwrap_or(&stem), "bash" | "zsh" | "sh")
}

pub(crate) fn chosen_shell(windows: bool, configured: &str, env_shell: Option<&str>, default_program: &str) -> String {
    if !windows {
        return default_program.to_owned();
    }
    let explicit = if configured.is_empty() { env_shell.unwrap_or_default() } else { configured };
    if explicit.is_empty() || explicit == super::ShellKind::COY_BASH || is_posix_shell(explicit) { default_program.to_owned() } else { explicit.to_owned() }
}

/// `resolveShell()`'s default program: the kept one, else a probe on `lane` kept for the next
/// spawns until the setting changes (the setting is its only source the kept value tracks, as
/// Node's `_resolvedShell`). `Err` is the reason the probe could not run.
pub(crate) async fn default_program(
    source: &std::sync::Arc<dyn super::jobs::ShellSource>,
    lane: mixdog_rt::SpawnIo,
    cancel: &tokio_util::sync::CancellationToken,
    configured: &str,
) -> Result<String, String> {
    if let Some(kept) = source.kept_default() {
        return Ok(kept);
    }
    use mixdog_rt::LaneToken;
    let probe = source.clone();
    let program =
        lane.submit(cancel, move |_lane| probe.resolve_default()).map_err(|_| "the lane is full".to_owned())?.await.map_err(|error| error.to_string())?;
    source.keep_default(configured, program.clone());
    Ok(program)
}

/// `basename(program)`: the file name of a program path, either separator, trailing ones ignored.
fn program_name(program: &str) -> &str {
    let trimmed = program.trim_end_matches(['\\', '/']);
    trimmed.rsplit(['\\', '/']).next().unwrap_or(trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The recorded `<default>` stands for the host's own default program.
    const DEFAULT: &str = "C:\\Host\\default-shell.exe";

    /// A setting whose change drops the kept default, as the daemon's `ConfiguredShell` does
    /// (`setConfiguredShell`); every probe answers a new program.
    #[derive(Default)]
    struct Setting {
        value: std::sync::Mutex<String>,
        kept: std::sync::Mutex<Option<String>>,
        probes: std::sync::atomic::AtomicUsize,
    }

    impl super::super::jobs::ShellSource for Setting {
        fn configured(&self) -> String {
            self.value.lock().unwrap().clone()
        }
        fn kept_default(&self) -> Option<String> {
            self.kept.lock().unwrap().clone()
        }
        fn resolve_default(&self) -> String {
            format!("probe-{}", self.probes.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1)
        }
        fn keep_default(&self, configured: &str, program: String) {
            if *self.value.lock().unwrap() == configured {
                *self.kept.lock().unwrap() = Some(program);
            }
        }
    }

    /// The default program of one spawn.
    async fn spawn_program(source: &std::sync::Arc<dyn super::super::jobs::ShellSource>) -> String {
        let cancel = tokio_util::sync::CancellationToken::new();
        default_program(source, mixdog_rt::testing::tokens().spawn_io, &cancel, &source.configured()).await.unwrap()
    }
    /// The default program is probed once and kept; a setting change makes the next spawn probe again.
    #[tokio::test]
    async fn the_kept_default_program_is_probed_again_after_the_setting_changes() {
        let setting = std::sync::Arc::new(Setting::default());
        let source: std::sync::Arc<dyn super::super::jobs::ShellSource> = setting.clone();
        assert_eq!(spawn_program(&source).await, "probe-1");
        assert_eq!(spawn_program(&source).await, "probe-1");
        *setting.value.lock().unwrap() = "pwsh".into();
        *setting.kept.lock().unwrap() = None;
        assert_eq!(spawn_program(&source).await, "probe-2");
        assert_eq!(spawn_program(&source).await, "probe-2");
        assert_eq!(setting.probes.load(std::sync::atomic::Ordering::SeqCst), 2);
    }
    /// The shell a spawn uses: off Windows always the platform's default; on Windows the setting (stored trimmed, as the
    /// daemon's `ConfiguredShell` does) wins over `COY_SHELL`, which is used as written, and `bash` names no shell of
    /// the Windows family so it falls back to the default.
    #[test]
    fn the_chosen_shell_follows_the_platform_then_the_setting_then_the_variable() {
        let choose = |windows: bool, configured: &str, env: Option<&str>| chosen_shell(windows, mixdog_js::js_trim(configured), env, DEFAULT);
        for (configured, env) in [("", None), ("", Some("pwsh")), ("pwsh", None), ("bash", Some("pwsh"))] {
            assert_eq!(choose(false, configured, env), DEFAULT, "off Windows: {configured:?} {env:?}");
        }
        assert_eq!(choose(true, "", None), DEFAULT);
        assert_eq!(choose(true, "", Some("")), DEFAULT);
        assert_eq!(choose(true, "", Some("pwsh")), "pwsh");
        assert_eq!(choose(true, "", Some(" pwsh ")), " pwsh ", "the variable is used as written");
        assert_eq!(choose(true, "", Some("cmd.exe")), "cmd.exe");
        assert_eq!(choose(true, "", Some("bash")), DEFAULT);
        for env in [None, Some(""), Some("pwsh"), Some("bash"), Some("cmd.exe"), Some("D:\\Tools\\PowerShell\\pwsh.exe")] {
            assert_eq!(choose(true, "powershell", env), "powershell", "the setting wins over {env:?}");
            assert_eq!(choose(true, "  pwsh  ", env), "pwsh", "the setting is trimmed ({env:?})");
            assert_eq!(choose(true, "D:\\Tools\\PowerShell\\pwsh.exe", env), "D:\\Tools\\PowerShell\\pwsh.exe");
        }
    }

    /// One process, the setting changing between spawns: each spawn follows the current value.
    #[test]
    fn the_setting_is_followed_from_one_spawn_to_the_next() {
        for (set, want) in [
            ("", DEFAULT),
            ("pwsh", "pwsh"),
            ("pwsh", "pwsh"),
            ("bash", DEFAULT),
            ("D:\\Tools\\PowerShell\\pwsh.exe", "D:\\Tools\\PowerShell\\pwsh.exe"),
            ("", DEFAULT),
            ("powershell.exe", "powershell.exe"),
        ] {
            assert_eq!(chosen_shell(true, mixdog_js::js_trim(set), None, DEFAULT), want, "{set:?}");
        }
    }
}
