//! The choice belongs to the conversation, not the process manager or the current settings page.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use mixdog_core_api::domain::tool::Tool;
use serde_json::{Map, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellKind {
    Posix,
    PowerShell,
    CoyBash,
}

/// Whether Coy's bash is there for a conversation on Windows whose person has chosen no shell.
static BASH_UNCHOSEN: AtomicBool = AtomicBool::new(false);

/// Said by the core once it knows that the shell came with it, and taken back if the shell does not run on this computer (ADR 0054).
pub fn take_bash_where_none_is_chosen(there: bool) {
    BASH_UNCHOSEN.store(there, Ordering::Relaxed);
}

impl ShellKind {
    pub const COY_BASH: &str = "coy-bash";
    pub const HEADER: &str = "shellKind";

    pub fn configured(windows: bool, command: &str) -> Self {
        match (windows, command) {
            (false, _) => Self::Posix,
            (true, Self::COY_BASH) => Self::CoyBash,
            (true, _) => Self::PowerShell,
        }
    }

    /// The shell of a conversation that begins now, with `command` as the setting has it.
    pub fn of_new(windows: bool, command: &str) -> Self {
        Self::unchosen(windows, command, BASH_UNCHOSEN.load(Ordering::Relaxed))
    }

    fn unchosen(windows: bool, command: &str, bash: bool) -> Self {
        Self::configured(windows, if bash && command.is_empty() { Self::COY_BASH } else { command })
    }

    /// Before the setting existed, every Windows conversation began with PowerShell.
    pub fn stored(header: &Map<String, Value>, windows: bool) -> Self {
        let bash = header.get(Self::HEADER).and_then(Value::as_str) == Some("bash");
        Self::configured(windows, if bash { Self::COY_BASH } else { "" })
    }

    pub fn stamp(self, header: &mut Map<String, Value>) {
        if self != Self::Posix {
            header.insert(Self::HEADER.into(), self.key().into());
        }
    }

    pub fn key(self) -> &'static str {
        if self.powershell() { "powershell" } else { "bash" }
    }

    pub fn powershell(self) -> bool {
        self == Self::PowerShell
    }

    pub fn bind(self, tool: &Arc<dyn Tool>) -> Arc<dyn Tool> {
        if self == Self::CoyBash
            && let Some(bound) = tool.coy_bash()
        {
            return bound;
        }
        tool.clone()
    }
}

impl Default for ShellKind {
    fn default() -> Self {
        Self::configured(cfg!(windows), "")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bash_is_for_those_who_have_chosen_nothing() {
        let kind = |command: &str, bash: bool| ShellKind::unchosen(true, command, bash);
        assert_eq!([kind("", true), kind("", false)], [ShellKind::CoyBash, ShellKind::PowerShell]);
        assert_eq!([kind("pwsh", true), kind("coy-bash", false)], [ShellKind::PowerShell, ShellKind::CoyBash], "a choice stays one");
        assert_eq!(ShellKind::unchosen(false, "", true), ShellKind::Posix);
        assert_eq!(ShellKind::stored(&Map::new(), true), ShellKind::PowerShell, "a conversation from before keeps its shell");
    }
}
