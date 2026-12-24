//! Whose an address is: this computer's, the web's, the person's own browser's or nobody's. Both ends ask here, so that they cannot differ.
use std::net::IpAddr;

use serde::{Deserialize, Serialize};
use url::{Host, Url};

/// The two engines (docs/adr/0030). By these words the core tells an engine which one it is, and an engine takes no page that is for the other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Shows {
    /// Pages of this computer.
    #[default]
    Here,
    Web,
}

/// Whose an address is, whoever asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// This computer serves it.
    Here,
    /// The web, at a public name or a public address.
    Web,
    /// Neither, and yet a page: a device in the house, or an address that pretends to be another. The person's own browser opens it.
    Browser,
    /// No page at all: a file, a script, another program's scheme. Nobody opens it because a page asked.
    Nowhere,
}

/// Where an address leads, for one of the two engines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// This engine may load it.
    Here,
    /// Another one shows it: the other engine or the person's own browser. [`side`] says which.
    Elsewhere,
    /// Neither: a file, a script, another program's scheme. Nobody opens it because a page asked.
    Nowhere,
}

/// Judges a parsed address, never its text: `http://127.0.0.1@example.com` starts like one of this computer and is not.
///
/// Not of this computer, although it may lead here: `0.0.0.0` (what a server listens on, no address to go to), an IPv4 address inside an
/// IPv6 one, and `localhost.` with a dot at its end, which a resolver may ask the network for. Nor is one of these of the web.
///
/// A name of the web may still lead into the house, which only whoever looks it up can know. The engine of the web refuses it when it connects.
pub fn side(url: &Url) -> Side {
    if is_empty_page(url) {
        return Side::Here;
    }
    if !matches!(url.scheme(), "http" | "https") {
        return Side::Nowhere;
    }
    // A name before the host is how an address pretends to be another, and no server of one's own needs it.
    if !url.username().is_empty() || url.password().is_some() {
        return Side::Browser;
    }
    let (ours, public) = match url.host() {
        Some(Host::Domain(name)) => (is_localhost(name), is_public_name(name)),
        Some(Host::Ipv4(address)) => (address.is_loopback(), coy_engine_reach::is_of_the_web(address.into())),
        Some(Host::Ipv6(address)) => (address.is_loopback(), coy_engine_reach::is_of_the_web(address.into())),
        None => (false, false),
    };
    match (ours, public) {
        (true, _) => Side::Here,
        (_, true) => Side::Web,
        _ => Side::Browser,
    }
}

/// The empty page of a new tab, which either engine shows.
fn is_empty_page(url: &Url) -> bool {
    url.as_str() == "about:blank"
}

fn is_localhost(name: &str) -> bool {
    name == "localhost" || name.strip_suffix(".localhost").is_some_and(|below| below.split('.').all(|label| !label.is_empty()))
}

/// The ends of names that are nobody's on the web: those that IANA keeps for other uses
/// (<https://www.iana.org/assignments/special-use-domain-names>), and the ones that houses and companies use although nobody gave them out (RFC
/// 6762, appendix G).
const PRIVATE_ENDS: [&str; 14] =
    ["localhost", "local", "home.arpa", "test", "invalid", "example", "onion", "alt", "internal", "intranet", "private", "corp", "home", "lan"];

/// `example.com`, but neither a lone word, which only a network of one's own knows, nor one of [`PRIVATE_ENDS`].
fn is_public_name(name: &str) -> bool {
    let name = name.strip_suffix('.').unwrap_or(name);
    let is_private = |end: &&str| name.strip_suffix(end).is_some_and(|before| before.is_empty() || before.ends_with('.'));
    is_site(name) && !PRIVATE_ENDS.iter().any(is_private)
}

impl Shows {
    pub fn place(self, url: &Url) -> Place {
        match (side(url), self) {
            _ if is_empty_page(url) => Place::Here,
            (Side::Nowhere, _) => Place::Nowhere,
            (Side::Here, Self::Here) | (Side::Web, Self::Web) => Place::Here,
            // A trial by hand of a desktop that knows one engine alone.
            _ if cfg!(feature = "the-web") && self == Self::Here && url.username().is_empty() && url.password().is_none() => Place::Here,
            _ => Place::Elsewhere,
        }
    }

    /// Whether this engine may load the address.
    pub fn takes(self, url: &Url) -> bool {
        self.place(url) == Place::Here
    }
}

/// Where an address leads for the engine of this computer.
pub fn place(url: &Url) -> Place {
    Shows::Here.place(url)
}

/// Whether this computer serves the address.
pub fn at_home(url: &Url) -> bool {
    place(url) == Place::Here
}

/// What a person's text in the address field means.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Typed {
    Here(Url),
    Elsewhere(Url),
    /// No address. There is no search here.
    Nothing,
}

/// Reads the text of an address field: a port alone is one of this computer (`3000`, `:3000/x`), a name without a scheme gets one.
pub fn address_typed(text: &str) -> Typed {
    let text = text.trim();
    if text.is_empty() || text.contains(char::is_whitespace) {
        return Typed::Nothing;
    }
    if let Some(typed) = port_first(text) {
        return typed;
    }
    // `localhost:3000` parses as an address of the scheme `localhost`, so only what has one written out counts as having one.
    if text.contains("://") || text.get(..6).is_some_and(|start| start.eq_ignore_ascii_case("about:")) {
        return judged(text);
    }
    let Ok(plain) = Url::parse(&format!("http://{text}")) else {
        return Typed::Nothing;
    };
    if at_home(&plain) {
        return Typed::Here(plain);
    }
    // `a@example.com` is where a letter goes, and `mailto:a@example.com` parses as a password.
    if !plain.username().is_empty() || plain.password().is_some() {
        return Typed::Nothing;
    }
    match plain.host() {
        // A device in the house rarely has a certificate.
        Some(Host::Ipv4(_) | Host::Ipv6(_)) => Typed::Elsewhere(plain),
        Some(Host::Domain(name)) if is_site(name) => judged(&format!("https://{text}")),
        _ => Typed::Nothing,
    }
}

/// `3000/x` and `:3000/x`. Without this a number is an IPv4 address (`3000` is `0.0.11.184`).
fn port_first(text: &str) -> Option<Typed> {
    let rest = text.strip_prefix(':').unwrap_or(text);
    let port = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(if port.parse::<u16>().is_ok_and(|port| port > 0) { judged(&format!("http://localhost:{rest}")) } else { Typed::Nothing })
}

/// `example.com`, but no lone word, which is a search in a browser and here a slip.
fn is_site(name: &str) -> bool {
    let name = name.strip_suffix('.').unwrap_or(name);
    name.contains('.') && name.split('.').all(|label| !label.is_empty())
}

fn judged(text: &str) -> Typed {
    match Url::parse(text) {
        Ok(url) => match place(&url) {
            Place::Here => Typed::Here(url),
            Place::Elsewhere => Typed::Elsewhere(url),
            Place::Nowhere => Typed::Nothing,
        },
        Err(_) => Typed::Nothing,
    }
}

/// Whether the engine's address is one a desktop may connect to and tell its token.
pub(crate) fn is_loopback(address: &std::net::SocketAddr) -> bool {
    match address.ip() {
        IpAddr::V4(ip) => ip.is_loopback(),
        IpAddr::V6(ip) => ip.is_loopback(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_judged_by_where_it_leads_and_not_by_how_it_looks() {
        use Place::*;
        for (text, expected, why) in [
            ("http://localhost", Here, "the name of this computer"),
            ("https://localhost:8443/a?b#c", Here, "a port, a path and a certificate change nothing"),
            ("HTTP://LOCALHOST:3000", Here, "scheme and host have no case"),
            ("http://app.localhost:3000", Here, "a name below .localhost is this computer (RFC 6761)"),
            ("http://a.b.localhost", Here, "at any depth"),
            ("http://127.0.0.1:5173", Here, "the loopback address"),
            ("http://127.8.9.10", Here, "all of 127.0.0.0/8 is loopback"),
            ("http://127.1", Here, "the short form of 127.0.0.1"),
            ("http://0x7f.1", Here, "127.0.0.1 with a hexadecimal part"),
            ("http://2130706433", Here, "127.0.0.1 as one number"),
            ("http://017700000001", Here, "127.0.0.1 as an octal number"),
            ("http://[::1]:3000", Here, "the loopback address of IPv6"),
            ("http://[0:0:0:0:0:0:0:1]", Here, "the same, written out"),
            ("http://loc%61lhost", Here, "the parser decodes the name before anyone asks for it"),
            ("http://ｌｏｃａｌｈｏｓｔ", Here, "wide letters are mapped to plain ones, as every browser does"),
            ("http://localhost\\@evil.com", Here, "a backslash ends the host, so this is a path of localhost"),
            ("about:blank", Here, "the empty page of a new tab"),
            ("http://localhost.evil.com", Elsewhere, "a name of evil.com"),
            ("http://evil.com/localhost", Elsewhere, "localhost is only its path"),
            ("http://evil.com#localhost", Elsewhere, "or its fragment"),
            ("http://localhost@evil.com", Elsewhere, "localhost is the user, evil.com the host"),
            ("http://127.0.0.1:80@evil.com", Elsewhere, "a user and a password that look like a host and a port"),
            ("http://localhost%2eevil.com", Elsewhere, "decoded, it is a name of evil.com"),
            ("http://user@localhost", Elsewhere, "an address with a user pretends too easily"),
            ("http://:secret@localhost", Elsewhere, "nor one with a password alone"),
            ("http://notlocalhost", Elsewhere, "the name ends alike and is another"),
            ("http://localhost.", Elsewhere, "with the dot a resolver may ask the network"),
            ("http://x.localhost.", Elsewhere, "the same below it"),
            ("http://.localhost", Elsewhere, "nothing stands before the dot"),
            ("http://a..localhost", Elsewhere, "an empty part is no name"),
            ("http://127.0.0.1.nip.io", Elsewhere, "a public name that somebody else answers for"),
            ("http://0.0.0.0:3000", Elsewhere, "what a server listens on, not where it is"),
            ("http://0", Elsewhere, "0.0.0.0 again"),
            ("http://128.0.0.1", Elsewhere, "one past the block"),
            ("http://192.168.0.2", Elsewhere, "another device of the house"),
            ("http://169.254.169.254", Elsewhere, "a cloud's own service"),
            ("http://[::ffff:127.0.0.1]", Elsewhere, "an IPv4 address inside an IPv6 one, which programs read differently"),
            ("http://[::]", Elsewhere, "the IPv6 form of 0.0.0.0"),
            ("http://[::2]", Elsewhere, "only ::1 is loopback"),
            ("file:///etc/passwd", Nowhere, "a file is no page that is served"),
            ("ftp://localhost", Nowhere, "another protocol"),
            ("ws://localhost:3000", Nowhere, "no page either"),
            ("javascript:alert(1)", Nowhere, "a script"),
            ("data:text/html,localhost", Nowhere, "a page out of the address itself"),
            ("blob:http://localhost/1", Nowhere, "made by a page, served by nobody"),
            ("about:srcdoc", Nowhere, "only about:blank is meant"),
            ("about:blank?x", Nowhere, "and only as it is"),
            ("mailto:a@localhost", Nowhere, "another program's"),
        ] {
            let url = Url::parse(text).unwrap_or_else(|error| panic!("{text}: {error}"));
            assert_eq!(place(&url), expected, "{text}: {why}");
            assert_eq!(at_home(&url), expected == Here, "{text}");
        }
    }

    #[test]
    fn an_address_belongs_to_one_engine_to_the_persons_browser_or_to_nobody() {
        use Side::*;
        for (text, expected, why) in [
            ("http://localhost:3000", Here, "this computer"),
            ("http://app.localhost", Here, "a name below it"),
            ("http://127.0.0.2", Here, "all of the block is loopback"),
            ("https://[::1]", Here, "and that of IPv6"),
            ("about:blank", Here, "the empty page, which the other engine shows as well"),
            ("https://example.com", Web, "a name of the web"),
            ("http://example.com:8080/a?b#c", Web, "a port, a path and no certificate change nothing"),
            ("https://한국.kr", Web, "a name in another script"),
            ("https://example.com.", Web, "the dot at the end is that of the root"),
            ("https://localhost.evil.com", Web, "a name of evil.com"),
            ("https://127.0.0.1.nip.io", Web, "by its name. Where that leads is judged by whoever connects"),
            ("https://glocal", Browser, "a lone word is a name of one's own network"),
            ("https://glocal.com", Web, "it only ends like one"),
            ("https://my.local.com", Web, "it only has one in it"),
            ("http://8.8.8.8", Web, "a public address"),
            ("https://[2606:4700:4700::1111]", Web, "and one of IPv6"),
            ("http://134744072", Web, "8.8.8.8 as one number"),
            ("http://192.168.0.1", Browser, "the router"),
            ("http://10.0.0.7:8080", Browser, "a device in the house"),
            ("http://100.101.102.103", Browser, "one in a private network over the web"),
            ("http://169.254.169.254", Browser, "a cloud's own service"),
            ("http://[fe80::1]", Browser, "a device in the house, by IPv6"),
            ("http://[fd00::1]", Browser, "the same"),
            ("http://0.0.0.0:3000", Browser, "it may lead to this computer, and says so to nobody"),
            ("http://[::]", Browser, "the same"),
            ("http://[::ffff:127.0.0.1]", Browser, "this computer, disguised"),
            ("http://[::ffff:8.8.8.8]", Browser, "the web, disguised"),
            ("http://nas.local", Browser, "a name that devices in the house give themselves"),
            ("http://printer.lan", Browser, "one that routers give"),
            ("http://fritz.box.home.arpa", Browser, "the one that routers should give"),
            ("http://home.arpa", Browser, "its end alone"),
            ("http://wiki.corp", Browser, "a company's own"),
            ("http://api.internal", Browser, "the same, or a cloud's"),
            ("http://a.test", Browser, "nobody's name"),
            ("http://nas.local.", Browser, "with the dot at the end"),
            ("http://localhost.", Browser, "with the dot a resolver may ask the network"),
            ("http://x.localhost.", Browser, "the same below it"),
            ("http://a..localhost", Browser, "an empty part is no name"),
            ("http://.example.com", Browser, "nor is this one"),
            ("http://router", Browser, "a lone word"),
            ("http://localhost@example.com", Browser, "a user that looks like a host"),
            ("https://user:secret@example.com", Browser, "a user and a password"),
            ("http://user@localhost", Browser, "nor does this computer need one"),
            ("file:///etc/passwd", Nowhere, "a file is no page that is served"),
            ("ws://example.com", Nowhere, "no page either"),
            ("data:text/html,x", Nowhere, "a page out of the address itself"),
            ("blob:https://example.com/1", Nowhere, "made by a page, served by nobody"),
            ("javascript:alert(1)", Nowhere, "a script"),
            ("about:srcdoc", Nowhere, "only about:blank is meant"),
            ("mailto:a@example.com", Nowhere, "another program's"),
        ] {
            let url = Url::parse(text).unwrap_or_else(|error| panic!("{text}: {error}"));
            assert_eq!(side(&url), expected, "{text}: {why}");
            let takes = [Shows::Here, Shows::Web].map(|shows| shows.takes(&url));
            let empty = text == "about:blank";
            assert_eq!(takes, [expected == Here, expected == Web || empty], "{text}: no address but the empty page is for both");
            // What an engine does not take is somebody else's, unless it is nobody's. So nothing is lost between the two.
            for shows in [Shows::Here, Shows::Web] {
                assert_eq!(shows.place(&url) == Place::Nowhere, expected == Nowhere, "{text}");
            }
        }
    }

    #[test]
    fn an_engine_is_told_which_one_it_is_by_a_word() {
        for (word, shows) in [("\"here\"", Shows::Here), ("\"web\"", Shows::Web)] {
            assert_eq!(serde_json::from_str::<Shows>(word).unwrap(), shows);
            assert_eq!(serde_json::to_string(&shows).unwrap(), word);
        }
        assert!(serde_json::from_str::<Shows>("\"both\"").is_err());
        assert_eq!(Shows::default(), Shows::Here);
    }

    #[test]
    fn what_a_person_types_gets_the_rest_of_its_address() {
        let here = |text: &str| Typed::Here(Url::parse(text).unwrap());
        let elsewhere = |text: &str| Typed::Elsewhere(Url::parse(text).unwrap());
        for (text, expected) in [
            ("3000", here("http://localhost:3000/")),
            (" 3000\n", here("http://localhost:3000/")),
            (":3000/x", here("http://localhost:3000/x")),
            ("3000/a?b=1#c", here("http://localhost:3000/a?b=1#c")),
            ("localhost", here("http://localhost/")),
            ("localhost:3000", here("http://localhost:3000/")),
            ("LocalHost:3000/X", here("http://localhost:3000/X")),
            ("app.localhost:3000", here("http://app.localhost:3000/")),
            ("127.0.0.1:8080", here("http://127.0.0.1:8080/")),
            ("127.1", here("http://127.0.0.1/")),
            ("[::1]:3000", here("http://[::1]:3000/")),
            ("https://localhost", here("https://localhost/")),
            ("about:blank", here("about:blank")),
            ("About:Blank", Typed::Nothing),
            ("example.com", elsewhere("https://example.com/")),
            ("example.com:8443/a", elsewhere("https://example.com:8443/a")),
            ("한국.kr", elsewhere("https://한국.kr")),
            ("https://example.com/a b", Typed::Nothing),
            ("https://example.com/a", elsewhere("https://example.com/a")),
            ("http://example.com", elsewhere("http://example.com/")),
            ("http://localhost.evil.com", elsewhere("http://localhost.evil.com/")),
            ("localhost.evil.com", elsewhere("https://localhost.evil.com/")),
            ("localhost@evil.com", Typed::Nothing),
            ("https://localhost@evil.com", elsewhere("https://localhost@evil.com/")),
            ("192.168.0.2:8080", elsewhere("http://192.168.0.2:8080/")),
            ("0.0.0.0:3000", elsewhere("http://0.0.0.0:3000/")),
            ("", Typed::Nothing),
            ("   ", Typed::Nothing),
            ("hello", Typed::Nothing),
            ("two words", Typed::Nothing),
            ("0", Typed::Nothing),
            (":", Typed::Nothing),
            ("70000", Typed::Nothing),
            ("a..b", Typed::Nothing),
            ("file:///etc/passwd", Typed::Nothing),
            ("javascript:alert(1)", Typed::Nothing),
            ("mailto:a@example.com", Typed::Nothing),
            ("https://", Typed::Nothing),
        ] {
            assert_eq!(address_typed(text), expected, "{text:?}");
        }
    }
}
