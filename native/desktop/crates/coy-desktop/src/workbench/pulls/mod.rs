//! Pull requests: the list at the side, each request as a document, and the form that opens a new one. GitHub is asked by way of the core, which
//! has its program `gh` and never shows anybody a token.
//!
//! - `model.rs` says what follows from what GitHub tells, without a window: groups, the order of the checks, why something cannot be merged, and
//!   what is written into the message field.
//! - `gh.rs` makes the calls, and knows why something was refused.
//! - `follow.rs` says when a request is read again and how much of it, and `agreed.rs` what can be done with it and what was agreed to.
//! - `known.rs` keeps what is known of each folder, for all who show some of it.
//! - `view.rs` is the list, and `setup.rs` what stands in its place until GitHub can be asked.
//! - `document.rs` is a request, drawn by `draw.rs`, and `form.rs` a new one.
//!
//! What people wrote on GitHub is shown and nothing more. Its links lead to the person's browser alone, and pictures in it are not loaded: the
//! app gives the Kit nothing to fetch them with, so their description stands there in their place.

use gpui_kit::*;

use super::document::AnyDocument;
use super::folder::Folder;
use super::side::AnySideView;
use crate::connection::Core;
use crate::strings::{self, I18n};

mod agreed;
mod document;
mod draw;
mod follow;
pub(super) mod form;
mod gh;
pub(super) mod known;
mod model;
mod setup;
pub(super) mod source;
mod view;

pub use model::Way;
pub(super) use view::{beside_changes, look_beside_changes};

/// Makes the view for the side panel.
pub(super) fn make(folder: &Folder, core: Option<Core>, window: &mut Window, cx: &mut App) -> AnySideView {
    view::make(folder, core, window, cx)
}

/// Makes the document of a request.
pub(super) fn open(folder: &Folder, number: u64, core: Option<Core>, window: &mut Window, cx: &mut App) -> AnyDocument {
    document::open(folder, number, core, window, cx)
}

/// When something was, by the time that GitHub writes: how long ago, or the day when that is long, and the date for a tooltip.
fn when(written: &str, cx: &App) -> Option<(String, String)> {
    let at = chrono::DateTime::parse_from_rfc3339(written).ok()?.timestamp_millis();
    let strings = &cx.global::<I18n>().0;
    let full = strings::local_time(strings, at)?.full;
    let short = model::ago(strings, at, strings::now_ms()).or_else(|| Some(super::changes_view::when(written, cx)?.time));
    Some((short.unwrap_or_else(|| full.clone()), full))
}

/// Goes where a link in somebody else's text leads: to a page of the web, in the person's browser. Any other link does nothing, for it could
/// name a file of this computer or a program that listens on it.
fn follow(url: &str, cx: &mut App) {
    if leads_to_the_web(url) {
        cx.open_url(url);
    }
}

fn leads_to_the_web(url: &str) -> bool {
    let Ok(url) = url::Url::parse(url) else { return false };
    let here = match url.host() {
        Some(url::Host::Domain(name)) => name == "localhost" || name.ends_with(".localhost") || !name.contains('.'),
        Some(url::Host::Ipv4(address)) => address.is_loopback() || address.is_private() || address.is_unspecified() || address.is_link_local(),
        Some(url::Host::Ipv6(_)) | None => true,
    };
    matches!(url.scheme(), "http" | "https") && !here
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn a_link_of_somebody_else_leads_to_the_web_or_nowhere() {
        assert!(leads_to_the_web("https://github.com/o/n/issues/1") && leads_to_the_web("http://example.org"));
        let elsewhere = [
            "docs/a.md",
            "/etc/passwd",
            "file:///etc/passwd",
            "http://localhost:3000/delete",
            "http://127.0.0.1:8787",
            "http://[::1]/",
            "http://192.168.0.1/",
            "http://router/",
            "javascript:alert(1)",
            "vscode://file/x",
            "#part",
        ];
        assert_eq!(elsewhere.into_iter().filter(|url| leads_to_the_web(url)).collect::<Vec<_>>(), [] as [&str; 0]);
    }
}
