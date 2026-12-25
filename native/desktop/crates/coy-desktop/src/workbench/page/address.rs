//! The address of a page as a person reads it, the addresses in what a program printed, and whether anybody answers at one.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::ops::Range;
use std::time::Duration;

use coy_page_link::{Side, Typed, address_typed, at_home, side};
use coy_terminal::links::{self, Target};
use url::{Host, Url};

use super::leads::web_is_open;

/// How long a server of this computer may take to let somebody in. A closed port says no at once, but on Windows only after two seconds.
const LET_IN: Duration = Duration::from_secs(1);

/// How much of an address is shown. A page may keep all that it holds in its address, and lay out a line of that length is what the window
/// would then do at each change, and nothing else.
const LONGEST: usize = 2048;

/// The address without what goes without saying. Typed into the field it leads to the same page, but for one that is cut.
pub fn shown(url: &str) -> String {
    short(url, web_is_open())
}

/// `open`: whether the tab opens the web. There it is `https` that goes without saying, and `http` is worth a look.
fn short(url: &str, open: bool) -> String {
    let parsed = Url::parse(url).ok();
    let without = match parsed.as_ref().filter(|url| open && side(url) == Side::Web).map(Url::host) {
        None => "http://",
        Some(Some(Host::Domain(_))) => "https://",
        // A number that is typed without either gets `http`.
        Some(_) => "",
    };
    let plain = url.strip_prefix(without).unwrap_or(url);
    let bare = parsed.is_some_and(|url| url.path() == "/" && url.query().is_none() && url.fragment().is_none());
    let plain = if bare { plain.trim_end_matches('/') } else { plain };
    let end = plain.floor_char_boundary(LONGEST);
    if end < plain.len() { readable(&plain[..end]) + "…" } else { readable(plain) }
}

/// Letters of other scripts, which an address has as numbers, are letters again. Signs stay as they are: one of them could end the address.
fn readable(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('%') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let code = |code: &[u8]| {
            let [b'%', high, low] = code else { return None };
            Some((char::from(*high).to_digit(16)? * 16 + char::from(*low).to_digit(16)?) as u8)
        };
        let bytes: Vec<u8> = rest.as_bytes().chunks(3).map_while(code).collect();
        if bytes.is_empty() {
            out.push('%');
            rest = &rest[1..];
            continue;
        }
        rest = &rest[bytes.len() * 3..];
        let as_code = |bytes: &[u8], out: &mut String| bytes.iter().for_each(|byte| out.push_str(&format!("%{byte:02X}")));
        for part in bytes.utf8_chunks() {
            for letter in part.valid().chars() {
                if !letter.is_ascii() && letter.is_alphanumeric() { out.push(letter) } else { as_code(letter.encode_utf8(&mut [0; 4]).as_bytes(), &mut out) }
            }
            as_code(part.invalid(), &mut out);
        }
    }
    out + rest
}

/// Where in an address, as [`shown`], stands whose page it is: the host with its port.
pub fn whose(url: &str, shown: &str) -> Option<Range<usize>> {
    let host = host(url)?;
    let start = shown.find("://").map_or(0, |at| at + 3);
    // An address without a scheme may have one further on, in what is asked for.
    [0, start].into_iter().find(|start| shown[*start..].starts_with(&host)).map(|start| start..start + host.len())
}

/// `localhost:3000`: who the page is when it has no title, and who asks when it asks something.
pub fn host(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    let host = url.host_str()?;
    Some(url.port().map_or_else(|| host.to_owned(), |port| format!("{host}:{port}")))
}

/// Whether a server of this computer listens at the address. It waits for one that does not, so it is not for the thread of the window.
pub fn answers(url: &Url) -> bool {
    let Some(port) = url.port_or_known_default() else { return true };
    let hosts: Vec<IpAddr> = match url.host() {
        Some(Host::Ipv4(ip)) => vec![ip.into()],
        Some(Host::Ipv6(ip)) => vec![ip.into()],
        // In a trial of the web the engine finds out.
        Some(Host::Domain(name)) if cfg!(feature = "the-web") && !name.ends_with("localhost") => return true,
        // Some servers listen at one of the two alone.
        Some(Host::Domain(_)) => vec![Ipv4Addr::LOCALHOST.into(), Ipv6Addr::LOCALHOST.into()],
        // The empty page.
        None => return true,
    };
    hosts.into_iter().any(|host| TcpStream::connect_timeout(&SocketAddr::new(host, port), LET_IN).is_ok())
}

/// The address of this computer that a piece of code is, whether its scheme is written out or not.
pub fn in_code(code: &str) -> Option<Url> {
    let begins = ["http://", "https://", "localhost:", "127.0.0.1:", "[::1]:"].iter().any(|start| code.starts_with(start));
    match address_typed(code) {
        Typed::Here(url) if begins => Some(url),
        _ => None,
    }
}

/// The addresses of this computer in what a program printed.
pub fn in_output(text: &str) -> Vec<(Range<usize>, String)> {
    let mut found = Vec::new();
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        // Most lines have none, and looking closer takes its time.
        if line.contains("://") {
            for link in links::find(line) {
                if let Target::Web(address) = link.target
                    && Url::parse(&address).is_ok_and(|url| at_home(&url))
                {
                    found.push((start + link.range.start..start + link.range.end, address));
                }
            }
        }
        start += line.len();
    }
    found
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn an_address_is_shown_short_and_leads_back_to_the_same_page() {
        for (url, expected) in [
            ("http://localhost:3000/", "localhost:3000"),
            ("http://localhost:3000/a/", "localhost:3000/a/"),
            ("http://localhost:3000/?q=1", "localhost:3000/?q=1"),
            ("https://localhost:8443/", "https://localhost:8443"),
            ("http://localhost/%ED%95%9C%EA%B8%80?q=%EA%B0%80%20%EB%82%98", "localhost/한글?q=가%20나"),
            ("http://localhost/100%25/%2F/%FF%ED%95", "localhost/100%25/%2F/%FF%ED%95"),
            ("about:blank", "about:blank"),
        ] {
            assert_eq!(shown(url), expected);
            assert_eq!(address_typed(expected), Typed::Here(Url::parse(url).unwrap()), "{expected}");
        }
        let long = format!("http://localhost:3000/#{}", "a".repeat(100_000));
        let cut = shown(&long);
        assert!(cut.starts_with("localhost:3000/#a") && cut.ends_with("a…") && cut.len() < LONGEST + 4, "{}", cut.len());
        // What the page itself put there is no reason to stumble.
        assert_eq!(readable("a%"), "a%");
        assert_eq!(readable("%zz%4"), "%zz%4");
    }

    #[test]
    fn an_address_of_the_web_says_when_it_is_not_encrypted() {
        for (url, expected) in [
            ("https://example.com/", "example.com"),
            ("https://example.com:8443/a?b", "example.com:8443/a?b"),
            ("https://ko.wikipedia.org/wiki/%ED%95%9C%EA%B8%80", "ko.wikipedia.org/wiki/한글"),
            ("http://example.com/", "http://example.com"),
            ("https://8.8.8.8/", "https://8.8.8.8"),
            ("http://8.8.8.8/", "http://8.8.8.8"),
        ] {
            assert_eq!(short(url, true), expected);
            assert_eq!(address_typed(expected), Typed::Elsewhere(Url::parse(url).unwrap()), "{expected}");
        }
        for (url, expected) in
            [("http://localhost:3000/", "localhost:3000"), ("https://localhost/", "https://localhost"), ("http://192.168.0.1/", "192.168.0.1")]
        {
            assert_eq!((short(url, true).as_str(), short(url, false).as_str()), (expected, expected), "as it always was");
        }
        assert_eq!((short("https://example.com/", false).as_str(), short("http://example.com/", false).as_str()), ("https://example.com", "example.com"));
    }

    #[test]
    fn whose_a_page_is_stands_out() {
        let whose = |url: &str| {
            let shown = short(url, true);
            whose(url, &shown).map(|range| shown[range].to_owned())
        };
        assert_eq!(whose("https://example.com/a?to=https://example.org/").as_deref(), Some("example.com"));
        assert_eq!(whose("http://example.com:8080/a").as_deref(), Some("example.com:8080"));
        assert_eq!(whose("http://localhost:3000/a").as_deref(), Some("localhost:3000"));
        assert_eq!(whose("https://http.example.com/http://").as_deref(), Some("http.example.com"));
        assert_eq!(whose("about:blank"), None);
    }

    #[test]
    fn a_page_is_called_by_its_host_and_port() {
        assert_eq!(host("http://localhost:3000/a?b").as_deref(), Some("localhost:3000"));
        assert_eq!(host("http://app.localhost/").as_deref(), Some("app.localhost"));
        assert_eq!(host("http://[::1]:5173/").as_deref(), Some("[::1]:5173"));
        assert_eq!((host("about:blank"), host("")), (None, None));
    }

    #[test]
    fn a_server_answers_or_does_not() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let url = |host: &str| Url::parse(&format!("http://{host}:{port}/")).unwrap();
        assert!(answers(&url("127.0.0.1")) && answers(&url("localhost")) && answers(&url("app.localhost")));
        drop(server);
        assert!(!answers(&url("127.0.0.1")) && !answers(&url("localhost")));
        assert!(answers(&Url::parse("about:blank").unwrap()));
    }

    #[test]
    fn code_is_an_address_only_beyond_doubt() {
        let to = |code: &str| in_code(code).map(String::from);
        assert_eq!(to("http://localhost:3000").as_deref(), Some("http://localhost:3000/"));
        assert_eq!(to("localhost:5173/app").as_deref(), Some("http://localhost:5173/app"));
        assert_eq!(to("127.0.0.1:8080").as_deref(), Some("http://127.0.0.1:8080/"));
        for other in ["3000", ":3000", "localhost", "https://coy.dev", "localhost:port", "localhost:3000 and more", "a.rs:12", "localhost.rs:4"] {
            assert_eq!(to(other), None, "{other}");
        }
    }

    #[test]
    fn the_output_of_a_server_names_its_address() {
        let output =
            "  VITE ready\n  ➜  Local:   http://localhost:5173/\n  ➜  Network: http://192.168.0.2:5173/\nsee https://vite.dev, or (http://127.0.0.1:5173/a).\n";
        let found = in_output(output);
        assert_eq!(found.iter().map(|(range, _)| &output[range.clone()]).collect::<Vec<_>>(), ["http://localhost:5173/", "http://127.0.0.1:5173/a"]);
        assert!(found.iter().all(|(range, address)| output[range.clone()] == *address));
        assert!(in_output("nothing: here").is_empty());
    }
}
