//! The rules the Browser Use host applies to every URL and every string that leaves it, and the per-command timing
//! record.
//!
//! - [`url_policy`], [`redaction`], [`suffix`]: the pure rules, re-exported from `mixdog-browser-rules`.
//! - [`url_admission`]: the same rules plus the address a name resolves to; every address of the answer is checked, as
//!   `dns.lookup(host, { all: true })` returned them, and an answer is never kept for a later request.
//! - [`timing`]: the `BrowserCommandTiming` record of one command and the merge of host-reported phase times into it.
//!
//! Every pattern compiles through `mixdog_js::JsRegex` (V8 semantics: ASCII-only `\b`, `\w`, `\d`; `\s` with U+FEFF), never the
//! `regex` crate.

pub use mixdog_browser_rules::{redaction, suffix, url_policy};

pub mod timing;
pub mod url_admission;
