//! A tab of the person that they share with a conversation (docs/adr/0055, decision 3). The agents of that conversation see the page and work in it,
//! signed in as the person is, for as long as it stays on the site that it was shared for.
//!
//! The core has the share, checks it before each step of an agent, and says when it ends. Here is the button in the bar, the sign beside the address
//! that says so for as long as it lasts, and the line below the bar with what it means and how it ended.

use std::time::Duration;

use coy_i18n::Arg;
use gpui_kit::component::{Icon, IconName, h_flex};
use gpui_kit::*;
use mixdog_app_protocol::v2::browser_surface::{BrowserAgentPage, BrowserSurfaceShareParams};
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClientExt};
use serde_json::Value;
use url::Url;

use super::agent_tab::WORKS;
use super::{Line, PageDocument, State, agents, says};
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};
use crate::workbench::side::band_button;
use crate::working_mark::WorkingMark;

const SHARE: &str = "Share this tab with the session";
const STOP: &str = "Stop sharing this tab";
const NO_SESSION: &str = "Start a session to share this tab with it.";
const SHARED: &str = "Shared with this session";
const SHARED_ELSEWHERE: &str = "Shared with another session";
pub(crate) const MEANS: &str = "While this tab is on {{site}}, the agent can see it and work in it with your sign-ins.";
pub(super) const ENDED: &str = "This tab is no longer shared. Sharing ends when the tab leaves {{site}}.";
const REFUSED: &str = "This tab could not be shared.";
const FULL: &str = "A session can have up to 4 shared tabs. Stop sharing another tab first.";
const AUTOMATION: &str = "Tabs cannot be shared with an automation.";
const STILL: &str = "Sharing could not be stopped.";
pub(super) const AGAIN: &str = "Share again";

const CALL: &str = "browser/surface/share";

/// Within this time the core has told of a new share.
const SOON: Duration = Duration::from_millis(1500);

/// The site that a tab is shared for, as the person reads it. `None` for a page that has none, and cannot be shared.
pub(super) fn site(url: &Url) -> Option<String> {
    matches!(url.scheme(), "http" | "https").then(|| url.origin().ascii_serialization())
}

/// The sentence for a share that the core has refused, or that was over at once.
pub(crate) fn why_not(error: Option<&ClientError>) -> &'static str {
    let Some(ClientError::Rpc(error)) = error else { return REFUSED };
    match error.data.as_ref().and_then(|data| data["reason"].as_str()) {
        Some("full") => FULL,
        Some("automation") => AUTOMATION,
        _ => REFUSED,
    }
}

fn has_session(cx: &App) -> bool {
    crate::workbench::here(cx).is_some_and(|here| here.thread().is_some())
}

impl PageDocument {
    /// What the core knows of the share of this tab.
    pub(super) fn shared<'a>(&self, cx: &'a App) -> Option<&'a BrowserAgentPage> {
        if self.agents.is_some() {
            return None;
        }
        agents::shared_page(self.page.as_deref()?, self.engine, cx)
    }

    /// The core has told of the pages: this one is shared now, or no more.
    pub(super) fn share_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let site = self.shared(cx).and_then(|page| page.shared.as_ref()).map(|shared| SharedString::from(shared.origin.clone()));
        let was = std::mem::replace(&mut self.shared_for, site);
        // What it means is said once the core has it. A share can be over before the desktop has heard of it, and then nothing is to speak of one. And
        // the core can be slow: then the line that says that there is none gives way to it.
        let late = was.is_none() && matches!(self.line, Some(Line::NotShared(_)));
        if let Some(site) = self.shared_for.clone().filter(|_| std::mem::take(&mut self.begins_share) || late) {
            self.tell(Line::Shared(site), cx);
        } else if let (Some(site), None) = (was, &self.shared_for) {
            if !std::mem::take(&mut self.ends_share) && self.link.is_some() {
                self.tell(Line::Unshared(site), cx);
            } else if matches!(self.line, Some(Line::Shared(_))) {
                self.put_away(window, cx);
            }
        }
        cx.notify();
    }

    fn may_share(&self, cx: &App) -> bool {
        let page = self.agents.is_none() && self.page.is_some() && matches!(self.state, State::There);
        page && self.core.is_some() && self.url.as_ref().is_some_and(|url| site(url).is_some()) && has_session(cx)
    }

    /// Shares the tab with the session that the person looks at, or takes that back.
    pub(super) fn share(&mut self, on: bool, cx: &mut Context<Self>) {
        let session = crate::workbench::here(cx).and_then(|here| here.thread().map(str::to_owned));
        let session = if on { session } else { self.shared(cx).map(|page| page.lead_thread_id.clone()) };
        let (Some(core), Some(page_id), Some(thread_id)) = (self.core.clone(), self.page.clone(), session) else {
            if !on && self.shared(cx).is_some() {
                self.tell(Line::NotShared(STILL), cx);
            }
            return;
        };
        self.share_turn += 1;
        let turn = self.share_turn;
        // What the person sees now. If the page has gone on meanwhile, the engine does not share it.
        let site = self.url.as_ref().and_then(site).filter(|_| on);
        (self.begins_share, self.ends_share) = (on, !on);
        let params = BrowserSurfaceShareParams { page_id, engine: self.engine, thread_id, origin: site.clone(), on };
        let client = core.client.clone();
        let asked = core.spawn(async move { client.call_typed::<_, Value>(CALL, &params, CallOptions::default()).await });
        cx.spawn(async move |this, cx| {
            // There is no answer if the connection ends first.
            let answer = asked.await;
            let failed = !matches!(answer, Some(Ok(_)));
            if let Some(Err(error)) = &answer {
                log::warn!("{CALL}: {error}");
            }
            if on && !failed {
                // The core tells of its pages by itself. If this one is not among them soon, the share has ended already.
                cx.background_executor().timer(SOON).await;
            }
            let _ = this.update(cx, |this, cx| {
                if this.share_turn != turn {
                    return;
                }
                if on && std::mem::take(&mut this.begins_share) {
                    this.tell(Line::NotShared(why_not(answer.and_then(Result::err).as_ref())), cx);
                } else if !on && failed && std::mem::take(&mut this.ends_share) {
                    this.tell(Line::NotShared(STILL), cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn share_button(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.agents.is_some() {
            return None;
        }
        let icon = || Icon::new(gpui_kit::assets::IconName::Share2);
        if self.shared(cx).is_some() {
            // Each has a name of its own, or the one that the pointer rests on would keep the words of the other.
            let button = band_button("unshare", icon(), t(cx, STOP), app).bg(app.pressed).text_color(app.text);
            return Some(button.on_click(cx.listener(|this, _, _, cx| this.share(false, cx))).into_any_element());
        }
        if self.may_share(cx) {
            let button = band_button("share", icon(), t(cx, SHARE), app);
            return Some(button.on_click(cx.listener(|this, _, _, cx| this.share(true, cx))).into_any_element());
        }
        let faint = div().id("no-share").size(px(28.)).flex_none().flex().items_center().justify_center().text_color(app.icon_muted).opacity(0.4);
        let words = if has_session(cx) { SHARE } else { NO_SESSION };
        Some(faint.child(icon().size(px(16.))).tooltip(says(t(cx, words))).into_any_element())
    }

    /// Before the address, for as long as the tab is shared: with whom, and that the agent is using it.
    pub(super) fn share_sign(&self, app: &AppTheme, cx: &App) -> Option<AnyElement> {
        let page = self.shared(cx)?;
        let elsewhere = crate::workbench::here(cx).is_none_or(|here| here.thread() != Some(page.lead_thread_id.as_str()));
        let (words, ink) = match (page.working, elsewhere) {
            (true, _) => (WORKS, app.status_running),
            (false, true) => (SHARED_ELSEWHERE, app.text_muted),
            (false, false) => (SHARED, app.text_muted),
        };
        let mark = if page.working {
            WorkingMark::new(app.status_running).into_any_element()
        } else {
            Icon::new(IconName::Bot).size(px(16.)).text_color(app.accent_ink).into_any_element()
        };
        let site = page.shared.as_ref().map(|shared| shared.origin.clone()).unwrap_or_default();
        let means = t_with(cx, MEANS, &[("site", Arg::Str(&site))]);
        // In a narrow bar the words give way, and the sign does not.
        let sign = h_flex().id("shared").flex_shrink(1000.).min_w(px(28.)).h(px(28.)).px(px(6.)).gap(px(6.)).overflow_hidden();
        let sign = sign.text_size(app.font_meta).text_color(ink).child(div().flex_none().child(mark));
        Some(sign.child(div().min_w_0().truncate().child(t(cx, words))).tooltip(says(means)).into_any_element())
    }

    /// What can be done about a line that speaks of the share.
    pub(super) fn share_way(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let on = match self.line {
            Some(Line::Shared(_)) => false,
            Some(Line::Unshared(_)) if self.may_share(cx) => true,
            _ => return None,
        };
        let (id, words) = if on { ("share-again", AGAIN) } else { ("stop-sharing", STOP) };
        let button = widgets::button(id, t(cx, words), Look::Plain, true, app).on_click(cx.listener(move |this, _, window, cx| {
            this.put_away(window, cx);
            this.share(on, cx);
        }));
        Some(button.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn a_tab_is_shared_for_a_site_and_a_page_without_one_is_not() {
        let site = |url: &str| site(&Url::parse(url).unwrap());
        assert_eq!(site("https://Mail.example.com:443/inbox?q=1#top").as_deref(), Some("https://mail.example.com"));
        assert_eq!(site("http://localhost:3000/a").as_deref(), Some("http://localhost:3000"));
        for none in ["about:blank", "data:text/html,hi", "file:///etc/hosts", "view-source:https://example.com/"] {
            assert_eq!(site(none), None, "{none}");
        }
    }

    #[test]
    fn what_is_said_of_a_share_is_said_in_every_language() {
        let words = [SHARE, STOP, NO_SESSION, SHARED, SHARED_ELSEWHERE, MEANS, ENDED, REFUSED, FULL, AUTOMATION, STILL, AGAIN];
        assert_eq!(crate::strings::tests::untranslated(words), [""; 0]);
    }
}
