//! The report the owner sends back: the machine and input method, the checklist as ticked, each field's final text with its
//! code points, and the whole event log.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::event_log::{Entry, loose_jamo, quoted_with_code_points};

/// The environment variables that decide which input method a GUI program talks to, and through which protocol.
const IME_VARS: &[&str] = &[
    "XDG_SESSION_TYPE",
    "XDG_CURRENT_DESKTOP",
    "WAYLAND_DISPLAY",
    "DISPLAY",
    "XMODIFIERS",
    "GTK_IM_MODULE",
    "QT_IM_MODULE",
    "SDL_IM_MODULE",
    "GLFW_IM_MODULE",
    "INPUT_METHOD",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
];

pub fn environment_lines() -> Vec<(String, String)> {
    let mut lines = vec![
        ("os".to_owned(), format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)),
        ("program".to_owned(), format!("coy-spike-ime {} (gpui 0.3.0, gpui-kit 1.0.0)", env!("CARGO_PKG_VERSION"))),
    ];
    for name in IME_VARS {
        if let Ok(value) = std::env::var(name) {
            lines.push(((*name).to_owned(), value));
        }
    }
    lines
}

pub struct Field<'a> {
    pub name: &'a str,
    pub text: &'a str,
}

pub struct Check<'a> {
    pub label: &'a str,
    pub ok: bool,
}

/// The report text. `platform_log` is false for the clipboard copy: the platform log is most of a report (about 360 KB on
/// X11), and on WSL a copy that size hung the X server's clipboard transfer twice (issue #7). The saved file keeps it.
pub fn render(keyboard_layout: &str, checks: &[Check<'_>], note: &str, fields: &[Field<'_>], entries: &[Entry], platform_log: bool) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Coy S1 Hangul composition report");
    let _ = writeln!(out, "written: {} (unix seconds)", SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0));
    let _ = writeln!(out, "keyboard layout: {keyboard_layout}");
    for (name, value) in environment_lines() {
        let _ = writeln!(out, "{name}: {value}");
    }
    let _ = writeln!(out, "\nchecklist (ticked = looked right):");
    for check in checks {
        let _ = writeln!(out, "  [{}] {}", if check.ok { "x" } else { " " }, check.label);
    }
    if !note.trim().is_empty() {
        let _ = writeln!(out, "\nnote: {}", note.trim());
    }
    let _ = writeln!(out, "\nfields:");
    for field in fields {
        let _ = writeln!(out, "  {}: {}", field.name, quoted_with_code_points(field.text));
        let loose = loose_jamo(field.text);
        if loose > 0 {
            let _ = writeln!(out, "    loose jamo: {loose}");
        }
    }
    let platform = crate::platform_log::lines();
    if platform_log {
        let _ = writeln!(out, "\nplatform log ({}):", platform.len());
        for line in platform {
            let _ = writeln!(out, "  {line}");
        }
    } else {
        let _ = writeln!(out, "\nplatform log: in the saved file only ({} lines)", platform.len());
    }
    let _ = writeln!(out, "\nevents ({}):", entries.len());
    for entry in entries {
        let _ = writeln!(out, "  {:>8} ms  {:<12} {:<18} {}", entry.millis, entry.source.label(), entry.kind, entry.detail);
    }
    out
}

/// Writes the report beside the working folder, or in the home folder when that is not writable, and returns the path.
pub fn save(text: &str) -> std::io::Result<PathBuf> {
    let name = format!("coy-spike-ime-report-{}.txt", SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0));
    let mut candidates = Vec::new();
    if let Ok(dir) = std::env::current_dir() {
        candidates.push(dir.join(&name));
    }
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        candidates.push(PathBuf::from(home).join(&name));
    }
    let mut last = std::io::Error::other("no folder to write the report in");
    for path in candidates {
        match std::fs::write(&path, text) {
            Ok(()) => return Ok(path),
            Err(error) => last = error,
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use super::{Field, render};

    #[test]
    fn the_clipboard_copy_leaves_the_platform_log_out() {
        crate::platform_log::push("      12 ms  DEBUG zed_xim::client: <-: Commit");
        let fields = [Field { name: "kit-textarea", text: "안녕" }];
        let file = render("Korean", &[], "", &fields, &[], true);
        let clipboard = render("Korean", &[], "", &fields, &[], false);
        assert!(file.contains("<-: Commit"));
        assert!(!clipboard.contains("<-: Commit"));
        assert!(clipboard.contains("platform log: in the saved file only (1 lines)"));
        assert!(clipboard.contains("kit-textarea: \"안녕\""));
    }
}
