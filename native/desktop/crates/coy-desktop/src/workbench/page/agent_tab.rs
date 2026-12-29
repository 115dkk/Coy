//! A tab that has a page of an agent (docs/adr/0055). It is a tab like the others in what a person can do in it: read, scroll, press, type, sign in.
//! What is different:
//!
//! - It has the agent's page and no other. An address that the page's engine does not show opens in a tab of the person's own. When the agent goes
//!   from the web to this computer or back, another engine takes the page over, and the tab goes along.
//! - It shows whose it is, and when the agent is using the page. The core holds the agent back for a moment when the person touches it.
//! - It goes when the agent closes the page, and when the person closes the tab the page goes too.

use coy_page_link::ToEngine;
use gpui_kit::component::{Icon, IconName, h_flex};
use gpui_kit::*;
use mixdog_app_protocol::v2::browser_surface::BrowserAgentPage;
use url::Url;

use super::agents::{self, Agents};
use super::{DocumentEvent, PageDocument, says};
use crate::strings::t;
use crate::theme::AppTheme;
use crate::working_mark::WorkingMark;

/// What the sign of the tab says to the pointer. Who signs in here should know who has the account then.
const WHOSE: &str = "The agent opened this page. If you sign in here, the agent can use that account.";
pub(super) const WORKS: &str = "Agent at work";

impl PageDocument {
    /// What the core knows of the agent's page that the tab has.
    pub(super) fn of_agent<'a>(&self, cx: &'a App) -> Option<&'a BrowserAgentPage> {
        agents::known(self.agents.as_deref()?, cx)
    }

    pub(super) fn agent_works(&self, cx: &App) -> bool {
        self.of_agent(cx).is_some_and(|page| page.working)
    }

    pub(super) fn agent_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let known = self.of_agent(cx).and_then(|page| Some((page.page_id.clone(), page.engine?, Url::parse(&page.url).ok())));
        let Some((page, engine, url)) = known else { return };
        if self.page.as_ref() != Some(&page) {
            // The engine that had it closes it, and that is no crash.
            self.forget_picture();
            self.forget_page(window, cx);
            self.leave_core();
            (self.page, self.engine) = (Some(page), engine);
            url.into_iter().for_each(|url| self.is_at(url, window, cx));
            if self.begun {
                self.comes(cx);
                self.load(window, cx);
            }
        } else if self.link.is_none() {
            // Until the tab is shown the core alone knows where the page is.
            url.into_iter().for_each(|url| self.is_at(url, window, cx));
        }
        cx.emit(DocumentEvent::Changed);
        cx.notify();
    }

    /// The person has closed the tab, or the page is gone, or the window goes. Only the first ends the page: with a window that is closed the
    /// agent goes on.
    pub(super) fn agents_tab_goes(&mut self, tab: &str, window: &Window, cx: &mut Context<Self>) {
        self.say(ToEngine::Visible { on: false });
        let ends = !crate::workbench::goes(window, cx);
        Agents::shared(cx).update(cx, |agents, cx| {
            if ends {
                agents.close(tab, cx);
            }
            agents.is_shown_no_more(tab, cx);
        });
    }

    /// Before the address: whose page it is, and that the agent is using it.
    pub(super) fn agent_sign(&self, app: &AppTheme, cx: &App) -> Option<AnyElement> {
        self.agents.as_ref()?;
        let works = self.agent_works(cx);
        let mark = if works {
            WorkingMark::new(app.status_running).into_any_element()
        } else {
            Icon::new(IconName::Bot).size(px(16.)).text_color(app.icon_muted).into_any_element()
        };
        // In a narrow bar the words give way, and the sign does not.
        let words = works.then(|| div().min_w_0().truncate().child(t(cx, WORKS)));
        let sign = h_flex().id("whose").flex_shrink(1000.).min_w(px(28.)).h(px(28.)).px(px(6.)).gap(px(6.)).overflow_hidden();
        let sign = sign.text_size(app.font_meta).text_color(app.status_running);
        Some(sign.child(div().flex_none().child(mark)).children(words).tooltip(says(t(cx, WHOSE))).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn what_the_tab_says_of_its_agent_is_said_in_every_language() {
        assert_eq!(crate::strings::tests::untranslated([WHOSE, WORKS]), [""; 0]);
    }
}
