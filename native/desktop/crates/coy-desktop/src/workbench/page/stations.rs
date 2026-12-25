//! The row of the pages that a tab has been at, as far as no engine knows it.
//!
//! An engine keeps the history of its own page, and the way back within it. When the tab goes to the other engine (docs/adr/0030), that page is let
//! go of, and what is left of it is a station: whose page it was, and the last address that its engine told. Going back over the change loads
//! that address anew.

use coy_page_link::Shows;
use url::Url;

/// As many as a browser keeps.
const MOST: usize = 50;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Station {
    pub shows: Shows,
    pub url: Url,
}

#[derive(Debug, Default)]
pub struct Stations {
    row: Vec<Station>,
    /// Where in the row the tab is. It counts for nothing while the row is empty.
    at: usize,
}

impl Stations {
    /// The tab goes to a page of `shows`. Within an engine that is the same station still. With `passing` the page that it comes from is no
    /// place to go back to.
    pub fn go(&mut self, shows: Shows, url: &Url, passing: bool) {
        let next = Station { shows, url: url.clone() };
        match self.row.get_mut(self.at) {
            // Loaded once more, as after going back.
            Some(now) if *now == next => return,
            Some(now) if now.shows == shows || passing => *now = next,
            Some(_) => {
                self.row.truncate(self.at + 1);
                self.row.push(next);
                self.at += 1;
            }
            None => self.row.push(next),
        }
        self.row.truncate(self.at + 1);
        if self.row.len() > MOST {
            self.row.remove(0);
            self.at -= 1;
        }
    }

    /// The engine tells where its page is, and whether there is one before it. Then somebody has gone on from the station's address, and what
    /// came after it is no more.
    pub fn is_at(&mut self, url: &Url, went_on: bool) {
        if let Some(now) = self.row.get_mut(self.at) {
            now.url = url.clone();
            if went_on {
                self.row.truncate(self.at + 1);
            }
        }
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
        stations.go(Shows::Here, &url("http://localhost:3000/"), false);
        stations.is_at(&url("http://localhost:3000/login"), true);
        stations.go(Shows::Web, &url("https://id.example.com/"), false);
        stations.go(Shows::Here, &url("http://localhost:3000/done"), false);
        stations
    }

    fn at(station: Option<Station>) -> Option<(Shows, String)> {
        station.map(|station| (station.shows, station.url.into()))
    }

    #[test]
    fn back_and_forward_lead_over_the_change_by_the_last_address() {
        let mut stations = a_sign_in();
        assert!(stations.has(true) && !stations.has(false));
        assert_eq!(at(stations.travel(true)), Some((Shows::Web, "https://id.example.com/".into())));
        assert_eq!(at(stations.travel(true)), Some((Shows::Here, "http://localhost:3000/login".into())), "not where the station began");
        assert_eq!(stations.travel(true), None);
        assert_eq!(at(stations.travel(false)), Some((Shows::Web, "https://id.example.com/".into())), "it did not move past the first");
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
        for (shows, address) in [(Shows::Web, "https://example.org/"), (Shows::Here, "http://localhost:4000/")] {
            let mut stations = a_sign_in();
            stations.travel(true);
            stations.go(shows, &url(address), false);
            assert!(!stations.has(false), "{address}");
            let before = if shows == Shows::Web { "http://localhost:3000/login" } else { "https://id.example.com/" };
            assert_eq!(at(stations.travel(true)).unwrap().1, before);
        }
    }

    #[test]
    fn loading_a_station_again_leaves_the_row_as_it_is() {
        let mut stations = a_sign_in();
        let station = stations.travel(true).unwrap();
        stations.go(station.shows, &station.url, false);
        assert!(stations.has(true) && stations.has(false));
    }

    #[test]
    fn a_page_that_only_led_on_is_no_station() {
        let mut stations = a_sign_in();
        stations.go(Shows::Web, &url("https://example.org/"), true);
        assert_eq!(at(stations.travel(true)), Some((Shows::Web, "https://id.example.com/".into())), "and not the address that leads on again");
        assert!(stations.has(false));
    }

    #[test]
    fn an_empty_row_leads_nowhere_and_a_long_one_forgets_its_beginning() {
        let mut stations = Stations::default();
        stations.is_at(&url("http://localhost/"), true);
        assert!(!stations.has(true) && !stations.has(false) && stations.travel(true).is_none());
        for n in 0..MOST * 2 {
            let shows = if n % 2 == 0 { Shows::Here } else { Shows::Web };
            stations.go(shows, &url(&format!("http://localhost/{n}")), false);
        }
        assert_eq!((stations.row.len(), stations.at), (MOST, MOST - 1));
        assert_eq!(stations.travel(true).unwrap().url.path(), format!("/{}", MOST * 2 - 2));
    }
}
