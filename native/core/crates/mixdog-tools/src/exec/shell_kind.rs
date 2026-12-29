//! The choice belongs to the conversation, not the process manager or the current settings page.

use std::sync::Arc;

use mixdog_core_api::domain::tool::Tool;
use serde_json::{Map, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellKind {
    Posix,
    PowerShell,
    CoyBash,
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
