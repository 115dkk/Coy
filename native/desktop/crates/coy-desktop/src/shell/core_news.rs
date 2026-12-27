//! What the core has to tell whoever sits at the computer: a conversation that it cannot save, a sign-in that has ended, a disk that runs full.
//! Each stands until its cause is gone or the person has closed it, and a cause that comes again is told again.

use coy_i18n::Strings;
use serde_json::Value;

use super::*;
use crate::widgets::{self, Look};

/// Where the person can do something about it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum To {
    Page(Category, &'static str),
    Session(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct News {
    key: String,
    words: String,
    to: Option<To>,
    /// It is a work that goes on, and nothing that is wrong.
    working: bool,
}

/// The kinds, the one that cannot wait first. What the core tells beside them has no words here.
const KINDS: [&str; 8] = [
    "conversation-save-failed",
    "secret-storage-failed",
    "disk-low",
    "provider-sign-in-expired",
    "connector-sign-in-expired",
    "offload-prune-blocked",
    "worktrees-first-cleanup",
    "memory-runtime-preparing",
];

/// The provider that a notice is about. The core knows no name of one that the person has added, and gives its id for it.
const PROVIDER: &str = "provider-sign-in:";

/// Its place among the kinds, and what it says. `called`: what the app calls a provider.
fn read(key: &str, notice: &Value, called: &dyn Fn(&str) -> Option<String>, strings: &Strings) -> Option<(usize, News)> {
    let code = notice["code"].as_str()?;
    let rank = KINDS.iter().position(|kind| *kind == code)?;
    let given = |name: &str| notice["params"][name].as_str().unwrap_or_default();
    let name = key.strip_prefix(PROVIDER).and_then(called).unwrap_or_else(|| given("name").to_owned());
    let named = |words: &str| strings.t_with(words, &[("name", Arg::Str(&name))]);
    let plain = |words: &str| strings.t(words).into_owned();
    let (words, to) = match code {
        "conversation-save-failed" => (
            plain("A conversation could not be saved. Recent messages may be lost if the app closes."),
            (!given("session").is_empty()).then(|| To::Session(given("session").to_owned())),
        ),
        "secret-storage-failed" => (
            plain(
                "This computer's secure storage is not working, so saved keys, passwords, and sign-ins could not be read or saved. Check the system \
                 keychain, then restart the app.",
            ),
            None,
        ),
        "disk-low" => {
            let free = coy_presentation::size(given("freeBytes").parse().unwrap_or(0));
            let words = strings.t_with("Low disk space on {{drive}} ({{free}} free).", &[("drive", Arg::Str(given("drive"))), ("free", Arg::Str(&free))]);
            (words, Some(To::Page(Category::Storage, Category::Storage.label())))
        }
        "provider-sign-in-expired" => {
            (named("The sign-in to {{name}} has expired or was refused."), Some(To::Page(Category::Providers, Category::Providers.label())))
        }
        "connector-sign-in-expired" => (named("The MCP server {{name}} needs a new sign-in."), Some(To::Page(Category::Mcp, Category::Mcp.label()))),
        "offload-prune-blocked" => (
            named(
                "Saved tool output cannot be cleaned up because conversation {{name}} cannot be read. Disk use will keep growing until that conversation can \
                 be read again or is deleted.",
            ),
            None,
        ),
        "worktrees-first-cleanup" => {
            let words = "Task folders that are no longer needed: {{count}}. They are deleted in a day. Their branches stay, and a folder comes back when \
                         its task goes on.";
            (strings.t_with(words, &[("count", Arg::Str(given("count")))]), Some(To::Page(Category::General, "Task folders")))
        }
        _ => (
            plain(match given("stage") {
                "embedding" => "Downloading the memory search model for the first time. This can take a few minutes.",
                _ => "Downloading the memory database for the first time. This can take a few minutes.",
            }),
            None,
        ),
    };
    Some((rank, News { key: key.to_owned(), words, to, working: code == "memory-runtime-preparing" }))
}

impl Shell {
    fn core_news(&self) -> Vec<(String, Value)> {
        self.core.as_ref().map(|core| core.sections(SectionName::Notice)).unwrap_or_default()
    }

    /// What is over is told again when it comes again.
    pub(super) fn follow_core_news(&mut self) {
        if !self.closed_news.is_empty() {
            let standing: HashSet<String> = self.core_news().into_iter().map(|(key, _)| key).collect();
            self.closed_news.retain(|key| standing.contains(key));
        }
    }

    /// The one that matters most of those that the person has not closed.
    pub(super) fn core_news_line(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let strings = cx.global::<I18n>().0;
        let standing = self.core_news();
        let open = standing.iter().filter(|(key, _)| !self.closed_news.contains(key));
        let called = |id: &str| self.provider_names.get(id).cloned();
        let (_, news) = open.filter_map(|(key, notice)| read(key, notice, &called, &strings)).min_by_key(|(rank, news)| (*rank, news.key.clone()))?;
        let go = news.to.map(|to| {
            let label = match &to {
                To::Page(_, label) => t(cx, label),
                To::Session(_) => t(cx, "View"),
            };
            widgets::button("core-news-go", label, Look::Plain, true, app).flex_none().on_click(cx.listener(move |this, _, window, cx| match &to {
                To::Page(page, _) => this.show_settings(*page, cx),
                To::Session(session) => this.open_session(session.clone(), window, cx),
            }))
        });
        let close = workbench::side::small_button("core-news-close", IconName::Close, t(cx, "Close"), true, app).on_click(cx.listener({
            let key = news.key;
            move |this, _, _, cx| {
                this.closed_news.insert(key.clone());
                cx.notify();
            }
        }));
        let ways = h_flex().flex_none().gap(px(6.)).children(go).child(close);
        Some(banner_pill(app, news.working, news.words.into(), None, Some(ways.into_any_element())))
    }
}

#[allow(clippy::disallowed_methods, reason = "a test may wait")]
#[cfg(test)]
mod tests {
    use coy_i18n::Locale;
    use serde_json::{Value, json};

    // `gpui_kit` has a `test` of its own.
    use super::{Category, KINDS, Strings, To, read};

    fn said(code: &str, params: Value) -> Option<(usize, String, Option<To>)> {
        read("k", &json!({ "code": code, "params": params }), &|_| None, &Strings::new(Locale::Ko)).map(|(rank, news)| (rank, news.words, news.to))
    }

    #[test]
    fn a_provider_that_the_person_has_named_is_called_by_that_name() {
        let notice = json!({ "code": "provider-sign-in-expired", "params": { "name": "custom-1" } });
        let words = |key: &str| read(key, &notice, &|id| (id == "custom-1").then(|| "Lab".to_owned()), &Strings::new(Locale::Ko)).unwrap().1.words;
        assert_eq!(words("provider-sign-in:custom-1"), "Lab 로그인이 만료되었거나 거부되었습니다.");
        assert_eq!(words("provider-sign-in:custom-2"), "custom-1 로그인이 만료되었거나 거부되었습니다.");
    }

    #[test]
    fn the_core_is_understood_and_leads_to_where_something_can_be_done() {
        let page = |category: Category| Some(To::Page(category, category.label()));
        let (_, disk, storage) = said("disk-low", json!({ "drive": "C:", "freeBytes": "1500000000" })).unwrap();
        assert_eq!((disk.as_str(), storage), ("C: 디스크 공간 부족(1.5 GB 남음)", page(Category::Storage)));
        assert_eq!(said("provider-sign-in-expired", json!({ "name": "OpenAI OAuth" })).unwrap().2, page(Category::Providers));
        assert_eq!(said("connector-sign-in-expired", json!({ "name": "linear" })).unwrap().2, page(Category::Mcp));
        assert_eq!(said("conversation-save-failed", json!({ "session": "s" })).unwrap().2, Some(To::Session("s".into())));
        assert_eq!(said("update-ready", json!({ "version": "1.5.0" })), None);
    }

    /// Every kind that the core can send has words, in the order in which they matter.
    #[test]
    fn every_kind_is_in_the_catalogs() {
        let core =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../core/crates/mixdog-core-domains/src/notify/desktop_notice.rs")).unwrap();
        for (rank, kind) in KINDS.iter().enumerate() {
            assert!(core.contains(&format!("\"{kind}\"")) || *kind == "memory-runtime-preparing", "the core no longer sends {kind}");
            let (place, words, _) = said(kind, json!({ "name": "가", "drive": "나", "count": "3", "freeBytes": "1", "stage": "embedding" })).unwrap();
            assert_eq!(place, rank);
            assert!(words.chars().any(|c| ('가'..='힣').contains(&c)) && !words.contains("Coy {{"), "{words}");
        }
        // The kind stands behind the key, in the same line.
        let calls = core.split(".raise(").skip(1).filter_map(|call| call.lines().next());
        for raised in calls.filter_map(|call| call.split('"').skip(1).step_by(2).find(|word| word.contains('-') && !word.contains(':'))) {
            assert!(KINDS.contains(&raised), "{raised} has no words");
        }
    }
}
