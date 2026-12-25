//! Which of the two engines shows an address (docs/adr/0030), and what becomes of one that a page wants to go to and that its own engine does not
//! show. The engine has judged the address already, and it is judged again here, so that no engine has to be believed.

use std::collections::VecDeque;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use coy_page_link::{Shows, Side, at_home, side};
use url::{Origin, Url};

/// How long after a click or a key a page of the web may lead to this computer. A person who signs in waits for as long.
const RETURNS: Duration = Duration::from_secs(10);

/// How often pages may change the engine by themselves, and within which time.
const CHANGES: usize = 5;
const WITHIN: Duration = Duration::from_secs(10);

/// The person wants it.
static WANTED: AtomicBool = AtomicBool::new(false);

/// Whether the tab opens the web. It does not until the trial at the end of docs/adr/0030 has passed, but for whoever switches it on
/// ([`open_the_web`]) or starts Coy with it.
pub fn web_is_open() -> bool {
    static BY_HAND: LazyLock<bool> = LazyLock::new(|| std::env::var_os("COY_WEB_IN_TAB").is_some_and(|value| value == "1"));
    *BY_HAND || WANTED.load(Ordering::Relaxed)
}

/// As the person has it in Settings. A tab that shows a page of the web already keeps it until it goes elsewhere.
pub fn open_the_web(open: bool) {
    WANTED.store(open, Ordering::Relaxed);
}

/// The engine that shows an address. `open`: whether the web is.
pub fn engine_of(url: &Url, open: bool) -> Option<Shows> {
    match side(url) {
        Side::Here => Some(Shows::Here),
        Side::Web if open => Some(Shows::Web),
        _ => None,
    }
}

/// What becomes of an address that a page wants to go to and that its engine does not load.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leads {
    /// The tab goes there, and the other engine shows it.
    Over,
    /// It is of this computer, and the page of the web that leads there has not been touched: the person is asked.
    Home,
    /// It is for the person's own browser, which gets it when the person has just pressed something.
    Browser,
    /// The same from a page of the web, which gets nothing opened by itself: the router would do what an address in it says.
    BrowserIfAsked,
    /// Nobody opens it.
    Nowhere,
}

impl Leads {
    /// `theirs`: whether the person has led the page there ([`Hand::leads_home`]).
    pub fn of(from: Shows, url: &Url, open: bool, theirs: bool) -> Leads {
        match (from, side(url)) {
            (_, Side::Nowhere) | (Shows::Here, Side::Here) | (Shows::Web, Side::Web) => Leads::Nowhere,
            (Shows::Here, Side::Web) if open => Leads::Over,
            (Shows::Here, Side::Web | Side::Browser) => Leads::Browser,
            (Shows::Web, Side::Here) if theirs => Leads::Over,
            (Shows::Web, Side::Here) => Leads::Home,
            (Shows::Web, Side::Browser) => Leads::BrowserIfAsked,
        }
    }
}

/// How long after a click or a key what the page opens is taken for what the person wanted.
const FOLLOWS: Duration = Duration::from_secs(1);
/// The same of what it copies, and of a list, a menu and files that it asks the person with. A page that is busy copies late, and nothing would
/// say that the clipboard has not got it.
const LATELY: Duration = Duration::from_secs(5);

/// The last click or key of the person in the page, which is good for one thing that the page opens, and for what it copies and asks.
#[derive(Default)]
pub struct Hand {
    at: Option<Instant>,
    /// The page has opened something for it.
    used: bool,
    /// The last one in the pages that the tab came here from, or when the person led it to one, and whose the page of this computer was that it
    /// left for the web.
    before: Option<Instant>,
    home: Option<Origin>,
}

impl Hand {
    pub fn acts(&mut self) {
        (self.at, self.used) = (Some(Instant::now()), false);
    }

    /// The person leads the tab to an address: they have typed it, have pressed a link to it elsewhere in Coy, or load it anew. For a server of
    /// this computer that is as good as a click in its page, for many a one sends whoever comes to the web to sign in, and gets them back at once.
    pub fn leads_to(&mut self, url: &Url) {
        if let Some(home) = Some(url).filter(|url| at_home(url)).map(Url::origin).filter(Origin::is_tuple) {
            (self.before, self.home) = (Some(Instant::now()), Some(home));
        }
    }

    /// The button that went down comes up. What the page has opened in between was all of it.
    pub fn goes_on(&mut self) {
        self.at = self.at.map(|_| Instant::now());
    }

    pub fn takes(&mut self, now: Instant) -> bool {
        !std::mem::replace(&mut self.used, true) && lies_within(FOLLOWS, self.at, now)
    }

    pub fn was_there(&self, now: Instant) -> bool {
        lies_within(LATELY, self.at, now)
    }

    /// The person has done nothing in this page yet.
    pub fn is_idle(&self) -> bool {
        self.at.is_none()
    }

    /// Whether the person has done something in this page as lately as a sign-in takes.
    pub fn leads(&self, now: Instant) -> bool {
        lies_within(RETURNS, self.at, now)
    }

    /// Whether a page of the web may lead to this address of this computer: the person has just done something in it. Somebody who is signed in
    /// already does nothing there, and is sent back at once. So what they did before is as good for the server that they came from, and no other.
    pub fn leads_home(&self, url: &Url, now: Instant) -> bool {
        self.leads(now) || lies_within(RETURNS, self.before, now) && self.home.as_ref() == Some(&url.origin())
    }

    /// The tab goes from the page at `url` to one of the other engine, which nobody has touched yet.
    pub fn goes_over(&mut self, from: Shows, url: Option<&Url>) {
        // A server that sends whoever comes on at once has no page there yet, and the empty one is nobody's.
        let home = url.filter(|_| from == Shows::Here).map(Url::origin).filter(Origin::is_tuple).or(self.home.take());
        *self = Hand { before: self.at.max(self.before), home, ..Hand::default() };
    }
}

fn lies_within(time: Duration, at: Option<Instant>, now: Instant) -> bool {
    at.is_some_and(|at| now.saturating_duration_since(at) <= time)
}

/// The changes of the engine that pages have made by themselves.
#[derive(Default)]
pub struct Changes {
    at: VecDeque<Instant>,
    stopped: bool,
}

impl Changes {
    /// Whether there may be one more. Two pages that send the tab to each other would go on for ever, and a page that was stopped tries again.
    pub fn one_more(&mut self, now: Instant) -> bool {
        self.at.retain(|at| lies_within(WITHIN, Some(*at), now));
        self.stopped |= self.at.len() >= CHANGES;
        if !self.stopped {
            self.at.push_back(now);
        }
        !self.stopped
    }

    /// The person has led the tab somewhere.
    pub fn forget(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn the_web_has_an_engine_only_while_it_is_open() {
        for (address, open, closed) in [
            ("http://localhost:3000/", Some(Shows::Here), Some(Shows::Here)),
            ("about:blank", Some(Shows::Here), Some(Shows::Here)),
            ("https://example.com/", Some(Shows::Web), None),
            ("http://192.168.0.1/", None, None),
            ("http://nas.local/", None, None),
            ("https://user@example.com/", None, None),
            ("file:///etc/passwd", None, None),
        ] {
            assert_eq!((engine_of(&url(address), true), engine_of(&url(address), false)), (open, closed), "{address}");
        }
    }

    #[test]
    fn where_a_page_wants_to_go_is_judged_by_where_it_is() {
        use Leads::*;
        let (home, web, router) = (url("http://localhost:3000/"), url("https://example.com/"), url("http://192.168.0.1/"));
        for (from, to, touched, alone) in [
            (Shows::Here, &web, Over, Over),
            (Shows::Here, &router, Browser, Browser),
            (Shows::Web, &home, Over, Home),
            (Shows::Web, &router, BrowserIfAsked, BrowserIfAsked),
            // An engine that says it of its own is wrong or taken over.
            (Shows::Here, &home, Nowhere, Nowhere),
            (Shows::Web, &web, Nowhere, Nowhere),
            (Shows::Web, &url("file:///etc/passwd"), Nowhere, Nowhere),
        ] {
            assert_eq!((Leads::of(from, to, true, true), Leads::of(from, to, true, false)), (touched, alone), "{from:?} to {to}");
        }
        for to in [&web, &router] {
            assert_eq!(Leads::of(Shows::Here, to, false, true), Browser, "{to}: as it was before the web was open");
        }
    }

    #[test]
    fn a_click_is_good_for_one_thing_and_for_a_second() {
        let mut hand = Hand::default();
        let now = Instant::now;
        assert!(!hand.takes(now()), "nobody has pressed anything");
        hand.acts();
        assert!(hand.takes(now()) && !hand.takes(now()), "the page tries twice");
        hand.acts();
        assert!(!hand.takes(now() + FOLLOWS + Duration::from_millis(1)), "it comes too late");
        // The page has opened something when the button went down, and tries again when it comes up.
        hand.acts();
        assert!(hand.takes(now()));
        hand.goes_on();
        assert!(!hand.takes(now()));
        hand.acts();
        hand.goes_on();
        assert!(hand.takes(now()));
    }

    #[test]
    fn a_page_copies_only_for_somebody() {
        let mut hand = Hand::default();
        assert!(!hand.was_there(Instant::now()), "nobody has pressed anything");
        hand.acts();
        assert!(hand.takes(Instant::now()) && hand.was_there(Instant::now()), "what it has opened does not count");
        assert!(hand.was_there(Instant::now() + FOLLOWS * 2), "it was busy");
        assert!(!hand.was_there(Instant::now() + LATELY * 2), "that was for something else");
    }

    #[test]
    fn a_page_of_the_web_leads_home_after_a_click_in_it() {
        let (home, now) = (url("http://localhost:3000/done"), Instant::now());
        let mut hand = Hand::default();
        assert!(!hand.leads_home(&home, now));
        hand.acts();
        assert!(hand.leads_home(&home, now) && hand.leads_home(&url("http://localhost:9000/"), now));
        assert!(!hand.leads_home(&home, now + RETURNS * 2));
    }

    #[test]
    fn who_is_signed_in_already_is_sent_back_to_where_they_came_from_and_nowhere_else() {
        let (home, later) = (url("http://localhost:3000/login"), |seconds| Instant::now() + Duration::from_secs(seconds));
        let mut hand = Hand::default();
        hand.acts();
        hand.goes_over(Shows::Here, Some(&home));
        assert!(hand.is_idle() && !hand.was_there(later(0)), "nobody has touched the page of the web");
        assert!(hand.leads_home(&url("http://localhost:3000/done?code=1"), later(1)));
        assert!(!hand.leads_home(&url("http://localhost:9000/"), later(1)), "another program of this computer");
        assert!(!hand.leads_home(&home, later(11)));
        // By way of the server at home and the web once more.
        hand.goes_over(Shows::Web, Some(&url("https://id.example.com/")));
        hand.goes_over(Shows::Here, Some(&home));
        assert!(hand.leads_home(&home, later(1)));

        let mut hand = Hand::default();
        hand.goes_over(Shows::Here, Some(&home));
        assert!(!hand.leads_home(&home, later(0)), "nobody has pressed anything at all");
    }

    #[test]
    fn an_address_that_was_typed_is_as_good_as_a_click_for_its_server() {
        let (home, later) = (url("http://localhost:3000/"), |seconds| Instant::now() + Duration::from_secs(seconds));
        // Its server sends the tab to the web at once, before there is a page of it.
        for there in [None, Some(url("about:blank")), Some(home.clone())] {
            let mut hand = Hand::default();
            hand.leads_to(&home);
            assert!(!hand.was_there(later(0)), "that is no click in the page");
            hand.goes_over(Shows::Here, there.as_ref());
            assert!(hand.leads_home(&url("http://localhost:3000/done?code=1"), later(1)), "{there:?}");
            assert!(!hand.leads_home(&url("http://localhost:9000/"), later(1)) && !hand.leads_home(&home, later(11)));
        }
        // A click of long ago does not take away from what was done just now.
        let mut hand = Hand { at: Some(Instant::now()), ..Hand::default() };
        hand.before = Some(later(60));
        hand.home = Some(home.origin());
        hand.goes_over(Shows::Here, None);
        assert!(hand.leads_home(&home, later(61)));
        for web in ["https://example.com/", "about:blank"] {
            let mut hand = Hand::default();
            hand.leads_to(&url(web));
            assert!(!hand.leads_home(&home, later(0)), "{web}");
        }
    }

    #[test]
    fn two_pages_that_send_the_tab_to_and_fro_are_stopped() {
        let (mut changes, begin) = (Changes::default(), Instant::now());
        let at = |seconds: u64| begin + Duration::from_secs(seconds);
        assert!((0..20).all(|n| changes.one_more(at(n * 3))), "now and then is no harm");
        changes.forget();
        assert!((0..5).all(|n| changes.one_more(at(n))) && !changes.one_more(at(5)));
        assert!(!changes.one_more(at(60)), "it stays stopped until somebody leads it on");
        changes.forget();
        assert!(changes.one_more(at(60)));
    }
}
