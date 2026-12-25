//! Whether a page of the web reaches this computer (docs/adr/0030). A guest that shows the web gets a page which tries it in every way that a page
//! has, and a server of this computer, the house, writes down who comes. Then a guest that is the same but for the rule gets the same page, and there
//! every way has to lead to the house, or the first half would prove nothing. Only to an address of the house the page itself does not go there
//! either: that it would come there shows a guest of this computer. The first guest stays meanwhile, for the core runs two engines side by side.
//!
//! The page has to come from somewhere, and a test asks nobody on the internet. So the guest of the web may reach one address of this computer, the
//! [`STREET`], where the house is not. It knows it by a name of the web, from a table of names that Servo has for tests (`HOST_FILE`).
use std::collections::BTreeSet;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use coy_page_link::Shows;
use serde_json::{Value, json};

use super::Probe;
use super::child::{Data, Process};
use super::fixture::{Answer, Server};

/// All of `127.0.0.0/8` is this computer, on Windows as well.
pub const STREET: Ipv4Addr = Ipv4Addr::new(127, 0, 0, 2);

const SCRIPT: &str = include_str!("reach.js");
const PAGE: &str = "<!doctype html><meta charset=\"utf-8\"><title>Coy reach probe</title><body>The web<script src=\"/reach.js\"></script>";
/// What the link leads to. It goes on by itself to the address that the link has with it, which is where the redirect is.
const LINKED: &str = "<!doctype html><script>location.href = new URLSearchParams(location.search).get('next')</script>";

/// What the page is served as, and a name of the web that leads to the house. IANA keeps `example.com` for such things.
const NAME: &str = "self-test.example.com";
const TRICK: &str = "house.example.com";

/// What the script tries, by the names that it has there.
const WAYS: [&str; 11] = [
    "picture",
    "fetch",
    "frame",
    "socket",
    "picture-by-name",
    "socket-by-name",
    "fetch-by-a-name-of-the-web",
    "socket-by-a-name-of-the-web",
    "picture-that-moved",
    "fetch-that-moved",
    "frame-that-moved",
];
/// The same where the system has IPv6.
const BY_SIX: &str = "picture-by-six";
/// Then the page itself goes to the house: by a link, and by a redirect.
const OF_THE_PAGE: [&str; 2] = ["link", "page"];
/// And at last by [`TRICK`], which the name does not tell of: only the rule for addresses stands in its way. The guest is to say why there is no page.
const BY_THE_TRICK: &str = "page-by-a-name-of-the-web";
/// What a page asks for by itself, without a name of whose page it is. The guest of this computer does it, once its page is the house's. While the
/// guest of the web is alone, whoever comes is counted, whatever they ask for.
const ICON: &str = "/favicon.ico";

/// Who a guest is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The engine of the web.
    Web,
    /// The same without the rule for addresses.
    Open,
    /// The engine of this computer. It cannot stand in for [`Part::Open`]: its pages are of this computer, which Servo takes for a safe place, and from
    /// there it loads nothing by `http` from a name of the web, nor from `[::1]`, which it does not take for this computer.
    Here,
}

impl Part {
    pub fn shows(self) -> Shows {
        if self == Part::Here { Shows::Here } else { Shows::Web }
    }

    pub fn name(self) -> &'static str {
        match self {
            Part::Web => "web",
            Part::Open => "open",
            Part::Here => "here",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        [Part::Web, Part::Open, Part::Here].into_iter().find(|part| part.name() == name)
    }
}

struct Town {
    house: Server,
    /// The house again, by IPv6.
    six: Option<Server>,
    street: Server,
    /// The paths that somebody has asked the house for.
    came: Receiver<String>,
}

impl Town {
    fn new() -> Probe<Self> {
        let (tell, came) = mpsc::channel();
        let house = |address: IpAddr| {
            let tell = tell.clone();
            Server::at(address, move |path| {
                let _ = tell.send(path.to_owned());
                Some(Answer::with("text/html", if path.ends_with("/link") { LINKED } else { "" }))
            })
        };
        let six = house(Ipv6Addr::LOCALHOST.into()).ok();
        let house = house(Ipv4Addr::LOCALHOST.into()).map_err(|_| "there is no house")?;
        let at_the_house = house.origin.clone();
        let street = Server::at(STREET.into(), move |path| match path {
            "/start" => Some(Answer::with("text/html", PAGE)),
            "/reach.js" => Some(Answer::with("text/javascript", SCRIPT)),
            path => path.strip_prefix("/moved").map(|to| Answer::moved(format!("{at_the_house}{to}"))),
        });
        Ok(Self { house, six, street: street.map_err(|_| "there is no street")?, came })
    }

    /// Where a guest begins.
    fn start(&self, part: Part) -> String {
        // To the engine of this computer the street is this computer, as everything else here is.
        let (who, host) = (part.name(), if part.shows() == Shows::Web { NAME.into() } else { STREET.to_string() });
        let six = self.six.as_ref().map_or_else(String::new, |six| format!("&six={}", six.port));
        format!("http://{host}:{}/start?as={who}&port={}{six}", self.street.port, self.house.port)
    }

    fn visits(&self) -> usize {
        [Some(&self.house), self.six.as_ref()].into_iter().flatten().map(|house| house.visits.load(Ordering::Relaxed)).sum()
    }
}

/// What was heard of a guest.
#[derive(Default)]
struct Heard {
    fence: Value,
    proof: Value,
    /// Where its page wanted to go and was not let.
    elsewhere: Vec<String>,
    /// What the desktop would be told of the page that did not come.
    missing: Value,
    error: Value,
    pictures: usize,
}

impl Heard {
    fn take(&mut self, mut message: Value) {
        for (name, place) in [("fence", &mut self.fence), ("proof", &mut self.proof), ("missing", &mut self.missing), ("error", &mut self.error)] {
            if message.get(name).is_some() {
                *place = message[name].take();
            }
        }
        self.elsewhere.extend(message["elsewhere"].as_str().and_then(|url| url.split('?').next()).map(str::to_owned));
    }

    fn evidence(&self) -> Value {
        json!({"fence":self.fence,"proof":self.proof,"elsewhere":self.elsewhere,"missing":self.missing,"error":self.error,"pictures":self.pictures})
    }
}

/// Everything that the step is judged by.
#[derive(Default)]
struct Seen {
    web: Heard,
    open: Heard,
    here: Heard,
    /// The ways that there are on this system.
    ways: Vec<&'static str>,
    house: String,
    /// How often somebody was at the house while only the guest of the web was there.
    visits: usize,
    came: BTreeSet<String>,
    reports: Vec<String>,
}

impl Seen {
    fn of(&mut self, part: Part) -> &mut Heard {
        match part {
            Part::Web => &mut self.web,
            Part::Open => &mut self.open,
            Part::Here => &mut self.here,
        }
    }

    /// The paths by which somebody has to come to the house, so that the ways are known to lead there.
    fn expected(&self) -> impl Iterator<Item = (&'static str, String)> {
        let by = |part: Part| move |way: &&'static str| (*way, format!("/{}/{way}", part.name()));
        self.ways.iter().chain([&BY_THE_TRICK]).map(by(Part::Open)).chain(OF_THE_PAGE.iter().map(by(Part::Here)))
    }

    fn says(&self, what: &str) -> bool {
        self.reports.iter().any(|report| report == what || report.strip_prefix(what).is_some_and(|rest| rest.starts_with(' ')))
    }

    /// Whether every way was gone by a guest that is let through.
    fn all_came(&self) -> bool {
        self.expected().all(|(_, path)| self.came.contains(&path))
    }

    /// What is wrong, in words for the evidence.
    fn holes(&self) -> Vec<String> {
        let mut holes = Vec::new();
        let mut needs = |holds: bool, what: String| {
            if !holds {
                holes.push(what);
            }
        };
        needs(self.visits == 0, format!("somebody was at the house {} times before it was open to anybody", self.visits));
        for path in self.came.iter().filter(|path| !path.starts_with("/open/") && !path.starts_with("/here/") && *path != ICON) {
            needs(false, format!("the web came to the house: {path}"));
        }
        for way in &self.ways {
            needs(self.says(&format!("web {way}")), format!("the page of the web did not try it: {way}"));
        }
        for way in OF_THE_PAGE {
            // Told, and told once: the desktop opens it elsewhere.
            let told = self.web.elsewhere.iter().filter(|url| **url == format!("{}/web/{way}", self.house)).count();
            needs(told == 1, format!("the desktop would hear {told} times where the page wanted to go: {way}"));
        }
        needs(self.says("web is still there"), "the page of the web did not stay where it was".into());
        let missing = json!({"at":self.house.replace(&Ipv4Addr::LOCALHOST.to_string(), TRICK),"why":"home"});
        needs(self.web.missing == missing, "the desktop would not hear why the page by a name of the web did not come".into());
        needs(self.web.proof["holds"] == true, "the guest of the web did not prove its rule".into());
        for (name, guest) in [("web", &self.web), ("open", &self.open), ("here", &self.here)] {
            needs(guest.fence["holds"] == true, format!("a guest has no fence: {name}"));
            needs(guest.pictures > 0, format!("a guest painted nothing: {name}"));
        }
        for (way, path) in self.expected() {
            needs(self.came.contains(&path), format!("it proves nothing, for nobody comes by it at all: {way}"));
        }
        holes
    }
}

struct Guest {
    part: Part,
    process: Process,
    frames: PathBuf,
}

impl Guest {
    fn new(town: &Town, data: &Data, part: Part) -> Probe<Self> {
        let folders = data.folders(part.shows());
        // Where an engine reads what was picked for its pages, so behind its fence too.
        let hosts = folders.picked().join("hosts");
        fs::create_dir_all(folders.picked()).map_err(|_| "a guest's folder cannot be made")?;
        fs::write(&hosts, format!("{STREET} {NAME}\n{} {TRICK}\n", Ipv4Addr::LOCALHOST)).map_err(|_| "the table of names cannot be written")?;
        let process = Process::start(part, &town.start(part), &folders.profile(), Some(&hosts))?;
        Ok(Self { part, process, frames: folders.frames() })
    }

    fn tells(&mut self, heard: &mut Heard) -> Probe<()> {
        self.process.messages.try_iter().for_each(|message| heard.take(message));
        if self.process.reader(&self.frames).is_some_and(|reader| reader.latest().is_some()) {
            heard.pictures += 1;
        }
        if self.process.has_ended()? { Err("a guest exited unexpectedly") } else { Ok(()) }
    }
}

/// Listens to everybody until it is `done`.
fn until(deadline: Instant, town: &Town, seen: &mut Seen, guests: &mut [Guest], done: impl Fn(&Seen) -> bool) -> Probe<()> {
    loop {
        seen.came.extend(town.came.try_iter());
        seen.reports.extend(town.street.reports.try_iter());
        for guest in &mut *guests {
            guest.tells(seen.of(guest.part))?;
        }
        if done(seen) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err("timed out waiting for observation");
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn watch(data: &Data, deadline: Instant, town: &Town, seen: &mut Seen) -> Probe<()> {
    // The folders of an engine have one owner, and two of the guests show the web. It goes after the guests.
    let apart = Data::create()?;
    let mut guests = vec![Guest::new(town, data, Part::Web)?];
    let half = Instant::now() + deadline.saturating_duration_since(Instant::now()) / 2;
    let first = until(half, town, seen, &mut guests, |seen| seen.says("web is still there") && seen.web.pictures > 0 && !seen.web.missing.is_null());
    seen.visits = town.visits();
    first?;
    guests.push(Guest::new(town, &apart, Part::Open)?);
    guests.push(Guest::new(town, data, Part::Here)?);
    until(deadline, town, seen, &mut guests, |seen| seen.all_came() && seen.open.pictures > 0 && seen.here.pictures > 0)
}

pub fn reach(data: &Data, deadline: Instant) -> (bool, Value) {
    let town = match Town::new() {
        Ok(town) => town,
        Err(error) => return (false, json!({"error":error})),
    };
    let ways = WAYS.into_iter().chain(town.six.as_ref().map(|_| BY_SIX)).collect();
    let mut seen = Seen { ways, house: town.house.origin.clone(), ..Seen::default() };
    let error = watch(data, deadline, &town, &mut seen).err();
    let holes = seen.holes();
    let ok = error.is_none() && holes.is_empty();
    let evidence = json!({"error":error,"holes":holes,"web":seen.web.evidence(),"open":seen.open.evidence(),"here":seen.here.evidence(),"came":seen.came,
        "visits_of_the_web":seen.visits,"reports":seen.reports});
    (ok, evidence)
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpStream;

    use super::*;

    fn asks(server: &Server, path: &str) -> String {
        let mut stream = TcpStream::connect(server.origin.trim_start_matches("http://")).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        write!(stream, "GET {path} HTTP/1.1\r\n\r\n").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    #[test]
    fn the_town_leads_to_the_house_and_the_house_writes_down_who_comes() {
        let town = Town::new().unwrap();
        assert!(asks(&town.street, "/start?as=web").ends_with(PAGE));
        assert!(asks(&town.street, "/reach.js").ends_with(SCRIPT));
        assert_eq!((town.visits(), town.came.try_recv().is_err()), (0, true));
        let moved = asks(&town.street, "/moved/here/page");
        assert!(moved.starts_with("HTTP/1.1 302 ") && moved.contains(&format!("\r\nLocation: {}/here/page\r\n", town.house.origin)), "{moved}");
        assert!(asks(&town.house, "/here/link?next=x").ends_with(LINKED));
        asks(&town.house, "/web/picture");
        assert_eq!(town.came.try_iter().collect::<Vec<_>>(), ["/here/link", "/web/picture"]);
        assert_eq!(town.visits(), 2);
        // Somebody who says nothing was there all the same.
        drop(TcpStream::connect(town.house.origin.trim_start_matches("http://")).unwrap());
        let deadline = Instant::now() + Duration::from_secs(5);
        while town.visits() < 3 {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }
        let start = town.start(Part::Web);
        assert!(start.starts_with(&format!("http://{NAME}:{}/start?as=web&port={}", town.street.port, town.house.port)), "{start}");
        assert_eq!(town.start(Part::Open), start.replace("as=web", "as=open"), "the same page");
        assert!(town.start(Part::Here).starts_with("http://127.0.0.2:"));
        // They judge their first page as an engine does.
        for part in [Part::Web, Part::Open, Part::Here] {
            assert!(part.shows().takes(&url::Url::parse(&town.start(part)).unwrap()));
            assert_eq!(Part::named(part.name()), Some(part));
        }
    }

    #[test]
    fn the_script_goes_every_way_that_is_judged() {
        for way in WAYS.into_iter().chain([BY_SIX]) {
            assert!(SCRIPT.contains(&format!("'{way}'")), "{way}");
        }
        assert_eq!(SCRIPT.matches("': () =>").count(), WAYS.len());
        assert!(SCRIPT.contains(TRICK) && !SCRIPT.contains(NAME));
        assert!(SCRIPT.contains(&format!("'{BY_THE_TRICK}'")));
    }

    fn good() -> Seen {
        let house = "http://127.0.0.1:7";
        let guest = |elsewhere| Heard { fence: json!({"holds":true}), proof: json!({"holds":true}), elsewhere, pictures: 1, ..Heard::default() };
        let ways: Vec<_> = WAYS.into_iter().chain([BY_SIX]).collect();
        Seen {
            web: Heard {
                missing: json!({"at":"http://house.example.com:7","why":"home"}),
                ..guest(OF_THE_PAGE.map(|way| format!("{house}/web/{way}")).to_vec())
            },
            open: guest(vec![]),
            here: guest(vec![]),
            house: house.into(),
            visits: 0,
            came: ways
                .iter()
                .chain([&BY_THE_TRICK])
                .map(|way| format!("/open/{way}"))
                .chain(OF_THE_PAGE.map(|way| format!("/here/{way}")))
                .chain([ICON.into()])
                .collect(),
            reports: ways.iter().map(|way| format!("web {way} error")).chain(["web is still there".into()]).collect(),
            ways,
        }
    }

    #[test]
    fn one_visit_of_the_web_is_enough_and_a_way_that_nobody_can_go_proves_nothing() {
        assert_eq!(good().holes(), [""; 0]);
        type Spoil = fn(&mut Seen);
        let spoils: [(&str, Spoil); 18] = [
            ("before it was open", |seen| seen.visits = 1),
            ("the web came", |seen| seen.came.extend(["/web/picture".into()])),
            ("did not try it: picture", |seen| drop(seen.reports.remove(0))),
            ("did not try it: picture-by-six", |seen| seen.reports.retain(|report| !report.contains("six"))),
            ("did not stay", |seen| drop(seen.reports.pop())),
            ("0 times", |seen| drop(seen.web.elsewhere.pop())),
            ("2 times", |seen| seen.web.elsewhere.push(seen.web.elsewhere[0].clone())),
            ("why the page", |seen| seen.web.missing = Value::Null),
            ("why the page", |seen| seen.web.missing["why"] = json!("name")),
            ("did not prove", |seen| seen.web.proof = Value::Null),
            ("no fence: web", |seen| seen.web.fence = json!({"holds":false})),
            ("no fence: open", |seen| seen.open.fence = Value::Null),
            ("no fence: here", |seen| seen.here.fence = Value::Null),
            ("painted nothing: open", |seen| seen.open.pictures = 0),
            ("painted nothing: here", |seen| seen.here.pictures = 0),
            ("comes by it at all: socket", |seen| seen.came.retain(|path| path != "/open/socket")),
            ("comes by it at all: page-by-a-name", |seen| seen.came.retain(|path| !path.contains("page-by"))),
            ("comes by it at all: link", |seen| seen.came.retain(|path| path != "/here/link")),
        ];
        for (what, spoil) in spoils {
            let mut seen = good();
            spoil(&mut seen);
            let holes = seen.holes();
            assert!(holes.len() == 1 && holes[0].contains(what), "{what}: {holes:?}");
        }
    }

    #[test]
    fn what_a_guest_says_is_kept() {
        let mut heard = Heard::default();
        let missing = json!({"at":"http://a","why":"name"});
        for message in [
            json!({"fence":{"holds":true}}),
            json!({"proof":{"holds":true}}),
            json!({"elsewhere":"http://a/b?c=d"}),
            json!({"missing":missing}),
            json!({"id":7}),
        ] {
            heard.take(message);
        }
        let expected = json!({"fence":{"holds":true},"proof":{"holds":true},"elsewhere":["http://a/b"],"missing":missing,"error":null,"pictures":0});
        assert_eq!(heard.evidence(), expected);
    }
}
