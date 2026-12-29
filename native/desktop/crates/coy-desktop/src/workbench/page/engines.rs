//! Which engine shows a page of the web (docs/adr/0040): the standard one, which is Servo, or Gecko, which shows what that one cannot.
//!
//! What a tab leads to is judged before this (`leads.rs`): this computer, the web or neither. Only for the web there are two engines, and the site
//! answers which of them it is ([`SiteEngines::engine_for`]):
//!
//! 1. What the person has chosen for the site holds. They choose with a button in the bar of the tab, and it is remembered in `desktop.json`.
//! 2. A site that is known to lack only video with the standard engine opens with Gecko, if that is there.
//! 3. Everything else opens with the standard engine.
//!
//! A page of Gecko that goes on to another site by itself stays with Gecko. Each engine has cookies of its own, and somebody who signs in by way
//! of another site would come back as a stranger.

use std::collections::BTreeSet;

use coy_page_link::Shows;
use serde::{Deserialize, Serialize};
use url::Url;

use super::known::{self, Lacks, is_of};
use super::leads::engine_of;
use super::link::Engine;

/// The side that an engine shows.
pub fn side_of(engine: Engine) -> Shows {
    match engine {
        Engine::Here => Shows::Here,
        Engine::Web | Engine::Gecko | Engine::Agent | Engine::AgentGecko => Shows::Web,
    }
}

/// How it stands with the Gecko engine, as far as the choice goes by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gecko {
    /// This computer cannot have it.
    Never,
    /// It has to be downloaded first.
    NotYet,
    There,
}

/// The sites for which the person has chosen the engine, by their names. What is below a name goes with it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SiteEngines {
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    gecko: BTreeSet<String>,
    /// Those that would open with Gecko by themselves.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    standard: BTreeSet<String>,
}

impl SiteEngines {
    pub fn is_plain(&self) -> bool {
        *self == SiteEngines::default()
    }

    /// The engine for an address of the web. A site that the person has chosen Gecko for gets it also when it is not there yet: then they are asked.
    pub fn engine_for(&self, url: &Url, gecko: Gecko) -> Engine {
        let by_itself = || gecko == Gecko::There && plays_with_gecko(url).is_some() && !has(&self.standard, url);
        if gecko != Gecko::Never && (self.wants_gecko(url) || by_itself()) { Engine::Gecko } else { Engine::Web }
    }

    /// Whether the person has chosen Gecko for the site.
    pub fn wants_gecko(&self, url: &Url) -> bool {
        has(&self.gecko, url)
    }

    /// The person opens the site of this address with Gecko from now on, or with the standard engine again.
    pub fn choose(&mut self, url: &Url, gecko: bool) {
        let Some(name) = name_of(url) else { return };
        self.standard.retain(|chosen| !covers(chosen, url));
        if !gecko {
            self.gecko.retain(|chosen| !covers(chosen, url));
            self.standard.extend(plays_with_gecko(url).map(str::to_owned));
        } else if !self.wants_gecko(url) {
            // What is below the name goes with it from now on.
            self.gecko.retain(|chosen| !is_of(chosen, &name));
            self.gecko.insert(name);
        }
    }

    /// Takes a site out of [`SiteEngines::with_gecko`].
    pub fn take_out(&mut self, name: &str) {
        self.gecko.remove(name);
        if known::with_video().any(|known| known == name) {
            self.standard.insert(name.into());
        }
    }

    /// The names of the sites that open with Gecko, in their order. Those that do so by themselves are among them as soon as it is there.
    pub fn with_gecko(&self, gecko: Gecko) -> Vec<String> {
        let by_itself = known::with_video().filter(|name| gecko == Gecko::There && !self.standard.contains(*name)).map(str::to_owned);
        let all: BTreeSet<String> = self.gecko.iter().cloned().chain(by_itself).collect();
        all.into_iter().collect()
    }
}

/// What the engine for an address goes by in a tab, beside its site.
#[derive(Clone, Copy, Debug)]
pub struct Tab {
    /// The engine that has the page of the tab, or was to have it, and the one that has a page of it now.
    pub engine: Engine,
    pub page: Option<Engine>,
    /// The person wants to see the site although it is known not to work.
    pub anyway: bool,
    /// Gecko may be asked for a page.
    pub stays: bool,
    /// Whether the tab opens the web.
    pub open: bool,
}

impl Tab {
    pub fn engine_for(self, url: &Url, sites: &SiteEngines, gecko: Gecko) -> Engine {
        let page = self.page.filter(|engine| side_of(*engine).takes(url));
        match engine_of(url, self.open) {
            // What is with Gecko stays there until the person leads the tab to another site.
            Some(Shows::Web) if self.engine == Engine::Gecko && self.stays => Engine::Gecko,
            Some(Shows::Web) if self.anyway => Engine::Web,
            Some(Shows::Web) => sites.engine_for(url, gecko),
            // A page of the web that was there before the person closed that.
            None if engine_of(url, true) == Some(Shows::Web) => page.unwrap_or(self.engine),
            // Any engine shows the empty page.
            _ => page.unwrap_or_default(),
        }
    }
}

/// The name of a known site that works with Gecko.
fn plays_with_gecko(url: &Url) -> Option<&'static str> {
    known::site(url).filter(|site| site.lacks == Lacks::Video).map(|site| site.name)
}

/// The name that a site is remembered by: that of a known one, and else the host without `www`. Whose a longer name is (`a.co.uk`, `a.github.io`)
/// would take a list that nobody here has, so what is remembered at `news.example.com` is that part of the site alone.
fn name_of(url: &Url) -> Option<String> {
    let host = known::host(url)?;
    Some(known::site(url).map_or_else(|| host.strip_prefix("www.").filter(|rest| rest.contains('.')).unwrap_or(host), |site| site.name).to_owned())
}

fn covers(name: &str, url: &Url) -> bool {
    known::host(url).is_some_and(|host| is_of(host, name)) || known::site(url).is_some_and(|site| site.name == name)
}

fn has(names: &BTreeSet<String>, url: &Url) -> bool {
    names.iter().any(|name| covers(name, url))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    fn chosen(addresses: &[&str]) -> SiteEngines {
        let mut sites = SiteEngines::default();
        addresses.iter().for_each(|address| sites.choose(&url(address), true));
        sites
    }

    #[test]
    fn a_site_opens_with_the_engine_that_was_chosen_for_it() {
        let sites = chosen(&["https://www.example.com/shop?a=1"]);
        for (address, there, not_yet) in [
            ("https://example.com/", Engine::Gecko, Engine::Gecko),
            ("http://news.example.com./a", Engine::Gecko, Engine::Gecko),
            ("https://notexample.com/", Engine::Web, Engine::Web),
            ("https://example.com.evil.org/", Engine::Web, Engine::Web),
            // Nobody has chosen anything for this one, and it is not asked about before it is there.
            ("https://www.youtube.com/watch?v=1", Engine::Gecko, Engine::Web),
            ("https://youtu.be/1", Engine::Gecko, Engine::Web),
            // It has no content protection.
            ("https://www.netflix.com/", Engine::Web, Engine::Web),
        ] {
            let of = |gecko| sites.engine_for(&url(address), gecko);
            assert_eq!((of(Gecko::There), of(Gecko::NotYet), of(Gecko::Never)), (there, not_yet, Engine::Web), "{address}");
        }
    }

    #[test]
    fn a_tab_stays_with_gecko_and_goes_over_to_it() {
        let sites = chosen(&["https://chosen.com/"]);
        let tab = |engine, page| Tab { engine, page, anyway: false, stays: true, open: true };
        let of = |tab: Tab, address: &str| tab.engine_for(&url(address), &sites, if tab.stays { Gecko::There } else { Gecko::NotYet });
        let (servo, gecko) = (tab(Engine::Web, Some(Engine::Web)), tab(Engine::Gecko, Some(Engine::Gecko)));
        for (address, from_servo, from_gecko) in [
            ("https://chosen.com/", Engine::Gecko, Engine::Gecko),
            ("https://www.youtube.com/", Engine::Gecko, Engine::Gecko),
            // Where somebody signs in for the site that they came from.
            ("https://accounts.example.com/", Engine::Web, Engine::Gecko),
            ("http://localhost:3000/", Engine::Here, Engine::Here),
            ("about:blank", Engine::Web, Engine::Gecko),
        ] {
            assert_eq!((of(servo, address), of(gecko, address)), (from_servo, from_gecko), "{address}");
        }
        assert_eq!(of(tab(Engine::Here, None), "about:blank"), Engine::Here);
        assert_eq!(of(Tab { anyway: true, ..servo }, "https://www.youtube.com/"), Engine::Web, "they have said so in this tab");

        // It was removed under the tab: a site that was chosen for it is asked about, and any other goes on without it.
        let removed = Tab { stays: false, page: None, ..gecko };
        assert_eq!((of(removed, "https://chosen.com/"), of(removed, "https://accounts.example.com/")), (Engine::Gecko, Engine::Web));
    }

    #[test]
    fn with_the_web_closed_nothing_opens_with_gecko_by_itself() {
        let sites = chosen(&["https://chosen.com/"]);
        let of = |engine, page| Tab { engine, page, anyway: false, stays: true, open: false }.engine_for(&url("https://chosen.com/"), &sites, Gecko::There);
        assert_eq!((of(Engine::Here, None), of(Engine::Web, Some(Engine::Web))), (Engine::Here, Engine::Web));
        assert_eq!(of(Engine::Gecko, None), Engine::Gecko, "a page that was there already is loaded anew");
    }

    #[test]
    fn the_other_press_takes_a_choice_back() {
        let mut sites = chosen(&["https://example.com/"]);
        sites.choose(&url("https://news.example.com/"), false);
        assert!(sites.is_plain(), "the choice that covers the address goes, and nothing is left of it");
        for both in [["https://news.example.com/", "https://example.com/"], ["https://example.com/", "https://news.example.com/"]] {
            assert_eq!(chosen(&both).with_gecko(Gecko::NotYet), ["example.com"], "the longer name says nothing more");
        }

        // One that opens with Gecko by itself has to be remembered for the other way.
        let watch = url("https://m.youtube.com/watch?v=1");
        sites.choose(&watch, false);
        assert_eq!((sites.engine_for(&watch, Gecko::There), sites.engine_for(&url("https://youtu.be/1"), Gecko::There)), (Engine::Web, Engine::Web));
        sites.choose(&url("https://youtu.be/1"), true);
        assert_eq!(sites, chosen(&["https://www.youtube.com/"]));
        assert_eq!(sites.engine_for(&watch, Gecko::NotYet), Engine::Gecko);
        // Whoever wants a site with protected films in it to be shown gets it shown.
        sites.choose(&url("https://www.netflix.com/browse"), true);
        assert_eq!(sites.engine_for(&url("https://netflix.com/"), Gecko::There), Engine::Gecko);
    }

    #[test]
    fn the_list_in_the_settings_is_what_opens_with_gecko() {
        let mut sites = chosen(&["https://www.example.com/", "https://a.example.org/"]);
        assert_eq!(sites.with_gecko(Gecko::NotYet), ["a.example.org", "example.com"]);
        assert_eq!(sites.with_gecko(Gecko::There), ["a.example.org", "example.com", "youtube.com"]);
        for name in ["example.com", "youtube.com"] {
            sites.take_out(name);
        }
        assert_eq!(sites.with_gecko(Gecko::There), ["a.example.org"]);
        assert_eq!(sites.engine_for(&url("https://www.youtube.com/"), Gecko::There), Engine::Web);
        assert!(SiteEngines::default().with_gecko(Gecko::NotYet).is_empty());
    }

    #[test]
    fn a_name_is_what_a_person_would_call_the_site() {
        for (address, name) in [
            ("https://www.example.com/", Some("example.com")),
            ("https://news.example.co.uk/", Some("news.example.co.uk")),
            ("https://music.youtube.com/", Some("youtube.com")),
            ("https://www.com/", Some("www.com")),
            ("http://93.184.216.34:8080/", Some("93.184.216.34")),
            ("about:blank", None),
        ] {
            assert_eq!(name_of(&url(address)).as_deref(), name, "{address}");
        }
    }

    #[test]
    fn a_choice_is_kept_over_a_new_start() {
        use crate::import_gate::DesktopPrefs;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("desktop.json");
        DesktopPrefs::default().save(&path).unwrap();
        #[allow(clippy::disallowed_methods, reason = "a test may wait")]
        let written = || std::fs::read_to_string(&path).unwrap();
        assert!(!written().contains("siteEngines"), "nothing is written until something was chosen");

        let mut prefs = DesktopPrefs { site_engines: chosen(&["https://www.example.com/"]), ..Default::default() };
        prefs.site_engines.choose(&url("https://www.youtube.com/"), false);
        prefs.save(&path).unwrap();
        let kept: serde_json::Value = serde_json::from_str(&written()).unwrap();
        assert_eq!(kept["siteEngines"], serde_json::json!({ "gecko": ["example.com"], "standard": ["youtube.com"] }));
        assert_eq!(DesktopPrefs::load(&path), prefs);
    }
}
