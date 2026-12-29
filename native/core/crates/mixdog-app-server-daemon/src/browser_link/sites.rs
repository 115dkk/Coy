use super::*;

const MAX_SITES: usize = 100;

pub(super) fn sites(config: &Value, browser: Browser) -> Vec<String> {
    let mut sites = Vec::new();
    if browser != Browser::Firefox {
        for value in config["sites"][browser.key()].as_array().into_iter().flatten() {
            if let Some(site) = value.as_str().and_then(origin)
                && *value == site
                && !sites.contains(&site)
            {
                sites.push(site);
                if sites.len() == MAX_SITES {
                    break;
                }
            }
        }
    }
    sites
}

impl BrowserLink {
    pub(super) fn room_for(&self, row: &BrowserLinkOffer) -> bool {
        self.lock().browsers.iter().any(|b| b.browser == row.browser && (b.sites.len() < MAX_SITES || b.sites.contains(&row.origin)))
    }

    pub(super) async fn forget(&self, p: BrowserLinkForgetParams) -> Result<Value, CoreError> {
        let _permit = self.changing.acquire().await.expect("not closed");
        self.save_site(p.browser, &p.origin, false).await?;
        Ok(self.lock().list())
    }

    // The changing permit covers the write and the in-memory decision together.
    pub(super) async fn save_site(&self, browser: Browser, site: &str, add: bool) -> Result<(), CoreError> {
        let mut next = sites(&self.config.get("browserLink").unwrap_or_default(), browser);
        if next.iter().any(|s| s == site) == add {
            return Ok(());
        }
        if add {
            if next.len() >= MAX_SITES || browser == Browser::Firefox {
                return Err(ShareRefusal::Full.into());
            }
            next.push(site.to_owned());
        } else {
            next.retain(|s| s != site);
        }
        let saved = next.clone();
        self.config
            .update(move |doc| {
                let mut config = doc.get("browserLink").cloned().unwrap_or_default();
                if !config["sites"].is_object() {
                    config["sites"] = json!({});
                }
                config["sites"][browser.key()] = json!(saved);
                doc.insert("browserLink".into(), config);
                Ok(())
            })
            .await
            .map_err(|_| refused("registration"))?;
        {
            let mut state = self.lock();
            if let Some(b) = state.browsers.iter_mut().find(|b| b.browser == browser) {
                b.sites = next;
            }
            if !add {
                state.cancel(|b, s, _| b == browser && s == site);
            }
        }
        if !add {
            self.pages.end_site(browser, Some(site)).await;
        }
        self.publish(None, Some(browser));
        self.changed();
        Ok(())
    }

    pub(super) fn publish(&self, from: Option<ConnectionId>, browser: Option<Browser>) {
        let Some(link) = self.weak.upgrade() else { return };
        mixdog_rt::spawn("browser-link-sites", TaskClass::Work, async move {
            // Read after taking the permit. An earlier claim must never restore a forgotten site.
            let _permit = link.publishing.acquire().await.expect("not closed");
            let updates = {
                let state = link.lock();
                state
                    .hosts
                    .iter()
                    .filter_map(|h| {
                        let id = h.from?;
                        if from.is_some_and(|f| f != id) || browser.is_some_and(|b| b != h.browser) {
                            return None;
                        }
                        let b = state.browsers.iter().find(|b| b.browser == h.browser)?;
                        Some((id, json!({"origins":b.sites})))
                    })
                    .collect::<Vec<_>>()
            };
            let requests = updates.into_iter().map(|(id, params)| link.outgoing.ask_engine(id, Method("host/browser/link/sites"), params));
            let _ = mixdog_rt::time::timeout(Duration::from_secs(5), futures::future::join_all(requests)).await;
        });
    }
}

#[test]
fn only_distinct_canonical_origins_up_to_the_limit_are_available() {
    let mut entries = vec!["bad".to_string(), "https://a.test/path".into(), "https://0.test".into()];
    entries.extend((0..101).map(|i| format!("https://{i}.test")));
    let config = json!({"sites":{"chrome":entries,"firefox":entries}});
    let rows = sites(&config, Browser::Chrome);
    assert_eq!(rows.len(), 100);
    assert_eq!(rows[99], "https://99.test");
    assert!(sites(&config, Browser::Firefox).is_empty());
}
