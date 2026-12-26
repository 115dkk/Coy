//! The row of the pages that a tab has been at, as far as no engine knows it.
//!
//! An engine keeps the history of its own page, and the way back within it. When the tab goes to another engine (docs/adr/0030, 0040), that page is
//! let go of, and what is left of it is a station: whose page it was, and the last address that its engine told. Going back over the change loads
//! that address anew.
//!
//! When the person has the other engine show the same address, the page before it is what "back" has to lead to, and not the address once more.
//! The engine knows that page and does not tell it, so the addresses that it did tell are kept here ([`Stations::is_at`]).

use url::Url;

use super::link::Engine;

/// As many as a browser keeps.
const MOST: usize = 50;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Station {
    pub engine: Engine,
    pub url: Url,
}

#[derive(Debug, Default)]
pub struct Stations {
    row: Vec<Station>,
    /// Where in the row the tab is. It counts for nothing while the row is empty.
    at: usize,
    /// Where the page of this station has been, as far as its engine told, up to where it is; and whether it has something to go back to.
    trail: Vec<Url>,
    went_on: bool,
}

impl Stations {
    /// The tab goes to a page of `engine`. Within an engine that is the same station still. With `passing` the page that it comes from is no
    /// place to go back to.
    pub fn go(&mut self, engine: Engine, url: &Url, passing: bool) {
        let next = Station { engine, url: url.clone() };
        match self.row.get_mut(self.at) {
            // Loaded once more, as after going back.
            Some(now) if *now == next => return,
            // The other engine shows the same address, in the same place of the row.
            Some(now) if now.url == next.url => {
                let before = self.before();
                self.row[self.at] = next;
                if let Some(before) = before {
                    self.row.insert(self.at, before);
                    self.at += 1;
                }
                self.forget_trail();
                return self.keep_to_most();
            }
            Some(now) if now.engine == engine => *now = next,
            Some(now) if passing => {
                *now = next;
                self.forget_trail();
            }
            Some(_) => {
                self.row.truncate(self.at + 1);
                self.row.push(next);
                self.at += 1;
                self.forget_trail();
            }
            None => self.row.push(next),
        }
        self.row.truncate(self.at + 1);
        self.keep_to_most();
    }

    fn keep_to_most(&mut self) {
        while self.row.len() > MOST && self.at > 0 {
            self.row.remove(0);
            self.at -= 1;
        }
    }

    /// The engine tells where its page is, and whether there is one before it. Then somebody has gone on from the station's address, and what
    /// came after it is no more.
    pub fn is_at(&mut self, url: &Url, went_on: bool) {
        let Some(now) = self.row.get_mut(self.at) else { return };
        now.url = url.clone();
        if went_on {
            self.row.truncate(self.at + 1);
        }
        self.went_on = went_on;
        if self.trail.iter().nth_back(1) == Some(url) {
            self.trail.pop();
        } else if self.trail.last() != Some(url) {
            self.trail.push(url.clone());
            let many = self.trail.len().saturating_sub(MOST);
            self.trail.drain(..many);
        }
    }

    /// The page before this one in the history of its engine, which ends with that. The person has just had another engine take over, so its site
    /// says which one it gets, and not what it had.
    fn before(&self) -> Option<Station> {
        let now = self.row.get(self.at)?;
        let url = self.trail.iter().nth_back(1).filter(|_| self.went_on && self.trail.last() == Some(&now.url))?;
        Some(Station { engine: Engine::Web, url: url.clone() })
    }

    fn forget_trail(&mut self) {
        (self.trail, self.went_on) = (Vec::new(), false);
    }

    fn beside(&self, back: bool) -> Option<usize> {
        let at = if back { self.at.checked_sub(1)? } else { self.at + 1 };
        (at < self.row.len()).then_some(at)
    }

    pub fn has(&self, back: bool) -> bool {
        self.beside(back).is_some()
    }

    /// Goes to the station before this one or to the one after it, and says which that is.
    pub fn travel(&mut self, back: bool) -> Option<Station> {
        self.at = self.beside(back)?;
        self.forget_trail();
        self.row.get(self.at).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    /// `localhost`, the web, and `localhost` again, as a sign-in goes.
    fn a_sign_in() -> Stations {
        let mut stations = Stations::default();
        stations.go(Engine::Here, &url("http://localhost:3000/"), false);
        stations.is_at(&url("http://localhost:3000/login"), true);
        stations.go(Engine::Web, &url("https://id.example.com/"), false);
        stations.go(Engine::Here, &url("http://localhost:3000/done"), false);
        stations
    }

    fn at(station: Option<Station>) -> Option<(Engine, String)> {
        station.map(|station| (station.engine, station.url.into()))
    }

    #[test]
    fn back_and_forward_lead_over_the_change_by_the_last_address() {
        let mut stations = a_sign_in();
        assert!(stations.has(true) && !stations.has(false));
        assert_eq!(at(stations.travel(true)), Some((Engine::Web, "https://id.example.com/".into())));
        assert_eq!(at(stations.travel(true)), Some((Engine::Here, "http://localhost:3000/login".into())), "not where the station began");
        assert_eq!(stations.travel(true), None);
        assert_eq!(at(stations.travel(false)), Some((Engine::Web, "https://id.example.com/".into())), "it did not move past the first");
        assert!(stations.has(false));
    }

    #[test]
    fn a_new_address_after_going_back_cuts_off_what_came_after() {
        // In the page itself, which its engine tells by having something to go back to.
        let mut stations = a_sign_in();
        stations.travel(true);
        stations.is_at(&url("https://id.example.com/start"), false);
        assert!(stations.has(false), "the address was only led on by the server");
        stations.is_at(&url("https://id.example.com/help"), true);
        assert!(!stations.has(false) && stations.has(true));
        // By the field, within the engine and to the other one.
        for (engine, address) in [(Engine::Web, "https://example.org/"), (Engine::Here, "http://localhost:4000/")] {
            let mut stations = a_sign_in();
            stations.travel(true);
            stations.go(engine, &url(address), false);
            assert!(!stations.has(false), "{address}");
            let before = if engine == Engine::Web { "http://localhost:3000/login" } else { "https://id.example.com/" };
            assert_eq!(at(stations.travel(true)).unwrap().1, before);
        }
    }

    #[test]
    fn loading_a_station_again_leaves_the_row_as_it_is() {
        let mut stations = a_sign_in();
        let station = stations.travel(true).unwrap();
        stations.go(station.engine, &station.url, false);
        assert!(stations.has(true) && stations.has(false));
    }

    #[test]
    fn a_page_that_only_led_on_is_no_station() {
        let mut stations = a_sign_in();
        stations.go(Engine::Web, &url("https://example.org/"), true);
        assert_eq!(at(stations.travel(true)), Some((Engine::Web, "https://id.example.com/".into())), "and not the address that leads on again");
        assert!(stations.has(false));
    }

    #[test]
    fn an_empty_row_leads_nowhere_and_a_long_one_forgets_its_beginning() {
        let mut stations = Stations::default();
        stations.is_at(&url("http://localhost/"), true);
        assert!(!stations.has(true) && !stations.has(false) && stations.travel(true).is_none());
        for n in 0..MOST * 2 {
            let engine = if n % 2 == 0 { Engine::Here } else { Engine::Web };
            stations.go(engine, &url(&format!("http://localhost/{n}")), false);
        }
        assert_eq!((stations.row.len(), stations.at), (MOST, MOST - 1));
        assert_eq!(stations.travel(true).unwrap().url.path(), format!("/{}", MOST * 2 - 2));
    }

    /// Results of a search, and one of them that the standard engine cannot show.
    fn a_search() -> Stations {
        let mut stations = Stations::default();
        stations.go(Engine::Here, &url("http://localhost:3000/"), false);
        stations.go(Engine::Web, &url("https://search.example/?q=a"), false);
        stations.is_at(&url("https://search.example/?q=a"), false);
        stations.is_at(&url("https://broken.example/"), true);
        stations
    }

    #[test]
    fn the_other_engine_takes_the_place_of_the_one_before_and_back_leads_to_the_page_before() {
        let mut stations = a_search();
        stations.go(Engine::Gecko, &url("https://broken.example/"), false);
        assert!(!stations.has(false));
        assert_eq!(at(stations.travel(true)), Some((Engine::Web, "https://search.example/?q=a".into())), "and not the address that did not work");
        assert_eq!(at(stations.travel(false)), Some((Engine::Gecko, "https://broken.example/".into())));
        // Gone on with Gecko, and then with the standard engine again.
        stations.is_at(&url("https://broken.example/"), false);
        stations.is_at(&url("https://broken.example/next"), true);
        stations.go(Engine::Web, &url("https://broken.example/next"), false);
        let row = [stations.travel(true), stations.travel(true), stations.travel(true)].map(at);
        assert_eq!(
            row,
            [
                Some((Engine::Web, "https://broken.example/".into())),
                Some((Engine::Web, "https://search.example/?q=a".into())),
                Some((Engine::Here, "http://localhost:3000/".into()))
            ]
        );
    }

    #[test]
    fn to_and_fro_between_the_engines_leaves_one_station() {
        let mut stations = Stations::default();
        let page = url("https://example.com/");
        for engine in [Engine::Web, Engine::Gecko, Engine::Web, Engine::Gecko] {
            stations.go(engine, &page, false);
            stations.is_at(&page, false);
        }
        assert!(!stations.has(true) && !stations.has(false));
        // What comes after it in the row stays.
        stations.go(Engine::Here, &url("http://localhost:3000/"), false);
        stations.travel(true);
        stations.go(Engine::Web, &page, false);
        assert!(stations.has(false));
    }

    #[test]
    fn the_page_before_is_known_after_going_back_in_the_engine_too() {
        let mut stations = a_search();
        stations.is_at(&url("https://broken.example/deep"), true);
        stations.is_at(&url("https://broken.example/"), true);
        stations.go(Engine::Gecko, &url("https://broken.example/"), false);
        assert_eq!(at(stations.travel(true)).unwrap().1, "https://search.example/?q=a", "and not the one that they went back from");
        // Its server has only led on from an address, and nobody was there.
        let mut stations = Stations::default();
        stations.go(Engine::Web, &url("https://example.com/"), false);
        stations.is_at(&url("https://example.com/"), false);
        stations.is_at(&url("https://www.example.com/"), false);
        stations.go(Engine::Gecko, &url("https://www.example.com/"), false);
        assert!(!stations.has(true));
    }
}
