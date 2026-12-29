use super::*;
use crate::browser_link::BrowserLink;

impl AgentPages {
    pub(crate) fn bind_links(&self, links: Weak<BrowserLink>) -> CancellationToken {
        let _ = self.links.set(links);
        self.stop.get().cloned().unwrap_or_default()
    }

    pub(super) fn links(&self) -> Option<Arc<BrowserLink>> {
        self.links.get().and_then(Weak::upgrade)
    }

    pub(crate) async fn own_sites(&self, session: &str, lead: &str) -> Option<String> {
        let text = self.links()?.description()?;
        self.human(session, lead).await.ok()?;
        Some(text)
    }

    pub(super) fn open_refusal(reason: ShareRefusal) -> HostError {
        failed(match reason {
            ShareRefusal::Automation => "An automation cannot use the person's browser.",
            ShareRefusal::Full => "Four tabs are already shared with this conversation. Close one first.",
            ShareRefusal::Unavailable => "The browser tab is no longer available.",
        })
    }

    pub(crate) async fn can_open(&self, session: &str, lead: &str) -> Result<(), HostError> {
        self.human(session, lead).await.map_err(Self::open_refusal)?;
        if !self.switch.enabled() {
            return Err(gone());
        }
        if self.state().pages.iter().filter(|p| p.shared().is_some() && p.lead() == lead).count() >= 4 {
            return Err(Self::open_refusal(ShareRefusal::Full));
        }
        Ok(())
    }

    pub(super) fn turn_ended(&self, session: &str) {
        let mut state = self.state();
        if let Some(used) = state.turns.remove(session) {
            for page in &mut state.pages {
                if used.contains(&page.row.page_id) {
                    page.used = Instant::now();
                }
            }
        }
    }

    pub(super) fn expire_outside(&self) {
        let mut state = self.state();
        for index in (0..state.pages.len()).rev() {
            let p = &state.pages[index];
            if p.row.opened == Some(true)
                && p.leases.is_empty()
                && p.used.elapsed() >= Duration::from_secs(600)
                && !state.turns.values().any(|used| used.contains(&p.row.page_id))
            {
                self.end_shared(&mut state, index);
            }
        }
    }
}

#[cfg(test)]
impl AgentPages {
    pub(crate) fn test_callers(&self, callers: Arc<dyn MemoryCallers>) {
        let _ = self.leads.set(callers);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::Holder;

    fn outside(pages: &AgentPages, id: &str, opened: bool) {
        lend(pages, id, "lead");
        let mut state = pages.state();
        let p = state.pages.last_mut().unwrap();
        p.row.opened = opened.then_some(true);
        p.row.outside = Some(true);
        p.link.engine = None;
        let Ownership::Shared { holder, .. } = &mut p.owner else { unreachable!() };
        *holder = if opened { Holder::Opened(Browser::Edge) } else { Holder::Browser(Browser::Edge) };
    }

    #[tokio::test(start_paused = true)]
    async fn idle_time_starts_with_the_last_turn_end_and_only_applies_to_app_windows() {
        mixdog_rt::testing::tokens();
        let pages = test_directory();
        outside(&pages, "p1", true);
        outside(&pages, "p2", false);
        pages.resolved("worker", "lead", "p1".into(), false, None).unwrap();
        tokio::time::advance(Duration::from_secs(601)).await;
        pages.expire();
        assert_eq!(pages.state().pages.len(), 2);
        pages.turn_ended("worker");
        tokio::time::advance(Duration::from_secs(599)).await;
        pages.expire();
        assert_eq!(pages.state().pages.len(), 2);
        tokio::time::advance(Duration::from_secs(1)).await;
        pages.expire();
        assert_eq!(pages.state().pages.len(), 1);
        assert_eq!(pages.list()["pages"][0]["pageId"], "p2");
    }

    #[tokio::test]
    async fn forgetting_a_site_ends_its_shares_in_only_that_browser() {
        mixdog_rt::testing::tokens();
        let pages = test_directory();
        outside(&pages, "p1", true);
        outside(&pages, "p2", false);
        pages.end_site(Browser::Chrome, None).await;
        pages.end_site(Browser::Edge, Some("https://other.test")).await;
        assert_eq!(pages.state().pages.len(), 2);
        pages.end_site(Browser::Edge, Some("https://a.test")).await;
        assert!(pages.state().pages.is_empty());
    }

    #[test]
    fn only_app_windows_allow_close_and_same_origin_navigation() {
        for opened in [true, false] {
            let pages = test_directory();
            outside(&pages, "p1", opened);
            let state = pages.state();
            let p = &state.pages[0];
            let navigate = |url: &str| p.check(Method("host/browser/page/navigate"), &json!({"kind":"url","url":url}), false);
            assert_eq!(navigate("https://a.test/x").is_ok(), opened);
            assert!(navigate("https://a.test:444/x").is_err());
            assert!(navigate("https://user@a.test").is_err());
            assert_eq!(p.check(CLOSE, &json!({}), false).is_ok(), opened);
        }
    }
}
