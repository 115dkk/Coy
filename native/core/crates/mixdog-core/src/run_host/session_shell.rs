//! Freeze the language before composing the first prompt. A policy lookup can bypass the request's tool set,
//! so the registry and the tools listed in the request need the same binding.

use std::sync::Arc;

use mixdog_core_api::domain::tool::Tool;
use mixdog_store::schema::record::Header;
use mixdog_tools::exec::{ShellKind, ShellSource};
use mixdog_tools::policy::{ToolResolver, Withdrawal};

pub(super) fn kind(header: &Header) -> ShellKind {
    ShellKind::stored(header, cfg!(windows))
}

pub(super) fn begin(header: &mut Header, windows: bool, source: Option<&dyn ShellSource>) -> ShellKind {
    if !header.contains_key(ShellKind::HEADER) {
        let command = source.map(ShellSource::configured).unwrap_or_default();
        ShellKind::configured(windows, &command).stamp(header);
    }
    ShellKind::stored(header, windows)
}

pub(super) fn registry(header: &Header, base: &Arc<dyn ToolResolver>) -> Arc<dyn ToolResolver> {
    let shell = kind(header);
    if shell == ShellKind::CoyBash { Arc::new(Bound { base: base.clone(), shell }) } else { base.clone() }
}

struct Bound {
    base: Arc<dyn ToolResolver>,
    shell: ShellKind,
}

impl ToolResolver for Bound {
    fn resolve(&self, scope: Option<&str>, name: &str) -> Option<Arc<dyn Tool>> {
        self.base.resolve(scope, name).map(|tool| self.shell.bind(&tool))
    }

    fn withdrawal(&self) -> Withdrawal {
        self.base.withdrawal()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Setting(Mutex<String>);

    impl ShellSource for Setting {
        fn configured(&self) -> String {
            self.0.lock().unwrap().clone()
        }
        fn kept_default(&self) -> Option<String> {
            None
        }
        fn resolve_default(&self) -> String {
            panic!("seeding never probes PATH")
        }
        fn keep_default(&self, _: &str, _: String) {}
    }

    #[test]
    fn only_the_first_prompt_takes_the_setting() {
        let setting = Setting(Mutex::new(String::new()));
        let seed = |header: &mut Header| begin(header, true, Some(&setting));
        let mut first = Header::new();
        assert_eq!(seed(&mut first), ShellKind::PowerShell);
        *setting.0.lock().unwrap() = "coy-bash".into();
        assert_eq!(seed(&mut first), ShellKind::PowerShell);
        let mut second = Header::new();
        assert_eq!(seed(&mut second), ShellKind::CoyBash);
        setting.0.lock().unwrap().clear();
        let saved: Header = serde_json::from_str(&serde_json::to_string(&second).unwrap()).unwrap();
        let mut child = Header::new();
        ShellKind::stored(&saved, true).stamp(&mut child);
        assert_eq!(seed(&mut child), ShellKind::CoyBash);
        assert_eq!(ShellKind::stored(&Header::new(), true), ShellKind::PowerShell);
        assert_eq!(seed(&mut Header::new()), ShellKind::PowerShell);
    }
}
